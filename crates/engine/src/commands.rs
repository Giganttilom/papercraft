//! Command registry and JSON dispatch for headless & UI parity.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use image::ImageDecoder;
use papercraft_color::Color;
use papercraft_compose::{
    PdfDocumentSummary, PdfError, PdfExportSession, PdfExportStep, PdfPageRenderer,
    RenderedPdfPage, export_notebook_pdf, export_notebook_pdf_pages, inspect_pdf,
    looks_like_svg_bytes, normalize_and_validate_svg, render_document, render_document_svg,
    render_math_equation, render_pdf_page_rgba, render_svg_to_rgba_unmultiplied,
    svg::parse_svg_tree, with_pdf_renderer,
};
use papercraft_doc::{
    BUILTIN_PALETTE_CLASSIC_ID, BufferAveraging, BufferPreprocessor, ColorPalettePreset,
    CustomPaperTemplate, CustomPenPreset, CustomTemplateKind, DEFAULT_TEXT_LETTER_SPACING,
    DEFAULT_TEXT_LINE_SPACING, Document, EmbeddedPdf, EraserMode, GeometricShape, HighlighterMode,
    InfiniteThemeConfig, InfiniteThemePreset, InkStroke, LibrarySortBy, LibraryViewMode,
    MAX_CUSTOM_PRESETS, MAX_CUSTOM_TEMPLATE_IMAGE_BYTES, MAX_CUSTOM_TEMPLATE_PDF_BYTES,
    MAX_CUSTOM_TEMPLATES, MAX_ELEMENT_IMAGES, MAX_ELEMENT_NAME_LEN, MAX_ELEMENT_SHAPES,
    MAX_ELEMENT_STROKES, MAX_ELEMENT_TEXTS, MAX_IMAGE_PIXEL_DIM, MAX_IMAGE_PNG_BYTES,
    MAX_IMAGE_SVG_BYTES, MAX_INFINITE_THEME_PRESETS, MAX_LIBRARY_FOLDERS, MAX_LIBRARY_TAG_COLORS,
    MAX_PAGE_IMAGE_BYTES, MAX_PAGE_IMAGES, MAX_PAGE_SHAPES, MAX_PAGE_TEXT_CHARS,
    MAX_PAGE_TEXT_ITEMS, MAX_PALETTE_COLORS, MAX_PALETTE_PRESETS, MAX_POLYGON_VERTICES,
    MAX_SAVED_ELEMENTS, MAX_STYLE_FAVORITES, MAX_TEXT_CHARS, MathEquation, NotebookCover,
    NotebookPage, NotebookPreset, PageImage, PageOrientation, PageResolutionPreset,
    PageSelectionClipboard, PaletteTarget, PaperColor, PaperTemplate, PdfPageBackdrop, PenKind,
    PenPreset, PenSettings, PressureCurve, PressureCurvePreset, SavedElement, ShapeKind,
    ShapeLineStyle, SmoothingConfig, StabilizationPreset, StabilizerMode, StrokeId, StrokeSample,
    StyleFavorite, StylusButtonAction, StylusButtonConfig, TextAlignment, TextFont, TextItem,
    TextSpan, ToolbarPosition, UiTheme, UserStudioConfig, base64_decode_bytes_unbounded,
    base64_decode_bytes_with_limit, folder_path_suffix, normalize_sticker_folders_and_elements,
    sanitize_folder_path, sanitize_infinite_preset_name, sanitize_library_folders,
    sanitize_link_url, sanitize_notebook_tag, sanitize_notebook_tags, sanitize_notebook_title,
    sanitize_palette_name, sanitize_pdf_name, sanitize_preset_description, sanitize_preset_id,
    sanitize_preset_name, sanitize_template_id,
};
use papercraft_format::{
    PackagedTrashEntry, StickerPack, WorkspacePackage, load_document, load_document_bytes,
    load_package_bytes, load_sticker_pack_bytes, save_document, save_document_bytes,
    save_package_bytes, save_sticker_pack_bytes,
};
use papercraft_geom::Point;
use papercraft_paint::eraser::erase_strokes_and_highlighter_shapes;
use papercraft_paint::{evaluate_scribble_erase, recognize_drawn_shape};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{EngineError, MAX_NOTEBOOKS, Session, ToolKind};

const MAX_COMMAND_POINTS: usize = 100_000;
const MAX_PATH_LEN: usize = 512;

/// Metadata describing an engine command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
}

const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "page.add",
        label: "Add Page",
        description: "Insert a blank page after the active page in the current notebook",
    },
    CommandSpec {
        id: "page.select",
        label: "Select Page",
        description: "Switch to a specific page index inside the active notebook",
    },
    CommandSpec {
        id: "page.duplicate",
        label: "Duplicate Page",
        description: "Duplicate the active notebook page with its ink, text, and geometric shapes",
    },
    CommandSpec {
        id: "page.remove",
        label: "Remove Page",
        description: "Delete a page from the active notebook while keeping at least one page",
    },
    CommandSpec {
        id: "page.move",
        label: "Reorder Page",
        description: "Move a page to another position inside the active notebook",
    },
    CommandSpec {
        id: "page.setBookmark",
        label: "Bookmark Page",
        description: "Mark or toggle a page as bookmarked inside the active notebook",
    },
    CommandSpec {
        id: "page.rotate",
        label: "Rotate Page",
        description: "Rotate one or more pages in 90-degree clockwise steps",
    },
    CommandSpec {
        id: "page.setSize",
        label: "Set Page Size",
        description: "Set preset dimensions, orientation, or custom width and height for one or more pages",
    },
    CommandSpec {
        id: "page.applyTemplateAll",
        label: "Apply Template to All Pages",
        description: "Apply a built-in ruling, tint, or custom template across every page in the notebook",
    },
    CommandSpec {
        id: "page.batchDuplicate",
        label: "Duplicate Selected Pages",
        description: "Duplicate one or more selected pages inside the active notebook",
    },
    CommandSpec {
        id: "page.batchRemove",
        label: "Remove Selected Pages",
        description: "Remove multiple selected pages while preserving at least one page",
    },
    CommandSpec {
        id: "page.transfer",
        label: "Transfer Pages",
        description: "Copy or move selected pages into another notebook or a new notebook",
    },
    CommandSpec {
        id: "notebook.create",
        label: "Create Notebook",
        description: "Create a new multi-page notebook from a preset or custom settings",
    },
    CommandSpec {
        id: "notebook.select",
        label: "Select Notebook",
        description: "Switch the workspace to another open notebook in the library",
    },
    CommandSpec {
        id: "notebook.rename",
        label: "Rename Notebook",
        description: "Rename the active notebook or change its cover theme",
    },
    CommandSpec {
        id: "notebook.setMetadata",
        label: "Update Notebook Metadata",
        description: "Set folder placement, favorite status, or label tags on a notebook",
    },
    CommandSpec {
        id: "notebook.merge",
        label: "Merge Notebooks",
        description: "Append every page of one notebook onto another notebook",
    },
    CommandSpec {
        id: "library.folder.create",
        label: "Create Library Folder",
        description: "Create a nested folder path in the notebook library",
    },
    CommandSpec {
        id: "library.folder.rename",
        label: "Rename Library Folder",
        description: "Rename or move a library folder and all subfolders/notebooks inside it",
    },
    CommandSpec {
        id: "library.folder.delete",
        label: "Delete Library Folder",
        description: "Remove a library folder and relocate its notebooks safely",
    },
    CommandSpec {
        id: "library.folder.setColor",
        label: "Set Library Folder Color",
        description: "Set or clear a custom color on a library folder",
    },
    CommandSpec {
        id: "library.tag.setColor",
        label: "Set Library Tag Color",
        description: "Set or clear a custom color on a library tag",
    },
    CommandSpec {
        id: "library.setViewPrefs",
        label: "Set Library View Preferences",
        description: "Switch between Grid and List views or change library sort order",
    },
    CommandSpec {
        id: "template.saveFromImage",
        label: "Save Image Template",
        description: "Save an uploaded image as a reusable custom paper template",
    },
    CommandSpec {
        id: "template.saveFromPdf",
        label: "Save PDF Template",
        description: "Save a PDF page as a reusable custom paper template",
    },
    CommandSpec {
        id: "template.delete",
        label: "Delete Custom Template",
        description: "Remove a saved user custom paper template",
    },
    CommandSpec {
        id: "notebook.delete",
        label: "Move Notebook to Trash",
        description: "Move a notebook to Trash, where it can be restored for 30 days",
    },
    CommandSpec {
        id: "notebook.restore",
        label: "Restore Notebook",
        description: "Move a notebook out of Trash and back into the active library",
    },
    CommandSpec {
        id: "notebook.trash.cleanupExpired",
        label: "Clean Expired Trash",
        description: "Permanently remove notebooks whose 30-day recovery period has ended",
    },
    CommandSpec {
        id: "notebook.save",
        label: "Save Notebook (.pcraft)",
        description: "Save the active multi-page notebook to a .pcraft JSON document",
    },
    CommandSpec {
        id: "notebook.load",
        label: "Open Notebook",
        description: "Open a .pcraft or .ncraft notebook, or import a zipped ink notebook or exported notebook folder (.goodnotes, .zip) into the library",
    },
    CommandSpec {
        id: "package.export",
        label: "Export Complete Package (.pcraftpkg)",
        description: "Export all notebooks, trash, folders, templates, and preferences into a single package archive",
    },
    CommandSpec {
        id: "package.import",
        label: "Import Complete Package (.pcraftpkg)",
        description: "Restore notebooks, trash, folders, templates, and preferences from a complete package archive",
    },
    CommandSpec {
        id: "pdf.import",
        label: "Import PDF",
        description: "Import a PDF document as a new notebook or insert its pages into the active notebook",
    },
    CommandSpec {
        id: "export.png",
        label: "Export Page (PNG)",
        description: "Render the active or chosen notebook page, including text and shapes, to PNG",
    },
    CommandSpec {
        id: "export.svg",
        label: "Export Page (SVG)",
        description: "Export the active or chosen notebook page with text and shapes as SVG artwork",
    },
    CommandSpec {
        id: "export.pdf",
        label: "Export Notebook (PDF)",
        description: "Export every notebook page, including text and shapes, to a multi-page PDF",
    },
    CommandSpec {
        id: "stroke.draw",
        label: "Draw Stroke",
        description: "Stabilize, smooth, and commit a new ink stroke onto the active page",
    },
    CommandSpec {
        id: "text.insert",
        label: "Insert Text",
        description: "Add a bounded, positioned text item to the active notebook page",
    },
    CommandSpec {
        id: "text.update",
        label: "Edit Text",
        description: "Update the content and style of a positioned text item",
    },
    CommandSpec {
        id: "stroke.update",
        label: "Edit Stroke",
        description: "Update the color or width of a committed ink stroke",
    },
    CommandSpec {
        id: "shape.insert",
        label: "Insert Shape",
        description: "Add a line or geometric outline to the active notebook page",
    },
    CommandSpec {
        id: "shape.update",
        label: "Edit Shape",
        description: "Update the kind or appearance of a geometric shape",
    },
    CommandSpec {
        id: "image.insert",
        label: "Insert Image",
        description: "Decode and place a raster image onto the active notebook page",
    },
    CommandSpec {
        id: "image.update",
        label: "Edit Image",
        description: "Update the position, size, or rotation of a placed page image",
    },
    CommandSpec {
        id: "math.insert",
        label: "Insert Equation",
        description: "Compile and place a standalone LaTeX math equation onto the active page",
    },
    CommandSpec {
        id: "math.update",
        label: "Edit Equation",
        description: "Update the LaTeX formula, color, or style of a placed math equation",
    },
    CommandSpec {
        id: "selection.transform",
        label: "Transform Selection",
        description: "Move, rotate, or resize selected page objects",
    },
    CommandSpec {
        id: "selection.update",
        label: "Edit Selection",
        description: "Apply shared color or shape format to selected page objects",
    },
    CommandSpec {
        id: "selection.group",
        label: "Group Selection",
        description: "Group selected page objects so they are selected and transformed together",
    },
    CommandSpec {
        id: "selection.ungroup",
        label: "Ungroup Selection",
        description: "Remove persistent group membership from selected page objects",
    },
    CommandSpec {
        id: "selection.delete",
        label: "Delete Selection",
        description: "Remove selected strokes, text items, shapes, and images from the active page",
    },
    CommandSpec {
        id: "stroke.erase",
        label: "Erase Strokes",
        description: "Run Stroke or Precision eraser along a point path",
    },
    CommandSpec {
        id: "edit.undo",
        label: "Undo",
        description: "Revert the most recent document edit",
    },
    CommandSpec {
        id: "edit.redo",
        label: "Redo",
        description: "Re-apply the most recently undone edit",
    },
    CommandSpec {
        id: "page.clear",
        label: "Clear Page",
        description: "Remove all ink, text, images, and geometric shapes from the active page",
    },
    CommandSpec {
        id: "page.setTemplate",
        label: "Set Paper Template",
        description: "Update the page ruling template and/or paper tint",
    },
    CommandSpec {
        id: "tool.select",
        label: "Select Tool",
        description: "Switch between the Select arrow, FountainPen, BallPen, BrushPen, Highlighter, and Eraser",
    },
    CommandSpec {
        id: "editor.setReadOnly",
        label: "Toggle Read-Only Mode",
        description: "Lock or unlock editing for the active notebook while keeping navigation, zoom, and export available",
    },
    CommandSpec {
        id: "pen.setSettings",
        label: "Update Pen Settings",
        description: "Configure size, color, opacity, nib geometry, pressure, or taper for a pen",
    },
    CommandSpec {
        id: "pen.setSmoothing",
        label: "Update Input Stabilization",
        description: "Select a curated stroke smoothing preset or stabilization configuration for a pen",
    },
    CommandSpec {
        id: "pen.setPressureCurve",
        label: "Update Pressure Curve",
        description: "Apply a pressure curve preset or custom control points",
    },
    CommandSpec {
        id: "pen.applyPreset",
        label: "Apply Pen Preset",
        description: "Select and apply a curated built-in pen preset",
    },
    CommandSpec {
        id: "eraser.setSettings",
        label: "Update Eraser Settings",
        description: "Set eraser mode (StrokeEraser/PrecisionEraser) and diameter",
    },
    CommandSpec {
        id: "highlighter.setSettings",
        label: "Update Highlighter Settings",
        description: "Set highlighter drawing mode (Freehand/Straight)",
    },
    CommandSpec {
        id: "palette.setWildcard",
        label: "Set Custom Color",
        description: "Update the persistent standalone custom (wildcard) color for ink or highlighter",
    },
    CommandSpec {
        id: "palette.setColor",
        label: "Set Palette Color",
        description: "Update an ink or highlighter palette swatch or add a new custom color",
    },
    CommandSpec {
        id: "palette.removeColor",
        label: "Remove Palette Color",
        description: "Remove a swatch slot from the ink or highlighter quick palette",
    },
    CommandSpec {
        id: "palette.reset",
        label: "Reset Color Palette",
        description: "Restore default curated ink and/or highlighter color swatches",
    },
    CommandSpec {
        id: "palette.selectPreset",
        label: "Select Color Palette",
        description: "Switch active toolbar and picker swatches to a named color palette group",
    },
    CommandSpec {
        id: "palette.savePreset",
        label: "Save Color Palette",
        description: "Create a new custom color palette group or rename/update an existing one",
    },
    CommandSpec {
        id: "palette.deletePreset",
        label: "Delete Color Palette",
        description: "Delete a user-created color palette group (built-in defaults are protected)",
    },
    CommandSpec {
        id: "preset.save",
        label: "Save Custom Preset",
        description: "Create or update a user-defined custom pen preset",
    },
    CommandSpec {
        id: "preset.applyCustom",
        label: "Apply Custom Preset",
        description: "Select and apply a saved user custom pen preset",
    },
    CommandSpec {
        id: "preset.delete",
        label: "Delete Custom Preset",
        description: "Remove a saved user custom pen preset",
    },
    CommandSpec {
        id: "stroke.recognizeShape",
        label: "Recognize Drawn Shape",
        description: "Convert a freehand circle, ellipse, rectangle, triangle, arrow, or polygon stroke into a crisp geometric shape",
    },
    CommandSpec {
        id: "stroke.scribbleErase",
        label: "Scribble to Erase",
        description: "Evaluate a pen scribble gesture and erase any intersecting ink strokes or geometric shapes",
    },
    CommandSpec {
        id: "text.toggleCheckbox",
        label: "Toggle Checklist Checkbox",
        description: "Toggle a checkbox paragraph inside a text box between unchecked and checked",
    },
    CommandSpec {
        id: "selection.copy",
        label: "Copy or Cut Selection",
        description: "Copy or cut any selected strokes, shapes, text boxes, and images to the workspace clipboard",
    },
    CommandSpec {
        id: "selection.paste",
        label: "Paste Selection",
        description: "Paste copied objects onto the current notebook page",
    },
    CommandSpec {
        id: "selection.duplicate",
        label: "Duplicate Selection",
        description: "Duplicate any selected objects in place with a clean offset",
    },
    CommandSpec {
        id: "element.save",
        label: "Save Element / Sticker",
        description: "Save selected strokes, shapes, text, and images as a reusable sticker or element",
    },
    CommandSpec {
        id: "element.place",
        label: "Place Element / Sticker",
        description: "Stamp a built-in or user-saved sticker/element onto the active notebook page",
    },
    CommandSpec {
        id: "element.delete",
        label: "Delete Saved Element",
        description: "Remove a user-saved sticker or element from the library",
    },
    CommandSpec {
        id: "element.rename",
        label: "Rename Saved Element",
        description: "Update the display name of a user-saved sticker or element",
    },
    CommandSpec {
        id: "element.folderCreate",
        label: "Create Sticker Folder",
        description: "Create an empty folder in the custom sticker library",
    },
    CommandSpec {
        id: "element.folderRename",
        label: "Rename Sticker Folder",
        description: "Rename a collection folder in the custom sticker library",
    },
    CommandSpec {
        id: "element.folderDelete",
        label: "Delete Sticker Folder",
        description: "Delete a sticker folder and move its contents to Unfiled",
    },
    CommandSpec {
        id: "element.setFolder",
        label: "Move Sticker to Folder",
        description: "Move a saved sticker to a folder or back to Unfiled",
    },
    CommandSpec {
        id: "element.setViewPrefs",
        label: "Set Sticker View Preferences",
        description: "Show or hide sticker names in the Stickers & Elements library",
    },
    CommandSpec {
        id: "element.exportPack",
        label: "Export Sticker Pack",
        description: "Export custom stickers and folder metadata as a portable .pcraftstickers file",
    },
    CommandSpec {
        id: "element.importPack",
        label: "Import Sticker Pack",
        description: "Merge a validated .pcraftstickers file into the custom sticker library",
    },
    CommandSpec {
        id: "styleFavorite.save",
        label: "Save Toolbar Style Favorite",
        description: "Pin the active pen tool, color, and stroke thickness as a quick toolbar favorite",
    },
    CommandSpec {
        id: "styleFavorite.apply",
        label: "Apply Toolbar Style Favorite",
        description: "Switch to a saved toolbar favorite tool, color, and stroke thickness",
    },
    CommandSpec {
        id: "styleFavorite.delete",
        label: "Delete Toolbar Style Favorite",
        description: "Remove a pinned toolbar style favorite",
    },
    CommandSpec {
        id: "theme.set",
        label: "Set UI Theme, Infinite Tint, Scale, Contrast, Toolbar & Dock Preferences",
        description: "Switch between Light, Dark, and Infinite studio themes, configure Infinite theme color and tint intensity, adjust interface scale, toggle automatic canvas color contrast, dock or auto-hide the toolbar on any screen edge, or pin floating dock presets open",
    },
    CommandSpec {
        id: "theme.saveInfinitePreset",
        label: "Save Infinite Theme Preset",
        description: "Create or update a named Infinite theme preset (UI color, base mode, tint, icon color, auto-contrast) and optionally apply it",
    },
    CommandSpec {
        id: "theme.applyInfinitePreset",
        label: "Apply Infinite Theme Preset",
        description: "Switch the studio UI to a saved Infinite theme preset",
    },
    CommandSpec {
        id: "theme.deleteInfinitePreset",
        label: "Delete Infinite Theme Preset",
        description: "Remove a saved custom Infinite theme preset",
    },
    CommandSpec {
        id: "stylus.setButtons",
        label: "Configure Stylus Buttons",
        description: "Assign shortcut actions to connected stylus side buttons and eraser end, or reset them to defaults",
    },
    CommandSpec {
        id: "stylus.setInputMode",
        label: "Configure Stylus Input Mode",
        description: "Enable or disable stylus-only drawing so finger and palm touches pan the canvas instead of drawing",
    },
    CommandSpec {
        id: "pen.setDrawAndHold",
        label: "Set Draw & Hold Settings",
        description: "Enable or disable Draw & Hold shape recognition and adjust the hold delay in milliseconds",
    },
    CommandSpec {
        id: "pen.setScribbleToErase",
        label: "Set Scribble to Erase",
        description: "Enable or disable erasing existing ink by scribbling over it with a pen tool",
    },
    CommandSpec {
        id: "canvas.setSnapSettings",
        label: "Set Canvas Snap Settings",
        description: "Enable or disable automatic snapping to the paper grid and smart alignment guides",
    },
    CommandSpec {
        id: "selection.setLockProportions",
        label: "Set Resize Proportion Lock",
        description: "Enable or disable maintaining aspect ratio when dragging selection corner resize handles",
    },
    CommandSpec {
        id: "updates.setAutoCheck",
        label: "Toggle Automatic Update Checks",
        description: "Enable or disable checking for official PaperCraft releases automatically on startup",
    },
    CommandSpec {
        id: "updates.setDesktopShortcut",
        label: "Toggle Desktop Shortcut",
        description: "Automatically create or remove the PaperCraft Desktop shortcut and refresh it after updates",
    },
    CommandSpec {
        id: "sync.status",
        label: "Get Sync Status",
        description: "Return the current account session, server URL, and pending write count",
    },
    CommandSpec {
        id: "sync.setServerUrl",
        label: "Set Sync Server URL",
        description: "Update the configured self-hosted server URL for server login and live server sessions",
    },
    CommandSpec {
        id: "sync.setPreferenceSync",
        label: "Set Per-Device Preference Sync Options",
        description: "Choose whether this device syncs Appearance theme settings and Toolbar Position across signed-in devices",
    },
    CommandSpec {
        id: "sync.signOut",
        label: "Sign Out Server Session",
        description: "Clear the active in-memory server session and check for saved local profiles",
    },
    CommandSpec {
        id: "profile.completeFirstAccess",
        label: "Complete First-Access Local Nickname",
        description: "Set the local user nickname on initial application launch",
    },
    CommandSpec {
        id: "profile.dismissWelcomeBanner",
        label: "Dismiss Welcome Banner",
        description: "Mark the welcome banner as seen for its active onboarding revision",
    },
    CommandSpec {
        id: "profile.dismissFirstNotebookDataNotice",
        label: "Dismiss First-Notebook Data Notice",
        description: "Mark the first-notebook data & privacy notice as seen for its active onboarding revision",
    },
    CommandSpec {
        id: "profile.dismissInfiniteThemeNotice",
        label: "Dismiss Infinite Theme Notice",
        description: "Mark the Infinite theme presentation notice as seen for its active onboarding revision",
    },
    CommandSpec {
        id: "profile.create",
        label: "Create Local Profile",
        description: "Create a new isolated local-only profile on this device",
    },
    CommandSpec {
        id: "profile.rename",
        label: "Rename Local Profile",
        description: "Rename an existing local profile without affecting its notebooks",
    },
    CommandSpec {
        id: "profile.switch",
        label: "Switch Local Profile",
        description: "Switch the workspace to a saved local profile on this device (disconnects any active server session)",
    },
    CommandSpec {
        id: "profile.delete",
        label: "Delete Local Profile",
        description: "Remove a local profile from this device",
    },
    CommandSpec {
        id: "profile.forgetServerAccount",
        label: "Forget Server Account Shortcut",
        description: "Remove a remembered server account shortcut from this device without deleting server data",
    },
    CommandSpec {
        id: "profile.setStartupPicker",
        label: "Set Startup Account Picker",
        description: "Choose whether to show the account picker modal automatically on startup",
    },
];

pub fn specs() -> &'static [CommandSpec] {
    COMMANDS
}

fn invalid(id: &str, reason: impl Into<String>) -> EngineError {
    EngineError::InvalidParams {
        command: id.to_string(),
        reason: reason.into(),
    }
}

fn parse_params<T: for<'de> Deserialize<'de>>(id: &str, params: &Value) -> Result<T, EngineError> {
    serde_json::from_value(params.clone()).map_err(|e| invalid(id, e.to_string()))
}

#[derive(Deserialize)]
struct DrawParams {
    points: Vec<StrokeSample>,
    kind: Option<PenKind>,
    pen: Option<PenSettings>,
}

#[derive(Deserialize)]
struct InsertTextParams {
    text: String,
    x: f64,
    y: f64,
    size: Option<f32>,
    #[serde(default)]
    angle_degrees: Option<f64>,
    color: Option<Color>,
    font: Option<TextFont>,
    line_spacing: Option<f32>,
    letter_spacing: Option<f32>,
    #[serde(default)]
    max_width: Option<f32>,
    #[serde(default)]
    link_url: Option<String>,
    #[serde(default)]
    alignment: Option<TextAlignment>,
    #[serde(default)]
    spans: Option<Vec<TextSpan>>,
    #[serde(default)]
    replace_image_index: Option<usize>,
}

#[derive(Deserialize)]
struct UpdateTextParams {
    index: usize,
    text: Option<String>,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    size: Option<f32>,
    color: Option<Color>,
    font: Option<TextFont>,
    line_spacing: Option<f32>,
    letter_spacing: Option<f32>,
    #[serde(default)]
    max_width: Option<f32>,
    #[serde(default)]
    clear_max_width: Option<bool>,
    #[serde(default)]
    link_url: Option<String>,
    #[serde(default)]
    clear_link_url: Option<bool>,
    #[serde(default)]
    alignment: Option<TextAlignment>,
    #[serde(default)]
    spans: Option<Vec<TextSpan>>,
    #[serde(default)]
    record_history: Option<bool>,
}

#[derive(Deserialize)]
struct UpdateStrokeParams {
    id: StrokeId,
    size: Option<f32>,
    color: Option<Color>,
    #[serde(default)]
    record_history: Option<bool>,
}

#[derive(Deserialize)]
struct InsertShapeParams {
    kind: ShapeKind,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    angle_degrees: Option<f64>,
    curve: Option<f64>,
    width: Option<f32>,
    color: Option<Color>,
    #[serde(default)]
    fill_color: Option<Color>,
    #[serde(default)]
    line_style: Option<ShapeLineStyle>,
    #[serde(default)]
    points: Option<Vec<Point>>,
    #[serde(default)]
    open: Option<bool>,
}

#[derive(Deserialize)]
struct UpdateShapeParams {
    index: usize,
    kind: Option<ShapeKind>,
    angle_degrees: Option<f64>,
    curve: Option<f64>,
    width: Option<f32>,
    color: Option<Color>,
    #[serde(default)]
    fill_color: Option<Color>,
    #[serde(default)]
    clear_fill: Option<bool>,
    #[serde(default)]
    line_style: Option<ShapeLineStyle>,
    #[serde(default)]
    open: Option<bool>,
    #[serde(default)]
    record_history: Option<bool>,
}

#[derive(Deserialize)]
struct InsertImageParams {
    #[serde(default)]
    bytes: Option<Vec<u8>>,
    #[serde(default)]
    base64_bytes: Option<String>,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    center_x: Option<f64>,
    #[serde(default)]
    center_y: Option<f64>,
    #[serde(default)]
    width: Option<f64>,
    #[serde(default)]
    height: Option<f64>,
    #[serde(default)]
    angle_degrees: Option<f64>,
}

#[derive(Deserialize)]
struct UpdateImageParams {
    index: usize,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    width: Option<f64>,
    #[serde(default)]
    height: Option<f64>,
    #[serde(default)]
    angle_degrees: Option<f64>,
    #[serde(default)]
    record_history: Option<bool>,
}

#[derive(Deserialize)]
struct InsertMathParams {
    latex: String,
    #[serde(default)]
    color: Option<Color>,
    #[serde(default)]
    display_mode: Option<bool>,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    center_x: Option<f64>,
    #[serde(default)]
    center_y: Option<f64>,
    #[serde(default)]
    angle_degrees: Option<f64>,
    #[serde(default)]
    replace_text_index: Option<usize>,
}

#[derive(Deserialize)]
struct UpdateMathParams {
    index: usize,
    #[serde(default)]
    latex: Option<String>,
    #[serde(default)]
    color: Option<Color>,
    #[serde(default)]
    display_mode: Option<bool>,
    #[serde(default)]
    record_history: Option<bool>,
}

#[derive(Clone, Copy, Debug, Deserialize, Hash, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum TransformTarget {
    Stroke { id: StrokeId },
    Shape { index: usize },
    Text { index: usize },
    Image { index: usize },
}

#[derive(Deserialize)]
struct DeleteSelectionParams {
    targets: Vec<TransformTarget>,
}

fn default_transform_scale() -> f64 {
    1.0
}

#[derive(Deserialize)]
struct TransformSelectionParams {
    targets: Vec<TransformTarget>,
    pivot: Point,
    translation: Point,
    #[serde(default = "default_transform_scale")]
    scale: f64,
    #[serde(default)]
    scale_x: Option<f64>,
    #[serde(default)]
    scale_y: Option<f64>,
    rotation_degrees: f64,
    record_history: Option<bool>,
}

#[derive(Deserialize)]
struct UpdateSelectionParams {
    targets: Vec<TransformTarget>,
    color: Option<Color>,
    shape_kind: Option<ShapeKind>,
    #[serde(default)]
    fill_color: Option<Color>,
    #[serde(default)]
    clear_fill: Option<bool>,
    #[serde(default)]
    line_style: Option<ShapeLineStyle>,
    #[serde(default)]
    record_history: Option<bool>,
}

#[derive(Deserialize)]
struct ErasePoint {
    x: f64,
    y: f64,
    radius: Option<f64>,
}

#[derive(Deserialize)]
struct EraseParams {
    path: Vec<ErasePoint>,
    mode: Option<EraserMode>,
    radius: Option<f64>,
    #[serde(default)]
    highlighter_only: Option<bool>,
}

#[derive(Deserialize)]
struct SetTemplateParams {
    template: Option<PaperTemplate>,
    color: Option<PaperColor>,
    #[serde(default)]
    custom_template_id: Option<String>,
    #[serde(default)]
    clear_custom_template: Option<bool>,
}

#[derive(Deserialize)]
struct SelectToolParams {
    tool: String,
}

#[derive(Deserialize)]
struct SetPenSettingsParams {
    kind: Option<PenKind>,
    settings: Option<PenSettings>,
    color: Option<Color>,
    color_hex: Option<String>,
    size: Option<f32>,
    opacity: Option<f32>,
    hardness: Option<f32>,
    pressure_enabled: Option<bool>,
    pressure_size_min: Option<f32>,
    pressure_opacity_min: Option<f32>,
    velocity_pressure_simulation: Option<bool>,
    tilt_sensitivity: Option<f32>,
    nib_flatness: Option<f32>,
    nib_angle_deg: Option<f32>,
    start_taper_px: Option<f32>,
    end_taper_px: Option<f32>,
    #[serde(default)]
    persist_size: Option<bool>,
}

#[derive(Deserialize)]
struct SetSmoothingParams {
    kind: Option<PenKind>,
    preset: Option<StabilizationPreset>,
    smoothing: Option<SmoothingConfig>,
    stabilizer_mode: Option<StabilizerMode>,
    stabilizer_strength: Option<f32>,
    #[serde(default)]
    preserve_strength: Option<bool>,
    #[serde(default)]
    persist: Option<bool>,
    catmull_rom_subdivision: Option<bool>,
    spline_tension: Option<f32>,
    adjust_for_zoom: Option<bool>,
    catch_up: Option<bool>,
    catch_up_on_end: Option<bool>,
    streamline_amount: Option<f32>,
    prediction_ms: Option<f32>,
    buffer_averaging: Option<BufferAveraging>,
    buffer_preprocessor: Option<BufferPreprocessor>,
    buffer_size: Option<u16>,
    buffer_sigma: Option<f32>,
    buffer_deadzone_radius: Option<f32>,
    buffer_cusp_detection: Option<bool>,
    buffer_drag: Option<f32>,
    buffer_mass: Option<f32>,
    buffer_finalize_stroke: Option<bool>,
}

#[derive(Deserialize)]
struct SetPressureCurveParams {
    kind: Option<PenKind>,
    preset: Option<PressureCurvePreset>,
    points: Option<Vec<[f32; 2]>>,
}

#[derive(Deserialize)]
struct ApplyPenPresetParams {
    preset: PenPreset,
    preserve_color: Option<bool>,
}

#[derive(Deserialize)]
struct SetEraserParams {
    mode: Option<EraserMode>,
    size: Option<f32>,
    #[serde(default)]
    highlighter_only: Option<bool>,
}

#[derive(Deserialize)]
struct SetHighlighterParams {
    mode: Option<HighlighterMode>,
}

#[derive(Deserialize)]
struct SetWildcardColorParams {
    target: Option<PaletteTarget>,
    color: Option<Color>,
    color_hex: Option<String>,
    apply_to_pen: Option<bool>,
    #[serde(default)]
    persist: Option<bool>,
}

#[derive(Deserialize)]
struct SetPaletteColorParams {
    target: Option<PaletteTarget>,
    preset_id: Option<String>,
    index: Option<usize>,
    color: Option<Color>,
    color_hex: Option<String>,
    apply_to_pen: Option<bool>,
    #[serde(default)]
    persist: Option<bool>,
}

#[derive(Deserialize)]
struct RemovePaletteColorParams {
    target: Option<PaletteTarget>,
    preset_id: Option<String>,
    index: usize,
}

#[derive(Default, Deserialize)]
struct ResetPaletteParams {
    target: Option<String>,
    id: Option<String>,
}

#[derive(Deserialize)]
struct SelectPalettePresetParams {
    id: String,
}

#[derive(Deserialize)]
struct SavePalettePresetParams {
    id: Option<String>,
    name: String,
    ink_colors: Option<Vec<Color>>,
    highlighter_colors: Option<Vec<Color>>,
    copy_from_active: Option<bool>,
    copy_from_id: Option<String>,
    seed_color: Option<Color>,
    seed_color_hex: Option<String>,
    select: Option<bool>,
}

#[derive(Deserialize)]
struct DeletePalettePresetParams {
    id: String,
}

#[derive(Deserialize)]
struct SaveCustomPresetParams {
    id: Option<String>,
    name: String,
    description: Option<String>,
    #[serde(default)]
    settings: Option<PenSettings>,
    include_color: Option<bool>,
    apply_now: Option<bool>,
}

#[derive(Deserialize)]
struct ApplyCustomPresetParams {
    id: String,
    preserve_color: Option<bool>,
}

#[derive(Deserialize)]
struct DeleteCustomPresetParams {
    id: String,
}

#[derive(Deserialize)]
struct SetThemeParams {
    theme: Option<UiTheme>,
    auto_contrast_with_theme: Option<bool>,
    ui_scale: Option<f32>,
    infinite_enabled: Option<bool>,
    infinite_hue: Option<f32>,
    infinite_saturation: Option<f32>,
    #[serde(default)]
    infinite_color: Option<Color>,
    #[serde(default)]
    infinite_color_hex: Option<String>,
    #[serde(default)]
    clear_infinite_color: Option<bool>,
    #[serde(default)]
    infinite_tint_intensity: Option<f32>,
    #[serde(default)]
    infinite_auto_contrast: Option<bool>,
    #[serde(default)]
    infinite_icon_color: Option<Color>,
    #[serde(default)]
    infinite_icon_color_hex: Option<String>,
    #[serde(default)]
    clear_infinite_icon_color: Option<bool>,
    #[serde(default)]
    infinite_canvas_color: Option<Color>,
    #[serde(default)]
    infinite_canvas_color_hex: Option<String>,
    #[serde(default)]
    clear_infinite_canvas_color: Option<bool>,
    #[serde(default)]
    reset_infinite: Option<bool>,
    toolbar_position: Option<ToolbarPosition>,
    #[serde(default)]
    mark_toolbar_position_customized: Option<bool>,
    #[serde(default)]
    toolbar_auto_hide: Option<bool>,
    #[serde(default)]
    dock_presets_pinned: Option<bool>,
    persist: Option<bool>,
}

#[derive(Deserialize)]
struct SaveInfiniteThemePresetParams {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    base_theme: Option<UiTheme>,
    #[serde(default)]
    color: Option<Color>,
    #[serde(default)]
    color_hex: Option<String>,
    #[serde(default)]
    tint_intensity: Option<f32>,
    #[serde(default)]
    auto_contrast: Option<bool>,
    #[serde(default)]
    icon_color: Option<Color>,
    #[serde(default)]
    icon_color_hex: Option<String>,
    #[serde(default)]
    clear_icon_color: Option<bool>,
    #[serde(default)]
    canvas_color: Option<Color>,
    #[serde(default)]
    canvas_color_hex: Option<String>,
    #[serde(default)]
    clear_canvas_color: Option<bool>,
    #[serde(default)]
    apply: Option<bool>,
}

#[derive(Deserialize)]
struct ApplyInfiniteThemePresetParams {
    id: String,
}

#[derive(Deserialize)]
struct DeleteInfiniteThemePresetParams {
    id: String,
}

#[derive(Default, Deserialize)]
struct AddPageParams {
    template: Option<PaperTemplate>,
    color: Option<PaperColor>,
    #[serde(default)]
    custom_template_id: Option<String>,
    #[serde(default)]
    resolution: Option<PageResolutionPreset>,
    #[serde(default)]
    orientation: Option<PageOrientation>,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
}

#[derive(Deserialize)]
struct SelectIndexParams {
    index: usize,
}

#[derive(Default, Deserialize)]
struct OptionalIndexParams {
    index: Option<usize>,
}

#[derive(Deserialize)]
struct MovePageParams {
    from: usize,
    to: usize,
}

#[derive(Default, Deserialize)]
struct BookmarkPageParams {
    index: Option<usize>,
    bookmarked: Option<bool>,
}

#[derive(Deserialize)]
struct RotatePageParams {
    #[serde(default)]
    index: Option<usize>,
    #[serde(default)]
    pages: Option<Vec<usize>>,
    quarter_turns: i32,
}

#[derive(Default, Deserialize)]
struct SetPageSizeParams {
    #[serde(default)]
    index: Option<usize>,
    #[serde(default)]
    pages: Option<Vec<usize>>,
    #[serde(default)]
    apply_all: Option<bool>,
    #[serde(default)]
    resolution: Option<PageResolutionPreset>,
    #[serde(default)]
    orientation: Option<PageOrientation>,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
}

#[derive(Default, Deserialize)]
struct ApplyTemplateAllParams {
    template: Option<PaperTemplate>,
    color: Option<PaperColor>,
    custom_template_id: Option<String>,
    clear_custom_template: Option<bool>,
}

#[derive(Deserialize)]
struct BatchPagesParams {
    indices: Vec<usize>,
}

#[derive(Deserialize)]
struct TransferPagesParams {
    pages: Vec<usize>,
    #[serde(default)]
    target_notebook: Option<usize>,
    #[serde(default)]
    new_notebook_title: Option<String>,
    #[serde(default)]
    move_pages: Option<bool>,
}

#[derive(Default, Deserialize)]
struct CreateNotebookParams {
    preset: Option<NotebookPreset>,
    title: Option<String>,
    cover: Option<NotebookCover>,
    cover_hex: Option<String>,
    template: Option<PaperTemplate>,
    paper_color: Option<PaperColor>,
    #[serde(default)]
    resolution: Option<PageResolutionPreset>,
    #[serde(default)]
    orientation: Option<PageOrientation>,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    #[serde(default)]
    folder_path: Option<String>,
    #[serde(default)]
    favorite: Option<bool>,
    #[serde(default)]
    tags: Option<Vec<String>>,
    #[serde(default)]
    custom_template_id: Option<String>,
}

#[derive(Default, Deserialize)]
struct RenameNotebookParams {
    #[serde(default)]
    index: Option<usize>,
    title: Option<String>,
    cover: Option<NotebookCover>,
    cover_hex: Option<String>,
}

#[derive(Default, Deserialize)]
struct SetNotebookMetadataParams {
    index: Option<usize>,
    folder_path: Option<String>,
    favorite: Option<bool>,
    tags: Option<Vec<String>>,
    add_tag: Option<String>,
    remove_tag: Option<String>,
}

#[derive(Deserialize)]
struct MergeNotebooksParams {
    source_index: usize,
    target_index: usize,
    #[serde(default)]
    delete_source: Option<bool>,
}

#[derive(Deserialize)]
struct CreateFolderParams {
    path: String,
    #[serde(default)]
    color: Option<Color>,
    #[serde(default)]
    color_hex: Option<String>,
}

#[derive(Deserialize)]
struct RenameFolderParams {
    old_path: String,
    new_path: String,
    #[serde(default)]
    color: Option<Color>,
    #[serde(default)]
    color_hex: Option<String>,
    #[serde(default)]
    clear_color: Option<bool>,
}

#[derive(Deserialize)]
struct DeleteFolderParams {
    path: String,
    #[serde(default)]
    move_notebooks_to: Option<String>,
}

#[derive(Deserialize)]
struct SetFolderColorParams {
    path: String,
    #[serde(default)]
    color: Option<Color>,
    #[serde(default)]
    color_hex: Option<String>,
    #[serde(default)]
    clear: Option<bool>,
}

#[derive(Deserialize)]
struct SetTagColorParams {
    tag: String,
    #[serde(default)]
    color: Option<Color>,
    #[serde(default)]
    color_hex: Option<String>,
    #[serde(default)]
    clear: Option<bool>,
}

#[derive(Default, Deserialize)]
struct SetLibraryViewPrefsParams {
    view_mode: Option<LibraryViewMode>,
    sort_by: Option<LibrarySortBy>,
    sort_ascending: Option<bool>,
}

#[derive(Deserialize)]
struct SaveImageTemplateParams {
    name: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    bytes: Option<Vec<u8>>,
    #[serde(default)]
    base64_bytes: Option<String>,
}

#[derive(Deserialize)]
struct SavePdfTemplateParams {
    name: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    bytes: Option<Vec<u8>>,
    #[serde(default)]
    base64_bytes: Option<String>,
    #[serde(default)]
    page_index: Option<usize>,
}

#[derive(Deserialize)]
struct DeleteCustomTemplateParams {
    id: String,
}

#[derive(Default, Deserialize)]
struct SaveOrExportParams {
    path: Option<String>,
    page: Option<usize>,
    #[serde(default)]
    pages: Option<Vec<usize>>,
    in_memory: Option<bool>,
}

#[derive(Default, Deserialize)]
struct ExportStickerPackParams {
    path: Option<String>,
    in_memory: Option<bool>,
    #[serde(default)]
    folder_path: Option<String>,
    #[serde(default)]
    unfiled_only: Option<bool>,
}

/// Target placement when importing a PDF file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PdfImportMode {
    #[default]
    NewNotebook,
    InsertPages,
}

#[derive(Default, Deserialize)]
struct LoadNotebookParams {
    path: Option<String>,
    json: Option<String>,
    bytes: Option<Vec<u8>>,
    source_name: Option<String>,
    replace_active: Option<bool>,
}

#[derive(Default, Deserialize)]
struct PdfImportParams {
    path: Option<String>,
    bytes: Option<Vec<u8>>,
    base64_bytes: Option<String>,
    title: Option<String>,
    source_name: Option<String>,
    mode: Option<PdfImportMode>,
    after_page: Option<usize>,
    replace_active: Option<bool>,
}

fn parse_optional_params<T: Default + for<'de> Deserialize<'de>>(
    id: &str,
    params: &Value,
) -> Result<T, EngineError> {
    if params.is_null() {
        return Ok(T::default());
    }
    parse_params(id, params)
}

fn is_active_doc_edit_command(id: &str) -> bool {
    matches!(
        id,
        "stroke.draw"
            | "text.insert"
            | "text.update"
            | "stroke.update"
            | "shape.insert"
            | "shape.update"
            | "image.insert"
            | "image.update"
            | "math.insert"
            | "math.update"
            | "selection.transform"
            | "selection.update"
            | "selection.group"
            | "selection.ungroup"
            | "selection.delete"
            | "stroke.erase"
            | "stroke.recognizeShape"
            | "stroke.scribbleErase"
            | "text.toggleCheckbox"
            | "selection.paste"
            | "selection.duplicate"
            | "element.place"
            | "edit.undo"
            | "edit.redo"
            | "page.clear"
            | "page.setTemplate"
            | "page.add"
            | "page.duplicate"
            | "page.remove"
            | "page.move"
            | "page.setBookmark"
            | "page.rotate"
            | "page.setSize"
            | "page.applyTemplateAll"
            | "page.batchDuplicate"
            | "page.batchRemove"
    )
}

pub fn execute(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    if session.is_read_only() && is_active_doc_edit_command(id) {
        return Err(invalid(id, "notebook is in read-only mode"));
    }
    let prev_rev = session.revision;
    let result = match id {
        "stroke.draw" => cmd_stroke_draw(session, id, params),
        "text.insert" => cmd_text_insert(session, id, params),
        "text.update" => cmd_text_update(session, id, params),
        "stroke.update" => cmd_stroke_update(session, id, params),
        "shape.insert" => cmd_shape_insert(session, id, params),
        "shape.update" => cmd_shape_update(session, id, params),
        "image.insert" => cmd_image_insert(session, id, params),
        "image.update" => cmd_image_update(session, id, params),
        "math.insert" => cmd_math_insert(session, id, params),
        "math.update" => cmd_math_update(session, id, params),
        "selection.transform" => cmd_transform_selection(session, id, params),
        "selection.update" => cmd_update_selection(session, id, params),
        "selection.group" => cmd_group_selection(session, id, params),
        "selection.ungroup" => cmd_ungroup_selection(session, id, params),
        "selection.delete" => cmd_delete_selection(session, id, params),
        "selection.setLockProportions" => cmd_selection_set_lock_proportions(session, id, params),
        "stroke.erase" => cmd_stroke_erase(session, id, params),
        "stroke.recognizeShape" => cmd_stroke_recognize_shape(session, id, params),
        "stroke.scribbleErase" => cmd_stroke_scribble_erase(session, id, params),
        "text.toggleCheckbox" => cmd_text_toggle_checkbox(session, id, params),
        "selection.copy" => cmd_selection_copy(session, id, params),
        "selection.paste" => cmd_selection_paste(session, id, params),
        "selection.duplicate" => cmd_selection_duplicate(session, id, params),
        "edit.undo" => cmd_undo(session),
        "edit.redo" => cmd_redo(session),
        "page.clear" => cmd_page_clear(session),
        "page.setTemplate" => cmd_set_template(session, id, params),
        "page.add" => cmd_page_add(session, id, params),
        "page.select" => cmd_page_select(session, id, params),
        "page.duplicate" => cmd_page_duplicate(session, id),
        "page.remove" => cmd_page_remove(session, id, params),
        "page.move" => cmd_page_move(session, id, params),
        "page.setBookmark" => cmd_page_set_bookmark(session, id, params),
        "page.rotate" => cmd_page_rotate(session, id, params),
        "page.setSize" => cmd_page_set_size(session, id, params),
        "page.applyTemplateAll" => cmd_page_apply_template_all(session, id, params),
        "page.batchDuplicate" => cmd_page_batch_duplicate(session, id, params),
        "page.batchRemove" => cmd_page_batch_remove(session, id, params),
        "page.transfer" => cmd_page_transfer(session, id, params),
        "notebook.create" => cmd_notebook_create(session, id, params),
        "notebook.select" => cmd_notebook_select(session, id, params),
        "notebook.rename" => cmd_notebook_rename(session, id, params),
        "notebook.setMetadata" => cmd_notebook_set_metadata(session, id, params),
        "notebook.merge" => cmd_notebook_merge(session, id, params),
        "notebook.delete" => cmd_notebook_delete(session, id, params),
        "notebook.restore" => cmd_notebook_restore(session, id, params),
        "notebook.trash.cleanupExpired" => cmd_notebook_trash_cleanup(session),
        "notebook.save" => cmd_notebook_save(session, id, params),
        "notebook.load" => cmd_notebook_load(session, id, params),
        "package.export" => cmd_package_export(session, id, params),
        "package.import" => cmd_package_import(session, id, params),
        "library.folder.create" => cmd_library_folder_create(session, id, params),
        "library.folder.rename" => cmd_library_folder_rename(session, id, params),
        "library.folder.delete" => cmd_library_folder_delete(session, id, params),
        "library.folder.setColor" => cmd_library_folder_set_color(session, id, params),
        "library.tag.setColor" => cmd_library_tag_set_color(session, id, params),
        "library.setViewPrefs" => cmd_library_set_view_prefs(session, id, params),
        "template.saveFromImage" => cmd_template_save_from_image(session, id, params),
        "template.saveFromPdf" => cmd_template_save_from_pdf(session, id, params),
        "template.delete" => cmd_template_delete(session, id, params),
        "pdf.import" => cmd_pdf_import(session, id, params),
        "export.png" => cmd_export_png(session, id, params),
        "export.svg" => cmd_export_svg(session, id, params),
        "export.pdf" => cmd_export_pdf(session, id, params),
        "tool.select" => cmd_select_tool(session, id, params),
        "editor.setReadOnly" => cmd_editor_set_read_only(session, id, params),
        "pen.setSettings" => cmd_set_pen_settings(session, id, params),
        "pen.setSmoothing" => cmd_set_smoothing(session, id, params),
        "pen.setPressureCurve" => cmd_set_pressure_curve(session, id, params),
        "pen.applyPreset" => cmd_apply_pen_preset(session, id, params),
        "eraser.setSettings" => cmd_set_eraser(session, id, params),
        "highlighter.setSettings" => cmd_set_highlighter(session, id, params),
        "palette.setWildcard" => cmd_palette_set_wildcard(session, id, params),
        "palette.setColor" => cmd_palette_set_color(session, id, params),
        "palette.removeColor" => cmd_palette_remove_color(session, id, params),
        "palette.reset" => cmd_palette_reset(session, id, params),
        "palette.selectPreset" => cmd_palette_select_preset(session, id, params),
        "palette.savePreset" => cmd_palette_save_preset(session, id, params),
        "palette.deletePreset" => cmd_palette_delete_preset(session, id, params),
        "preset.save" => cmd_preset_save(session, id, params),
        "preset.applyCustom" => cmd_preset_apply_custom(session, id, params),
        "preset.delete" => cmd_preset_delete(session, id, params),
        "element.save" => cmd_element_save(session, id, params),
        "element.place" => cmd_element_place(session, id, params),
        "element.delete" => cmd_element_delete(session, id, params),
        "element.rename" => cmd_element_rename(session, id, params),
        "element.folderCreate" => cmd_element_folder_create(session, id, params),
        "element.folderRename" => cmd_element_folder_rename(session, id, params),
        "element.folderDelete" => cmd_element_folder_delete(session, id, params),
        "element.setFolder" => cmd_element_set_folder(session, id, params),
        "element.setViewPrefs" => cmd_element_set_view_prefs(session, id, params),
        "element.exportPack" => cmd_element_export_pack(session, id, params),
        "element.importPack" => cmd_element_import_pack(session, id, params),
        "styleFavorite.save" => cmd_style_favorite_save(session, id, params),
        "styleFavorite.apply" => cmd_style_favorite_apply(session, id, params),
        "styleFavorite.delete" => cmd_style_favorite_delete(session, id, params),
        "theme.set" => cmd_theme_set(session, id, params),
        "theme.saveInfinitePreset" => cmd_theme_save_infinite_preset(session, id, params),
        "theme.applyInfinitePreset" => cmd_theme_apply_infinite_preset(session, id, params),
        "theme.deleteInfinitePreset" => cmd_theme_delete_infinite_preset(session, id, params),
        "stylus.setButtons" => cmd_stylus_set_buttons(session, id, params),
        "stylus.setInputMode" => cmd_stylus_set_input_mode(session, id, params),
        "pen.setDrawAndHold" => cmd_pen_set_draw_and_hold(session, id, params),
        "pen.setScribbleToErase" => cmd_pen_set_scribble_to_erase(session, id, params),
        "canvas.setSnapSettings" => cmd_canvas_set_snap_settings(session, id, params),
        "updates.setAutoCheck" => cmd_updates_set_auto_check(session, id, params),
        "updates.setDesktopShortcut" => cmd_updates_set_desktop_shortcut(session, id, params),
        "sync.status" => cmd_sync_status(session),
        "sync.setServerUrl" => cmd_sync_set_server_url(session, id, params),
        "sync.setPreferenceSync" => cmd_sync_set_preference_sync(session, id, params),
        "sync.signOut" => cmd_sync_sign_out(session),
        "profile.completeFirstAccess" => cmd_profile_complete_first_access(session, id, params),
        "profile.dismissWelcomeBanner" => cmd_profile_dismiss_welcome_banner(session),
        "profile.dismissFirstNotebookDataNotice" => {
            cmd_profile_dismiss_first_notebook_data_notice(session)
        }
        "profile.dismissInfiniteThemeNotice" => cmd_profile_dismiss_infinite_theme_notice(session),
        "profile.create" => cmd_profile_create(session, id, params),
        "profile.rename" => cmd_profile_rename(session, id, params),
        "profile.switch" => cmd_profile_switch(session, id, params),
        "profile.delete" => cmd_profile_delete(session, id, params),
        "profile.forgetServerAccount" => cmd_profile_forget_server_account(session, id, params),
        "profile.setStartupPicker" => cmd_profile_set_startup_picker(session, id, params),
        _ => return Err(EngineError::UnknownCommand(id.to_string())),
    };
    if result.is_ok() {
        let mark_dirty = match id {
            "theme.set" => theme_set_touches_synced_prefs(session, params),
            "theme.saveInfinitePreset"
            | "theme.applyInfinitePreset"
            | "theme.deleteInfinitePreset" => session.is_sync_theme_enabled(),
            "pen.setDrawAndHold"
            | "pen.setScribbleToErase"
            | "palette.setWildcard"
            | "palette.setColor" => params
                .get("persist")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            _ => true,
        };
        if mark_dirty
            && (id.starts_with("palette.")
                || id.starts_with("preset.")
                || id == "element.save"
                || id == "element.delete"
                || id == "element.rename"
                || id == "element.folderCreate"
                || id == "element.folderRename"
                || id == "element.folderDelete"
                || id == "element.setFolder"
                || id == "element.setViewPrefs"
                || id == "element.importPack"
                || id == "styleFavorite.save"
                || id == "styleFavorite.delete"
                || id == "theme.set"
                || id == "theme.saveInfinitePreset"
                || id == "theme.applyInfinitePreset"
                || id == "theme.deleteInfinitePreset"
                || id == "stylus.setButtons"
                || id == "stylus.setInputMode"
                || id == "pen.setDrawAndHold"
                || id == "pen.setScribbleToErase"
                || id == "canvas.setSnapSettings"
                || id == "selection.setLockProportions"
                || id == "updates.setAutoCheck"
                || id == "updates.setDesktopShortcut"
                || id.starts_with("library.")
                || id.starts_with("template."))
        {
            session.sync_mark_prefs_dirty();
        }
        if session.revision != prev_rev
            && !matches!(
                id,
                "page.select"
                    | "notebook.select"
                    | "editor.setReadOnly"
                    | "theme.set"
                    | "theme.saveInfinitePreset"
                    | "theme.applyInfinitePreset"
                    | "theme.deleteInfinitePreset"
                    | "stylus.setButtons"
                    | "stylus.setInputMode"
                    | "pen.setDrawAndHold"
                    | "pen.setScribbleToErase"
                    | "canvas.setSnapSettings"
                    | "selection.setLockProportions"
                    | "updates.setAutoCheck"
                    | "updates.setDesktopShortcut"
                    | "library.setViewPrefs"
                    | "library.folder.setColor"
                    | "library.tag.setColor"
                    | "element.rename"
                    | "element.folderRename"
                    | "element.setViewPrefs"
                    | "styleFavorite.apply"
                    | "preset.save"
                    | "preset.applyCustom"
                    | "preset.delete"
                    | "profile.create"
                    | "profile.completeFirstAccess"
                    | "profile.dismissWelcomeBanner"
                    | "profile.dismissFirstNotebookDataNotice"
                    | "profile.dismissInfiniteThemeNotice"
                    | "profile.rename"
                    | "profile.switch"
                    | "profile.delete"
                    | "profile.forgetServerAccount"
                    | "profile.setStartupPicker"
                    | "sync.setPreferenceSync"
                    | "sync.signOut"
                    | "package.export"
                    | "package.import"
            )
        {
            if !matches!(
                id,
                "notebook.create"
                    | "notebook.rename"
                    | "notebook.setMetadata"
                    | "notebook.merge"
                    | "notebook.delete"
                    | "notebook.restore"
                    | "notebook.trash.cleanupExpired"
                    | "library.folder.create"
                    | "library.folder.rename"
                    | "library.folder.delete"
            ) {
                session.bump_active_doc_modified_timestamp();
            }
            session.touch_cloud_dirty_clock_if_needed();
        }
        session.sync_active_notebook_slot();
        session.sync_active_notebook_id();
    }
    result
}

fn cmd_stroke_draw(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: DrawParams = parse_params(id, params)?;
    if p.points.is_empty() {
        return Err(invalid(id, "points must not be empty"));
    }
    if p.points.len() > MAX_COMMAND_POINTS {
        return Err(invalid(id, "points exceed maximum stroke sample cap"));
    }
    if !p.points.iter().all(|s| s.x.is_finite() && s.y.is_finite()) {
        return Err(invalid(id, "stroke points contain non-finite coordinates"));
    }
    let pen = match p.pen {
        Some(custom) => custom.sanitized(),
        None => {
            let kind = p.kind.unwrap_or_else(|| session.active_pen_kind());
            session.pen(kind).sanitized()
        }
    };
    let clean_raw: Vec<StrokeSample> = p.points.into_iter().map(StrokeSample::sanitized).collect();
    let stroke_id = session
        .commit_raw_stroke(pen, clean_raw)
        .ok_or_else(|| invalid(id, "failed to build valid stroke"))?;
    let point_count = session
        .doc
        .strokes
        .last()
        .map_or(0, |s| s.smoothed_points.len());
    Ok(json!({ "strokeId": stroke_id.0, "pointCount": point_count }))
}

fn cmd_text_insert(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: InsertTextParams = parse_params(id, params)?;
    if !p.x.is_finite() || !p.y.is_finite() {
        return Err(invalid(id, "text position must contain finite coordinates"));
    }
    if p.size.is_some_and(|size| !size.is_finite()) {
        return Err(invalid(id, "text size must be finite"));
    }
    if p.line_spacing.is_some_and(|v| !v.is_finite()) {
        return Err(invalid(id, "text line spacing must be finite"));
    }
    if p.letter_spacing.is_some_and(|v| !v.is_finite()) {
        return Err(invalid(id, "text letter spacing must be finite"));
    }
    if p.max_width.is_some_and(|v| !v.is_finite()) {
        return Err(invalid(id, "text max width must be finite"));
    }
    if p.angle_degrees.is_some_and(|a| !a.is_finite()) {
        return Err(invalid(id, "text angle must be finite"));
    }
    let link_url = match p.link_url.as_deref() {
        Some(raw) if !raw.trim().is_empty() => {
            Some(sanitize_link_url(raw).ok_or_else(|| invalid(id, "invalid link URL"))?)
        }
        _ => None,
    };
    if p.text.chars().count() > MAX_TEXT_CHARS {
        return Err(invalid(id, "text exceeds the maximum character limit"));
    }
    let mut item = TextItem {
        text: p.text,
        x: p.x,
        y: p.y,
        size: p.size.unwrap_or(24.0),
        angle_degrees: p.angle_degrees.unwrap_or(0.0),
        color: p.color.unwrap_or_else(|| session.active_pen().color),
        font: p.font.unwrap_or_default(),
        line_spacing: p.line_spacing.unwrap_or(DEFAULT_TEXT_LINE_SPACING),
        letter_spacing: p.letter_spacing.unwrap_or(DEFAULT_TEXT_LETTER_SPACING),
        max_width: p.max_width,
        link_url,
        alignment: p.alignment.unwrap_or_default(),
        spans: p.spans.unwrap_or_default(),
        z_order: 0,
        group_id: 0,
    }
    .sanitized();
    if item.text.trim().is_empty() {
        return Err(invalid(id, "text must not be empty"));
    }
    if session.doc.texts.len() >= MAX_PAGE_TEXT_ITEMS {
        return Err(invalid(id, "active page text item limit reached"));
    }
    let current_chars = session.doc.texts.iter().fold(0_usize, |total, current| {
        total.saturating_add(current.text.chars().count())
    });
    if current_chars.saturating_add(item.text.chars().count()) > MAX_PAGE_TEXT_CHARS {
        return Err(invalid(id, "active page text character limit reached"));
    }

    if p.replace_image_index
        .is_some_and(|idx| idx >= session.doc.images.len())
    {
        return Err(invalid(
            id,
            "image item to replace does not exist on the active page",
        ));
    }
    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    if let Some(replace_idx) = p.replace_image_index {
        let removed = next.images.remove(replace_idx);
        item.z_order = if removed.z_order > 0 {
            removed.z_order
        } else {
            next.alloc_z_order()
        };
        item.group_id = removed.group_id;
    } else {
        item.z_order = next.alloc_z_order();
    }
    next.texts.push(Arc::new(item));
    next.sync_active_to_pages();
    let text_count = next.texts.len();
    let history_label = if p.replace_image_index.is_some() {
        "Edit Equation as Text"
    } else {
        "Insert Text"
    };
    session.history.record(history_label, before);
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();
    let mut out = json!({
        "textCount": text_count,
        "textIndex": text_count.saturating_sub(1),
    });
    if let Some(replace_idx) = p.replace_image_index {
        out["replacedImageIndex"] = json!(replace_idx);
    }
    Ok(out)
}

fn cmd_text_update(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: UpdateTextParams = parse_params(id, params)?;
    let Some(current) = session.doc.texts.get(p.index) else {
        return Err(invalid(id, "text item does not exist on the active page"));
    };
    if p.x.is_some_and(|v| !v.is_finite()) || p.y.is_some_and(|v| !v.is_finite()) {
        return Err(invalid(id, "text position must contain finite coordinates"));
    }
    if p.size.is_some_and(|size| !size.is_finite()) {
        return Err(invalid(id, "text size must be finite"));
    }
    if p.line_spacing.is_some_and(|v| !v.is_finite()) {
        return Err(invalid(id, "text line spacing must be finite"));
    }
    if p.letter_spacing.is_some_and(|v| !v.is_finite()) {
        return Err(invalid(id, "text letter spacing must be finite"));
    }
    if p.max_width.is_some_and(|v| !v.is_finite()) {
        return Err(invalid(id, "text max width must be finite"));
    }
    if let Some(text) = &p.text {
        if text.chars().count() > MAX_TEXT_CHARS {
            return Err(invalid(id, "text exceeds the maximum character limit"));
        }
        if text.trim().is_empty() {
            return Err(invalid(id, "text must not be empty"));
        }
        let other_chars = session
            .doc
            .texts
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != p.index)
            .fold(0_usize, |total, (_, item)| {
                total.saturating_add(item.text.chars().count())
            });
        if other_chars.saturating_add(text.chars().count()) > MAX_PAGE_TEXT_CHARS {
            return Err(invalid(id, "active page text character limit reached"));
        }
    }

    let mut item = current.as_ref().clone();
    if let Some(text) = p.text {
        item.text = text;
    }
    if let Some(x) = p.x {
        item.x = x;
    }
    if let Some(y) = p.y {
        item.y = y;
    }
    if let Some(size) = p.size {
        item.size = size;
    }
    if let Some(color) = p.color {
        item.color = color;
    }
    if let Some(font) = p.font {
        item.font = font;
    }
    if let Some(line_spacing) = p.line_spacing {
        item.line_spacing = line_spacing;
    }
    if let Some(letter_spacing) = p.letter_spacing {
        item.letter_spacing = letter_spacing;
    }
    if p.clear_max_width.unwrap_or(false) {
        item.max_width = None;
    } else if let Some(max_width) = p.max_width {
        item.max_width = Some(max_width);
    }
    if p.clear_link_url.unwrap_or(false) {
        item.link_url = None;
    } else if let Some(raw_link) = &p.link_url {
        if raw_link.trim().is_empty() {
            item.link_url = None;
        } else {
            item.link_url =
                Some(sanitize_link_url(raw_link).ok_or_else(|| invalid(id, "invalid link URL"))?);
        }
    }
    if let Some(alignment) = p.alignment {
        item.alignment = alignment;
    }
    if let Some(spans) = p.spans {
        item.spans = spans;
    } else {
        let full_len = item.text.len();
        if p.size.is_some() {
            item.set_span_size(0, full_len, None);
        }
        if p.color.is_some() {
            item.set_span_color(0, full_len, None);
        }
        if p.font.is_some() {
            item.set_span_font(0, full_len, None);
        }
    }
    item = item.sanitized();

    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let Some(target) = next.texts.get_mut(p.index) else {
        return Err(invalid(id, "text item does not exist on the active page"));
    };
    *target = Arc::new(item);
    next.sync_active_to_pages();
    if p.record_history.unwrap_or(true) {
        session.history.record("Edit Text", before);
    }
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();
    Ok(json!({ "textIndex": p.index }))
}

fn cmd_stroke_update(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: UpdateStrokeParams = parse_params(id, params)?;
    if p.size.is_some_and(|size| !size.is_finite()) {
        return Err(invalid(id, "stroke width must be finite"));
    }
    let Some(current) = session.doc.strokes.iter().find(|stroke| stroke.id == p.id) else {
        return Err(invalid(id, "stroke does not exist on the active page"));
    };

    let mut stroke = current.as_ref().clone();
    if let Some(size) = p.size {
        stroke.pen.size = size;
    }
    if let Some(color) = p.color {
        stroke.pen.color = color;
    }
    stroke.pen = stroke.pen.sanitized();
    stroke.bounds = papercraft_doc::compute_stroke_bounds(&stroke.smoothed_points, stroke.pen.size);

    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let Some(target) = next.strokes.iter_mut().find(|item| item.id == p.id) else {
        return Err(invalid(id, "stroke does not exist on the active page"));
    };
    *target = Arc::new(stroke);
    next.sync_active_to_pages();
    if p.record_history.unwrap_or(true) {
        session.history.record("Edit Stroke", before);
    }
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();
    Ok(json!({ "strokeId": p.id.0 }))
}

fn cmd_shape_insert(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: InsertShapeParams = parse_params(id, params)?;
    if !(p.x1.is_finite() && p.y1.is_finite() && p.x2.is_finite() && p.y2.is_finite()) {
        return Err(invalid(id, "shape coordinates must be finite"));
    }
    if p.kind != ShapeKind::Polygon && (p.x2 - p.x1).hypot(p.y2 - p.y1) < 1.0 {
        return Err(invalid(id, "shape must be at least one page point long"));
    }
    if session.doc.shapes.len() >= MAX_PAGE_SHAPES {
        return Err(invalid(id, "active page shape limit reached"));
    }
    if p.angle_degrees.is_some_and(|value| !value.is_finite())
        || p.curve.is_some_and(|value| !value.is_finite())
        || p.width.is_some_and(|value| !value.is_finite())
    {
        return Err(invalid(id, "shape style numbers must be finite"));
    }
    let points = if let Some(pts) = p.points {
        if pts.len() > MAX_POLYGON_VERTICES {
            return Err(invalid(id, "polygon vertex count exceeds limit"));
        }
        if pts.iter().any(|pt| !pt.x.is_finite() || !pt.y.is_finite()) {
            return Err(invalid(
                id,
                "polygon points must contain finite coordinates",
            ));
        }
        pts
    } else {
        Vec::new()
    };
    let mut shape = GeometricShape {
        kind: p.kind,
        x1: p.x1,
        y1: p.y1,
        x2: p.x2,
        y2: p.y2,
        angle_degrees: p.angle_degrees.unwrap_or(0.0),
        curve: p.curve.unwrap_or(0.0),
        width: p.width.unwrap_or_else(|| session.active_pen().size),
        color: p.color.unwrap_or_else(|| session.active_pen().color),
        fill_color: p.fill_color,
        line_style: p.line_style.unwrap_or_default(),
        points,
        open: p.open.unwrap_or(false),
        is_highlighter: false,
        z_order: 0,
        group_id: 0,
    }
    .sanitized();
    if (shape.x2 - shape.x1).hypot(shape.y2 - shape.y1) < 1.0 {
        return Err(invalid(id, "shape must be at least one page point long"));
    }

    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    shape.z_order = next.alloc_z_order();
    next.shapes.push(Arc::new(shape));
    next.sync_active_to_pages();
    let shape_count = next.shapes.len();
    let shape_index = shape_count.saturating_sub(1);
    session.history.record("Insert Shape", before);
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();
    Ok(json!({
        "shapeIndex": shape_index,
        "shapeCount": shape_count,
    }))
}

fn cmd_shape_update(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: UpdateShapeParams = parse_params(id, params)?;
    if p.angle_degrees.is_some_and(|value| !value.is_finite()) {
        return Err(invalid(id, "shape angle must be finite"));
    }
    if p.curve.is_some_and(|value| !value.is_finite()) {
        return Err(invalid(id, "shape curve must be finite"));
    }
    if p.width.is_some_and(|value| !value.is_finite()) {
        return Err(invalid(id, "shape width must be finite"));
    }
    let Some(current) = session.doc.shapes.get(p.index) else {
        return Err(invalid(id, "shape does not exist on the active page"));
    };

    let mut shape = current.as_ref().clone();
    if let Some(kind) = p.kind {
        shape.kind = kind;
    }
    if let Some(angle_degrees) = p.angle_degrees {
        shape.angle_degrees = angle_degrees;
    }
    if let Some(curve) = p.curve {
        shape.curve = curve;
    }
    if let Some(width) = p.width {
        shape.width = width;
    }
    if let Some(color) = p.color {
        shape.color = color;
    }
    if p.clear_fill.unwrap_or(false) {
        shape.fill_color = None;
    } else if let Some(fill) = p.fill_color {
        shape.fill_color = Some(fill);
    }
    if let Some(line_style) = p.line_style {
        shape.line_style = line_style;
    }
    if let Some(open) = p.open {
        shape.open = open;
    }
    shape = shape.sanitized();

    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let Some(target) = next.shapes.get_mut(p.index) else {
        return Err(invalid(id, "shape does not exist on the active page"));
    };
    *target = Arc::new(shape);
    next.sync_active_to_pages();
    if p.record_history.unwrap_or(true) {
        session.history.record("Edit Shape", before);
    }
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();
    Ok(json!({ "shapeIndex": p.index }))
}

const MAX_RAW_IMAGE_BYTES: usize = 64 * 1024 * 1024;

fn looks_like_tga_header(raw_bytes: &[u8]) -> bool {
    if raw_bytes.len() < 18 {
        return false;
    }
    if raw_bytes.len() >= 26
        && &raw_bytes[raw_bytes.len() - 18..raw_bytes.len() - 2] == b"TRUEVISION-XFILE"
    {
        return true;
    }
    let id_len = usize::from(raw_bytes[0]);
    let color_map_type = raw_bytes[1];
    let image_type = raw_bytes[2];
    let valid_type = matches!(image_type, 1 | 2 | 3 | 9 | 10 | 11);
    let width = u16::from_le_bytes([raw_bytes[12], raw_bytes[13]]);
    let height = u16::from_le_bytes([raw_bytes[14], raw_bytes[15]]);
    let depth = raw_bytes[16];
    let descriptor = raw_bytes[17];
    let color_map_ok = match color_map_type {
        0 => raw_bytes[3..8] == [0, 0, 0, 0, 0],
        1 => raw_bytes[5..7] != [0, 0],
        _ => false,
    };
    valid_type
        && color_map_ok
        && width > 0
        && height > 0
        && matches!(depth, 8 | 15 | 16 | 24 | 32)
        && (descriptor & 0xC0) == 0
        && raw_bytes.len() > 18 + id_len
}

fn decode_svg_image(id: &str, raw_bytes: &[u8]) -> Result<image::DynamicImage, EngineError> {
    const MAX_SVG_RENDER_DIM: f64 = 2048.0;
    const MIN_SVG_RENDER_LONG_SIDE: f64 = 512.0;

    let info = normalize_and_validate_svg(raw_bytes, MAX_IMAGE_SVG_BYTES)
        .map_err(|err| invalid(id, err))?;
    let long_side = info.intrinsic_width.max(info.intrinsic_height);
    let scale = if long_side < MIN_SVG_RENDER_LONG_SIDE {
        MIN_SVG_RENDER_LONG_SIDE / long_side
    } else if long_side > MAX_SVG_RENDER_DIM {
        MAX_SVG_RENDER_DIM / long_side
    } else {
        1.0
    };
    let width = (info.intrinsic_width * scale)
        .round()
        .clamp(1.0, MAX_SVG_RENDER_DIM) as u32;
    let height = (info.intrinsic_height * scale)
        .round()
        .clamp(1.0, MAX_SVG_RENDER_DIM) as u32;
    let rgba = render_svg_to_rgba_unmultiplied(&info.svg_bytes, width, height, None)
        .ok_or_else(|| invalid(id, "failed to render SVG pixels"))?;
    let image = image::RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| invalid(id, "failed to materialize rendered SVG pixels"))?;
    Ok(image::DynamicImage::ImageRgba8(image))
}

fn decode_image_with_orientation(
    id: &str,
    raw_bytes: &[u8],
) -> Result<(Option<image::ImageFormat>, image::DynamicImage), EngineError> {
    if looks_like_svg_bytes(raw_bytes) {
        return decode_svg_image(id, raw_bytes).map(|image| (None, image));
    }
    let reader = image::ImageReader::new(std::io::Cursor::new(raw_bytes))
        .with_guessed_format()
        .map_err(|e| invalid(id, format!("failed reading image bytes: {e}")))?;
    let format = reader.format();
    if format.is_some() {
        let mut decoder = reader
            .into_decoder()
            .map_err(|e| invalid(id, format!("unsupported or corrupted image: {e}")))?;
        let orientation = decoder
            .orientation()
            .unwrap_or(image::metadata::Orientation::NoTransforms);
        let mut decoded = image::DynamicImage::from_decoder(decoder)
            .map_err(|e| invalid(id, format!("unsupported or corrupted image: {e}")))?;
        decoded.apply_orientation(orientation);
        return Ok((format, decoded));
    }
    if looks_like_tga_header(raw_bytes) {
        let mut tga_reader = image::ImageReader::new(std::io::Cursor::new(raw_bytes));
        tga_reader.set_format(image::ImageFormat::Tga);
        let decoded = tga_reader
            .decode()
            .map_err(|e| invalid(id, format!("unsupported or corrupted image: {e}")))?;
        return Ok((Some(image::ImageFormat::Tga), decoded));
    }
    Err(invalid(id, "unsupported or unrecognized image format"))
}

pub(crate) fn decode_and_normalize_image(
    id: &str,
    raw_bytes: &[u8],
) -> Result<(u32, u32, Vec<u8>), EngineError> {
    const MAX_NORMALIZED_DIM: u32 = 2048;

    if raw_bytes.is_empty() {
        return Err(invalid(id, "image payload must not be empty"));
    }
    if raw_bytes.len() > MAX_RAW_IMAGE_BYTES {
        return Err(invalid(id, "raw image payload exceeds 64 MiB limit"));
    }
    let (format, decoded) = decode_image_with_orientation(id, raw_bytes)?;
    let mut rgba = decoded.to_rgba8();
    if matches!(format, Some(image::ImageFormat::Bmp)) && rgba.pixels().all(|pixel| pixel.0[3] == 0)
    {
        for pixel in rgba.pixels_mut() {
            pixel.0[3] = 255;
        }
    }
    let (w, h) = (rgba.width(), rgba.height());
    if w == 0 || h == 0 {
        return Err(invalid(id, "image dimensions must be non-zero"));
    }
    let mut rgba = if w > MAX_NORMALIZED_DIM || h > MAX_NORMALIZED_DIM {
        let scale = (f64::from(MAX_NORMALIZED_DIM) / f64::from(w))
            .min(f64::from(MAX_NORMALIZED_DIM) / f64::from(h));
        let new_w = (f64::from(w) * scale)
            .round()
            .clamp(1.0, f64::from(MAX_NORMALIZED_DIM)) as u32;
        let new_h = (f64::from(h) * scale)
            .round()
            .clamp(1.0, f64::from(MAX_NORMALIZED_DIM)) as u32;
        image::imageops::resize(&rgba, new_w, new_h, image::imageops::FilterType::Triangle)
    } else {
        rgba
    };

    let mut png = papercraft_raster::png_encode(rgba.width(), rgba.height(), rgba.as_raw())
        .map_err(|e| invalid(id, format!("failed to encode PNG: {e}")))?;
    for _ in 0..4 {
        if png.len() <= MAX_IMAGE_PNG_BYTES {
            break;
        }
        let next_w = ((rgba.width() * 3) / 4).max(256).min(rgba.width());
        let next_h = ((rgba.height() * 3) / 4).max(256).min(rgba.height());
        if next_w == rgba.width() && next_h == rgba.height() {
            break;
        }
        rgba =
            image::imageops::resize(&rgba, next_w, next_h, image::imageops::FilterType::Triangle);
        png = papercraft_raster::png_encode(rgba.width(), rgba.height(), rgba.as_raw())
            .map_err(|e| invalid(id, format!("failed to encode PNG: {e}")))?;
    }
    if png.len() > MAX_IMAGE_PNG_BYTES {
        return Err(invalid(
            id,
            "encoded image exceeds maximum per-image payload limit",
        ));
    }
    Ok((rgba.width(), rgba.height(), png))
}

fn extract_image_raw_parts(
    id: &str,
    bytes: Option<&Vec<u8>>,
    base64_bytes: Option<&String>,
) -> Result<Vec<u8>, EngineError> {
    if let Some(bytes) = bytes {
        return Ok(bytes.clone());
    }
    if let Some(b64) = base64_bytes {
        return base64_decode_bytes_with_limit(b64, MAX_RAW_IMAGE_BYTES)
            .map_err(|reason| invalid(id, reason));
    }
    Err(invalid(id, "provide either `bytes` or `base64_bytes`"))
}

fn extract_image_raw_bytes(id: &str, p: &InsertImageParams) -> Result<Vec<u8>, EngineError> {
    extract_image_raw_parts(id, p.bytes.as_ref(), p.base64_bytes.as_ref())
}

fn resolve_image_placement_f64(
    doc: &Document,
    nat_w: f64,
    nat_h: f64,
    min_long_side: f64,
    p: &InsertImageParams,
    id: &str,
) -> Result<(f64, f64, f64, f64), EngineError> {
    for opt in [
        p.x,
        p.y,
        p.center_x,
        p.center_y,
        p.width,
        p.height,
        p.angle_degrees,
    ] {
        if opt.is_some_and(|value| !value.is_finite()) {
            return Err(invalid(id, "image geometry values must be finite"));
        }
    }
    let page_w = f64::from(doc.width.max(64));
    let page_h = f64::from(doc.height.max(64));
    let nat_w = nat_w.max(1.0);
    let nat_h = nat_h.max(1.0);
    let (width, height) = match (p.width, p.height) {
        (Some(w), Some(h)) => (w.clamp(8.0, 8192.0), h.clamp(8.0, 8192.0)),
        (Some(w), None) => {
            let w = w.clamp(8.0, 8192.0);
            let h = (w * (nat_h / nat_w)).clamp(8.0, 8192.0);
            (w, h)
        }
        (None, Some(h)) => {
            let h = h.clamp(8.0, 8192.0);
            let w = (h * (nat_w / nat_h)).clamp(8.0, 8192.0);
            (w, h)
        }
        (None, None) => {
            let max_w = (page_w * 0.6).max(64.0);
            let max_h = (page_h * 0.6).max(64.0);
            let mut scale = (max_w / nat_w).min(max_h / nat_h).min(1.0);
            let long_side = nat_w.max(nat_h);
            if long_side < min_long_side {
                scale = (min_long_side / long_side)
                    .min(max_w / nat_w)
                    .min(max_h / nat_h);
            } else if nat_w < 24.0 && nat_h < 24.0 {
                scale = (24.0 / nat_w)
                    .min(24.0 / nat_h)
                    .min(max_w / nat_w)
                    .min(max_h / nat_h);
            }
            let w = (nat_w * scale).clamp(8.0, 8192.0);
            let h = (nat_h * scale).clamp(8.0, 8192.0);
            (w, h)
        }
    };
    let max_x = (page_w - width).max(0.0);
    let max_y = (page_h - height).max(0.0);
    let x = match (p.x, p.center_x) {
        (Some(x), _) => x,
        (None, Some(cx)) => cx - width * 0.5,
        (None, None) => ((page_w - width) * 0.5).clamp(0.0, max_x),
    };
    let y = match (p.y, p.center_y) {
        (Some(y), _) => y,
        (None, Some(cy)) => cy - height * 0.5,
        (None, None) => ((page_h - height) * 0.5).clamp(0.0, max_y),
    };
    Ok((x, y, width, height))
}

fn cmd_image_insert(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: InsertImageParams = parse_params(id, params)?;
    if session.doc.images.len() >= MAX_PAGE_IMAGES {
        return Err(invalid(id, "active page image limit reached"));
    }
    let raw_bytes = extract_image_raw_bytes(id, &p)?;
    if raw_bytes.is_empty() {
        return Err(invalid(id, "image payload must not be empty"));
    }
    if raw_bytes.len() > MAX_RAW_IMAGE_BYTES {
        return Err(invalid(id, "raw image payload exceeds 64 MiB limit"));
    }
    let used_bytes: usize = session
        .doc
        .images
        .iter()
        .map(|img| img.payload_byte_len())
        .sum();

    let (is_svg, mut image) = if looks_like_svg_bytes(&raw_bytes) {
        let info = normalize_and_validate_svg(&raw_bytes, MAX_IMAGE_SVG_BYTES)
            .map_err(|err| invalid(id, err))?;
        if used_bytes.saturating_add(info.svg_bytes.len()) > MAX_PAGE_IMAGE_BYTES {
            return Err(invalid(id, "active page total image payload limit reached"));
        }
        let (x, y, width, height) = resolve_image_placement_f64(
            &session.doc,
            info.intrinsic_width,
            info.intrinsic_height,
            128.0,
            &p,
            id,
        )?;
        let px_w = info
            .intrinsic_width
            .round()
            .clamp(1.0, f64::from(MAX_IMAGE_PIXEL_DIM)) as u32;
        let px_h = info
            .intrinsic_height
            .round()
            .clamp(1.0, f64::from(MAX_IMAGE_PIXEL_DIM)) as u32;
        (
            true,
            PageImage {
                x,
                y,
                width,
                height,
                angle_degrees: p.angle_degrees.unwrap_or(0.0),
                pixel_width: px_w,
                pixel_height: px_h,
                png_bytes: Arc::new(Vec::new()),
                svg_bytes: Arc::new(info.svg_bytes),
                math: None,
                z_order: 0,
                group_id: 0,
            }
            .sanitized(),
        )
    } else {
        let (px_w, px_h, png_bytes) = decode_and_normalize_image(id, &raw_bytes)?;
        if used_bytes.saturating_add(png_bytes.len()) > MAX_PAGE_IMAGE_BYTES {
            return Err(invalid(id, "active page total image payload limit reached"));
        }
        let (x, y, width, height) = resolve_image_placement_f64(
            &session.doc,
            f64::from(px_w.max(1)),
            f64::from(px_h.max(1)),
            0.0,
            &p,
            id,
        )?;
        (
            false,
            PageImage {
                x,
                y,
                width,
                height,
                angle_degrees: p.angle_degrees.unwrap_or(0.0),
                pixel_width: px_w,
                pixel_height: px_h,
                png_bytes: Arc::new(png_bytes),
                svg_bytes: Arc::new(Vec::new()),
                math: None,
                z_order: 0,
                group_id: 0,
            }
            .sanitized(),
        )
    };

    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    image.z_order = next.alloc_z_order();
    next.images.push(Arc::new(image));
    next.sync_active_to_pages();
    let image_count = next.images.len();
    let image_index = image_count.saturating_sub(1);
    session.history.record("Insert Image", before);
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();
    Ok(json!({
        "imageIndex": image_index,
        "imageCount": image_count,
        "isSvg": is_svg,
    }))
}

fn cmd_image_update(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: UpdateImageParams = parse_params(id, params)?;
    for opt in [p.x, p.y, p.width, p.height, p.angle_degrees] {
        if opt.is_some_and(|value| !value.is_finite()) {
            return Err(invalid(id, "image geometry values must be finite"));
        }
    }
    let Some(current) = session.doc.images.get(p.index) else {
        return Err(invalid(id, "image does not exist on the active page"));
    };
    let mut image = current.as_ref().clone();
    if let Some(x) = p.x {
        image.x = x;
    }
    if let Some(y) = p.y {
        image.y = y;
    }
    if let Some(width) = p.width {
        image.width = width;
    }
    if let Some(height) = p.height {
        image.height = height;
    }
    if let Some(angle) = p.angle_degrees {
        image.angle_degrees = angle;
    }
    image = image.sanitized();

    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let Some(target) = next.images.get_mut(p.index) else {
        return Err(invalid(id, "image does not exist on the active page"));
    };
    *target = Arc::new(image);
    next.sync_active_to_pages();
    if p.record_history.unwrap_or(true) {
        session.history.record("Edit Image", before);
    }
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();
    Ok(json!({ "imageIndex": p.index }))
}

fn page_images_payload_bytes(images: &[Arc<PageImage>], skip_index: Option<usize>) -> usize {
    images
        .iter()
        .enumerate()
        .filter(|&(idx, _)| skip_index != Some(idx))
        .map(|(_, img)| img.payload_byte_len())
        .sum()
}

fn math_intrinsic_dimensions(image: &PageImage) -> (f64, f64) {
    parse_svg_tree(&image.svg_bytes)
        .map(|tree| {
            let size = tree.size();
            (
                f64::from(size.width()).max(1.0),
                f64::from(size.height()).max(1.0),
            )
        })
        .unwrap_or_else(|| {
            (
                f64::from(image.pixel_width.max(1)),
                f64::from(image.pixel_height.max(1)),
            )
        })
}

fn rebuild_math_page_image(
    current: &PageImage,
    next_math: MathEquation,
    preserve_geometry: bool,
    id: &str,
) -> Result<PageImage, EngineError> {
    let clean_math = next_math.sanitized();
    let rendered =
        render_math_equation(&clean_math.latex, clean_math.color, clean_math.display_mode)
            .map_err(|err| invalid(id, err.to_string()))?;
    let px_w = rendered
        .intrinsic_width
        .round()
        .clamp(1.0, f64::from(MAX_IMAGE_PIXEL_DIM)) as u32;
    let px_h = rendered
        .intrinsic_height
        .round()
        .clamp(1.0, f64::from(MAX_IMAGE_PIXEL_DIM)) as u32;

    let mut updated = current.clone();
    if !preserve_geometry {
        let (old_iw, old_ih) = math_intrinsic_dimensions(current);
        let sx = (current.width / old_iw).clamp(0.05, 50.0);
        let sy = (current.height / old_ih).clamp(0.05, 50.0);
        let new_w = (rendered.intrinsic_width * sx).clamp(8.0, 8192.0);
        let new_h = (rendered.intrinsic_height * sy).clamp(8.0, 8192.0);
        let center = current.center();
        updated.x = center.x - new_w * 0.5;
        updated.y = center.y - new_h * 0.5;
        updated.width = new_w;
        updated.height = new_h;
    }
    updated.pixel_width = px_w;
    updated.pixel_height = px_h;
    updated.png_bytes = Arc::new(Vec::new());
    updated.svg_bytes = Arc::new(rendered.svg_bytes);
    updated.math = Some(clean_math);
    Ok(updated.sanitized())
}

fn cmd_math_insert(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: InsertMathParams = parse_params(id, params)?;
    let replaced_item = match p.replace_text_index {
        Some(text_idx) => {
            let Some(item) = session.doc.texts.get(text_idx).cloned() else {
                return Err(invalid(id, "text item does not exist on the active page"));
            };
            Some((text_idx, item))
        }
        None => None,
    };
    let replaced_text_idx = replaced_item.as_ref().map(|(idx, _)| *idx);
    if session.doc.images.len() >= MAX_PAGE_IMAGES {
        return Err(invalid(id, "active page image limit reached"));
    }
    for opt in [p.x, p.y, p.center_x, p.center_y, p.angle_degrees] {
        if opt.is_some_and(|value| !value.is_finite()) {
            return Err(invalid(id, "equation geometry values must be finite"));
        }
    }
    let color = p
        .color
        .unwrap_or_else(|| {
            replaced_item
                .as_ref()
                .map_or_else(|| session.active_pen().color, |(_, item)| item.color)
        })
        .sanitized();
    let display_mode = p.display_mode.unwrap_or(true);
    let clean_math = MathEquation {
        latex: p.latex,
        color,
        display_mode,
    }
    .sanitized();
    let rendered =
        render_math_equation(&clean_math.latex, clean_math.color, clean_math.display_mode)
            .map_err(|err| invalid(id, err.to_string()))?;

    let used_bytes = page_images_payload_bytes(&session.doc.images, None);
    if used_bytes.saturating_add(rendered.svg_bytes.len()) > MAX_PAGE_IMAGE_BYTES {
        return Err(invalid(id, "active page total image payload limit reached"));
    }

    let page_w = f64::from(session.doc.width.max(64));
    let page_h = f64::from(session.doc.height.max(64));
    let nat_w = rendered.intrinsic_width.max(1.0);
    let nat_h = rendered.intrinsic_height.max(1.0);
    let max_w = (page_w * 0.80).max(64.0);
    let max_h = (page_h * 0.60).max(64.0);
    let scale = (max_w / nat_w).min(max_h / nat_h).min(1.0);
    let width = (nat_w * scale).clamp(8.0, 8192.0);
    let height = (nat_h * scale).clamp(8.0, 8192.0);
    let max_x = (page_w - width).max(0.0);
    let max_y = (page_h - height).max(0.0);
    let x = match (p.x, p.center_x) {
        (Some(x), _) => x,
        (None, Some(cx)) => cx - width * 0.5,
        (None, None) => replaced_item
            .as_ref()
            .map_or((page_w - width) * 0.5, |(_, item)| item.x),
    }
    .clamp(0.0, max_x);
    let y = match (p.y, p.center_y) {
        (Some(y), _) => y,
        (None, Some(cy)) => cy - height * 0.5,
        (None, None) => replaced_item
            .as_ref()
            .map_or((page_h - height) * 0.5, |(_, item)| item.y),
    }
    .clamp(0.0, max_y);
    let px_w = rendered
        .intrinsic_width
        .round()
        .clamp(1.0, f64::from(MAX_IMAGE_PIXEL_DIM)) as u32;
    let px_h = rendered
        .intrinsic_height
        .round()
        .clamp(1.0, f64::from(MAX_IMAGE_PIXEL_DIM)) as u32;

    let mut image = PageImage {
        x,
        y,
        width,
        height,
        angle_degrees: p.angle_degrees.unwrap_or_else(|| {
            replaced_item
                .as_ref()
                .map_or(0.0, |(_, item)| item.angle_degrees)
        }),
        pixel_width: px_w,
        pixel_height: px_h,
        png_bytes: Arc::new(Vec::new()),
        svg_bytes: Arc::new(rendered.svg_bytes),
        math: Some(clean_math),
        z_order: 0,
        group_id: replaced_item.as_ref().map_or(0, |(_, item)| item.group_id),
    }
    .sanitized();

    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let history_label = if let Some(text_idx) = replaced_text_idx {
        let removed = next.texts.remove(text_idx);
        image.z_order = if removed.z_order > 0 {
            removed.z_order
        } else {
            next.alloc_z_order()
        };
        "Convert Text to Equation"
    } else {
        image.z_order = next.alloc_z_order();
        "Insert Equation"
    };
    next.images.push(Arc::new(image));
    next.sync_active_to_pages();
    let image_count = next.images.len();
    let image_index = image_count.saturating_sub(1);
    session.history.record(history_label, before);
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();
    let mut result = json!({
        "imageIndex": image_index,
        "imageCount": image_count,
    });
    if let Some(text_idx) = replaced_text_idx {
        result["replacedTextIndex"] = json!(text_idx);
    }
    Ok(result)
}

fn cmd_math_update(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: UpdateMathParams = parse_params(id, params)?;
    let Some(current) = session.doc.images.get(p.index).cloned() else {
        return Err(invalid(id, "equation does not exist on the active page"));
    };
    let Some(existing_math) = current.math_equation().cloned() else {
        return Err(invalid(id, "selected image is not a math equation"));
    };
    let next_math = MathEquation {
        latex: p.latex.unwrap_or_else(|| existing_math.latex.clone()),
        color: p.color.unwrap_or(existing_math.color),
        display_mode: p.display_mode.unwrap_or(existing_math.display_mode),
    }
    .sanitized();
    let source_changed = next_math.latex != existing_math.latex
        || next_math.display_mode != existing_math.display_mode;
    let updated = rebuild_math_page_image(&current, next_math, !source_changed, id)?;

    let used_other = page_images_payload_bytes(&session.doc.images, Some(p.index));
    if used_other.saturating_add(updated.payload_byte_len()) > MAX_PAGE_IMAGE_BYTES {
        return Err(invalid(id, "active page total image payload limit reached"));
    }

    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let Some(target) = next.images.get_mut(p.index) else {
        return Err(invalid(id, "equation does not exist on the active page"));
    };
    *target = Arc::new(updated);
    next.sync_active_to_pages();
    if p.record_history.unwrap_or(true) {
        let label = if source_changed {
            "Edit Equation"
        } else {
            "Recolor Equation"
        };
        session.history.record(label, before);
    }
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();
    Ok(json!({ "imageIndex": p.index }))
}

fn transform_point(
    point: Point,
    pivot: Point,
    translation: Point,
    scale_x: f64,
    scale_y: f64,
    angle_radians: f64,
) -> Point {
    let dx = (point.x - pivot.x) * scale_x;
    let dy = (point.y - pivot.y) * scale_y;
    let (sin, cos) = angle_radians.sin_cos();
    Point::new(
        pivot.x + dx * cos - dy * sin + translation.x,
        pivot.y + dx * sin + dy * cos + translation.y,
    )
}

fn cmd_transform_selection(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: TransformSelectionParams = parse_params(id, params)?;
    if p.targets.is_empty() || p.targets.len() > 8192 {
        return Err(invalid(
            id,
            "selection must contain between 1 and 8192 objects",
        ));
    }
    if !p.pivot.is_finite()
        || !p.translation.is_finite()
        || p.pivot.x.abs() > 1e6
        || p.pivot.y.abs() > 1e6
        || p.translation.x.abs() > 1e6
        || p.translation.y.abs() > 1e6
    {
        return Err(invalid(
            id,
            "transform coordinates must be finite and bounded",
        ));
    }
    if !p.scale.is_finite() || !(0.01..=100.0).contains(&p.scale) {
        return Err(invalid(id, "transform scale must be between 0.01 and 100"));
    }
    let scale_x = p.scale_x.unwrap_or(p.scale);
    let scale_y = p.scale_y.unwrap_or(p.scale);
    if !scale_x.is_finite()
        || !(0.01..=100.0).contains(&scale_x)
        || !scale_y.is_finite()
        || !(0.01..=100.0).contains(&scale_y)
    {
        return Err(invalid(
            id,
            "transform axis scales must be between 0.01 and 100",
        ));
    }
    if !p.rotation_degrees.is_finite() {
        return Err(invalid(id, "transform rotation must be finite"));
    }
    let stroke_indexes: HashMap<_, _> = session
        .doc
        .strokes
        .iter()
        .enumerate()
        .map(|(index, stroke)| (stroke.id, index))
        .collect();
    let mut seen_targets = HashSet::with_capacity(p.targets.len());
    for target in &p.targets {
        if !seen_targets.insert(*target) {
            return Err(invalid(id, "selection contains a duplicate object"));
        }
        let exists = match target {
            TransformTarget::Stroke { id } => stroke_indexes.contains_key(id),
            TransformTarget::Shape { index } => *index < session.doc.shapes.len(),
            TransformTarget::Text { index } => *index < session.doc.texts.len(),
            TransformTarget::Image { index } => *index < session.doc.images.len(),
        };
        if !exists {
            return Err(invalid(
                id,
                "a selected object no longer exists on the active page",
            ));
        }
    }

    let pivot = p.pivot;
    let translation = p.translation;
    let is_uniform_scale = (scale_x - scale_y).abs() <= 1e-6;
    let rotation_degrees = p.rotation_degrees.rem_euclid(360.0);
    let angle_radians = rotation_degrees.to_radians();
    let object_count = p.targets.len();
    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    for target in p.targets {
        match target {
            TransformTarget::Stroke { id: stroke_id } => {
                let Some(stroke_index) = stroke_indexes.get(&stroke_id).copied() else {
                    return Err(invalid(id, "stroke does not exist on the active page"));
                };
                let Some(current) = next.strokes.get(stroke_index).cloned() else {
                    return Err(invalid(id, "stroke does not exist on the active page"));
                };
                let mut stroke = current.as_ref().clone();
                let transform_samples = |samples: &[StrokeSample]| {
                    samples
                        .iter()
                        .map(|sample| {
                            let point = transform_point(
                                sample.point(),
                                pivot,
                                translation,
                                scale_x,
                                scale_y,
                                angle_radians,
                            );
                            let (sin, cos) = (angle_radians as f32).sin_cos();
                            StrokeSample {
                                x: point.x,
                                y: point.y,
                                tilt_x: sample.tilt_x * cos - sample.tilt_y * sin,
                                tilt_y: sample.tilt_x * sin + sample.tilt_y * cos,
                                rotation: (sample.rotation + rotation_degrees as f32)
                                    .rem_euclid(360.0),
                                ..*sample
                            }
                            .sanitized()
                        })
                        .collect::<Vec<_>>()
                };
                stroke.raw_points = Arc::new(transform_samples(&stroke.raw_points));
                stroke.smoothed_points = Arc::new(transform_samples(&stroke.smoothed_points));
                stroke.pen.nib_angle_deg =
                    ((f64::from(stroke.pen.nib_angle_deg) + rotation_degrees + 180.0)
                        .rem_euclid(360.0)
                        - 180.0) as f32;
                stroke.pen = stroke.pen.sanitized();
                stroke.bounds =
                    papercraft_doc::compute_stroke_bounds(&stroke.smoothed_points, stroke.pen.size);
                if let Some(target) = next.strokes.get_mut(stroke_index) {
                    *target = Arc::new(stroke);
                }
            }
            TransformTarget::Shape { index } => {
                let Some(current) = next.shapes.get(index).cloned() else {
                    return Err(invalid(id, "shape does not exist on the active page"));
                };
                let mut shape = current.as_ref().clone();
                let center = Point::new((shape.x1 + shape.x2) * 0.5, (shape.y1 + shape.y2) * 0.5);
                let transformed_center =
                    transform_point(center, pivot, translation, scale_x, scale_y, angle_radians);
                let (sin, cos) = shape.angle_degrees.to_radians().sin_cos();
                let local_scale_x = (scale_x * cos).hypot(scale_y * sin);
                let local_scale_y = (scale_x * sin).hypot(scale_y * cos);
                let half_x = (shape.x2 - shape.x1) * local_scale_x * 0.5;
                let half_y = (shape.y2 - shape.y1) * local_scale_y * 0.5;
                shape.x1 = transformed_center.x - half_x;
                shape.y1 = transformed_center.y - half_y;
                shape.x2 = transformed_center.x + half_x;
                shape.y2 = transformed_center.y + half_y;
                for pt in &mut shape.points {
                    let dx = pt.x - center.x;
                    let dy = pt.y - center.y;
                    let lx = dx * cos + dy * sin;
                    let ly = -dx * sin + dy * cos;
                    let slx = lx * local_scale_x;
                    let sly = ly * local_scale_y;
                    pt.x = transformed_center.x + slx * cos - sly * sin;
                    pt.y = transformed_center.y + slx * sin + sly * cos;
                }
                shape.angle_degrees += rotation_degrees;
                if let Some(target) = next.shapes.get_mut(index) {
                    *target = Arc::new(shape.sanitized());
                }
            }
            TransformTarget::Text { index } => {
                let Some(current) = next.texts.get(index).cloned() else {
                    return Err(invalid(id, "text item does not exist on the active page"));
                };
                let mut item = current.as_ref().clone();
                let anchor = transform_point(
                    Point::new(item.x, item.y),
                    pivot,
                    translation,
                    scale_x,
                    scale_y,
                    angle_radians,
                );
                item.x = anchor.x;
                item.y = anchor.y;
                if is_uniform_scale {
                    let old_size = f64::from(item.size);
                    let new_size = (old_size * scale_x).clamp(6.0, 120.0);
                    let size_scale = if old_size > f64::EPSILON {
                        new_size / old_size
                    } else {
                        scale_x
                    };
                    item.size = new_size as f32;
                    item.max_width = item
                        .max_width
                        .map(|width| (f64::from(width) * size_scale) as f32);
                } else if (scale_x - 1.0).abs() > 1e-6 {
                    item.max_width = item
                        .max_width
                        .map(|width| (f64::from(width) * scale_x) as f32);
                }
                item.angle_degrees += rotation_degrees;
                if let Some(target) = next.texts.get_mut(index) {
                    *target = Arc::new(item.sanitized());
                }
            }
            TransformTarget::Image { index } => {
                let Some(current) = next.images.get(index).cloned() else {
                    return Err(invalid(id, "image does not exist on the active page"));
                };
                let mut image = current.as_ref().clone();
                let transformed_center = transform_point(
                    image.center(),
                    pivot,
                    translation,
                    scale_x,
                    scale_y,
                    angle_radians,
                );
                let (sin, cos) = image.angle_degrees.to_radians().sin_cos();
                let local_scale_x = (scale_x * cos).hypot(scale_y * sin);
                let local_scale_y = (scale_x * sin).hypot(scale_y * cos);
                image.width = (image.width * local_scale_x).clamp(8.0, 8192.0);
                image.height = (image.height * local_scale_y).clamp(8.0, 8192.0);
                image.x = transformed_center.x - image.width * 0.5;
                image.y = transformed_center.y - image.height * 0.5;
                image.angle_degrees += rotation_degrees;
                if let Some(target) = next.images.get_mut(index) {
                    *target = Arc::new(image.sanitized());
                }
            }
        }
    }
    next.sync_active_to_pages();
    if p.record_history.unwrap_or(true) {
        session.history.record("Transform Selection", before);
    }
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();
    Ok(json!({ "objectCount": object_count }))
}

fn cmd_update_selection(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: UpdateSelectionParams = parse_params(id, params)?;
    if p.targets.is_empty() || p.targets.len() > 8192 {
        return Err(invalid(
            id,
            "selection must contain between 1 and 8192 objects",
        ));
    }
    let has_shape_style = p.shape_kind.is_some()
        || p.fill_color.is_some()
        || p.clear_fill.unwrap_or(false)
        || p.line_style.is_some();
    if p.color.is_none() && !has_shape_style {
        return Err(invalid(
            id,
            "provide a shared color or shape format to apply",
        ));
    }

    let stroke_indexes: HashMap<_, _> = session
        .doc
        .strokes
        .iter()
        .enumerate()
        .map(|(index, stroke)| (stroke.id, index))
        .collect();
    let mut seen_targets = HashSet::with_capacity(p.targets.len());
    for target in &p.targets {
        if !seen_targets.insert(*target) {
            return Err(invalid(id, "selection contains a duplicate object"));
        }
        let exists = match target {
            TransformTarget::Stroke { id } => stroke_indexes.contains_key(id),
            TransformTarget::Shape { index } => *index < session.doc.shapes.len(),
            TransformTarget::Text { index } => *index < session.doc.texts.len(),
            TransformTarget::Image { index } => *index < session.doc.images.len(),
        };
        if !exists {
            return Err(invalid(
                id,
                "a selected object no longer exists on the active page",
            ));
        }
        if has_shape_style && !matches!(target, TransformTarget::Shape { .. }) {
            return Err(invalid(
                id,
                "shape format can only be applied to geometric shapes",
            ));
        }
    }

    let mut updated_math_images: HashMap<usize, PageImage> = HashMap::new();
    if let Some(color) = p.color {
        let mut delta_used: isize = 0;
        let base_used = page_images_payload_bytes(&session.doc.images, None) as isize;
        for target in &p.targets {
            if let TransformTarget::Image { index } = *target
                && let Some(current) = session.doc.images.get(index)
                && let Some(existing_math) = current.math_equation()
            {
                let mut next_math = existing_math.clone();
                next_math.color = color;
                let updated = rebuild_math_page_image(current, next_math, true, id)?;
                delta_used +=
                    updated.payload_byte_len() as isize - current.payload_byte_len() as isize;
                if base_used.saturating_add(delta_used) > MAX_PAGE_IMAGE_BYTES as isize {
                    return Err(invalid(id, "active page total image payload limit reached"));
                }
                updated_math_images.insert(index, updated);
            }
        }
    }

    let object_count = p.targets.len();
    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    for target in p.targets {
        match target {
            TransformTarget::Stroke { id: stroke_id } => {
                let Some(stroke_index) = stroke_indexes.get(&stroke_id).copied() else {
                    return Err(invalid(id, "stroke does not exist on the active page"));
                };
                let Some(current) = next.strokes.get(stroke_index).cloned() else {
                    return Err(invalid(id, "stroke does not exist on the active page"));
                };
                let mut stroke = current.as_ref().clone();
                if let Some(color) = p.color {
                    stroke.pen.color = color;
                }
                stroke.pen = stroke.pen.sanitized();
                if let Some(target) = next.strokes.get_mut(stroke_index) {
                    *target = Arc::new(stroke);
                }
            }
            TransformTarget::Shape { index } => {
                let Some(current) = next.shapes.get(index).cloned() else {
                    return Err(invalid(id, "shape does not exist on the active page"));
                };
                let mut shape = current.as_ref().clone();
                if let Some(color) = p.color {
                    shape.color = color;
                }
                if let Some(kind) = p.shape_kind {
                    shape.kind = kind;
                }
                if p.clear_fill.unwrap_or(false) {
                    shape.fill_color = None;
                } else if let Some(fill) = p.fill_color {
                    shape.fill_color = Some(fill);
                }
                if let Some(line_style) = p.line_style {
                    shape.line_style = line_style;
                }
                if let Some(target) = next.shapes.get_mut(index) {
                    *target = Arc::new(shape.sanitized());
                }
            }
            TransformTarget::Text { index } => {
                let Some(current) = next.texts.get(index).cloned() else {
                    return Err(invalid(id, "text item does not exist on the active page"));
                };
                let mut item = current.as_ref().clone();
                if let Some(color) = p.color {
                    item.color = color;
                    let full_len = item.text.len();
                    item.set_span_color(0, full_len, None);
                }
                if let Some(target) = next.texts.get_mut(index) {
                    *target = Arc::new(item.sanitized());
                }
            }
            TransformTarget::Image { index } => {
                if let Some(updated) = updated_math_images.remove(&index)
                    && let Some(slot) = next.images.get_mut(index)
                {
                    *slot = Arc::new(updated);
                }
            }
        }
    }

    next.sync_active_to_pages();
    if p.record_history.unwrap_or(true) {
        session.history.record("Edit Selection", before);
    }
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();
    Ok(json!({ "objectCount": object_count }))
}

fn cmd_delete_selection(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: DeleteSelectionParams = parse_params(id, params)?;
    if p.targets.is_empty() || p.targets.len() > 8192 {
        return Err(invalid(
            id,
            "selection must contain between 1 and 8192 objects",
        ));
    }
    let stroke_indexes: HashMap<_, _> = session
        .doc
        .strokes
        .iter()
        .enumerate()
        .map(|(index, stroke)| (stroke.id, index))
        .collect();
    let mut seen_targets = HashSet::with_capacity(p.targets.len());
    let mut stroke_ids = HashSet::new();
    let mut shape_indices = Vec::new();
    let mut text_indices = Vec::new();
    let mut image_indices = Vec::new();

    for target in p.targets {
        if !seen_targets.insert(target) {
            return Err(invalid(id, "selection contains a duplicate object"));
        }
        match target {
            TransformTarget::Stroke { id: sid } if stroke_indexes.contains_key(&sid) => {
                stroke_ids.insert(sid);
            }
            TransformTarget::Shape { index } if index < session.doc.shapes.len() => {
                shape_indices.push(index);
            }
            TransformTarget::Text { index } if index < session.doc.texts.len() => {
                text_indices.push(index);
            }
            TransformTarget::Image { index } if index < session.doc.images.len() => {
                image_indices.push(index);
            }
            _ => {
                return Err(invalid(
                    id,
                    "a selected object no longer exists on the active page",
                ));
            }
        }
    }

    shape_indices.sort_unstable_by(|a, b| b.cmp(a));
    text_indices.sort_unstable_by(|a, b| b.cmp(a));
    image_indices.sort_unstable_by(|a, b| b.cmp(a));

    let deleted_count = seen_targets.len();
    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    if !stroke_ids.is_empty() {
        next.strokes.retain(|s| !stroke_ids.contains(&s.id));
    }
    for index in shape_indices {
        next.shapes.remove(index);
    }
    for index in text_indices {
        next.texts.remove(index);
    }
    for index in image_indices {
        next.images.remove(index);
    }
    next.sync_active_to_pages();
    session.history.record("Delete Selection", before);
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();
    Ok(json!({ "deletedCount": deleted_count }))
}

fn cmd_stroke_erase(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: EraseParams = parse_params(id, params)?;
    if p.path.is_empty() {
        return Err(invalid(id, "path must not be empty"));
    }
    if p.path.len() > MAX_COMMAND_POINTS {
        return Err(invalid(id, "path exceeds maximum length"));
    }
    let default_r = p
        .radius
        .unwrap_or_else(|| f64::from(session.eraser_size * 0.5));
    if !default_r.is_finite() || default_r <= 0.0 {
        return Err(invalid(id, "radius must be finite and positive"));
    }
    let mut clean_path = Vec::with_capacity(p.path.len());
    for pt in p.path {
        if !(pt.x.is_finite() && pt.y.is_finite()) {
            return Err(invalid(id, "path contains non-finite coordinates"));
        }
        let r = pt.radius.unwrap_or(default_r);
        if !r.is_finite() || r <= 0.0 {
            return Err(invalid(id, "point radius must be finite and positive"));
        }
        clean_path.push((Point::new(pt.x, pt.y), r.clamp(1.0, 200.0)));
    }

    let mode = p.mode.unwrap_or(session.eraser_mode);
    let highlighter_only = p
        .highlighter_only
        .unwrap_or(session.eraser_highlighter_only);
    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let (updated_strokes, updated_shapes, changed) = erase_strokes_and_highlighter_shapes(
        &next.strokes,
        &next.shapes,
        &clean_path,
        mode,
        highlighter_only,
        &mut next.next_stroke_id,
    );
    if changed {
        next.strokes = updated_strokes;
        next.shapes = updated_shapes;
        next.sync_active_to_pages();
        session.history.record("Erase", before);
        session.doc = Arc::new(next);
        session.mark_active_dirty();
        session.bump_revision();
    }
    Ok(json!({ "changed": changed, "strokeCount": session.doc.strokes.len() }))
}

fn cmd_undo(session: &mut Session) -> Result<Value, EngineError> {
    match session.history.undo(Arc::clone(&session.doc)) {
        Some((label, doc)) => {
            session.doc = doc;
            session.mark_active_dirty();
            session.bump_revision();
            Ok(json!({ "undone": true, "label": label }))
        }
        None => Ok(json!({ "undone": false, "label": Value::Null })),
    }
}

fn cmd_redo(session: &mut Session) -> Result<Value, EngineError> {
    match session.history.redo(Arc::clone(&session.doc)) {
        Some((label, doc)) => {
            session.doc = doc;
            session.mark_active_dirty();
            session.bump_revision();
            Ok(json!({ "redone": true, "label": label }))
        }
        None => Ok(json!({ "redone": false, "label": Value::Null })),
    }
}

fn cmd_page_clear(session: &mut Session) -> Result<Value, EngineError> {
    let count = session.doc.strokes.len();
    let text_count = session.doc.texts.len();
    let shape_count = session.doc.shapes.len();
    let image_count = session.doc.images.len();
    if count > 0 || text_count > 0 || shape_count > 0 || image_count > 0 {
        let before = Arc::clone(&session.doc);
        let mut next = (*session.doc).clone();
        next.strokes.clear();
        next.texts.clear();
        next.shapes.clear();
        next.images.clear();
        next.sync_active_to_pages();
        session.history.record("Clear Page", before);
        session.doc = Arc::new(next);
        session.mark_active_dirty();
        session.bump_revision();
    }
    Ok(json!({
        "cleared": count,
        "clearedText": text_count,
        "clearedShapes": shape_count,
        "clearedImages": image_count,
    }))
}

fn find_custom_template<'a>(
    prefs: &'a papercraft_doc::UserStudioConfig,
    id_cmd: &str,
    raw_id: &str,
) -> Result<&'a CustomPaperTemplate, EngineError> {
    let clean_id = sanitize_template_id(raw_id);
    if clean_id.is_empty() {
        return Err(invalid(id_cmd, "custom template ID must not be empty"));
    }
    prefs
        .custom_templates
        .iter()
        .find(|t| t.id == clean_id)
        .ok_or_else(|| {
            invalid(
                id_cmd,
                format!("unknown custom paper template `{clean_id}`"),
            )
        })
}

fn validate_page_selection_ordered(
    id: &str,
    indices: &[usize],
    page_count: usize,
) -> Result<Vec<usize>, EngineError> {
    if indices.is_empty() {
        return Err(invalid(id, "select at least one page index"));
    }
    let mut seen = HashSet::new();
    let mut ordered = Vec::with_capacity(indices.len().min(page_count));
    for &idx in indices {
        if idx >= page_count {
            return Err(invalid(id, format!("page index {idx} out of bounds")));
        }
        if seen.insert(idx) {
            ordered.push(idx);
        }
    }
    Ok(ordered)
}

fn validate_page_selection(
    id: &str,
    indices: &[usize],
    page_count: usize,
) -> Result<Vec<usize>, EngineError> {
    let mut unique = validate_page_selection_ordered(id, indices, page_count)?;
    unique.sort_unstable();
    Ok(unique)
}

fn cmd_set_template(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: SetTemplateParams = parse_params(id, params)?;
    if p.template.is_none()
        && p.color.is_none()
        && p.custom_template_id.is_none()
        && p.clear_custom_template.is_none()
    {
        return Err(invalid(
            id,
            "provide `template`, `color`, `custom_template_id`, and/or `clear_custom_template`",
        ));
    }
    let custom_tpl = match p.custom_template_id.as_deref() {
        Some(raw) => Some(find_custom_template(&session.prefs, id, raw)?.clone()),
        None => None,
    };
    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let active_idx = next.active_page_index();
    if let Some(ref tpl) = custom_tpl {
        next.apply_custom_template_to_page(active_idx, tpl)
            .map_err(|reason| invalid(id, reason))?;
    } else if p.clear_custom_template == Some(true) {
        next.clear_page_custom_template(active_idx);
    }
    if let Some(t) = p.template {
        next.paper_template = t;
    }
    if let Some(c) = p.color {
        next.paper_color = c;
    }
    next.sync_active_to_pages();
    if next != *before {
        session.history.record("Page Template", before);
        session.doc = Arc::new(next);
        session.mark_active_dirty();
        session.bump_revision();
    }
    Ok(json!({
        "template": session.doc.paper_template,
        "color": session.doc.paper_color,
        "customTemplateId": session.doc.custom_template_id,
    }))
}

fn is_windows_reserved_device_name(stem: &str) -> bool {
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn sanitize_io_path(id: &str, raw: &str) -> Result<PathBuf, EngineError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_PATH_LEN || trimmed.contains('\0') {
        return Err(invalid(
            id,
            "file path must be non-empty and under 512 characters",
        ));
    }
    if trimmed
        .chars()
        .any(|c| matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
    {
        return Err(invalid(id, "file path contains unsupported characters"));
    }
    let path = Path::new(trimmed);
    if path
        .components()
        .any(|comp| matches!(comp, Component::ParentDir))
    {
        return Err(invalid(
            id,
            "parent directory traversal (`..`) is not allowed",
        ));
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid(id, "file path must include a valid file name"))?;
    let trimmed_name = file_name.trim_end_matches([' ', '.']);
    let first_segment = trimmed_name.split('.').next().unwrap_or("");
    if trimmed_name.is_empty() || is_windows_reserved_device_name(first_segment) {
        return Err(invalid(
            id,
            "file path uses a reserved operating-system device name",
        ));
    }
    Ok(path.to_path_buf())
}

fn write_export_bytes(
    id: &str,
    path_opt: Option<&str>,
    bytes: &[u8],
) -> Result<String, EngineError> {
    let raw =
        path_opt.ok_or_else(|| invalid(id, "provide output `path` or set `in_memory: true`"))?;
    let path = sanitize_io_path(id, raw)?;
    if let Err(err) = papercraft_sync::write_bytes_atomic(&path, bytes) {
        return Err(invalid(id, format!("failed to write export file: {err}")));
    }
    Ok(path.to_string_lossy().into_owned())
}

fn validate_page_dimension_bounds(
    id: &str,
    width: Option<u32>,
    height: Option<u32>,
) -> Result<(), EngineError> {
    if let Some(w) = width
        && !(64..=8192).contains(&w)
    {
        return Err(invalid(id, "page width must be between 64 and 8192"));
    }
    if let Some(h) = height
        && !(64..=8192).contains(&h)
    {
        return Err(invalid(id, "page height must be between 64 and 8192"));
    }
    Ok(())
}

fn resolve_requested_page_dimensions(
    fallback: (u32, u32),
    resolution: Option<PageResolutionPreset>,
    orientation: Option<PageOrientation>,
    width: Option<u32>,
    height: Option<u32>,
) -> (u32, u32) {
    let (mut w, mut h) = match resolution {
        Some(res) if res != PageResolutionPreset::Custom => res.dimensions(),
        _ => fallback,
    };
    if let Some(explicit_w) = width {
        w = explicit_w;
    }
    if let Some(explicit_h) = height {
        h = explicit_h;
    }
    if let Some(orient) = orientation {
        (w, h) = orient.apply(w, h);
    }
    (w.clamp(64, 8192), h.clamp(64, 8192))
}

fn cmd_page_add(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: AddPageParams = parse_optional_params(id, params)?;
    validate_page_dimension_bounds(id, p.width, p.height)?;
    let custom_tpl = match p.custom_template_id.as_deref() {
        Some(raw) => Some(find_custom_template(&session.prefs, id, raw)?.clone()),
        None => None,
    };
    let has_size_override = p.resolution.is_some()
        || p.orientation.is_some()
        || p.width.is_some()
        || p.height.is_some();
    session.cancel_live_stroke();
    session.cancel_live_eraser();
    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let (req_w, req_h) = if has_size_override {
        let fallback = custom_tpl
            .as_ref()
            .map(|tpl| (tpl.width.clamp(64, 8192), tpl.height.clamp(64, 8192)))
            .unwrap_or((next.width, next.height));
        let (w, h) = resolve_requested_page_dimensions(
            fallback,
            p.resolution,
            p.orientation,
            p.width,
            p.height,
        );
        (Some(w), Some(h))
    } else {
        (None, None)
    };
    let Some(idx) = next.add_page_with_size(req_w, req_h, p.template, p.color) else {
        return Err(invalid(id, "notebook page limit reached"));
    };
    if let Some(ref tpl) = custom_tpl {
        next.apply_custom_template_to_page(idx, tpl)
            .map_err(|reason| invalid(id, reason))?;
        if let Some(c) = p.color {
            next.paper_color = c;
            next.sync_active_to_pages();
        }
        if let (Some(w), Some(h)) = (req_w, req_h) {
            next.set_page_dimensions(idx, w, h);
        }
    }
    session.history.record("Add Page", before);
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();
    Ok(json!({
        "pageIndex": idx,
        "pageCount": session.doc.page_count(),
        "width": session.doc.width,
        "height": session.doc.height,
    }))
}

fn cmd_page_select(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: SelectIndexParams = parse_params(id, params)?;
    let page_count = session.doc.page_count();
    if p.index < page_count && p.index == session.doc.active_page_index() {
        return Ok(json!({
            "pageIndex": p.index,
            "pageCount": page_count
        }));
    }
    session.cancel_live_stroke();
    session.cancel_live_eraser();
    let mut next = (*session.doc).clone();
    if !next.select_page(p.index) {
        return Err(invalid(id, "page index out of bounds"));
    }
    session.doc = Arc::new(next);
    session.mark_active_view_dirty();
    session.bump_revision();
    Ok(json!({
        "pageIndex": session.doc.active_page_index(),
        "pageCount": session.doc.page_count()
    }))
}

fn cmd_page_duplicate(session: &mut Session, id: &str) -> Result<Value, EngineError> {
    session.cancel_live_stroke();
    session.cancel_live_eraser();
    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let Some(idx) = next.duplicate_active_page() else {
        return Err(invalid(id, "notebook page limit reached"));
    };
    session.history.record("Duplicate Page", before);
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();
    Ok(json!({ "pageIndex": idx, "pageCount": session.doc.page_count() }))
}

fn cmd_page_remove(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: OptionalIndexParams = parse_optional_params(id, params)?;
    session.cancel_live_stroke();
    session.cancel_live_eraser();
    if session.doc.page_count() <= 1 {
        return Err(invalid(id, "cannot remove the last remaining page"));
    }
    let target = p.index.unwrap_or_else(|| session.doc.active_page_index());
    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    if !next.remove_page(target) {
        return Err(invalid(id, "page index out of bounds"));
    }
    session.history.record("Remove Page", before);
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();
    Ok(json!({
        "pageIndex": session.doc.active_page_index(),
        "pageCount": session.doc.page_count()
    }))
}

fn cmd_page_move(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: MovePageParams = parse_params(id, params)?;
    session.cancel_live_stroke();
    session.cancel_live_eraser();
    let count = session.doc.page_count();
    if p.from >= count || p.to >= count {
        return Err(invalid(id, "page index out of bounds"));
    }
    if p.from != p.to {
        let before = Arc::clone(&session.doc);
        let mut next = (*session.doc).clone();
        if next.move_page(p.from, p.to) {
            session.history.record("Reorder Page", before);
            session.doc = Arc::new(next);
            session.mark_active_dirty();
            session.bump_revision();
        }
    }
    Ok(json!({
        "pageIndex": session.doc.active_page_index(),
        "pageCount": session.doc.page_count(),
    }))
}

fn cmd_page_set_bookmark(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: BookmarkPageParams = parse_optional_params(id, params)?;
    session.cancel_live_stroke();
    session.cancel_live_eraser();
    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    next.sync_active_to_pages();
    let target = p.index.unwrap_or_else(|| next.active_page_index());
    let Some(slot) = next.pages.get_mut(target) else {
        return Err(invalid(id, "page index out of bounds"));
    };
    let next_state = p.bookmarked.unwrap_or(!slot.bookmarked);
    if slot.bookmarked != next_state {
        slot.bookmarked = next_state;
        next.load_active_from_pages();
        session.history.record("Bookmark Page", before);
        session.doc = Arc::new(next);
        session.mark_active_dirty();
        session.bump_revision();
    }
    let bookmarked = session
        .doc
        .pages
        .get(target)
        .is_some_and(|page| page.bookmarked);
    Ok(json!({ "pageIndex": target, "bookmarked": bookmarked }))
}

fn cmd_page_rotate(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: RotatePageParams = parse_params(id, params)?;
    session.cancel_live_stroke();
    session.cancel_live_eraser();
    let turns = p.quarter_turns.rem_euclid(4);
    if turns == 0 {
        return Err(invalid(id, "quarter_turns must not be a multiple of 4"));
    }
    let page_count = session.doc.page_count();
    let targets = match p.pages {
        Some(ref list) => validate_page_selection(id, list, page_count)?,
        None => {
            let idx = p.index.unwrap_or_else(|| session.doc.active_page_index());
            if idx >= page_count {
                return Err(invalid(id, "page index out of bounds"));
            }
            vec![idx]
        }
    };
    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let mut rotated_count = 0usize;
    for idx in &targets {
        if next.rotate_page_quarter_turns(*idx, turns) {
            rotated_count += 1;
        }
    }
    if rotated_count > 0 {
        session.history.record("Rotate Page", before);
        session.doc = Arc::new(next);
        session.mark_active_dirty();
        session.bump_revision();
    }
    Ok(json!({
        "rotatedCount": rotated_count,
        "pageIndex": session.doc.active_page_index(),
        "width": session.doc.width,
        "height": session.doc.height,
    }))
}

fn cmd_page_set_size(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetPageSizeParams = parse_params(id, params)?;
    if p.resolution.is_none() && p.orientation.is_none() && p.width.is_none() && p.height.is_none()
    {
        return Err(invalid(
            id,
            "provide `resolution`, `orientation`, `width`, or `height`",
        ));
    }
    validate_page_dimension_bounds(id, p.width, p.height)?;
    session.cancel_live_stroke();
    session.cancel_live_eraser();
    let page_count = session.doc.page_count();
    let targets = if p.apply_all == Some(true) {
        (0..page_count).collect()
    } else if let Some(ref list) = p.pages {
        validate_page_selection(id, list, page_count)?
    } else {
        let idx = p.index.unwrap_or_else(|| session.doc.active_page_index());
        if idx >= page_count {
            return Err(invalid(id, "page index out of bounds"));
        }
        vec![idx]
    };
    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let mut updated_count = 0usize;
    for idx in targets {
        let fallback = next
            .pages
            .get(idx)
            .map(|page| (page.width, page.height))
            .unwrap_or((next.width, next.height));
        let (tw, th) = resolve_requested_page_dimensions(
            fallback,
            p.resolution,
            p.orientation,
            p.width,
            p.height,
        );
        if next.set_page_dimensions(idx, tw, th) {
            updated_count += 1;
        }
    }
    if updated_count > 0 {
        session.history.record("Page Size", before);
        session.doc = Arc::new(next);
        session.mark_active_dirty();
        session.bump_revision();
    }
    Ok(json!({
        "updatedCount": updated_count,
        "pageIndex": session.doc.active_page_index(),
        "width": session.doc.width,
        "height": session.doc.height,
    }))
}

fn cmd_page_apply_template_all(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: ApplyTemplateAllParams = parse_params(id, params)?;
    if p.template.is_none()
        && p.color.is_none()
        && p.custom_template_id.is_none()
        && p.clear_custom_template.is_none()
    {
        return Err(invalid(
            id,
            "provide `template`, `color`, `custom_template_id`, or `clear_custom_template`",
        ));
    }
    let custom_tpl = match p.custom_template_id.as_deref() {
        Some(raw) => Some(find_custom_template(&session.prefs, id, raw)?.clone()),
        None => None,
    };
    session.cancel_live_stroke();
    session.cancel_live_eraser();
    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    if let Some(ref tpl) = custom_tpl {
        next.apply_custom_template_to_all_pages(tpl)
            .map_err(|reason| invalid(id, reason))?;
        if let Some(c) = p.color {
            next.apply_template_to_all_pages(None, Some(c), false);
        }
    } else {
        next.apply_template_to_all_pages(
            p.template,
            p.color,
            p.clear_custom_template.unwrap_or(false),
        );
    }
    if next != *before {
        session
            .history
            .record("Apply Template to All Pages", before);
        session.doc = Arc::new(next);
        session.mark_active_dirty();
        session.bump_revision();
    }
    Ok(json!({
        "pageCount": session.doc.page_count(),
        "template": session.doc.paper_template,
        "color": session.doc.paper_color,
        "customTemplateId": session.doc.custom_template_id,
    }))
}

fn cmd_page_batch_duplicate(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: BatchPagesParams = parse_params(id, params)?;
    session.cancel_live_stroke();
    session.cancel_live_eraser();
    let count = session.doc.page_count();
    let unique = validate_page_selection(id, &p.indices, count)?;
    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let mut duplicated = 0usize;
    for &idx in unique.iter().rev() {
        if next.duplicate_page_at(idx).is_some() {
            duplicated += 1;
        }
    }
    if duplicated > 0 {
        session.history.record("Duplicate Pages", before);
        session.doc = Arc::new(next);
        session.mark_active_dirty();
        session.bump_revision();
    }
    Ok(json!({
        "duplicatedCount": duplicated,
        "pageCount": session.doc.page_count(),
        "pageIndex": session.doc.active_page_index(),
    }))
}

fn cmd_page_batch_remove(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: BatchPagesParams = parse_params(id, params)?;
    session.cancel_live_stroke();
    session.cancel_live_eraser();
    let count = session.doc.page_count();
    let unique = validate_page_selection(id, &p.indices, count)?;
    if unique.len() >= count {
        return Err(invalid(
            id,
            "cannot remove every page; at least one page must remain",
        ));
    }
    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let mut removed = 0usize;
    for &idx in unique.iter().rev() {
        if next.remove_page(idx) {
            removed += 1;
        }
    }
    if removed > 0 {
        session.history.record("Remove Pages", before);
        session.doc = Arc::new(next);
        session.mark_active_dirty();
        session.bump_revision();
    }
    Ok(json!({
        "removedCount": removed,
        "pageCount": session.doc.page_count(),
        "pageIndex": session.doc.active_page_index(),
    }))
}

fn cmd_page_transfer(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: TransferPagesParams = parse_params(id, params)?;
    session.cancel_live_stroke();
    session.cancel_live_eraser();
    session.sync_active_notebook_slot();

    let source_doc = (*session.doc).clone();
    let source_pages = source_doc.resolved_pages();
    let selected = validate_page_selection(id, &p.pages, source_pages.len())?;
    let move_pages = p.move_pages.unwrap_or(false);
    if move_pages && session.is_read_only() {
        return Err(invalid(id, "source notebook is in read-only mode"));
    }
    if move_pages && selected.len() >= source_pages.len() {
        return Err(invalid(
            id,
            "cannot move every page out of the source notebook; at least one page must remain",
        ));
    }

    let (target_idx, is_new_notebook, mut dst_doc) = match p.target_notebook {
        Some(target_idx) => {
            if target_idx >= session.notebooks.len() {
                return Err(invalid(id, "target notebook index out of bounds"));
            }
            if session.is_notebook_read_only(target_idx) {
                return Err(invalid(id, "target notebook is in read-only mode"));
            }
            if move_pages && target_idx == session.active_notebook {
                return Err(invalid(id, "cannot move pages into the same notebook"));
            }
            let existing = (*session.notebooks[target_idx]).clone();
            (target_idx, false, existing)
        }
        None => {
            if session.notebooks.len() >= MAX_NOTEBOOKS {
                return Err(invalid(id, "open notebook limit reached"));
            }
            let first_page = &source_pages[selected[0]];
            let mut created = Document::new(first_page.width, first_page.height);
            created.title = p
                .new_notebook_title
                .as_deref()
                .map(sanitize_notebook_title)
                .unwrap_or_else(|| {
                    format!("{} (Extract)", sanitize_notebook_title(&source_doc.title))
                });
            created.cover = source_doc.cover;
            created.folder_path = source_doc.folder_path.clone();
            let now = papercraft_sync_protocol::now_unix_ms();
            created.created_at_ms = now;
            created.updated_at_ms = now;
            created.pages.clear();
            (session.notebooks.len(), true, created)
        }
    };

    let mut transferred = 0usize;
    for &page_idx in &selected {
        dst_doc
            .append_cloned_page(&source_pages[page_idx], &source_doc)
            .map_err(|reason| invalid(id, reason))?;
        transferred += 1;
    }
    let now = papercraft_sync_protocol::now_unix_ms();
    if dst_doc.created_at_ms == 0 {
        dst_doc.created_at_ms = now;
    }
    dst_doc.updated_at_ms = now.max(dst_doc.updated_at_ms);
    dst_doc.load_active_from_pages();

    if is_new_notebook {
        session.notebooks.push(Arc::new(dst_doc));
        session
            .library
            .push_slot(None, true, session.notebooks.len());
        session.sync_mark_slot_dirty(target_idx);
    } else if target_idx == session.active_notebook {
        // Copying pages within the active notebook itself (when move_pages == false).
        let before = Arc::clone(&session.doc);
        session.history.record("Copy Pages", before);
        session.doc = Arc::new(dst_doc);
        session.mark_active_dirty();
    } else {
        session.notebooks[target_idx] = Arc::new(dst_doc);
        session
            .library
            .mark_dirty(target_idx, session.notebooks.len());
        session.sync_mark_slot_dirty(target_idx);
    }

    if move_pages {
        let before = Arc::clone(&session.doc);
        let mut next = (*session.doc).clone();
        for &page_idx in selected.iter().rev() {
            next.remove_page(page_idx);
        }
        next.updated_at_ms = now.max(next.updated_at_ms);
        session.history.record("Move Pages", before);
        session.doc = Arc::new(next);
        session.mark_active_dirty();
    }

    session.sync_active_notebook_slot();
    session.bump_revision();
    session.persist_library_best_effort();
    let dest_pages = session
        .notebooks
        .get(target_idx)
        .map_or(0, |d| d.page_count());
    Ok(json!({
        "targetNotebookIndex": target_idx,
        "transferredCount": transferred,
        "moved": move_pages,
        "targetPageCount": dest_pages,
        "sourcePageCount": session.doc.page_count(),
    }))
}

fn resolve_cover_override(
    id: &str,
    cover: Option<NotebookCover>,
    cover_hex: Option<&str>,
) -> Result<Option<NotebookCover>, EngineError> {
    if let Some(hex) = cover_hex {
        let parsed = NotebookCover::from_hex(hex)
            .ok_or_else(|| invalid(id, format!("invalid cover_hex `{hex}` (expected #RRGGBB)")))?;
        return Ok(Some(parsed));
    }
    Ok(cover)
}

fn ensure_folder_tracked_in_prefs(session: &mut Session, folder_path: &str) {
    let clean = sanitize_folder_path(folder_path);
    if clean.is_empty() {
        return;
    }
    let mut updated = session.prefs.library_folders.clone();
    updated.push(clean);
    let normalized = sanitize_library_folders(&updated);
    if normalized != session.prefs.library_folders {
        session.prefs.library_folders = normalized;
        session.prefs = session.prefs.sanitized();
        session.persist_prefs_best_effort();
        session.sync_mark_prefs_dirty();
    }
}

fn folder_matches_prefix(candidate: &str, prefix: &str) -> Option<String> {
    folder_path_suffix(candidate, prefix)
}

fn cmd_notebook_create(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: CreateNotebookParams = parse_optional_params(id, params)?;
    let cover_override = resolve_cover_override(id, p.cover, p.cover_hex.as_deref())?;
    let custom_tpl = match p.custom_template_id.as_deref() {
        Some(raw) if !raw.trim().is_empty() => {
            Some(find_custom_template(&session.prefs, id, raw)?.clone())
        }
        _ => None,
    };
    validate_page_dimension_bounds(id, p.width, p.height)?;
    if session.notebooks.len() >= MAX_NOTEBOOKS {
        return Err(invalid(id, "open notebook limit reached"));
    }
    session.sync_active_notebook_slot();
    session.cancel_live_stroke();
    session.cancel_live_eraser();

    let mut doc = p.preset.unwrap_or_default().create_document();
    let has_size_override = p.resolution.is_some()
        || p.orientation.is_some()
        || p.width.is_some()
        || p.height.is_some();
    if has_size_override {
        let fallback = custom_tpl
            .as_ref()
            .map(|tpl| (tpl.width.clamp(64, 8192), tpl.height.clamp(64, 8192)))
            .unwrap_or((doc.width, doc.height));
        let (w, h) = resolve_requested_page_dimensions(
            fallback,
            p.resolution,
            p.orientation,
            p.width,
            p.height,
        );
        doc.width = w;
        doc.height = h;
    }
    if let Some(ref title) = p.title {
        doc.title = sanitize_notebook_title(title);
    }
    if let Some(cover) = cover_override {
        doc.cover = cover;
    }
    if let Some(t) = p.template {
        doc.paper_template = t;
    }
    if let Some(c) = p.paper_color {
        doc.paper_color = c;
    }
    if let Some(ref raw_folder) = p.folder_path {
        doc.folder_path = sanitize_folder_path(raw_folder);
        ensure_folder_tracked_in_prefs(session, &doc.folder_path);
    }
    if let Some(fav) = p.favorite {
        doc.favorite = fav;
    }
    if let Some(ref raw_tags) = p.tags {
        doc.tags = sanitize_notebook_tags(raw_tags);
    }
    let now = papercraft_sync_protocol::now_unix_ms();
    doc.id = uuid::Uuid::new_v4().to_string();
    doc.created_at_ms = now;
    doc.updated_at_ms = now;
    doc.meta_updated_at_ms = now;
    doc.sync_active_to_pages();
    if let Some(ref tpl) = custom_tpl {
        let override_dims = has_size_override.then_some((doc.width, doc.height));
        doc.apply_custom_template_to_page(0, tpl)
            .map_err(|reason| invalid(id, reason))?;
        if let Some(c) = p.paper_color {
            doc.paper_color = c;
            doc.sync_active_to_pages();
        }
        if let Some((w, h)) = override_dims {
            doc.set_page_dimensions(0, w, h);
        }
    }

    let title = doc.title.clone();
    let arc_doc = Arc::new(doc);
    session.notebooks.push(Arc::clone(&arc_doc));
    session
        .library
        .push_slot(None, true, session.notebooks.len());
    session.active_notebook = session.notebooks.len().saturating_sub(1);
    session.doc = arc_doc;
    session.history.clear();
    session.bump_revision();
    session.persist_library_best_effort();
    Ok(json!({
        "notebookIndex": session.active_notebook,
        "notebookCount": session.notebooks.len(),
        "title": title,
        "folderPath": session.doc.folder_path,
        "width": session.doc.width,
        "height": session.doc.height,
    }))
}

fn cmd_notebook_set_metadata(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetNotebookMetadataParams = parse_params(id, params)?;
    if p.folder_path.is_none()
        && p.favorite.is_none()
        && p.tags.is_none()
        && p.add_tag.is_none()
        && p.remove_tag.is_none()
    {
        return Err(invalid(
            id,
            "provide `folder_path`, `favorite`, `tags`, `add_tag`, or `remove_tag`",
        ));
    }
    session.sync_active_notebook_slot();
    let idx = p.index.unwrap_or(session.active_notebook);
    let Some(existing_arc) = session.notebooks.get(idx).cloned() else {
        return Err(invalid(id, "notebook index out of bounds"));
    };
    if session.is_notebook_read_only(idx) {
        return Err(invalid(id, "notebook is in read-only mode"));
    }
    let mut next = (*existing_arc).clone();
    if let Some(ref raw_folder) = p.folder_path {
        next.folder_path = sanitize_folder_path(raw_folder);
        ensure_folder_tracked_in_prefs(session, &next.folder_path);
    }
    if let Some(fav) = p.favorite {
        next.favorite = fav;
    }
    if let Some(ref raw_tags) = p.tags {
        next.tags = sanitize_notebook_tags(raw_tags);
    }
    if let Some(ref raw_add) = p.add_tag
        && let Some(clean_tag) = sanitize_notebook_tag(raw_add)
    {
        let mut combined = next.tags.clone();
        combined.push(clean_tag);
        next.tags = sanitize_notebook_tags(&combined);
    }
    if let Some(ref raw_rem) = p.remove_tag
        && let Some(clean_rem) = sanitize_notebook_tag(raw_rem)
    {
        next.tags
            .retain(|tag| !tag.eq_ignore_ascii_case(&clean_rem));
    }

    if next != *existing_arc {
        let now = papercraft_sync_protocol::now_unix_ms();
        if next.created_at_ms == 0 {
            next.created_at_ms = now;
        }
        next.updated_at_ms = now.max(next.updated_at_ms);
        next.meta_updated_at_ms = now.max(next.meta_updated_at_ms);
        let updated_arc = Arc::new(next);
        session.notebooks[idx] = Arc::clone(&updated_arc);
        if idx == session.active_notebook {
            session.doc = updated_arc;
        }
        session.library.mark_dirty(idx, session.notebooks.len());
        session.sync_mark_slot_dirty(idx);
        session.bump_revision();
        session.persist_library_best_effort();
    }
    let meta_doc = &session.notebooks[idx];
    Ok(json!({
        "notebookIndex": idx,
        "folderPath": meta_doc.folder_path,
        "favorite": meta_doc.favorite,
        "tags": meta_doc.tags,
    }))
}

fn cmd_notebook_merge(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: MergeNotebooksParams = parse_params(id, params)?;
    session.sync_active_notebook_slot();
    session.cancel_live_stroke();
    session.cancel_live_eraser();
    if p.source_index >= session.notebooks.len() || p.target_index >= session.notebooks.len() {
        return Err(invalid(id, "notebook index out of bounds"));
    }
    if p.source_index == p.target_index {
        return Err(invalid(id, "source and target notebooks must be different"));
    }
    if session.is_notebook_read_only(p.target_index) {
        return Err(invalid(id, "target notebook is in read-only mode"));
    }
    let source_doc = (*session.notebooks[p.source_index]).clone();
    let mut target_doc = (*session.notebooks[p.target_index]).clone();
    let src_pages = source_doc.resolved_pages();
    for page in &src_pages {
        target_doc
            .append_cloned_page(page, &source_doc)
            .map_err(|reason| invalid(id, reason))?;
    }
    let now = papercraft_sync_protocol::now_unix_ms();
    if target_doc.created_at_ms == 0 {
        target_doc.created_at_ms = now;
    }
    target_doc.updated_at_ms = now.max(target_doc.updated_at_ms);
    let page_count = target_doc.page_count();
    let target_arc = Arc::new(target_doc);
    session.notebooks[p.target_index] = Arc::clone(&target_arc);
    if p.target_index == session.active_notebook {
        session.doc = target_arc;
        session.history.clear();
    }
    session
        .library
        .mark_dirty(p.target_index, session.notebooks.len());
    session.sync_mark_slot_dirty(p.target_index);

    let mut final_target_idx = p.target_index;
    let deleted_source = if p.delete_source.unwrap_or(false) && session.notebooks.len() > 1 {
        session
            .move_notebook_to_trash(p.source_index)
            .map_err(|reason| invalid(id, reason))?;
        session.sync_before_remove_slot(p.source_index);
        session.notebooks.remove(p.source_index);
        session.library.remove_slot(p.source_index);
        if p.source_index < final_target_idx {
            final_target_idx = final_target_idx.saturating_sub(1);
        }
        if session.active_notebook == p.source_index {
            session.active_notebook = final_target_idx;
        } else if p.source_index < session.active_notebook {
            session.active_notebook = session.active_notebook.saturating_sub(1);
        }
        session.doc = Arc::clone(&session.notebooks[session.active_notebook]);
        session.history.clear();
        true
    } else {
        false
    };

    session.bump_revision();
    session.persist_library_best_effort();
    Ok(json!({
        "targetNotebookIndex": final_target_idx,
        "pageCount": page_count,
        "mergedPages": src_pages.len(),
        "deletedSource": deleted_source,
        "notebookCount": session.notebooks.len(),
    }))
}

fn parse_optional_folder_color(
    cmd_id: &str,
    color: Option<Color>,
    color_hex: Option<&str>,
    clear: Option<bool>,
) -> Result<Option<Option<Color>>, EngineError> {
    if clear == Some(true) {
        return Ok(Some(None));
    }
    if color.is_some() || color_hex.is_some() {
        return Ok(Some(Some(parse_finite_opaque_color(
            cmd_id, color, color_hex,
        )?)));
    }
    Ok(None)
}

fn cmd_library_folder_create(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: CreateFolderParams = parse_params(id, params)?;
    let clean = sanitize_folder_path(&p.path);
    if clean.is_empty() {
        return Err(invalid(id, "folder path must not be empty"));
    }
    let color_update = parse_optional_folder_color(id, p.color, p.color_hex.as_deref(), None)?;
    let mut combined = session.prefs.library_folders.clone();
    combined.push(clean.clone());
    session.prefs.library_folders = sanitize_library_folders(&combined);
    if let Some(Some(color)) = color_update {
        session.prefs.set_folder_color(&clean, Some(color));
    }
    session.prefs = session.prefs.sanitized();
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "path": clean,
        "folders": session.prefs.library_folders,
        "color": session.prefs.folder_color(&clean),
    }))
}

fn cmd_library_folder_rename(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: RenameFolderParams = parse_params(id, params)?;
    let old_clean = sanitize_folder_path(&p.old_path);
    let new_clean = sanitize_folder_path(&p.new_path);
    if old_clean.is_empty() || new_clean.is_empty() {
        return Err(invalid(id, "old_path and new_path must not be empty"));
    }
    if folder_matches_prefix(&new_clean, &old_clean).is_some_and(|suffix| !suffix.is_empty()) {
        return Err(invalid(
            id,
            "cannot move a folder inside itself or one of its subfolders",
        ));
    }
    let color_update =
        parse_optional_folder_color(id, p.color, p.color_hex.as_deref(), p.clear_color)?;
    session.sync_active_notebook_slot();

    let rewrite = |candidate: &str| -> Option<String> {
        let suffix = folder_matches_prefix(candidate, &old_clean)?;
        Some(if suffix.is_empty() {
            new_clean.clone()
        } else {
            format!("{new_clean}/{suffix}")
        })
    };

    for path in session
        .prefs
        .library_folders
        .iter()
        .map(String::as_str)
        .chain(session.notebooks.iter().map(|nb| nb.folder_path.as_str()))
    {
        if let Some(remapped) = rewrite(path)
            && (remapped.split('/').count() > papercraft_doc::MAX_FOLDER_DEPTH
                || remapped.chars().count() > papercraft_doc::MAX_FOLDER_PATH_CHARS)
        {
            return Err(invalid(
                id,
                "renaming this folder would exceed the maximum folder depth or path length",
            ));
        }
    }

    let mut updated_folders = Vec::with_capacity(session.prefs.library_folders.len() + 1);
    for folder in &session.prefs.library_folders {
        updated_folders.push(rewrite(folder).unwrap_or_else(|| folder.clone()));
    }
    updated_folders.push(new_clean.clone());
    session.prefs.library_folders = sanitize_library_folders(&updated_folders);
    session.prefs.remap_folder_colors(&old_clean, &new_clean);
    if let Some(next_color) = color_update {
        session.prefs.set_folder_color(&new_clean, next_color);
    }
    session.prefs = session.prefs.sanitized();
    session.persist_prefs_best_effort();

    let count = session.notebooks.len();
    let now = papercraft_sync_protocol::now_unix_ms();
    let mut moved_notebooks = 0usize;
    for idx in 0..count {
        if let Some(replaced) = rewrite(&session.notebooks[idx].folder_path) {
            let mut next = (*session.notebooks[idx]).clone();
            next.folder_path = sanitize_folder_path(&replaced);
            next.meta_updated_at_ms = now.max(next.meta_updated_at_ms);
            next.updated_at_ms = now.max(next.updated_at_ms);
            let arc = Arc::new(next);
            session.notebooks[idx] = Arc::clone(&arc);
            if idx == session.active_notebook {
                session.doc = arc;
            }
            session.library.mark_dirty(idx, count);
            session.sync_mark_slot_dirty(idx);
            moved_notebooks += 1;
        }
    }
    if moved_notebooks > 0 {
        session.persist_library_best_effort();
    }
    session.bump_revision();
    Ok(json!({
        "oldPath": old_clean,
        "newPath": new_clean,
        "updatedNotebooks": moved_notebooks,
        "folders": session.prefs.library_folders,
        "color": session.prefs.folder_color(&new_clean),
    }))
}

fn cmd_library_folder_delete(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: DeleteFolderParams = parse_params(id, params)?;
    let target = sanitize_folder_path(&p.path);
    if target.is_empty() {
        return Err(invalid(id, "folder path must not be empty"));
    }
    let mut dest = p
        .move_notebooks_to
        .as_deref()
        .map(sanitize_folder_path)
        .unwrap_or_default();
    if folder_matches_prefix(&dest, &target).is_some() {
        dest = target
            .rsplit_once('/')
            .map_or(String::new(), |(parent, _)| parent.to_string());
    }
    session.sync_active_notebook_slot();

    session
        .prefs
        .library_folders
        .retain(|folder| folder_matches_prefix(folder, &target).is_none());
    session.prefs.remove_folder_colors(&target);
    session.prefs = session.prefs.sanitized();
    session.persist_prefs_best_effort();

    let count = session.notebooks.len();
    let now = papercraft_sync_protocol::now_unix_ms();
    let mut relocated = 0usize;
    for idx in 0..count {
        if folder_matches_prefix(&session.notebooks[idx].folder_path, &target).is_some() {
            let mut next = (*session.notebooks[idx]).clone();
            next.folder_path = dest.clone();
            next.meta_updated_at_ms = now.max(next.meta_updated_at_ms);
            next.updated_at_ms = now.max(next.updated_at_ms);
            let arc = Arc::new(next);
            session.notebooks[idx] = Arc::clone(&arc);
            if idx == session.active_notebook {
                session.doc = arc;
            }
            session.library.mark_dirty(idx, count);
            session.sync_mark_slot_dirty(idx);
            relocated += 1;
        }
    }
    if relocated > 0 {
        session.persist_library_best_effort();
    }
    session.bump_revision();
    Ok(json!({
        "deleted": target,
        "movedNotebooks": relocated,
        "destinationFolder": dest,
        "folders": session.prefs.library_folders,
    }))
}

fn cmd_library_folder_set_color(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetFolderColorParams = parse_params(id, params)?;
    let clean = sanitize_folder_path(&p.path);
    if clean.is_empty() {
        return Err(invalid(id, "folder path must not be empty"));
    }
    let Some(next_color) =
        parse_optional_folder_color(id, p.color, p.color_hex.as_deref(), p.clear)?
    else {
        return Err(invalid(
            id,
            "provide `color`, `color_hex`, or `clear: true`",
        ));
    };

    let already_colored = session.prefs.folder_color(&clean).is_some();
    if next_color.is_some()
        && !already_colored
        && session.prefs.library_folder_colors.len() >= MAX_LIBRARY_FOLDERS
    {
        return Err(invalid(id, "folder color limit reached"));
    }
    if next_color.is_some() {
        ensure_folder_tracked_in_prefs(session, &clean);
    }
    let changed = session.prefs.set_folder_color(&clean, next_color);
    session.prefs = session.prefs.sanitized();
    if changed {
        session.persist_prefs_best_effort();
        session.bump_revision();
    }
    let saved = session.prefs.folder_color(&clean);
    Ok(json!({
        "path": clean,
        "color": saved,
        "color_hex": saved.map(Color::to_hex),
    }))
}

fn cmd_library_tag_set_color(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetTagColorParams = parse_params(id, params)?;
    let Some(clean) = sanitize_notebook_tag(&p.tag) else {
        return Err(invalid(id, "tag must not be empty"));
    };
    let Some(next_color) =
        parse_optional_folder_color(id, p.color, p.color_hex.as_deref(), p.clear)?
    else {
        return Err(invalid(
            id,
            "provide `color`, `color_hex`, or `clear: true`",
        ));
    };

    let already_colored = session.prefs.tag_color(&clean).is_some();
    if next_color.is_some()
        && !already_colored
        && session.prefs.library_tag_colors.len() >= MAX_LIBRARY_TAG_COLORS
    {
        return Err(invalid(id, "tag color limit reached"));
    }
    let changed = session.prefs.set_tag_color(&clean, next_color);
    session.prefs = session.prefs.sanitized();
    if changed {
        session.persist_prefs_best_effort();
        session.bump_revision();
    }
    let saved = session.prefs.tag_color(&clean);
    Ok(json!({
        "tag": clean,
        "color": saved,
        "color_hex": saved.map(Color::to_hex),
    }))
}

fn cmd_library_set_view_prefs(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetLibraryViewPrefsParams = parse_params(id, params)?;
    if p.view_mode.is_none() && p.sort_by.is_none() && p.sort_ascending.is_none() {
        return Err(invalid(
            id,
            "provide `view_mode`, `sort_by`, and/or `sort_ascending`",
        ));
    }
    if let Some(mode) = p.view_mode {
        session.prefs.library_view_mode = mode;
    }
    if let Some(sort) = p.sort_by {
        session.prefs.library_sort_by = sort;
    }
    if let Some(asc) = p.sort_ascending {
        session.prefs.library_sort_ascending = asc;
    }
    session.prefs = session.prefs.sanitized();
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "viewMode": session.prefs.library_view_mode,
        "sortBy": session.prefs.library_sort_by,
        "sortAscending": session.prefs.library_sort_ascending,
    }))
}

fn extract_binary_payload(
    id: &str,
    path: Option<&str>,
    bytes: Option<&[u8]>,
    base64_bytes: Option<&str>,
    max_bytes: Option<usize>,
) -> Result<Vec<u8>, EngineError> {
    if let Some(b) = bytes {
        if max_bytes.is_some_and(|limit| b.len() > limit) {
            return Err(invalid(id, "payload exceeds maximum size limit"));
        }
        return Ok(b.to_vec());
    }
    if let Some(b64) = base64_bytes {
        return match max_bytes {
            Some(limit) => base64_decode_bytes_with_limit(b64, limit),
            None => base64_decode_bytes_unbounded(b64),
        }
        .map_err(|reason| invalid(id, reason));
    }
    if let Some(raw_path) = path {
        let clean = sanitize_io_path(id, raw_path)?;
        if let Some(limit) = max_bytes
            && let Ok(meta) = std::fs::metadata(&clean)
            && meta.len() > limit as u64
        {
            return Err(invalid(id, "file exceeds maximum size limit"));
        }
        let raw = std::fs::read(&clean)
            .map_err(|err| invalid(id, format!("failed to read file: {err}")))?;
        if max_bytes.is_some_and(|limit| raw.len() > limit) {
            return Err(invalid(id, "file exceeds maximum size limit"));
        }
        return Ok(raw);
    }
    Err(invalid(id, "provide `path`, `bytes`, or `base64_bytes`"))
}

fn shrink_png_to_limit(id: &str, png: Vec<u8>, max_bytes: usize) -> Result<Vec<u8>, EngineError> {
    if png.len() <= max_bytes {
        return Ok(png);
    }
    let decoded = image::load_from_memory(&png)
        .map_err(|e| invalid(id, format!("failed re-reading encoded template PNG: {e}")))?;
    let mut rgba = decoded.to_rgba8();
    for _ in 0..6 {
        let next_w = ((rgba.width() * 3) / 4).max(256).min(rgba.width());
        let next_h = ((rgba.height() * 3) / 4).max(256).min(rgba.height());
        if next_w == rgba.width() && next_h == rgba.height() {
            break;
        }
        rgba =
            image::imageops::resize(&rgba, next_w, next_h, image::imageops::FilterType::Triangle);
        let encoded = papercraft_raster::png_encode(rgba.width(), rgba.height(), rgba.as_raw())
            .map_err(|e| invalid(id, format!("failed encoding PNG template: {e}")))?;
        if encoded.len() <= max_bytes {
            return Ok(encoded);
        }
    }
    Err(invalid(
        id,
        "template image exceeds maximum 3 MiB PNG limit even after scaling",
    ))
}

fn template_page_size_for_pixels(w: u32, h: u32) -> (u32, u32) {
    let wf = f64::from(w.max(1));
    let hf = f64::from(h.max(1));
    let scale = 1600.0 / wf.max(hf);
    let pw = (wf * scale).round().clamp(400.0, 2400.0) as u32;
    let ph = (hf * scale).round().clamp(400.0, 2400.0) as u32;
    (pw, ph)
}

fn next_custom_template_id(existing: &[CustomPaperTemplate]) -> String {
    let mut seq = 1usize;
    loop {
        let candidate = format!("tpl_{seq}");
        if !existing.iter().any(|t| t.id == candidate) {
            return candidate;
        }
        seq = seq.saturating_add(1);
    }
}

fn cmd_template_save_from_image(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SaveImageTemplateParams = parse_params(id, params)?;
    if session.prefs.custom_templates.len() >= MAX_CUSTOM_TEMPLATES {
        return Err(invalid(
            id,
            format!("reached the {MAX_CUSTOM_TEMPLATES} custom paper templates limit"),
        ));
    }
    let raw = extract_binary_payload(
        id,
        p.path.as_deref(),
        p.bytes.as_deref(),
        p.base64_bytes.as_deref(),
        Some(MAX_RAW_IMAGE_BYTES),
    )?;
    let (px_w, px_h, png) = decode_and_normalize_image(id, &raw)?;
    let png = shrink_png_to_limit(id, png, MAX_CUSTOM_TEMPLATE_IMAGE_BYTES)?;
    let (pw, ph) = template_page_size_for_pixels(px_w, px_h);
    let tpl_id = next_custom_template_id(&session.prefs.custom_templates);
    let tpl = CustomPaperTemplate {
        id: tpl_id,
        name: p.name,
        kind: CustomTemplateKind::Image,
        width: pw,
        height: ph,
        pdf_page_index: 0,
        bytes: Arc::new(png),
    };
    let clean_tpl = tpl
        .sanitized()
        .ok_or_else(|| invalid(id, "custom image template failed validation"))?;
    let mut next_prefs = session.prefs.clone();
    next_prefs.custom_templates.push(clean_tpl.clone());
    session.prefs = next_prefs.sanitized();
    if !session
        .prefs
        .custom_templates
        .iter()
        .any(|t| t.id == clean_tpl.id)
    {
        return Err(invalid(
            id,
            "custom templates storage budget exceeded; remove older custom templates first",
        ));
    }
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "id": clean_tpl.id,
        "name": clean_tpl.name,
        "kind": clean_tpl.kind,
        "width": clean_tpl.width,
        "height": clean_tpl.height,
        "count": session.prefs.custom_templates.len(),
    }))
}

fn cmd_template_save_from_pdf(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SavePdfTemplateParams = parse_params(id, params)?;
    if session.prefs.custom_templates.len() >= MAX_CUSTOM_TEMPLATES {
        return Err(invalid(
            id,
            format!("reached the {MAX_CUSTOM_TEMPLATES} custom paper templates limit"),
        ));
    }
    let raw = extract_binary_payload(
        id,
        p.path.as_deref(),
        p.bytes.as_deref(),
        p.base64_bytes.as_deref(),
        None,
    )?;
    let arc_pdf = Arc::new(raw);
    let summary = inspect_pdf(Arc::clone(&arc_pdf), usize::MAX)
        .map_err(|err| invalid(id, err.to_string()))?;
    let page_index = p.page_index.unwrap_or(0);
    let metrics = summary
        .pages
        .get(page_index)
        .copied()
        .ok_or_else(|| invalid(id, "PDF template page index out of bounds"))?;
    let (pw, ph) = (metrics.page_width, metrics.page_height);
    let tpl_id = next_custom_template_id(&session.prefs.custom_templates);

    let tpl = if arc_pdf.len() <= MAX_CUSTOM_TEMPLATE_PDF_BYTES {
        CustomPaperTemplate {
            id: tpl_id,
            name: p.name,
            kind: CustomTemplateKind::Pdf,
            width: pw,
            height: ph,
            pdf_page_index: page_index,
            bytes: arc_pdf,
        }
    } else {
        // Oversized multi-page PDF: rasterize the selected page crisply to keep template storage bounded.
        let rendered = papercraft_compose::pdf::render_pdf_page_exact_rgba(
            arc_pdf,
            page_index,
            pw.min(1600),
            ph.min(1600),
        )
        .map_err(|err| invalid(id, format!("failed rasterizing PDF template page: {err}")))?;
        let png = papercraft_raster::png_encode(rendered.width, rendered.height, &rendered.rgba)
            .map_err(|e| invalid(id, format!("failed encoding PDF template PNG: {e}")))?;
        let png = shrink_png_to_limit(id, png, MAX_CUSTOM_TEMPLATE_IMAGE_BYTES)?;
        CustomPaperTemplate {
            id: tpl_id,
            name: p.name,
            kind: CustomTemplateKind::Image,
            width: pw,
            height: ph,
            pdf_page_index: 0,
            bytes: Arc::new(png),
        }
    };

    let clean_tpl = tpl
        .sanitized()
        .ok_or_else(|| invalid(id, "custom PDF template failed validation"))?;
    let mut next_prefs = session.prefs.clone();
    next_prefs.custom_templates.push(clean_tpl.clone());
    session.prefs = next_prefs.sanitized();
    if !session
        .prefs
        .custom_templates
        .iter()
        .any(|t| t.id == clean_tpl.id)
    {
        return Err(invalid(
            id,
            "custom templates storage budget exceeded; remove older custom templates first",
        ));
    }
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "id": clean_tpl.id,
        "name": clean_tpl.name,
        "kind": clean_tpl.kind,
        "width": clean_tpl.width,
        "height": clean_tpl.height,
        "count": session.prefs.custom_templates.len(),
    }))
}

fn cmd_template_delete(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: DeleteCustomTemplateParams = parse_params(id, params)?;
    let clean_id = sanitize_template_id(&p.id);
    let Some(pos) = session
        .prefs
        .custom_templates
        .iter()
        .position(|t| t.id == clean_id)
    else {
        return Err(invalid(id, format!("unknown custom template `{clean_id}`")));
    };
    session.prefs.custom_templates.remove(pos);
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "deleted": clean_id,
        "count": session.prefs.custom_templates.len(),
    }))
}

fn cmd_notebook_select(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SelectIndexParams = parse_params(id, params)?;
    if !session.switch_notebook(p.index) {
        return Err(invalid(id, "notebook index out of bounds"));
    }
    Ok(json!({
        "notebookIndex": session.active_notebook,
        "title": session.doc.title
    }))
}

fn cmd_notebook_rename(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: RenameNotebookParams = parse_params(id, params)?;
    let cover_override = resolve_cover_override(id, p.cover, p.cover_hex.as_deref())?;
    if p.title.is_none() && cover_override.is_none() {
        return Err(invalid(id, "provide `title`, `cover`, and/or `cover_hex`"));
    }
    session.sync_active_notebook_slot();
    let idx = p.index.unwrap_or(session.active_notebook);
    let Some(existing_arc) = session.notebooks.get(idx).cloned() else {
        return Err(invalid(id, "notebook index out of bounds"));
    };
    if session.is_notebook_read_only(idx) {
        return Err(invalid(id, "notebook is in read-only mode"));
    }
    let mut next = (*existing_arc).clone();
    if let Some(ref raw) = p.title {
        next.title = sanitize_notebook_title(raw);
    }
    if let Some(cover) = cover_override {
        next.cover = cover;
    }
    if next != *existing_arc {
        let now = papercraft_sync_protocol::now_unix_ms();
        next.meta_updated_at_ms = now.max(next.meta_updated_at_ms);
        next.updated_at_ms = now.max(next.updated_at_ms);
        let updated = Arc::new(next);
        session.notebooks[idx] = Arc::clone(&updated);
        if idx == session.active_notebook {
            session.history.record("Notebook Metadata", existing_arc);
            session.doc = Arc::clone(&updated);
            session.mark_active_dirty();
        } else {
            let count = session.notebooks.len();
            session.library.mark_dirty(idx, count);
            session.sync_mark_slot_dirty(idx);
        }
        session.bump_revision();
        session.persist_library_best_effort();
    }
    let (title, cover) = session.notebooks.get(idx).map_or_else(
        || (session.doc.title.clone(), session.doc.cover),
        |nb| (nb.title.clone(), nb.cover),
    );
    Ok(json!({ "title": title, "cover": cover }))
}

fn cmd_notebook_delete(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: OptionalIndexParams = parse_optional_params(id, params)?;
    session.sync_active_notebook_slot();
    let idx = p.index.unwrap_or(session.active_notebook);
    if idx >= session.notebooks.len() {
        return Err(invalid(id, "notebook index out of bounds"));
    }
    session.cancel_live_stroke();
    session.cancel_live_eraser();
    session
        .move_notebook_to_trash(idx)
        .map_err(|reason| invalid(id, reason))?;
    session.sync_before_remove_slot(idx);
    session.notebooks.remove(idx);
    session.library.remove_slot(idx);
    if session.notebooks.is_empty() {
        session.active_notebook = 0;
        let mut blank = papercraft_doc::Document::default();
        blank.sync_active_to_pages();
        session.doc = Arc::new(blank);
    } else {
        if idx < session.active_notebook {
            session.active_notebook = session.active_notebook.saturating_sub(1);
        } else if session.active_notebook >= session.notebooks.len() {
            session.active_notebook = session.notebooks.len().saturating_sub(1);
        }
        session.doc = Arc::clone(&session.notebooks[session.active_notebook]);
    }
    session.history.clear();
    session.bump_revision();
    Ok(json!({
        "notebookIndex": session.active_notebook,
        "notebookCount": session.notebooks.len(),
        "trashCount": session.trashed_notebooks.len()
    }))
}

fn cmd_notebook_restore(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SelectIndexParams = parse_params(id, params)?;
    session
        .restore_trashed_notebook(p.index)
        .map_err(|reason| invalid(id, reason))?;
    Ok(json!({
        "notebookIndex": session.active_notebook,
        "notebookCount": session.notebooks.len(),
        "trashCount": session.trashed_notebooks.len(),
        "title": session.doc.title
    }))
}

fn cmd_notebook_trash_cleanup(session: &mut Session) -> Result<Value, EngineError> {
    let before = session.trashed_notebooks.len();
    session.cleanup_expired_trash();
    Ok(json!({
        "removed": before.saturating_sub(session.trashed_notebooks.len()),
        "trashCount": session.trashed_notebooks.len()
    }))
}

fn cmd_notebook_save(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SaveOrExportParams = parse_optional_params(id, params)?;
    let snapshot = build_notebook_subset_snapshot(&session.doc, id, p.page, p.pages.as_deref())?;
    if p.in_memory == Some(true) {
        let json_text =
            save_document(&snapshot).map_err(|err| invalid(id, format!("save failed: {err}")))?;
        session.last_export_status = Some(format!(
            "Saved notebook ({} pages, {} bytes in memory).",
            snapshot.page_count(),
            json_text.len()
        ));
        return Ok(json!({ "bytes": json_text.len(), "json": json_text }));
    }
    let bytes =
        save_document_bytes(&snapshot).map_err(|err| invalid(id, format!("save failed: {err}")))?;
    let written = write_export_bytes(id, p.path.as_deref(), &bytes)?;
    session.last_export_status = Some(format!("Saved notebook to `{written}`."));
    Ok(json!({ "path": written, "bytes": bytes.len() }))
}

fn cmd_notebook_load(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: LoadNotebookParams = parse_params(id, params)?;
    let replace = p.replace_active == Some(true);
    let source = p.source_name.as_deref();
    match (p.json, p.bytes, p.path) {
        (Some(text), _, _) => {
            let doc = load_document(&text)
                .map_err(|err| invalid(id, format!("invalid .pcraft notebook: {err}")))?;
            insert_loaded_document(id, session, doc, source, replace, true)
        }
        (None, Some(raw), _) => session.load_notebook_bytes(&raw, source, replace),
        (None, None, Some(path_str)) => {
            let clean = sanitize_io_path(id, &path_str)?;
            let raw = std::fs::read(&clean)
                .map_err(|err| invalid(id, format!("failed to read notebook file: {err}")))?;
            let name = source.or_else(|| clean.file_name()?.to_str());
            session.load_notebook_bytes(&raw, name, replace)
        }
        (None, None, None) => Err(invalid(
            id,
            "provide `path`, `bytes`, or `json` to open a notebook",
        )),
    }
}

fn insert_loaded_document(
    id: &str,
    session: &mut Session,
    mut doc: papercraft_doc::Document,
    source_name: Option<&str>,
    replace_active: bool,
    persist_now: bool,
) -> Result<Value, EngineError> {
    if !replace_active && session.notebooks.len() >= MAX_NOTEBOOKS {
        return Err(invalid(
            id,
            format!(
                "notebook library reached the maximum of {MAX_NOTEBOOKS} notebooks; delete a notebook or replace the active one"
            ),
        ));
    }
    let clean_existing_id = papercraft_doc::sanitize_notebook_id(&doc.id);
    if clean_existing_id.is_empty()
        || (!replace_active
            && session
                .notebooks
                .iter()
                .any(|existing| existing.id == clean_existing_id))
    {
        doc.id = uuid::Uuid::new_v4().to_string();
    } else {
        doc.id = clean_existing_id;
    }
    doc.title = sanitize_notebook_title(&doc.title);
    let now = papercraft_sync_protocol::now_unix_ms();
    if doc.created_at_ms == 0 {
        doc.created_at_ms = now;
    }
    if doc.updated_at_ms == 0 {
        doc.updated_at_ms = doc.created_at_ms.max(now);
    }
    if doc.meta_updated_at_ms == 0 {
        doc.meta_updated_at_ms = doc.updated_at_ms;
    }
    doc.sync_active_to_pages();
    doc.load_active_from_pages();

    session.sync_active_notebook_slot();
    session.cancel_live_stroke();
    session.cancel_live_eraser();
    let title = doc.title.clone();
    let page_count = doc.page_count();
    let arc_doc = Arc::new(doc);

    if replace_active && !session.notebooks.is_empty() {
        session.notebooks[session.active_notebook] = Arc::clone(&arc_doc);
        session
            .library
            .mark_dirty(session.active_notebook, session.notebooks.len());
        session.sync_mark_slot_dirty(session.active_notebook);
    } else {
        session.notebooks.push(Arc::clone(&arc_doc));
        let new_idx = session.notebooks.len().saturating_sub(1);
        session
            .library
            .push_slot(None, true, session.notebooks.len());
        session.active_notebook = new_idx;
        session.sync_mark_slot_dirty(new_idx);
    }
    session.doc = arc_doc;
    session.history.clear();
    session.sync_active_notebook_id();
    session.bump_revision();
    session.touch_cloud_dirty_clock_if_needed();
    if persist_now {
        session.persist_library_best_effort();
    }
    let clean_source = source_name.map(str::trim).filter(|s| !s.is_empty());
    session.last_export_status = Some(match clean_source {
        Some(name) => format!("Opened \"{title}\" from `{name}` ({page_count} pages)."),
        None => format!("Opened \"{title}\" ({page_count} pages)."),
    });
    Ok(json!({
        "notebookIndex": session.active_notebook,
        "title": title,
        "pageCount": page_count
    }))
}

/// Lower-cased folder path and each of its parents (`a`, `a/b`, `a/b/c`).
fn folder_prefixes(path: &str) -> Vec<String> {
    let clean = sanitize_folder_path(path).to_lowercase();
    let mut out = Vec::new();
    let mut prefix = String::new();
    for part in clean.split('/').filter(|p| !p.is_empty()) {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(part);
        out.push(prefix.clone());
    }
    out
}

/// Returns `title`, or `title (2)`, `title (3)`, ... when the folder already holds it.
fn unique_notebook_title(session: &Session, folder: &str, title: &str) -> String {
    let base = sanitize_notebook_title(title);
    let taken: HashSet<String> = session
        .notebooks
        .iter()
        .filter(|nb| nb.folder_path.to_lowercase() == folder.to_lowercase())
        .map(|nb| nb.title.to_lowercase())
        .collect();
    if !taken.contains(&base.to_lowercase()) {
        return base;
    }
    (2..10_000)
        .map(|n| sanitize_notebook_title(&format!("{base} ({n})")))
        .find(|candidate| !taken.contains(&candidate.to_lowercase()))
        .unwrap_or(base)
}

/// JSON result of an archive import for `notebook.load`.
fn archive_report_json(report: &crate::ArchiveImportReport) -> Value {
    let pairs = |items: &[(String, String)]| {
        items
            .iter()
            .map(|(notebook, note)| json!({ "notebook": notebook, "message": note }))
            .collect::<Vec<_>>()
    };
    let mut value = json!({
        "notebookIndex": report.first_notebook,
        "title": report.notebook_titles.first(),
        "pageCount": report.pages_imported,
        "folderExport": report.folder_export,
        "foldersCreated": report.folders_created,
        "notebooksImported": report.notebooks_imported,
        "notebooks": report.notebook_titles,
        "unsupported": pairs(&report.unsupported),
        "failed": pairs(&report.failed),
        "ignoredFiles": report.ignored_files,
        "summary": report.status_line(),
    });
    if let Some((_, warning)) = report.unsupported.first() {
        value["warning"] = json!(format!("{warning} Keep the original file."));
    }
    value
}

/// Validated and parsed PDF import payload ready to commit into a [`Session`] without further I/O.
pub struct PreparedPdfImport {
    pub bytes: Arc<Vec<u8>>,
    pub summary: PdfDocumentSummary,
    pub title: Option<String>,
    pub source_name: Option<String>,
    pub mode: PdfImportMode,
    pub after_page: Option<usize>,
}

/// Reads and inspects a PDF from disk off the UI thread so importing large PDFs does not block frames.
pub fn prepare_pdf_import_from_path(
    path: &Path,
    source_name: Option<String>,
    mode: PdfImportMode,
) -> Result<PreparedPdfImport, EngineError> {
    let raw = std::fs::read(path)
        .map_err(|err| invalid("pdf.import", format!("failed to read PDF file: {err}")))?;
    let resolved_name = source_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            path.file_name()
                .and_then(|n| n.to_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        });
    prepare_pdf_import_from_bytes(raw, resolved_name, mode)
}

/// Validates and inspects raw PDF bytes off the UI thread so multi-page imports stay responsive.
pub fn prepare_pdf_import_from_bytes(
    bytes: Vec<u8>,
    source_name: Option<String>,
    mode: PdfImportMode,
) -> Result<PreparedPdfImport, EngineError> {
    let arc_bytes = Arc::new(bytes);
    let summary = inspect_pdf(Arc::clone(&arc_bytes), usize::MAX)
        .map_err(|err| invalid("pdf.import", err.to_string()))?;
    if summary.pages.is_empty() {
        return Err(invalid(
            "pdf.import",
            "PDF file does not contain any pages.",
        ));
    }
    Ok(PreparedPdfImport {
        bytes: arc_bytes,
        summary,
        title: None,
        source_name: source_name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        mode,
        after_page: None,
    })
}

fn prepare_pdf_import_from_params(
    id: &str,
    p: PdfImportParams,
) -> Result<(PreparedPdfImport, bool), EngineError> {
    let mode = p.mode.unwrap_or_default();
    let replace_active = p.replace_active.unwrap_or(false);
    let mut source_name = p
        .source_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let bytes = if let Some(raw) = p.bytes {
        Arc::new(raw)
    } else if let Some(b64) = p.base64_bytes {
        let raw = base64_decode_bytes_unbounded(&b64).map_err(|why| invalid(id, why))?;
        Arc::new(raw)
    } else if let Some(path_str) = p.path {
        let clean = sanitize_io_path(id, &path_str)?;
        let raw = std::fs::read(&clean)
            .map_err(|err| invalid(id, format!("failed to read PDF file: {err}")))?;
        if source_name.is_none() {
            source_name = clean
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
        }
        Arc::new(raw)
    } else {
        return Err(invalid(
            id,
            "provide `path`, `bytes`, or `base64_bytes` to import a PDF",
        ));
    };

    let summary =
        inspect_pdf(Arc::clone(&bytes), usize::MAX).map_err(|err| invalid(id, err.to_string()))?;
    if summary.pages.is_empty() {
        return Err(invalid(id, "PDF file does not contain any pages."));
    }
    Ok((
        PreparedPdfImport {
            bytes,
            summary,
            title: p.title,
            source_name,
            mode,
            after_page: p.after_page,
        },
        replace_active,
    ))
}

fn resolve_imported_pdf_title(
    explicit: Option<&str>,
    metadata_title: Option<&str>,
    source_name: Option<&str>,
) -> String {
    if let Some(t) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        return sanitize_notebook_title(t);
    }
    if let Some(t) = metadata_title.map(str::trim).filter(|s| !s.is_empty()) {
        return sanitize_notebook_title(t);
    }
    if let Some(src) = source_name
        .map(papercraft_doc::strip_pdf_extension)
        .filter(|s| !s.is_empty())
    {
        return sanitize_notebook_title(src);
    }
    "Imported PDF".to_string()
}

fn build_pdf_backdrop_pages(pdf_index: usize, summary: &PdfDocumentSummary) -> Vec<NotebookPage> {
    summary
        .pages
        .iter()
        .enumerate()
        .map(|(page_index, metrics)| {
            let mut page = NotebookPage::new(
                metrics.page_width,
                metrics.page_height,
                PaperTemplate::Blank,
                PaperColor::PureWhite,
            );
            page.pdf_backdrop = Some(PdfPageBackdrop {
                pdf_index,
                page_index,
            });
            page
        })
        .collect()
}

fn commit_pdf_as_notebook(
    session: &mut Session,
    id: &str,
    req: PreparedPdfImport,
    replace_active: bool,
    persist_now: bool,
) -> Result<Value, EngineError> {
    let first = req
        .summary
        .pages
        .first()
        .copied()
        .ok_or_else(|| invalid(id, "PDF file does not contain any pages."))?;
    let source_ref = req.source_name.as_deref();
    let pdf_name = sanitize_pdf_name(source_ref.unwrap_or("Imported.pdf"));
    let title = resolve_imported_pdf_title(
        req.title.as_deref(),
        req.summary.title.as_deref(),
        source_ref,
    );

    let mut doc = Document::new(first.page_width, first.page_height);
    doc.title = title;
    doc.cover = NotebookCover::SlateGraphite;
    doc.paper_template = PaperTemplate::Blank;
    doc.paper_color = PaperColor::PureWhite;
    doc.pdf_documents = vec![EmbeddedPdf {
        name: pdf_name.clone(),
        bytes: req.bytes,
    }];
    doc.pages = build_pdf_backdrop_pages(0, &req.summary);
    doc.current_page = 0;
    doc.load_active_from_pages();

    let mut out =
        insert_loaded_document(id, session, doc, source_ref, replace_active, persist_now)?;
    let page_count = session.doc.page_count();
    session.last_export_status = Some(format!(
        "Imported PDF \"{}\" ({page_count} {}).",
        session.doc.title,
        if page_count == 1 { "page" } else { "pages" }
    ));
    if let Some(obj) = out.as_object_mut() {
        obj.insert("mode".to_string(), json!("new_notebook"));
        obj.insert("pdfName".to_string(), json!(pdf_name));
        obj.insert("insertedPages".to_string(), json!(page_count));
    }
    Ok(out)
}

fn find_existing_embedded_pdf(doc: &Document, new_bytes: &[u8]) -> Option<usize> {
    doc.pdf_documents
        .iter()
        .position(|pdf| pdf.bytes.as_slice() == new_bytes)
}

fn commit_pdf_into_active(
    session: &mut Session,
    req: PreparedPdfImport,
    persist_now: bool,
) -> Result<Value, EngineError> {
    let existing_pdf_idx = find_existing_embedded_pdf(&session.doc, &req.bytes);
    let pdf_name = sanitize_pdf_name(req.source_name.as_deref().unwrap_or("Imported.pdf"));
    session.cancel_live_stroke();
    session.cancel_live_eraser();
    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    next.sync_active_to_pages();

    let pdf_index = match existing_pdf_idx {
        Some(idx) => idx,
        None => {
            let idx = next.pdf_documents.len();
            next.pdf_documents.push(EmbeddedPdf {
                name: pdf_name.clone(),
                bytes: req.bytes,
            });
            idx
        }
    };
    let insert_at = req
        .after_page
        .map_or_else(
            || next.current_page.saturating_add(1),
            |idx| idx.saturating_add(1),
        )
        .min(next.pages.len());
    let new_pages = build_pdf_backdrop_pages(pdf_index, &req.summary);
    let inserted_pages = new_pages.len();
    next.pages.splice(insert_at..insert_at, new_pages);
    next.current_page = insert_at;
    next.load_active_from_pages();

    let now = papercraft_sync_protocol::now_unix_ms();
    if next.created_at_ms == 0 {
        next.created_at_ms = now;
    }
    next.updated_at_ms = now.max(next.updated_at_ms);
    if next.meta_updated_at_ms == 0 {
        next.meta_updated_at_ms = next.updated_at_ms;
    }

    session.history.record("Import PDF Pages", before);
    session.doc = Arc::new(next);
    session.sync_active_notebook_slot();
    session.mark_active_dirty();
    session.bump_revision();
    session.touch_cloud_dirty_clock_if_needed();
    if persist_now {
        session.persist_library_best_effort();
    }
    session.last_export_status = Some(format!(
        "Inserted {inserted_pages} PDF {} from `{pdf_name}`.",
        if inserted_pages == 1 { "page" } else { "pages" }
    ));

    Ok(json!({
        "mode": "insert_pages",
        "notebookIndex": session.active_notebook,
        "title": session.doc.title,
        "pdfName": pdf_name,
        "pdfIndex": pdf_index,
        "startPageIndex": insert_at,
        "insertedPages": inserted_pages,
        "pageCount": session.doc.page_count()
    }))
}

fn cmd_pdf_import(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: PdfImportParams = parse_params(id, params)?;
    let (prepared, replace_active) = prepare_pdf_import_from_params(id, p)?;
    session.apply_prepared_pdf_import(prepared, replace_active, true)
}

impl Session {
    /// Commits a pre-parsed [`PreparedPdfImport`] into the session.
    pub fn apply_prepared_pdf_import(
        &mut self,
        prepared: PreparedPdfImport,
        replace_active: bool,
        persist_now: bool,
    ) -> Result<Value, EngineError> {
        if (prepared.mode == PdfImportMode::InsertPages || replace_active) && self.is_read_only() {
            return Err(invalid("pdf.import", "notebook is in read-only mode"));
        }
        match prepared.mode {
            PdfImportMode::NewNotebook => {
                commit_pdf_as_notebook(self, "pdf.import", prepared, replace_active, persist_now)
            }
            PdfImportMode::InsertPages => commit_pdf_into_active(self, prepared, persist_now),
        }
    }

    /// Imports a PDF payload directly from raw bytes into a new notebook or the active notebook.
    pub fn import_pdf_bytes(
        &mut self,
        bytes: &[u8],
        source_name: Option<&str>,
        mode: PdfImportMode,
        replace_active: bool,
    ) -> Result<Value, EngineError> {
        let prepared =
            prepare_pdf_import_from_bytes(bytes.to_vec(), source_name.map(str::to_string), mode)?;
        self.apply_prepared_pdf_import(prepared, replace_active, true)
    }

    /// Inspects metadata and page dimensions of an in-memory PDF payload.
    pub fn inspect_pdf_bytes(bytes: Arc<Vec<u8>>) -> Result<PdfDocumentSummary, PdfError> {
        inspect_pdf(bytes, usize::MAX)
    }

    /// Opens a PDF once and passes a reusable [`PdfPageRenderer`] to `f`.
    pub fn with_pdf_renderer<R, F>(bytes: Arc<Vec<u8>>, f: F) -> Result<R, PdfError>
    where
        F: FnOnce(&mut PdfPageRenderer<'_>) -> R,
    {
        with_pdf_renderer(bytes, f)
    }

    /// Rasterizes one page of an in-memory PDF into opaque RGBA8 pixels within `max_w x max_h`.
    pub fn render_pdf_page_rgba(
        bytes: Arc<Vec<u8>>,
        page_index: usize,
        max_w: u32,
        max_h: u32,
    ) -> Result<RenderedPdfPage, PdfError> {
        render_pdf_page_rgba(bytes, page_index, max_w, max_h)
    }
    /// Returns the 0-based page indices containing at least one annotation (strokes, text, shapes, or images).
    #[must_use]
    pub fn annotated_page_indices(&self) -> Vec<usize> {
        self.doc.annotated_page_indices()
    }

    /// Snapshots the active notebook (with live page edits synced) for non-blocking background PDF export.
    #[must_use]
    pub fn snapshot_for_pdf_export(&self) -> Arc<Document> {
        let mut snap = Arc::clone(&self.doc);
        Arc::make_mut(&mut snap).sync_active_to_pages();
        snap
    }

    /// Validates `pages` selection (or selects all pages when `None`) and starts an incremental [`PdfExportJob`].
    pub fn start_pdf_export_job(
        &self,
        pages: Option<&[usize]>,
    ) -> Result<PdfExportJob, EngineError> {
        let ordered = if let Some(indices) = pages {
            Some(validate_page_selection_ordered(
                "export.pdf",
                indices,
                self.doc.page_count(),
            )?)
        } else {
            None
        };
        Ok(PdfExportJob::new(self.snapshot_for_pdf_export(), ordered))
    }

    /// Exports all pages (or selected 0-based `pages`) of the active notebook as PDF bytes without touching the filesystem.
    pub fn export_pdf_bytes(&mut self) -> Result<Vec<u8>, EngineError> {
        self.export_pdf_bytes_for_pages(None)
    }

    /// Exports either all pages (`None`) or the selected 0-based `pages` as PDF bytes.
    pub fn export_pdf_bytes_for_pages(
        &mut self,
        pages: Option<&[usize]>,
    ) -> Result<Vec<u8>, EngineError> {
        let (pdf, page_count) = if let Some(indices) = pages {
            let ordered =
                validate_page_selection_ordered("export.pdf", indices, self.doc.page_count())?;
            (
                export_notebook_pdf_pages(&self.doc, &ordered),
                ordered.len(),
            )
        } else {
            (export_notebook_pdf(&self.doc), self.doc.page_count())
        };
        self.last_export_status = Some(format!(
            "Prepared {page_count}-page PDF ({} bytes).",
            pdf.len()
        ));
        Ok(pdf)
    }

    /// Exports `page` (or the active page) as SVG bytes without touching the filesystem.
    pub fn export_svg_bytes(&mut self, page: Option<usize>) -> Result<Vec<u8>, EngineError> {
        let page_doc = resolve_page_snapshot(self, "export.svg", page)?;
        let svg = render_document_svg(&page_doc);
        self.last_export_status = Some(format!("Prepared SVG ({} bytes).", svg.len()));
        Ok(svg.into_bytes())
    }

    /// Exports `page` (or the active page) as PNG bytes without touching the filesystem.
    pub fn export_png_bytes(&mut self, page: Option<usize>) -> Result<Vec<u8>, EngineError> {
        let page_doc = resolve_page_snapshot(self, "export.png", page)?;
        let surface = render_document(&page_doc, None);
        let png = surface
            .encode_png()
            .map_err(|err| invalid("export.png", format!("PNG encoding failed: {err}")))?;
        self.last_export_status = Some(format!("Prepared PNG ({} bytes).", png.len()));
        Ok(png)
    }

    /// Serializes the active notebook to binary `.pcraft` bytes without touching the filesystem.
    pub fn save_notebook_bytes(&mut self) -> Result<Vec<u8>, EngineError> {
        self.save_notebook_bytes_for_pages(None)
    }

    /// Serializes either all pages (`None`) or the selected 0-based `pages` (in order) to `.pcraft` bytes.
    pub fn save_notebook_bytes_for_pages(
        &mut self,
        pages: Option<&[usize]>,
    ) -> Result<Vec<u8>, EngineError> {
        let snapshot = build_notebook_subset_snapshot(&self.doc, "notebook.save", None, pages)?;
        let bytes = save_document_bytes(&snapshot)
            .map_err(|err| invalid("notebook.save", format!("save failed: {err}")))?;
        self.last_export_status = Some(format!(
            "Prepared \"{}\" ({} pages, {} bytes).",
            snapshot.title,
            snapshot.page_count(),
            bytes.len()
        ));
        Ok(bytes)
    }

    /// Loads a native notebook or imports a zipped ink notebook or exported notebook folder
    /// directly from raw bytes (used by file pickers, drag-and-drop and the CLI).
    pub fn load_notebook_bytes(
        &mut self,
        bytes: &[u8],
        source_name: Option<&str>,
        replace_active: bool,
    ) -> Result<Value, EngineError> {
        let id = "notebook.load";
        if bytes.starts_with(b"PK\x03\x04") {
            let mut job = crate::ArchiveImport::open(bytes.to_vec(), source_name)
                .map_err(|message| invalid(id, message))?;
            while !job.step() {}
            let report = self.apply_archive_import(job.finish(), true)?;
            return Ok(archive_report_json(&report));
        }
        let doc = load_document_bytes(bytes)
            .map_err(|err| invalid(id, format!("invalid .pcraft notebook: {err}")))?;
        insert_loaded_document(id, self, doc, source_name, replace_active, true)
    }

    /// Adds the notebooks and folders of a finished archive import to the library.
    ///
    /// Existing notebooks are never replaced: imported notebooks get fresh identifiers,
    /// titles that already exist in the same folder get a numbered suffix, folders with
    /// the same name are merged and keep any color the user already chose.
    ///
    /// With `persist_now == false` the new notebooks stay dirty for the next (background)
    /// autosave instead of being written synchronously.
    ///
    /// # Errors
    /// Fails without changing the library when nothing could be imported.
    pub fn apply_archive_import(
        &mut self,
        prepared: crate::PreparedArchiveImport,
        persist_now: bool,
    ) -> Result<crate::ArchiveImportReport, EngineError> {
        let id = "notebook.load";
        let crate::PreparedArchiveImport {
            notebooks,
            folders,
            mut report,
        } = prepared;
        // Folders implied only by notebooks that failed to convert are not created.
        let folders: Vec<(String, Option<Color>)> = folders
            .into_iter()
            .filter(|f| {
                f.explicit
                    || notebooks
                        .iter()
                        .any(|nb| folder_path_suffix(&nb.doc.folder_path, &f.path).is_some())
            })
            .map(|f| (f.path, f.color))
            .collect();
        if notebooks.is_empty() && (folders.is_empty() || !report.folder_export) {
            let reason = match report.failed.as_slice() {
                [(_, reason)] if !report.folder_export => reason.clone(),
                [] => "No notebooks were found in the file.".to_owned(),
                [(_, reason)] => format!("The notebook could not be imported: {reason}"),
                failed => format!(
                    "None of the {} notebooks could be imported: {}",
                    failed.len(),
                    failed[0].1
                ),
            };
            return Err(invalid(id, reason));
        }
        self.sync_active_notebook_slot();
        let mut known: HashSet<String> = HashSet::new();
        for path in self
            .prefs
            .library_folders
            .iter()
            .chain(self.notebooks.iter().map(|nb| &nb.folder_path))
        {
            known.extend(folder_prefixes(path));
        }
        let mut created = 0;
        let mut tracked = self.prefs.library_folders.clone();
        for (path, _) in &folders {
            for prefix in folder_prefixes(path) {
                if known.insert(prefix) {
                    created += 1;
                }
            }
            tracked.push(path.clone());
        }
        report.folders_created = created;
        if !folders.is_empty() {
            self.prefs.library_folders = sanitize_library_folders(&tracked);
            for (path, color) in &folders {
                if let Some(color) = color
                    && self.prefs.folder_color(path).is_none()
                {
                    self.prefs.set_folder_color(path, Some(*color));
                }
            }
            self.prefs = self.prefs.sanitized();
            self.persist_prefs_best_effort();
            self.sync_mark_prefs_dirty();
        }
        let source = report.source_name.clone();
        for notebook in notebooks {
            let mut doc = notebook.doc;
            doc.title = unique_notebook_title(self, &doc.folder_path, &doc.title);
            let title = doc.title.clone();
            let pages = doc.page_count();
            match insert_loaded_document(id, self, doc, Some(&source), false, false) {
                Ok(_) => {
                    report.notebooks_imported += 1;
                    report.pages_imported += pages;
                    report.notebook_titles.push(title);
                    report.first_notebook.get_or_insert(self.active_notebook);
                }
                Err(err) => report.failed.push((title, err.to_string())),
            }
        }
        if report.flattened > 0 {
            report.unsupported.push((
                report.source_name.clone(),
                format!(
                    "{} nested deeper than {} levels {} placed in the deepest supported folder.",
                    if report.flattened == 1 {
                        "1 item".to_owned()
                    } else {
                        format!("{} items", report.flattened)
                    },
                    papercraft_doc::MAX_FOLDER_DEPTH,
                    if report.flattened == 1 { "was" } else { "were" },
                ),
            ));
        }
        let missing = folders
            .iter()
            .filter(|(path, _)| {
                !self
                    .prefs
                    .library_folders
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case(path))
                    && !self
                        .notebooks
                        .iter()
                        .any(|nb| folder_path_suffix(&nb.folder_path, path).is_some())
            })
            .count();
        if missing > 0 {
            report.unsupported.push((
                report.source_name.clone(),
                format!(
                    "{missing} empty folder{} could not be added because the library folder limit was reached.",
                    if missing == 1 { "" } else { "s" }
                ),
            ));
        }
        if persist_now && report.notebooks_imported > 0 {
            self.persist_library_best_effort();
        }
        self.bump_revision();
        self.last_export_status = Some(report.status_line());
        Ok(report)
    }
    /// Exports custom stickers and their folder metadata without including notebooks or preferences.
    pub fn export_sticker_pack_bytes(&mut self) -> Result<Vec<u8>, EngineError> {
        self.export_sticker_pack_bytes_for_filter(None, false)
    }

    /// Exports custom stickers scoped to a collection (`folder_path`), unfiled stickers
    /// (`unfiled_only`), or the entire custom sticker library (`None`, `false`).
    pub fn export_sticker_pack_bytes_for_filter(
        &mut self,
        folder_path: Option<&str>,
        unfiled_only: bool,
    ) -> Result<Vec<u8>, EngineError> {
        self.export_sticker_pack_with_count(folder_path, unfiled_only)
            .map(|(bytes, _)| bytes)
    }

    fn export_sticker_pack_with_count(
        &mut self,
        folder_path: Option<&str>,
        unfiled_only: bool,
    ) -> Result<(Vec<u8>, usize), EngineError> {
        let clean_folder = sanitize_optional_sticker_folder(folder_path);
        if unfiled_only && clean_folder.is_some() {
            return Err(invalid(
                "element.exportPack",
                "cannot specify both `folder_path` and `unfiled_only`",
            ));
        }
        let (mut elements, raw_folders): (Vec<SavedElement>, Vec<String>) = if unfiled_only {
            let items: Vec<SavedElement> = self
                .prefs
                .saved_elements
                .iter()
                .filter(|el| el.folder_path.is_none())
                .cloned()
                .collect();
            if items.is_empty() {
                return Err(invalid(
                    "element.exportPack",
                    "there are no unfiled stickers to export",
                ));
            }
            (items, Vec::new())
        } else if let Some(target) = clean_folder {
            let items: Vec<SavedElement> = self
                .prefs
                .saved_elements
                .iter()
                .filter(|el| {
                    el.folder_path
                        .as_deref()
                        .is_some_and(|p| folder_path_suffix(p, &target).is_some())
                })
                .cloned()
                .collect();
            if items.is_empty() {
                return Err(invalid(
                    "element.exportPack",
                    format!("collection `{target}` has no stickers to export"),
                ));
            }
            let folders: Vec<String> = self
                .prefs
                .sticker_folders
                .iter()
                .filter(|f| folder_path_suffix(f, &target).is_some())
                .cloned()
                .collect();
            (items, folders)
        } else {
            if self.prefs.saved_elements.is_empty() {
                return Err(invalid(
                    "element.exportPack",
                    "there are no custom stickers to export",
                ));
            }
            (
                self.prefs.saved_elements.clone(),
                self.prefs.sticker_folders.clone(),
            )
        };
        let folders = normalize_sticker_folders_and_elements(&raw_folders, &mut elements);
        let count = elements.len();
        let source_name = self.active_local_profile().map_or_else(
            || "Personal".to_string(),
            |profile| profile.nickname.clone(),
        );
        let pack = StickerPack {
            exported_at_ms: papercraft_sync_protocol::now_unix_ms(),
            source_name,
            elements,
            folders,
        };
        let bytes = save_sticker_pack_bytes(&pack).map_err(|err| {
            invalid(
                "element.exportPack",
                format!("sticker pack export failed: {err}"),
            )
        })?;
        Ok((bytes, count))
    }

    /// Exports all active notebooks, trashed notebooks, folders, templates, and preferences
    /// into a single compressed `.pcraftpkg` package archive.
    pub fn export_package_bytes(&mut self) -> Result<Vec<u8>, EngineError> {
        self.sync_active_notebook_slot();
        let mut notebooks = Vec::new();
        for (idx, doc_arc) in self.notebooks.iter().enumerate() {
            if self
                .sync
                .slot_placeholder_blank
                .get(idx)
                .copied()
                .unwrap_or(false)
            {
                continue;
            }
            let mut d = (**doc_arc).clone();
            d.sync_active_to_pages();
            notebooks.push(d);
        }
        let trashed_notebooks = self
            .trashed_notebooks
            .iter()
            .map(|entry| PackagedTrashEntry {
                deleted_at_ms: entry.deleted_at_ms,
                document: (*entry.doc).clone(),
            })
            .collect();
        let source_name = if let Some(acct) = self
            .active_account_session()
            .filter(|_| self.is_viewing_cloud())
        {
            if acct.user.display_name.trim().is_empty() {
                acct.user.username.clone()
            } else {
                acct.user.display_name.clone()
            }
        } else {
            self.active_local_profile()
                .map_or_else(|| "Personal".to_string(), |p| p.nickname.clone())
        };
        let pkg = WorkspacePackage {
            exported_at_ms: papercraft_sync_protocol::now_unix_ms(),
            source_name,
            prefs: self.prefs.clone(),
            notebooks,
            trashed_notebooks,
        };
        let bytes = save_package_bytes(&pkg)
            .map_err(|err| invalid("package.export", format!("package export failed: {err}")))?;
        self.last_export_status = Some(format!(
            "Exported complete package ({} notebooks, {} trashed, {} bytes).",
            pkg.notebooks.len(),
            pkg.trashed_notebooks.len(),
            bytes.len()
        ));
        Ok(bytes)
    }

    /// Restores notebooks, trashed items, folders, templates, and preferences from a
    /// complete `.pcraftpkg` archive.
    pub fn import_package_bytes(
        &mut self,
        bytes: &[u8],
    ) -> Result<PackageImportSummary, EngineError> {
        let pkg = load_package_bytes(bytes)
            .map_err(|err| invalid("package.import", format!("invalid package archive: {err}")))?;
        self.sync_active_notebook_slot();
        self.cancel_live_stroke();
        self.cancel_live_eraser();

        let mut imported_notebooks = 0usize;
        let mut updated_notebooks = 0usize;
        let mut skipped_notebooks = 0usize;
        let mut imported_trashed = 0usize;

        for mut doc in pkg.notebooks {
            let clean_id = papercraft_doc::sanitize_notebook_id(&doc.id);
            doc.id = if clean_id.is_empty() {
                uuid::Uuid::new_v4().to_string()
            } else {
                clean_id
            };
            doc.title = sanitize_notebook_title(&doc.title);
            doc.sync_active_to_pages();
            doc.load_active_from_pages();
            match insert_or_update_packaged_notebook(self, doc) {
                PackageNotebookOutcome::Updated => {
                    updated_notebooks = updated_notebooks.saturating_add(1);
                }
                PackageNotebookOutcome::Inserted => {
                    imported_notebooks = imported_notebooks.saturating_add(1);
                }
                PackageNotebookOutcome::SkippedCapacity
                | PackageNotebookOutcome::SkippedReadOnly => {
                    skipped_notebooks = skipped_notebooks.saturating_add(1);
                }
            }
        }

        let now = papercraft_sync_protocol::now_unix_ms().max(0);
        for mut entry in pkg.trashed_notebooks {
            let clean_id = papercraft_doc::sanitize_notebook_id(&entry.document.id);
            entry.document.id = if clean_id.is_empty() {
                uuid::Uuid::new_v4().to_string()
            } else {
                clean_id
            };
            entry.document.title = sanitize_notebook_title(&entry.document.title);
            entry.deleted_at_ms = entry.deleted_at_ms.clamp(0, now);
            let already_exists = self.notebooks.iter().any(|d| d.id == entry.document.id)
                || self
                    .trashed_notebooks
                    .iter()
                    .any(|t| t.doc.id == entry.document.id);
            if !already_exists
                && self
                    .add_trash_entry_persisted(entry.document, entry.deleted_at_ms)
                    .is_ok()
            {
                imported_trashed = imported_trashed.saturating_add(1);
            }
        }

        crate::sync_state::merge_studio_prefs(&mut self.prefs, pkg.prefs, true);
        self.apply_pen_size_preferences();
        self.persist_prefs_best_effort();
        if !self.notebooks.is_empty() {
            let idx = self.active_notebook.min(self.notebooks.len() - 1);
            self.active_notebook = idx;
            self.doc = Arc::clone(&self.notebooks[idx]);
        }
        self.history.clear();
        self.sync_reconcile_slots();
        self.sync_mark_prefs_dirty();
        self.persist_library_best_effort();
        self.sync_persist_manifest();
        self.save_current_web_bundle();
        self.bump_revision();

        self.last_export_status = Some(if skipped_notebooks > 0 {
            format!(
                "Imported complete package ({imported_notebooks} new, {updated_notebooks} updated, {imported_trashed} trashed, {skipped_notebooks} skipped).",
            )
        } else {
            format!(
                "Imported complete package ({imported_notebooks} new, {updated_notebooks} updated, {imported_trashed} trashed).",
            )
        });
        Ok(PackageImportSummary {
            imported_notebooks,
            updated_notebooks,
            skipped_notebooks,
            imported_trashed,
            source_name: pkg.source_name,
        })
    }
}

/// Summary returned after importing a `.pcraftpkg` complete package archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageImportSummary {
    pub imported_notebooks: usize,
    pub updated_notebooks: usize,
    pub skipped_notebooks: usize,
    pub imported_trashed: usize,
    pub source_name: String,
}

/// Incremental, non-blocking PDF export handle exposed by `papercraft-engine` for UI/background runners.
pub struct PdfExportJob {
    inner: PdfExportSession,
}

impl PdfExportJob {
    /// Creates an incremental export job for `doc` over all pages (`None`) or unique `page_indices`.
    #[must_use]
    pub fn new(doc: Arc<Document>, page_indices: Option<Vec<usize>>) -> Self {
        Self {
            inner: PdfExportSession::new(doc, page_indices),
        }
    }

    /// Total number of pages scheduled in this export job.
    #[must_use]
    pub fn total_pages(&self) -> usize {
        self.inner.total_pages()
    }

    /// Number of pages completed so far.
    #[must_use]
    pub fn done_pages(&self) -> usize {
        self.inner.done_pages()
    }

    /// True once final bytes have been emitted.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.inner.is_finished()
    }

    /// Advances by 1 page (or emits final PDF bytes once all pages are processed).
    pub fn step_one(&mut self) -> PdfExportStep {
        self.inner.step_one()
    }

    /// Advances up to `max_pages.max(1)` pages and returns progress or final bytes.
    pub fn step_batch(&mut self, max_pages: usize) -> PdfExportStep {
        self.inner.step_batch(max_pages)
    }
}

enum PackageNotebookOutcome {
    Updated,
    Inserted,
    SkippedCapacity,
    SkippedReadOnly,
}

fn insert_or_update_packaged_notebook(
    session: &mut Session,
    doc: papercraft_doc::Document,
) -> PackageNotebookOutcome {
    let id = doc.id.clone();
    if let Some(idx) = session.find_slot_by_id(&id) {
        if session.is_notebook_read_only(idx) {
            return PackageNotebookOutcome::SkippedReadOnly;
        }
        session.notebooks[idx] = Arc::new(doc);
        session.library.mark_dirty(idx, session.notebooks.len());
        session.sync_mark_slot_dirty(idx);
        return PackageNotebookOutcome::Updated;
    }
    if let Some(p_idx) = session.sync.slot_placeholder_blank.iter().position(|&b| b) {
        session.notebooks[p_idx] = Arc::new(doc);
        session.library.mark_dirty(p_idx, session.notebooks.len());
        if p_idx < session.sync.slot_ids.len() {
            session.sync.slot_ids[p_idx] = id;
        }
        if p_idx < session.sync.slot_dirty_hash.len() {
            session.sync.slot_dirty_hash[p_idx] = true;
        }
        session.sync.slot_placeholder_blank[p_idx] = false;
        session.active_notebook = p_idx;
        return PackageNotebookOutcome::Inserted;
    }
    if session.notebooks.len() < MAX_NOTEBOOKS {
        session.notebooks.push(Arc::new(doc));
        let count = session.notebooks.len();
        session.library.push_slot(None, true, count);
        session.sync.slot_ids.push(id);
        session.sync.slot_dirty_hash.push(true);
        session.sync.slot_placeholder_blank.push(false);
        session.active_notebook = count.saturating_sub(1);
        return PackageNotebookOutcome::Inserted;
    }
    PackageNotebookOutcome::SkippedCapacity
}

fn build_notebook_subset_snapshot(
    doc: &Document,
    id: &str,
    page: Option<usize>,
    pages: Option<&[usize]>,
) -> Result<Document, EngineError> {
    if let Some(indices) = pages {
        let resolved_pages = doc.resolved_pages();
        let ordered = validate_page_selection_ordered(id, indices, resolved_pages.len())?;
        let mut snapshot = doc
            .document_for_page(ordered[0])
            .ok_or_else(|| invalid(id, "page index out of bounds"))?;
        for &idx in &ordered[1..] {
            snapshot
                .append_cloned_page(&resolved_pages[idx], doc)
                .map_err(|reason| invalid(id, reason))?;
        }
        snapshot.current_page = 0;
        snapshot.load_active_from_pages();
        return Ok(snapshot);
    }
    if let Some(idx) = page {
        return doc
            .document_for_page(idx)
            .ok_or_else(|| invalid(id, "page index out of bounds"));
    }
    let mut snapshot = doc.clone();
    snapshot.sync_active_to_pages();
    Ok(snapshot)
}

fn resolve_page_snapshot(
    session: &Session,
    id: &str,
    page_opt: Option<usize>,
) -> Result<papercraft_doc::Document, EngineError> {
    let idx = page_opt.unwrap_or_else(|| session.doc.active_page_index());
    session
        .doc
        .document_for_page(idx)
        .ok_or_else(|| invalid(id, "page index out of bounds"))
}

fn cmd_export_png(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: SaveOrExportParams = parse_optional_params(id, params)?;
    let page_doc = resolve_page_snapshot(session, id, p.page)?;
    let surface = render_document(&page_doc, None);
    let png = surface
        .encode_png()
        .map_err(|err| invalid(id, format!("PNG encoding failed: {err}")))?;
    if p.in_memory == Some(true) {
        session.last_export_status = Some(format!("Rendered PNG ({} bytes).", png.len()));
        return Ok(json!({ "bytes": png.len(), "pageCount": 1 }));
    }
    let written = write_export_bytes(id, p.path.as_deref(), &png)?;
    session.last_export_status = Some(format!("Exported PNG to `{written}`."));
    Ok(json!({ "path": written, "bytes": png.len(), "pageCount": 1 }))
}

fn cmd_export_svg(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: SaveOrExportParams = parse_optional_params(id, params)?;
    let page_doc = resolve_page_snapshot(session, id, p.page)?;
    let svg = render_document_svg(&page_doc);
    if p.in_memory == Some(true) {
        session.last_export_status = Some(format!("Rendered SVG ({} bytes).", svg.len()));
        return Ok(json!({ "bytes": svg.len(), "svg": svg }));
    }
    let written = write_export_bytes(id, p.path.as_deref(), svg.as_bytes())?;
    session.last_export_status = Some(format!("Exported SVG to `{written}`."));
    Ok(json!({ "path": written, "bytes": svg.len() }))
}

fn cmd_export_pdf(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: SaveOrExportParams = parse_optional_params(id, params)?;
    let (pdf, page_count) = match p.pages {
        Some(ref raw_pages) => {
            let ordered = validate_page_selection_ordered(id, raw_pages, session.doc.page_count())?;
            (
                export_notebook_pdf_pages(&session.doc, &ordered),
                ordered.len(),
            )
        }
        None => (export_notebook_pdf(&session.doc), session.doc.page_count()),
    };
    if p.in_memory == Some(true) {
        session.last_export_status = Some(format!(
            "Generated {page_count}-page PDF ({} bytes).",
            pdf.len()
        ));
        return Ok(json!({ "bytes": pdf.len(), "pageCount": page_count }));
    }
    let written = write_export_bytes(id, p.path.as_deref(), &pdf)?;
    session.last_export_status = Some(format!("Exported {page_count}-page PDF to `{written}`."));
    Ok(json!({ "path": written, "bytes": pdf.len(), "pageCount": page_count }))
}

#[derive(Deserialize)]
struct SetReadOnlyParams {
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    read_only: Option<bool>,
}

fn cmd_editor_set_read_only(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let target = if params.is_null() {
        !session.is_read_only()
    } else {
        let p: SetReadOnlyParams = parse_params(id, params)?;
        p.enabled
            .or(p.read_only)
            .unwrap_or_else(|| !session.is_read_only())
    };
    let active = session.set_read_only(target);
    Ok(json!({ "read_only": active }))
}

fn cmd_select_tool(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: SelectToolParams = parse_params(id, params)?;
    let tool = match p.tool.as_str() {
        "Select" | "select" => ToolKind::Select,
        "FountainPen" | "fountain_pen" => ToolKind::Pen(PenKind::FountainPen),
        "BallPen" | "ball_pen" => ToolKind::Pen(PenKind::BallPen),
        "BrushPen" | "brush_pen" => ToolKind::Pen(PenKind::BrushPen),
        "Highlighter" | "highlighter" => ToolKind::Pen(PenKind::Highlighter),
        "Pencil" | "pencil" => ToolKind::Pen(PenKind::Pencil),
        "Eraser" | "eraser" => ToolKind::Eraser,
        "LaserPointer" | "laser_pointer" => ToolKind::LaserPointer,
        other => return Err(invalid(id, format!("unknown tool `{other}`"))),
    };
    session.set_active_tool(tool);
    Ok(json!({ "tool": session.active_tool }))
}

fn apply_pen_patches(
    pen: &mut PenSettings,
    p: &SetPenSettingsParams,
    id: &str,
) -> Result<(), EngineError> {
    if let Some(c) = p.color {
        pen.color = c;
    }
    if let Some(ref hex) = p.color_hex {
        pen.color = Color::from_hex(hex)
            .ok_or_else(|| invalid(id, format!("invalid hex color `{hex}`")))?;
    }
    if let Some(v) = p.size {
        pen.size = v;
    }
    if let Some(v) = p.opacity {
        pen.opacity = v;
    }
    if let Some(v) = p.hardness {
        pen.hardness = v;
    }
    if let Some(v) = p.pressure_enabled {
        pen.pressure_enabled = v;
    }
    if let Some(v) = p.pressure_size_min {
        pen.pressure_size_min = v;
    }
    if let Some(v) = p.pressure_opacity_min {
        pen.pressure_opacity_min = v;
    }
    if let Some(v) = p.velocity_pressure_simulation {
        pen.velocity_pressure_simulation = v;
    }
    if let Some(v) = p.tilt_sensitivity {
        pen.tilt_sensitivity = v;
    }
    if let Some(v) = p.nib_flatness {
        pen.nib_flatness = v;
    }
    if let Some(v) = p.nib_angle_deg {
        pen.nib_angle_deg = v;
    }
    if let Some(v) = p.start_taper_px {
        pen.start_taper_px = v;
    }
    if let Some(v) = p.end_taper_px {
        pen.end_taper_px = v;
    }
    Ok(())
}

fn cmd_set_pen_settings(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetPenSettingsParams = parse_params(id, params)?;
    let kind = p.kind.unwrap_or_else(|| session.active_pen_kind());
    let mut pen = match p.settings {
        Some(ref s) => {
            let mut cloned = s.clone();
            cloned.kind = kind;
            cloned
        }
        None => session.pen(kind).clone(),
    };
    apply_pen_patches(&mut pen, &p, id)?;
    let clean = pen.sanitized();
    *session.pen_mut(kind) = clean.clone();
    if (p.size.is_some() || p.settings.is_some()) && p.persist_size.unwrap_or(true) {
        remember_pen_size(session, kind, clean.size);
        if p.settings.is_some() {
            remember_pen_smoothing(session, kind, &clean.smoothing);
        }
    }
    Ok(json!({ "kind": kind, "settings": clean }))
}

fn remember_pen_size(session: &mut Session, kind: PenKind, size: f32) {
    let Some(saved_size) = session.prefs.pen_sizes.get_mut(kind.index()) else {
        return;
    };
    if *saved_size == size {
        return;
    }
    *saved_size = size;
    session.sync_mark_prefs_dirty();
    session.persist_prefs_best_effort();
}

fn remember_pen_smoothing(session: &mut Session, kind: PenKind, smoothing: &SmoothingConfig) {
    let clean = smoothing.sanitized();
    let Some(saved) = session.prefs.pen_smoothings.get_mut(kind.index()) else {
        return;
    };
    if *saved == clean {
        return;
    }
    *saved = clean;
    session.sync_mark_prefs_dirty();
    session.persist_prefs_best_effort();
}

fn apply_buffer_patches(sm: &mut SmoothingConfig, p: &SetSmoothingParams) {
    if let Some(v) = p.buffer_averaging {
        sm.buffer_averaging = v;
    }
    if let Some(v) = p.buffer_preprocessor {
        sm.buffer_preprocessor = v;
    }
    if let Some(v) = p.buffer_size {
        sm.buffer_size = v;
    }
    if let Some(v) = p.buffer_sigma {
        sm.buffer_sigma = v;
    }
    if let Some(v) = p.buffer_deadzone_radius {
        sm.buffer_deadzone_radius = v;
    }
    if let Some(v) = p.buffer_cusp_detection {
        sm.buffer_cusp_detection = v;
    }
    if let Some(v) = p.buffer_drag {
        sm.buffer_drag = v;
    }
    if let Some(v) = p.buffer_mass {
        sm.buffer_mass = v;
    }
    if let Some(v) = p.buffer_finalize_stroke {
        sm.buffer_finalize_stroke = v;
    }
}

fn resolve_smoothing_base(
    session: &Session,
    kind: PenKind,
    p: &SetSmoothingParams,
) -> SmoothingConfig {
    if let Some(preset) = p.preset {
        if let Some(raw_s) = p.stabilizer_strength {
            return preset.to_smoothing_config_with_strength(raw_s);
        }
        if p.preserve_strength == Some(true) && preset != StabilizationPreset::SimpleDirect {
            let cur = session.pen(kind).smoothing.effective_strength();
            if cur > SmoothingConfig::SMOOTHING_OFF_EPSILON {
                return preset.to_smoothing_config_with_strength(cur);
            }
        }
        return preset.to_smoothing_config();
    }
    if let Some(smoothing) = &p.smoothing {
        return smoothing.clone();
    }
    let mut sm = session.pen(kind).smoothing.clone();
    if let Some(raw_s) = p.stabilizer_strength
        && p.stabilizer_mode.is_none()
    {
        let clean_s = if raw_s.is_finite() {
            raw_s.clamp(0.0, 1.0)
        } else {
            SmoothingConfig::DEFAULT_SMOOTHING_STRENGTH
        };
        if clean_s > SmoothingConfig::SMOOTHING_OFF_EPSILON
            && matches!(
                sm.stabilizer_mode,
                StabilizerMode::SimpleDirect | StabilizerMode::None
            )
        {
            return StabilizationPreset::ArithmeticBuffer10
                .to_smoothing_config_with_strength(clean_s);
        }
        if sm.stabilizer_mode == StabilizerMode::CircularBuffer && p.buffer_size.is_none() {
            sm.buffer_size = SmoothingConfig::buffer_size_for_strength(clean_s);
        } else if sm.stabilizer_mode == StabilizerMode::CurvedBezier
            && p.streamline_amount.is_none()
        {
            sm.streamline_amount = (0.22 * clean_s).clamp(0.0, 0.25);
        } else if sm.stabilizer_mode == StabilizerMode::ModeledSpring && p.prediction_ms.is_none() {
            sm.prediction_ms = if clean_s > SmoothingConfig::SMOOTHING_OFF_EPSILON {
                4.0 * clean_s
            } else {
                0.0
            };
        }
    }
    sm
}

fn apply_smoothing_overrides(sm: &mut SmoothingConfig, p: &SetSmoothingParams) {
    if let Some(m) = p.stabilizer_mode {
        sm.stabilizer_mode = m;
    }
    if let Some(v) = p.stabilizer_strength {
        sm.stabilizer_strength = v;
    }
    if let Some(v) = p.catmull_rom_subdivision {
        sm.catmull_rom_subdivision = v;
    }
    if let Some(v) = p.spline_tension {
        sm.spline_tension = v;
    }
    if let Some(v) = p.adjust_for_zoom {
        sm.adjust_for_zoom = v;
    }
    if let Some(v) = p.catch_up {
        sm.catch_up = v;
    }
    if let Some(v) = p.catch_up_on_end {
        sm.catch_up_on_end = v;
    }
    if let Some(v) = p.streamline_amount {
        sm.streamline_amount = v;
    }
    if let Some(v) = p.prediction_ms {
        sm.prediction_ms = v;
    }
    apply_buffer_patches(sm, p);
}

fn cmd_set_smoothing(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetSmoothingParams = parse_params(id, params)?;
    let kind = p.kind.unwrap_or_else(|| session.active_pen_kind());
    let mut sm = resolve_smoothing_base(session, kind, &p);
    apply_smoothing_overrides(&mut sm, &p);
    let clean = sm.sanitized();
    session.pen_mut(kind).smoothing = clean.clone();
    if p.persist.unwrap_or(true) {
        remember_pen_smoothing(session, kind, &clean);
    }
    Ok(json!({
        "kind": kind,
        "preset": clean.preset(),
        "strength": clean.effective_strength(),
        "smoothing": clean,
    }))
}

fn cmd_set_pressure_curve(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetPressureCurveParams = parse_params(id, params)?;
    let kind = p.kind.unwrap_or_else(|| session.active_pen_kind());
    let curve = if let Some(preset) = p.preset {
        PressureCurve::from_preset(preset)
    } else if let Some(pts) = p.points {
        if pts.len() < 2 {
            return Err(invalid(id, "pressure curve needs at least 2 points"));
        }
        PressureCurve::new(pts)
    } else {
        return Err(invalid(id, "provide `preset` or `points`"));
    };
    session.pen_mut(kind).pressure_curve = curve.clone();
    Ok(json!({ "kind": kind, "pressureCurve": curve }))
}

fn cmd_apply_pen_preset(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: ApplyPenPresetParams = parse_params(id, params)?;
    let kind = p.preset.kind();
    let preserve = p.preserve_color.unwrap_or(true);
    let updated = if preserve {
        p.preset.apply_preserving_color(session.pen(kind).color)
    } else {
        p.preset.settings()
    }
    .sanitized();
    *session.pen_mut(kind) = updated.clone();
    remember_pen_size(session, kind, updated.size);
    remember_pen_smoothing(session, kind, &updated.smoothing);
    session.set_active_tool(ToolKind::Pen(kind));
    Ok(json!({ "kind": kind, "preset": p.preset, "settings": updated }))
}

fn cmd_set_eraser(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: SetEraserParams = parse_params(id, params)?;
    if let Some(m) = p.mode {
        session.eraser_mode = m;
    }
    if let Some(s) = p.size {
        if !s.is_finite() || s <= 0.0 {
            return Err(invalid(id, "eraser size must be finite and positive"));
        }
        session.eraser_size = s.clamp(2.0, 160.0);
    }
    if let Some(ho) = p.highlighter_only {
        session.eraser_highlighter_only = ho;
    }
    Ok(json!({
        "mode": session.eraser_mode,
        "size": session.eraser_size,
        "highlighter_only": session.eraser_highlighter_only,
    }))
}

fn cmd_set_highlighter(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetHighlighterParams = parse_params(id, params)?;
    if let Some(m) = p.mode {
        session.highlighter_mode = m;
    }
    Ok(json!({ "mode": session.highlighter_mode }))
}

fn parse_finite_color(
    cmd_id: &str,
    color: Option<Color>,
    color_hex: Option<&str>,
) -> Result<Color, EngineError> {
    let raw_color = match (color, color_hex) {
        (_, Some(hex)) => Color::from_hex(hex)
            .ok_or_else(|| invalid(cmd_id, format!("invalid hex color `{hex}`")))?,
        (Some(c), None) => c,
        (None, None) => return Err(invalid(cmd_id, "provide `color` or `color_hex`")),
    };
    if !(raw_color.r.is_finite()
        && raw_color.g.is_finite()
        && raw_color.b.is_finite()
        && raw_color.a.is_finite())
    {
        return Err(invalid(cmd_id, "color components must be finite"));
    }
    Ok(raw_color.sanitized())
}

fn parse_finite_opaque_color(
    cmd_id: &str,
    color: Option<Color>,
    color_hex: Option<&str>,
) -> Result<Color, EngineError> {
    parse_finite_color(cmd_id, color, color_hex).map(|c| c.with_alpha(1.0))
}

fn allocate_unique_id(existing: &[&str], preferred: Option<&str>, prefix: &str) -> String {
    if let Some(raw) = preferred {
        let slug = sanitize_preset_id(raw);
        if !slug.is_empty() && !existing.contains(&slug.as_str()) {
            return slug;
        }
    }
    let mut idx = existing.len().saturating_add(1);
    loop {
        let candidate = format!("{prefix}_{idx}");
        if !existing.contains(&candidate.as_str()) {
            return candidate;
        }
        idx = idx.saturating_add(1);
    }
}

fn sanitize_color_vec(
    cmd_id: &str,
    raw: Vec<Color>,
    field_name: &str,
) -> Result<Vec<Color>, EngineError> {
    if raw.is_empty() {
        return Err(invalid(cmd_id, format!("{field_name} cannot be empty")));
    }
    let mut out = Vec::with_capacity(raw.len().min(MAX_PALETTE_COLORS));
    for c in raw.into_iter().take(MAX_PALETTE_COLORS) {
        if !(c.r.is_finite() && c.g.is_finite() && c.b.is_finite() && c.a.is_finite()) {
            return Err(invalid(cmd_id, "color components must be finite"));
        }
        out.push(c.sanitized());
    }
    Ok(out)
}

fn apply_target_pen_color(session: &mut Session, target: PaletteTarget, color: Color) {
    let active_kind = session.active_pen_kind();
    let active_matches_target = PaletteTarget::for_pen(active_kind) == target;
    if active_matches_target {
        session.pen_mut(active_kind).color = color;
    } else if target == PaletteTarget::Highlighter {
        session.pen_mut(PenKind::Highlighter).color = color;
    } else {
        session.pen_mut(PenKind::FountainPen).color = color;
    }
}

fn cmd_palette_set_wildcard(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetWildcardColorParams = parse_params(id, params)?;
    let target = p
        .target
        .unwrap_or_else(|| PaletteTarget::for_pen(session.active_pen_kind()));
    let clean_color = parse_finite_color(id, p.color, p.color_hex.as_deref())?;
    session.prefs.set_wildcard_color(target, clean_color);

    if p.apply_to_pen.unwrap_or(true) {
        apply_target_pen_color(session, target, clean_color);
    }

    if p.persist.unwrap_or(true) {
        session.persist_prefs_best_effort();
    }
    Ok(json!({
        "target": target,
        "color": clean_color,
    }))
}

fn cmd_palette_set_color(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetPaletteColorParams = parse_params(id, params)?;
    let target = p
        .target
        .unwrap_or_else(|| PaletteTarget::for_pen(session.active_pen_kind()));
    let clean_color = parse_finite_color(id, p.color, p.color_hex.as_deref())?;

    let target_preset_id = p
        .preset_id
        .as_deref()
        .map(sanitize_preset_id)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| session.prefs.active_palette_id.clone());

    let slot_index = {
        let preset = session
            .prefs
            .palette_by_id_mut(&target_preset_id)
            .ok_or_else(|| invalid(id, format!("unknown color palette `{target_preset_id}`")))?;
        if preset.built_in {
            return Err(invalid(
                id,
                "built-in default color palettes are read-only; duplicate or create a custom palette to edit swatches",
            ));
        }
        let palette = preset.colors_mut(target);
        if let Some(idx) = p.index {
            if idx >= palette.len() {
                return Err(invalid(id, "palette swatch index out of bounds"));
            }
            palette[idx] = clean_color;
            idx
        } else {
            if palette.len() >= MAX_PALETTE_COLORS {
                return Err(invalid(id, "palette swatch limit reached"));
            }
            palette.push(clean_color);
            palette.len().saturating_sub(1)
        }
    };
    session.prefs.sync_active_palettes();

    if p.apply_to_pen.unwrap_or(true) {
        apply_target_pen_color(session, target, clean_color);
    }

    let count = session
        .prefs
        .palette_by_id(&target_preset_id)
        .map_or(0, |pal| pal.colors(target).len());
    if p.persist.unwrap_or(true) {
        session.persist_prefs_best_effort();
    }
    Ok(json!({
        "preset_id": target_preset_id,
        "target": target,
        "index": slot_index,
        "color": clean_color,
        "count": count
    }))
}

fn cmd_palette_remove_color(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: RemovePaletteColorParams = parse_params(id, params)?;
    let target = p
        .target
        .unwrap_or_else(|| PaletteTarget::for_pen(session.active_pen_kind()));
    let target_preset_id = p
        .preset_id
        .as_deref()
        .map(sanitize_preset_id)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| session.prefs.active_palette_id.clone());

    let (removed, remaining) = {
        let preset = session
            .prefs
            .palette_by_id_mut(&target_preset_id)
            .ok_or_else(|| invalid(id, format!("unknown color palette `{target_preset_id}`")))?;
        if preset.built_in {
            return Err(invalid(
                id,
                "built-in default color palettes are read-only; duplicate or create a custom palette to edit swatches",
            ));
        }
        let palette = preset.colors_mut(target);
        if palette.len() <= 1 {
            return Err(invalid(
                id,
                "cannot remove the last remaining palette color",
            ));
        }
        if p.index >= palette.len() {
            return Err(invalid(id, "palette swatch index out of bounds"));
        }
        let removed = palette.remove(p.index);
        (removed, palette.len())
    };
    session.prefs.sync_active_palettes();

    session.persist_prefs_best_effort();
    Ok(json!({
        "preset_id": target_preset_id,
        "target": target,
        "removed": removed,
        "count": remaining
    }))
}

fn cmd_palette_reset(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: ResetPaletteParams = parse_optional_params(id, params)?;
    let scope = p.target.as_deref().unwrap_or("all");
    let target_id =
        p.id.as_deref()
            .map(sanitize_preset_id)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| session.prefs.active_palette_id.clone());

    let factory = ColorPalettePreset::builtin_by_id(&target_id)
        .unwrap_or_else(ColorPalettePreset::builtin_classic);
    let preset = session
        .prefs
        .palette_by_id_mut(&target_id)
        .ok_or_else(|| invalid(id, format!("unknown color palette `{target_id}`")))?;

    match scope {
        "ink" | "Ink" => {
            preset.ink_colors = factory.ink_colors;
        }
        "highlighter" | "Highlighter" => {
            preset.highlighter_colors = factory.highlighter_colors;
        }
        "all" | "All" => {
            preset.ink_colors = factory.ink_colors;
            preset.highlighter_colors = factory.highlighter_colors;
        }
        other => return Err(invalid(id, format!("unknown palette target `{other}`"))),
    }
    session.prefs.sync_active_palettes();
    session.persist_prefs_best_effort();
    Ok(json!({
        "preset_id": target_id,
        "inkCount": session.prefs.ink_palette.len(),
        "highlighterCount": session.prefs.highlighter_palette.len()
    }))
}

fn cmd_palette_select_preset(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SelectPalettePresetParams = parse_params(id, params)?;
    let req_id = sanitize_preset_id(&p.id);
    if req_id.is_empty() || session.prefs.palette_by_id(&req_id).is_none() {
        return Err(invalid(id, format!("unknown color palette `{}`", p.id)));
    }
    session.prefs.active_palette_id = req_id.clone();
    session.prefs.sync_active_palettes();
    session.persist_prefs_best_effort();
    Ok(json!({
        "active_id": req_id,
        "preset": session.prefs.active_palette(),
    }))
}

fn cmd_palette_save_preset(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SavePalettePresetParams = parse_params(id, params)?;
    let has_non_control = p.name.trim().chars().any(|ch| !ch.is_control());
    if !has_non_control {
        return Err(invalid(id, "palette name cannot be empty"));
    }
    let clean_name = sanitize_palette_name(&p.name);

    let custom_ink = p
        .ink_colors
        .map(|v| sanitize_color_vec(id, v, "ink_colors"))
        .transpose()?;
    let custom_hi = p
        .highlighter_colors
        .map(|v| sanitize_color_vec(id, v, "highlighter_colors"))
        .transpose()?;

    let req_id =
        p.id.as_deref()
            .map(sanitize_preset_id)
            .filter(|s| !s.is_empty());

    let preset_id = if let Some(req) = req_id
        && let Some(pos) = session
            .prefs
            .palette_presets
            .iter()
            .position(|x| x.id == req)
    {
        if session.prefs.palette_presets[pos].built_in {
            return Err(invalid(id, "built-in default color palettes are read-only"));
        }
        if session
            .prefs
            .palette_presets
            .iter()
            .enumerate()
            .any(|(idx, x)| idx != pos && x.name.eq_ignore_ascii_case(&clean_name))
        {
            return Err(invalid(id, "a palette with that name already exists"));
        }
        let existing = &mut session.prefs.palette_presets[pos];
        existing.name = clean_name;
        if let Some(ink) = custom_ink {
            existing.ink_colors = ink;
        }
        if let Some(hi) = custom_hi {
            existing.highlighter_colors = hi;
        }
        existing.id.clone()
    } else {
        if session.prefs.palette_presets.len() >= MAX_PALETTE_PRESETS {
            return Err(invalid(id, "color palette preset limit reached"));
        }
        if session
            .prefs
            .palette_presets
            .iter()
            .any(|x| x.name.eq_ignore_ascii_case(&clean_name))
        {
            return Err(invalid(id, "a palette with that name already exists"));
        }
        let seed_color = match (p.seed_color, p.seed_color_hex.as_deref()) {
            (None, None) => None,
            (c, hex) => Some(parse_finite_color(id, c, hex)?),
        };
        let copy_source = if let Some(raw_source) = p.copy_from_id.as_deref() {
            let source_id = sanitize_preset_id(raw_source);
            let found = session
                .prefs
                .palette_by_id(&source_id)
                .cloned()
                .ok_or_else(|| invalid(id, format!("unknown color palette `{raw_source}`")))?;
            Some(found)
        } else if p.copy_from_active.unwrap_or(false) {
            Some(session.prefs.active_palette().cloned().unwrap_or_default())
        } else {
            None
        };
        let active_target = PaletteTarget::for_pen(session.active_pen_kind());
        let active_pal = session.prefs.active_palette().cloned().unwrap_or_default();

        let ink_colors = if let Some(ink) = custom_ink {
            ink
        } else if let Some(ref src) = copy_source {
            src.ink_colors.clone()
        } else if active_target == PaletteTarget::Ink {
            vec![seed_color.unwrap_or_else(|| session.active_pen().color.sanitized())]
        } else {
            vec![
                active_pal
                    .ink_colors
                    .first()
                    .copied()
                    .unwrap_or(Color::BLACK),
            ]
        };

        let highlighter_colors = if let Some(hi) = custom_hi {
            hi
        } else if let Some(ref src) = copy_source {
            src.highlighter_colors.clone()
        } else if active_target == PaletteTarget::Highlighter {
            vec![seed_color.unwrap_or_else(|| session.pen(PenKind::Highlighter).color.sanitized())]
        } else {
            vec![
                active_pal
                    .highlighter_colors
                    .first()
                    .copied()
                    .unwrap_or_else(|| session.pen(PenKind::Highlighter).color.sanitized()),
            ]
        };

        let existing_ids: Vec<&str> = session
            .prefs
            .palette_presets
            .iter()
            .map(|x| x.id.as_str())
            .collect();
        let new_id = allocate_unique_id(&existing_ids, None, "palette");
        session.prefs.palette_presets.push(ColorPalettePreset {
            id: new_id.clone(),
            name: clean_name,
            built_in: false,
            ink_colors,
            highlighter_colors,
        });
        new_id
    };

    if p.select.unwrap_or(true) {
        session.prefs.active_palette_id = preset_id.clone();
    }
    session.prefs.sync_active_palettes();

    let saved = session
        .prefs
        .palette_by_id(&preset_id)
        .cloned()
        .ok_or_else(|| invalid(id, "failed to store color palette preset"))?;
    session.persist_prefs_best_effort();
    Ok(json!({
        "id": saved.id,
        "preset": saved,
        "active_id": session.prefs.active_palette_id,
        "count": session.prefs.palette_presets.len(),
    }))
}

fn cmd_palette_delete_preset(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: DeletePalettePresetParams = parse_params(id, params)?;
    let req_id = sanitize_preset_id(&p.id);
    let Some(pos) = session
        .prefs
        .palette_presets
        .iter()
        .position(|x| x.id == req_id)
    else {
        return Err(invalid(id, format!("unknown color palette `{}`", p.id)));
    };
    if session.prefs.palette_presets[pos].built_in {
        return Err(invalid(
            id,
            "built-in default color palettes cannot be deleted",
        ));
    }

    session.prefs.palette_presets.remove(pos);
    if session.prefs.active_palette_id == req_id {
        let fallback_pos = pos.saturating_sub(1);
        session.prefs.active_palette_id =
            session.prefs.palette_presets.get(fallback_pos).map_or_else(
                || BUILTIN_PALETTE_CLASSIC_ID.to_string(),
                |pal| pal.id.clone(),
            );
    }
    session.prefs.sync_active_palettes();

    session.persist_prefs_best_effort();
    Ok(json!({
        "deleted_id": req_id,
        "active_id": session.prefs.active_palette_id,
        "count": session.prefs.palette_presets.len(),
    }))
}

fn allocate_unique_preset_id(existing: &[CustomPenPreset], preferred: Option<&str>) -> String {
    let ids: Vec<&str> = existing.iter().map(|p| p.id.as_str()).collect();
    allocate_unique_id(&ids, preferred, "custom")
}

fn cmd_preset_save(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: SaveCustomPresetParams = parse_params(id, params)?;
    let clean_name = sanitize_preset_name(&p.name);
    let clean_desc = p
        .description
        .as_deref()
        .map(sanitize_preset_description)
        .unwrap_or_default();
    let include_color = p.include_color.unwrap_or(false);

    let requested_id =
        p.id.as_deref()
            .map(sanitize_preset_id)
            .filter(|s| !s.is_empty());

    let existing_pos = requested_id.as_deref().and_then(|req| {
        session
            .prefs
            .custom_presets
            .iter()
            .position(|x| x.id == req)
    });
    let clean_settings = match p.settings.as_ref() {
        Some(explicit) => explicit.sanitized(),
        None => existing_pos
            .and_then(|pos| session.prefs.custom_presets.get(pos))
            .map_or_else(
                || session.active_pen().sanitized(),
                |existing| existing.settings.sanitized(),
            ),
    };

    let duplicate_exists = session
        .prefs
        .custom_presets
        .iter()
        .enumerate()
        .any(|(idx, preset)| {
            existing_pos != Some(idx)
                && preset.has_equivalent_config(&clean_settings, include_color)
        });
    if duplicate_exists {
        return Err(invalid(id, "an identical custom preset already exists"));
    }

    let preset_id = if let Some(pos) = existing_pos {
        let existing_id = session.prefs.custom_presets[pos].id.clone();
        session.prefs.custom_presets[pos] = CustomPenPreset {
            id: existing_id.clone(),
            name: clean_name,
            description: clean_desc,
            settings: clean_settings.clone(),
            include_color,
        };
        existing_id
    } else {
        if session.prefs.custom_presets.len() >= MAX_CUSTOM_PRESETS {
            return Err(invalid(id, "custom preset limit reached"));
        }
        let new_id =
            allocate_unique_preset_id(&session.prefs.custom_presets, requested_id.as_deref());
        session.prefs.custom_presets.push(CustomPenPreset {
            id: new_id.clone(),
            name: clean_name,
            description: clean_desc,
            settings: clean_settings.clone(),
            include_color,
        });
        new_id
    };

    let saved = session
        .prefs
        .custom_presets
        .iter()
        .find(|x| x.id == preset_id)
        .cloned()
        .ok_or_else(|| invalid(id, "failed to store custom preset"))?;

    if p.apply_now.unwrap_or(false) {
        let kind = saved.settings.kind;
        let applied = saved.to_applied_settings(session.pen(kind).color, None);
        *session.pen_mut(kind) = applied.clone();
        remember_pen_size(session, kind, applied.size);
        remember_pen_smoothing(session, kind, &applied.smoothing);
        session.set_active_tool(ToolKind::Pen(kind));
        session.set_active_custom_preset(kind, Some(saved.id.clone()));
    }

    session.persist_prefs_best_effort();
    Ok(json!({
        "id": saved.id,
        "preset": saved,
        "count": session.prefs.custom_presets.len()
    }))
}

fn cmd_preset_apply_custom(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: ApplyCustomPresetParams = parse_params(id, params)?;
    let req_id = sanitize_preset_id(&p.id);
    if req_id.is_empty() {
        return Err(invalid(id, "preset `id` must not be empty"));
    }
    if papercraft_doc::is_starter_infinite_preset_id(&req_id) {
        return Err(invalid(id, "built-in starter presets cannot be deleted"));
    }
    let preset = session
        .prefs
        .custom_presets
        .iter()
        .find(|x| x.id == req_id)
        .cloned()
        .ok_or_else(|| invalid(id, format!("unknown custom preset `{req_id}`")))?;

    let kind = preset.settings.kind;
    let applied = preset.to_applied_settings(session.pen(kind).color, p.preserve_color);
    *session.pen_mut(kind) = applied.clone();
    remember_pen_size(session, kind, applied.size);
    remember_pen_smoothing(session, kind, &applied.smoothing);
    session.set_active_tool(ToolKind::Pen(kind));
    session.set_active_custom_preset(kind, Some(preset.id.clone()));
    Ok(json!({
        "id": preset.id,
        "kind": kind,
        "settings": applied
    }))
}

fn cmd_preset_delete(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: DeleteCustomPresetParams = parse_params(id, params)?;
    let req_id = sanitize_preset_id(&p.id);
    if req_id.is_empty() {
        return Err(invalid(id, "preset `id` must not be empty"));
    }
    if papercraft_doc::is_starter_infinite_preset_id(&req_id) {
        return Err(invalid(id, "built-in starter presets cannot be deleted"));
    }
    let Some(pos) = session
        .prefs
        .custom_presets
        .iter()
        .position(|x| x.id == req_id)
    else {
        return Err(invalid(id, format!("unknown custom preset `{req_id}`")));
    };
    session.prefs.custom_presets.remove(pos);
    session.clear_active_custom_preset_by_id(&req_id);
    session.persist_prefs_best_effort();
    Ok(json!({
        "deleted": req_id,
        "count": session.prefs.custom_presets.len()
    }))
}

impl SetThemeParams {
    fn touches_appearance(&self) -> bool {
        self.theme.is_some()
            || self.auto_contrast_with_theme.is_some()
            || self.infinite_enabled.is_some()
            || self.infinite_hue.is_some()
            || self.infinite_saturation.is_some()
            || self.infinite_color.is_some()
            || self.infinite_color_hex.is_some()
            || self.clear_infinite_color.is_some()
            || self.infinite_tint_intensity.is_some()
            || self.infinite_auto_contrast.is_some()
            || self.infinite_icon_color.is_some()
            || self.infinite_icon_color_hex.is_some()
            || self.clear_infinite_icon_color.is_some()
            || self.infinite_canvas_color.is_some()
            || self.infinite_canvas_color_hex.is_some()
            || self.clear_infinite_canvas_color.is_some()
            || self.reset_infinite.is_some()
    }

    fn has_any_update(&self) -> bool {
        self.touches_appearance()
            || self.ui_scale.is_some()
            || self.toolbar_position.is_some()
            || self.toolbar_auto_hide.is_some()
            || self.dock_presets_pinned.is_some()
    }
}

fn validate_optional_theme_color(
    id: &str,
    color_field: &str,
    hex_field: &str,
    color: Option<Color>,
    hex: Option<&str>,
) -> Result<Option<Color>, EngineError> {
    if let Some(c) = color
        && (!c.r.is_finite() || !c.g.is_finite() || !c.b.is_finite() || !c.a.is_finite())
    {
        return Err(invalid(
            id,
            format!("{color_field} channels must be finite"),
        ));
    }
    if let Some(raw_hex) = hex {
        let Some(parsed) = Color::from_hex(raw_hex.trim()) else {
            return Err(invalid(
                id,
                format!("invalid {hex_field} `{raw_hex}` (expected #RRGGBB)"),
            ));
        };
        return Ok(Some(parsed));
    }
    Ok(color)
}

fn theme_set_touches_synced_prefs(session: &Session, params: &Value) -> bool {
    let Ok(p) = serde_json::from_value::<SetThemeParams>(params.clone()) else {
        return false;
    };
    if !p.persist.unwrap_or(true) {
        return false;
    }
    let touches_appearance = p.touches_appearance();
    let touches_toolbar = p.toolbar_position.is_some();
    p.ui_scale.is_some()
        || p.toolbar_auto_hide.is_some()
        || p.dock_presets_pinned.is_some()
        || (session.is_sync_theme_enabled() && touches_appearance)
        || (session.is_sync_toolbar_position_enabled() && touches_toolbar)
}

fn apply_infinite_theme_updates(
    infinite: &mut papercraft_doc::InfiniteThemeConfig,
    p: &SetThemeParams,
    next_ui_color: Option<Color>,
    next_icon_color: Option<Color>,
    next_canvas_color: Option<Color>,
) {
    if let Some(enabled) = p.infinite_enabled {
        infinite.enabled = enabled;
    }
    if p.reset_infinite == Some(true) {
        let was_enabled = infinite.enabled;
        *infinite = papercraft_doc::InfiniteThemeConfig {
            enabled: was_enabled,
            ..papercraft_doc::InfiniteThemeConfig::default()
        };
    }
    if let Some(raw_hue) = p.infinite_hue {
        infinite.hue_degrees = papercraft_doc::InfiniteThemeConfig::sanitize_hue_degrees(raw_hue);
    }
    if let Some(raw_sat) = p.infinite_saturation {
        infinite.saturation_percent =
            papercraft_doc::InfiniteThemeConfig::sanitize_saturation_percent(raw_sat);
    }
    if p.clear_infinite_color == Some(true) {
        infinite.custom_color = None;
    }
    if let Some(c) = next_ui_color {
        infinite.custom_color = Some(papercraft_doc::InfiniteThemeConfig::sanitize_custom_color(
            c,
        ));
    }
    if let Some(raw_tint) = p.infinite_tint_intensity {
        infinite.tint_intensity =
            papercraft_doc::InfiniteThemeConfig::sanitize_tint_intensity(raw_tint);
    }
    if let Some(auto_contrast) = p.infinite_auto_contrast {
        infinite.auto_contrast = auto_contrast;
    }
    if p.clear_infinite_icon_color == Some(true) {
        infinite.icon_color = None;
    }
    if let Some(c) = next_icon_color {
        infinite.icon_color = Some(papercraft_doc::InfiniteThemeConfig::sanitize_custom_color(
            c,
        ));
    }
    if p.clear_infinite_canvas_color == Some(true) {
        infinite.canvas_color = None;
    }
    if let Some(c) = next_canvas_color {
        infinite.canvas_color = Some(papercraft_doc::InfiniteThemeConfig::sanitize_custom_color(
            c,
        ));
    }
}

fn parse_optional_clearable_color(
    id: &str,
    clear: Option<bool>,
    color: Option<Color>,
    color_hex: Option<&str>,
) -> Result<Option<Option<Color>>, EngineError> {
    if clear == Some(true) {
        return Ok(Some(None));
    }
    match (color, color_hex) {
        (None, None) => Ok(None),
        (c, hex) => Ok(Some(Some(InfiniteThemeConfig::sanitize_custom_color(
            parse_finite_opaque_color(id, c, hex)?,
        )))),
    }
}

fn cmd_theme_set(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: SetThemeParams = parse_params(id, params)?;
    if !p.has_any_update() {
        return Err(invalid(
            id,
            "requires at least one of `theme`, `auto_contrast_with_theme`, `ui_scale`, `infinite_enabled`, `infinite_hue`, `infinite_saturation`, `infinite_color`, `infinite_color_hex`, `clear_infinite_color`, `infinite_tint_intensity`, `infinite_auto_contrast`, `infinite_icon_color`, `infinite_icon_color_hex`, `clear_infinite_icon_color`, `infinite_canvas_color`, `infinite_canvas_color_hex`, `clear_infinite_canvas_color`, `reset_infinite`, `toolbar_position`, `toolbar_auto_hide`, or `dock_presets_pinned`",
        ));
    }
    for (field, val) in [
        ("ui_scale", p.ui_scale),
        ("infinite_hue", p.infinite_hue),
        ("infinite_saturation", p.infinite_saturation),
        ("infinite_tint_intensity", p.infinite_tint_intensity),
    ] {
        if let Some(raw) = val
            && !raw.is_finite()
        {
            return Err(invalid(id, format!("{field} must be a finite number")));
        }
    }
    let next_ui_color = validate_optional_theme_color(
        id,
        "infinite_color",
        "infinite_color_hex",
        p.infinite_color,
        p.infinite_color_hex.as_deref(),
    )?;
    let next_icon_color = validate_optional_theme_color(
        id,
        "infinite_icon_color",
        "infinite_icon_color_hex",
        p.infinite_icon_color,
        p.infinite_icon_color_hex.as_deref(),
    )?;
    let next_canvas_color = validate_optional_theme_color(
        id,
        "infinite_canvas_color",
        "infinite_canvas_color_hex",
        p.infinite_canvas_color,
        p.infinite_canvas_color_hex.as_deref(),
    )?;

    if let Some(theme) = p.theme {
        session.prefs.theme = theme;
    }
    if let Some(auto_contrast) = p.auto_contrast_with_theme {
        session.prefs.auto_contrast_with_theme = auto_contrast;
    }
    if let Some(raw_scale) = p.ui_scale {
        session.prefs.ui_scale = papercraft_doc::UserStudioConfig::sanitize_ui_scale(raw_scale);
    }
    apply_infinite_theme_updates(
        &mut session.prefs.infinite_theme,
        &p,
        next_ui_color,
        next_icon_color,
        next_canvas_color,
    );
    if let Some(toolbar_position) = p.toolbar_position {
        session.prefs.toolbar_position = toolbar_position;
        if p.mark_toolbar_position_customized.unwrap_or(true) {
            session.prefs.toolbar_position_customized = true;
        }
    }
    if let Some(toolbar_auto_hide) = p.toolbar_auto_hide {
        session.prefs.toolbar_auto_hide = toolbar_auto_hide;
    }
    if let Some(dock_presets_pinned) = p.dock_presets_pinned {
        session.prefs.dock_presets_pinned = dock_presets_pinned;
    }
    if p.persist.unwrap_or(true) {
        session.persist_prefs_best_effort();
        session.bump_revision();
    }
    Ok(json!({
        "theme": session.prefs.theme,
        "auto_contrast_with_theme": session.prefs.auto_contrast_with_theme,
        "ui_scale": session.prefs.ui_scale,
        "infinite_theme": session.prefs.infinite_theme,
        "toolbar_position": session.prefs.toolbar_position,
        "toolbar_position_customized": session.prefs.toolbar_position_customized,
        "toolbar_auto_hide": session.prefs.toolbar_auto_hide,
        "dock_presets_pinned": session.prefs.dock_presets_pinned,
    }))
}

fn cmd_theme_save_infinite_preset(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SaveInfiniteThemePresetParams = parse_params(id, params)?;
    let requested_id =
        p.id.as_deref()
            .map(sanitize_preset_id)
            .filter(|s| !s.is_empty());
    if requested_id
        .as_deref()
        .is_some_and(papercraft_doc::is_starter_infinite_preset_id)
    {
        return Err(invalid(id, "built-in starter presets cannot be modified"));
    }
    let existing_pos = requested_id.as_deref().and_then(|req| {
        session
            .prefs
            .infinite_theme_presets
            .iter()
            .position(|preset| preset.id == req)
    });

    let requested_color = match (p.color, p.color_hex.as_deref()) {
        (None, None) => None,
        (c, hex) => Some(InfiniteThemeConfig::sanitize_custom_color(
            parse_finite_opaque_color(id, c, hex)?,
        )),
    };

    let clean_color = match (requested_color, existing_pos) {
        (Some(c), _) => c,
        (None, Some(pos)) => InfiniteThemeConfig::sanitize_custom_color(
            session.prefs.infinite_theme_presets[pos].color,
        ),
        (None, None) => {
            return Err(invalid(id, "provide `color` or `color_hex`"));
        }
    };

    let requested_icon_color = parse_optional_clearable_color(
        id,
        p.clear_icon_color,
        p.icon_color,
        p.icon_color_hex.as_deref(),
    )?;
    let requested_canvas_color = parse_optional_clearable_color(
        id,
        p.clear_canvas_color,
        p.canvas_color,
        p.canvas_color_hex.as_deref(),
    )?;

    let non_empty_name = p
        .name
        .as_deref()
        .filter(|raw| raw.trim().chars().any(|ch| !ch.is_control()))
        .map(sanitize_infinite_preset_name);

    let saved = if let Some(pos) = existing_pos {
        let existing = &mut session.prefs.infinite_theme_presets[pos];
        if let Some(name) = non_empty_name {
            existing.name = name;
        }
        if let Some(base_theme) = p.base_theme {
            existing.base_theme = base_theme;
        }
        existing.color = clean_color;
        if let Some(tint) = p.tint_intensity {
            existing.tint_intensity = InfiniteThemeConfig::sanitize_tint_intensity(tint);
        }
        if let Some(auto_c) = p.auto_contrast {
            existing.auto_contrast = auto_c;
        }
        if let Some(icon_col) = requested_icon_color {
            existing.icon_color = icon_col;
        }
        if let Some(canvas_col) = requested_canvas_color {
            existing.canvas_color = canvas_col;
        }
        existing.clone()
    } else {
        if session.prefs.infinite_theme_presets.len() >= MAX_INFINITE_THEME_PRESETS {
            return Err(invalid(id, "infinite theme color preset limit reached"));
        }
        let starter_list = papercraft_doc::starter_infinite_theme_presets();
        let mut existing_ids: Vec<&str> = session
            .prefs
            .infinite_theme_presets
            .iter()
            .map(|preset| preset.id.as_str())
            .collect();
        existing_ids.extend(starter_list.iter().map(|preset| preset.id.as_str()));
        let new_id = allocate_unique_id(&existing_ids, requested_id.as_deref(), "inf_preset");
        let name = non_empty_name.unwrap_or_else(|| {
            format!(
                "Color {}",
                session.prefs.infinite_theme_presets.len().saturating_add(1)
            )
        });
        let cur_inf = session.prefs.infinite_theme.sanitized();
        let preset = InfiniteThemePreset {
            id: new_id,
            name,
            base_theme: p.base_theme.unwrap_or(session.prefs.theme),
            color: clean_color,
            tint_intensity: InfiniteThemeConfig::sanitize_tint_intensity(
                p.tint_intensity.unwrap_or(cur_inf.tint_intensity),
            ),
            auto_contrast: p.auto_contrast.unwrap_or(cur_inf.auto_contrast),
            icon_color: requested_icon_color.unwrap_or(cur_inf.icon_color),
            canvas_color: requested_canvas_color.unwrap_or(cur_inf.canvas_color),
        };
        session.prefs.infinite_theme_presets.push(preset.clone());
        preset
    };

    if p.apply.unwrap_or(true) {
        session.prefs.theme = saved.base_theme;
        session.prefs.infinite_theme = saved.to_infinite_config();
    }

    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "preset": saved,
        "count": session.prefs.infinite_theme_presets.len(),
        "theme": session.prefs.theme,
        "infinite_theme": session.prefs.infinite_theme,
    }))
}

fn cmd_theme_apply_infinite_preset(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: ApplyInfiniteThemePresetParams = parse_params(id, params)?;
    let req_id = sanitize_preset_id(&p.id);
    if req_id.is_empty() {
        return Err(invalid(id, "preset `id` must not be empty"));
    }
    let Some(preset) = papercraft_doc::find_starter_infinite_preset(&req_id).or_else(|| {
        session
            .prefs
            .infinite_theme_presets
            .iter()
            .find(|preset| preset.id == req_id)
            .cloned()
    }) else {
        return Err(invalid(
            id,
            format!("unknown infinite theme preset `{req_id}`"),
        ));
    };
    session.prefs.theme = preset.base_theme;
    session.prefs.infinite_theme = preset.to_infinite_config();
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "preset": preset,
        "theme": session.prefs.theme,
        "infinite_theme": session.prefs.infinite_theme,
    }))
}

fn cmd_theme_delete_infinite_preset(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: DeleteInfiniteThemePresetParams = parse_params(id, params)?;
    let req_id = sanitize_preset_id(&p.id);
    if req_id.is_empty() {
        return Err(invalid(id, "preset `id` must not be empty"));
    }
    if papercraft_doc::is_starter_infinite_preset_id(&req_id) {
        return Err(invalid(id, "built-in starter presets cannot be deleted"));
    }
    let Some(pos) = session
        .prefs
        .infinite_theme_presets
        .iter()
        .position(|preset| preset.id == req_id)
    else {
        return Err(invalid(
            id,
            format!("unknown infinite theme preset `{req_id}`"),
        ));
    };
    session.prefs.infinite_theme_presets.remove(pos);
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "deleted": req_id,
        "count": session.prefs.infinite_theme_presets.len(),
    }))
}

#[derive(Deserialize)]
struct SetStylusButtonsParams {
    barrel_button: Option<StylusButtonAction>,
    secondary_barrel_button: Option<StylusButtonAction>,
    eraser_end: Option<StylusButtonAction>,
    #[serde(default)]
    reset: bool,
}

#[derive(Deserialize)]
struct SetAutoCheckUpdatesParams {
    enabled: bool,
}

fn cmd_updates_set_auto_check(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetAutoCheckUpdatesParams = parse_params(id, params)?;
    session.prefs.auto_check_updates = p.enabled;
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "auto_check_updates": session.prefs.auto_check_updates,
    }))
}

#[derive(Deserialize)]
struct SetDesktopShortcutParams {
    enabled: bool,
}

fn cmd_updates_set_desktop_shortcut(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetDesktopShortcutParams = parse_params(id, params)?;
    session.prefs.auto_create_desktop_shortcut = p.enabled;
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "auto_create_desktop_shortcut": session.prefs.auto_create_desktop_shortcut,
    }))
}

fn cmd_stylus_set_buttons(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetStylusButtonsParams = parse_params(id, params)?;
    if !p.reset
        && p.barrel_button.is_none()
        && p.secondary_barrel_button.is_none()
        && p.eraser_end.is_none()
    {
        return Err(invalid(
            id,
            "requires `reset: true` or at least one of `barrel_button`, `secondary_barrel_button`, or `eraser_end`",
        ));
    }
    if let Some(eraser_action) = p.eraser_end
        && !eraser_action.supports_eraser_end()
    {
        return Err(invalid(
            id,
            "eraser_end only supports hold actions (`EraserHold`, `LassoSelectHold`, `PanCanvasHold`, `HighlighterHold`) or `None`",
        ));
    }
    if p.reset {
        session.prefs.stylus_buttons = StylusButtonConfig::default();
    }
    if let Some(action) = p.barrel_button {
        session.prefs.stylus_buttons.barrel_button = action;
    }
    if let Some(action) = p.secondary_barrel_button {
        session.prefs.stylus_buttons.secondary_barrel_button = action;
    }
    if let Some(action) = p.eraser_end {
        session.prefs.stylus_buttons.eraser_end = action;
    }
    session.prefs.stylus_buttons = session.prefs.stylus_buttons.sanitized();
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "barrel_button": session.prefs.stylus_buttons.barrel_button,
        "secondary_barrel_button": session.prefs.stylus_buttons.secondary_barrel_button,
        "eraser_end": session.prefs.stylus_buttons.eraser_end,
    }))
}

#[derive(Deserialize)]
struct SetStylusInputModeParams {
    stylus_only_drawing: bool,
}

fn cmd_stylus_set_input_mode(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetStylusInputModeParams = parse_params(id, params)?;
    session.prefs.stylus_only_drawing = p.stylus_only_drawing;
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "stylus_only_drawing": session.prefs.stylus_only_drawing,
    }))
}

#[derive(Deserialize)]
struct SetDrawAndHoldParams {
    enabled: Option<bool>,
    delay_ms: Option<f64>,
    #[serde(default)]
    reset: bool,
    persist: Option<bool>,
}

fn cmd_pen_set_draw_and_hold(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetDrawAndHoldParams = parse_params(id, params)?;
    if !p.reset && p.enabled.is_none() && p.delay_ms.is_none() {
        return Err(invalid(
            id,
            "requires at least one of `enabled`, `delay_ms`, or `reset: true`",
        ));
    }
    let next_delay_ms = if let Some(raw) = p.delay_ms {
        if !raw.is_finite() {
            return Err(invalid(id, "delay_ms must be a finite number"));
        }
        let min_ms = f64::from(UserStudioConfig::MIN_DRAW_AND_HOLD_DELAY_MS);
        let max_ms = f64::from(UserStudioConfig::MAX_DRAW_AND_HOLD_DELAY_MS);
        Some(UserStudioConfig::sanitize_draw_and_hold_delay_ms(
            raw.round().clamp(min_ms, max_ms) as u16,
        ))
    } else {
        None
    };
    if p.reset {
        session.prefs.draw_and_hold_enabled = true;
        session.prefs.draw_and_hold_delay_ms = UserStudioConfig::DEFAULT_DRAW_AND_HOLD_DELAY_MS;
    }
    if let Some(enabled) = p.enabled {
        session.prefs.draw_and_hold_enabled = enabled;
    }
    if let Some(delay_ms) = next_delay_ms {
        session.prefs.draw_and_hold_delay_ms = delay_ms;
    }
    if p.persist.unwrap_or(true) {
        session.persist_prefs_best_effort();
    }
    session.bump_revision();
    Ok(json!({
        "enabled": session.prefs.draw_and_hold_enabled,
        "delay_ms": session.prefs.draw_and_hold_delay_ms,
    }))
}

#[derive(Deserialize)]
struct SetScribbleToEraseParams {
    enabled: Option<bool>,
    #[serde(default)]
    reset: bool,
    persist: Option<bool>,
}

fn cmd_pen_set_scribble_to_erase(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetScribbleToEraseParams = parse_params(id, params)?;
    if !p.reset && p.enabled.is_none() {
        return Err(invalid(
            id,
            "requires at least one of `enabled` or `reset: true`",
        ));
    }
    if p.reset {
        session.prefs.scribble_to_erase_enabled = true;
    }
    if let Some(enabled) = p.enabled {
        session.prefs.scribble_to_erase_enabled = enabled;
    }
    if !session.prefs.scribble_to_erase_enabled
        && let Some(live) = session.live_stroke.as_mut()
    {
        live.scribble_erase_plan = None;
    }
    if p.persist.unwrap_or(true) {
        session.persist_prefs_best_effort();
    }
    session.bump_revision();
    Ok(json!({
        "enabled": session.prefs.scribble_to_erase_enabled,
    }))
}

#[derive(Deserialize)]
struct SetCanvasSnapParams {
    snap_to_grid: Option<bool>,
    snap_to_alignment_guides: Option<bool>,
    #[serde(default)]
    reset: bool,
}

fn cmd_canvas_set_snap_settings(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetCanvasSnapParams = parse_params(id, params)?;
    if !p.reset && p.snap_to_grid.is_none() && p.snap_to_alignment_guides.is_none() {
        return Err(invalid(
            id,
            "requires at least one of `snap_to_grid`, `snap_to_alignment_guides`, or `reset: true`",
        ));
    }
    if p.reset {
        session.prefs.snap_to_grid = true;
        session.prefs.snap_to_alignment_guides = true;
    }
    if let Some(snap_to_grid) = p.snap_to_grid {
        session.prefs.snap_to_grid = snap_to_grid;
    }
    if let Some(snap_to_alignment_guides) = p.snap_to_alignment_guides {
        session.prefs.snap_to_alignment_guides = snap_to_alignment_guides;
    }
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "snap_to_grid": session.prefs.snap_to_grid,
        "snap_to_alignment_guides": session.prefs.snap_to_alignment_guides,
    }))
}

#[derive(Deserialize)]
struct SetLockProportionsParams {
    locked: Option<bool>,
    #[serde(default)]
    reset: bool,
}

fn cmd_selection_set_lock_proportions(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetLockProportionsParams = parse_params(id, params)?;
    if !p.reset && p.locked.is_none() {
        return Err(invalid(
            id,
            "requires at least one of `locked` or `reset: true`",
        ));
    }
    if p.reset {
        session.prefs.lock_proportions_on_resize = false;
    }
    if let Some(locked) = p.locked {
        session.prefs.lock_proportions_on_resize = locked;
    }
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "lock_proportions_on_resize": session.prefs.lock_proportions_on_resize,
    }))
}

#[derive(Deserialize)]
struct SetServerUrlParams {
    url: String,
}

#[derive(Deserialize)]
struct SetPreferenceSyncParams {
    #[serde(alias = "syncTheme")]
    sync_theme: Option<bool>,
    #[serde(alias = "syncToolbarPosition")]
    sync_toolbar_position: Option<bool>,
}

fn cmd_sync_status(session: &Session) -> Result<Value, EngineError> {
    let summary = session.sync_status_summary();
    let has_cached = session
        .active_account_session()
        .is_some_and(|s| session.has_cached_server_account(&s.server_url, &s.user.user_id));
    Ok(json!({
        "signedIn": summary.signed_in,
        "viewingCloud": summary.viewing_cloud,
        "hasCachedSession": has_cached,
        "serverUrl": summary.server_url,
        "deviceName": summary.device_name,
        "username": summary.username,
        "email": summary.email,
        "displayName": summary.display_name,
        "activeLocalProfileId": summary.active_local_profile_id,
        "activeLocalProfileName": summary.active_local_profile_name,
        "pendingChanges": summary.pending_changes,
        "cloudPendingChanges": session.cloud_pending_changes_count(),
        "lastSyncAtMs": summary.last_sync_at_ms,
        "lastError": summary.last_error,
        "syncTheme": session.is_sync_theme_enabled(),
        "syncToolbarPosition": session.is_sync_toolbar_position_enabled(),
    }))
}

fn cmd_sync_set_server_url(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetServerUrlParams = parse_params(id, params)?;
    let normalized = session
        .set_server_url_preference(&p.url)
        .map_err(|reason| invalid(id, reason))?;
    Ok(json!({ "serverUrl": normalized }))
}

fn cmd_sync_set_preference_sync(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetPreferenceSyncParams = parse_params(id, params)?;
    if p.sync_theme.is_none() && p.sync_toolbar_position.is_none() {
        return Err(invalid(
            id,
            "requires at least one of `sync_theme` or `sync_toolbar_position`",
        ));
    }
    session.set_preference_sync_options(p.sync_theme, p.sync_toolbar_position);
    Ok(json!({
        "syncTheme": session.is_sync_theme_enabled(),
        "syncToolbarPosition": session.is_sync_toolbar_position_enabled(),
    }))
}

fn cmd_sync_sign_out(session: &mut Session) -> Result<Value, EngineError> {
    let has_saved_local_accounts = session.sign_out_from_server_session();
    let summary = session.sync_status_summary();
    Ok(json!({
        "signedIn": summary.signed_in,
        "hasSavedLocalAccounts": has_saved_local_accounts,
        "notebookCount": session.notebooks.len(),
    }))
}

#[derive(Deserialize)]
struct ForgetServerAccountParams {
    #[serde(alias = "serverUrl")]
    server_url: String,
    #[serde(alias = "userId")]
    user_id: String,
}

fn cmd_profile_forget_server_account(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: ForgetServerAccountParams = parse_params(id, params)?;
    let forgotten = session
        .forget_server_account(&p.server_url, &p.user_id)
        .map_err(|reason| invalid(id, reason))?;
    Ok(json!({
        "forgotten": forgotten,
        "rememberedCount": session.remembered_server_accounts().len(),
    }))
}

#[derive(Deserialize)]
struct FirstAccessNicknameParams {
    nickname: String,
}

fn cmd_profile_complete_first_access(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: FirstAccessNicknameParams = parse_params(id, params)?;
    let prof = session
        .complete_first_access_nickname(&p.nickname)
        .map_err(|reason| invalid(id, reason))?;
    Ok(json!({
        "localProfileId": prof.local_profile_id,
        "nickname": prof.nickname,
        "needsInitialNickname": session.needs_initial_nickname(),
    }))
}

fn cmd_profile_dismiss_welcome_banner(session: &mut Session) -> Result<Value, EngineError> {
    session.dismiss_welcome_banner();
    Ok(json!({
        "welcomeBannerSeen": !session.should_show_welcome_banner(),
        "welcomeBannerSeenVersion": session.welcome_banner_seen_version(),
        "welcomeBannerSeenRevision": session.welcome_banner_seen_revision(),
        "needsInitialNickname": session.needs_initial_nickname(),
    }))
}

fn cmd_profile_dismiss_first_notebook_data_notice(
    session: &mut Session,
) -> Result<Value, EngineError> {
    session.dismiss_first_notebook_data_notice();
    Ok(json!({
        "firstNotebookDataNoticeSeen": !session.should_show_first_notebook_data_notice(),
        "firstNotebookDataNoticeSeenVersion": session.first_notebook_data_notice_seen_version(),
        "firstNotebookDataNoticeSeenRevision": session.first_notebook_data_notice_seen_revision(),
    }))
}

fn cmd_profile_dismiss_infinite_theme_notice(session: &mut Session) -> Result<Value, EngineError> {
    session.dismiss_infinite_theme_notice();
    Ok(json!({
        "infiniteThemeNoticeSeen": !session.should_show_infinite_theme_notice(),
        "infiniteThemeNoticeSeenVersion": session.infinite_theme_notice_seen_version(),
        "infiniteThemeNoticeSeenRevision": session.infinite_theme_notice_seen_revision(),
    }))
}

fn cmd_package_export(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SaveOrExportParams = parse_optional_params(id, params)?;
    let bytes = session.export_package_bytes()?;
    if p.in_memory == Some(true) {
        return Ok(json!({
            "bytes": bytes.len(),
            "notebooks": session.notebooks.len(),
            "trashed": session.trashed_notebooks.len(),
        }));
    }
    let written = write_export_bytes(id, p.path.as_deref(), &bytes)?;
    session.last_export_status = Some(format!("Saved complete package to `{written}`."));
    Ok(json!({
        "path": written,
        "bytes": bytes.len(),
        "notebooks": session.notebooks.len(),
        "trashed": session.trashed_notebooks.len(),
    }))
}

#[derive(Deserialize)]
struct ImportPackageParams {
    path: String,
}

fn cmd_package_import(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: ImportPackageParams = parse_params(id, params)?;
    let clean = sanitize_io_path(id, &p.path)?;
    let raw = std::fs::read(&clean)
        .map_err(|err| invalid(id, format!("failed to read package file: {err}")))?;
    let summary = session.import_package_bytes(&raw)?;
    Ok(json!({
        "importedNotebooks": summary.imported_notebooks,
        "updatedNotebooks": summary.updated_notebooks,
        "skippedNotebooks": summary.skipped_notebooks,
        "importedTrashed": summary.imported_trashed,
        "sourceName": summary.source_name,
    }))
}

#[derive(Deserialize)]
struct CreateProfileParams {
    nickname: String,
    #[serde(default, alias = "switchNow")]
    switch_now: bool,
}

fn cmd_profile_create(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: CreateProfileParams = parse_params(id, params)?;
    let created = session
        .create_local_profile(&p.nickname, p.switch_now)
        .map_err(|reason| invalid(id, reason))?;
    Ok(json!({
        "localProfileId": created.local_profile_id,
        "nickname": created.nickname,
    }))
}

#[derive(Deserialize)]
struct RenameProfileParams {
    #[serde(alias = "profileId")]
    profile_id: String,
    nickname: String,
}

fn cmd_profile_rename(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: RenameProfileParams = parse_params(id, params)?;
    session
        .rename_local_profile(&p.profile_id, &p.nickname)
        .map_err(|reason| invalid(id, reason))?;
    Ok(json!({ "profileId": p.profile_id }))
}

#[derive(Deserialize)]
struct SwitchWorkspaceParams {
    #[serde(default)]
    target: Option<String>,
    #[serde(default, alias = "profileId")]
    profile_id: Option<String>,
    #[serde(default, alias = "serverUrl")]
    server_url: Option<String>,
    #[serde(default, alias = "userId")]
    user_id: Option<String>,
}

fn cmd_profile_switch(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SwitchWorkspaceParams = parse_params(id, params)?;
    let effective_target = match p.target.as_deref() {
        Some(t) => t,
        None if p.profile_id.is_some() => "local",
        None if p.user_id.is_some() => "cloud",
        None => return Err(invalid(id, "target must be `local` or `cloud`")),
    };
    match effective_target {
        "local" => {
            let pid = p
                .profile_id
                .ok_or_else(|| invalid(id, "provide `profile_id` when switching local profiles"))?;
            session
                .switch_to_local_profile(&pid)
                .map_err(|reason| invalid(id, reason))?;
        }
        "cloud" => {
            let uid = p.user_id.ok_or_else(|| {
                invalid(
                    id,
                    "provide `user_id` when switching cached server accounts",
                )
            })?;
            let url = p
                .server_url
                .unwrap_or_else(|| session.server_url().to_string());
            session
                .switch_to_cached_server_account(&url, &uid)
                .map_err(|reason| invalid(id, reason))?;
        }
        _ => return Err(invalid(id, "target must be `local` or `cloud`")),
    }
    Ok(json!({
        "viewingCloud": session.is_viewing_cloud(),
        "notebookCount": session.notebooks.len(),
    }))
}

#[derive(Deserialize)]
struct DeleteProfileParams {
    #[serde(alias = "profileId")]
    profile_id: String,
}

fn cmd_profile_delete(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: DeleteProfileParams = parse_params(id, params)?;
    session
        .delete_local_profile(&p.profile_id)
        .map_err(|reason| invalid(id, reason))?;
    Ok(json!({ "deletedProfileId": p.profile_id }))
}

#[derive(Deserialize)]
struct SetStartupPickerParams {
    #[serde(alias = "skipOnStartup", alias = "skip_account_picker_on_startup")]
    skip: bool,
}

fn cmd_profile_set_startup_picker(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetStartupPickerParams = parse_params(id, params)?;
    session.set_skip_account_picker_on_startup(p.skip);
    Ok(json!({
        "skipAccountPickerOnStartup": session.skip_account_picker_on_startup(),
    }))
}

#[derive(Deserialize)]
struct RecognizeShapeParams {
    stroke_id: Option<StrokeId>,
    #[serde(default)]
    samples: Option<Vec<StrokeSample>>,
    color: Option<Color>,
    width: Option<f32>,
    include_line: Option<bool>,
    replace_stroke: Option<bool>,
}

fn cmd_stroke_recognize_shape(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: RecognizeShapeParams = parse_params(id, params)?;
    if let Some(ref raw_samples) = p.samples
        && raw_samples.len() > MAX_COMMAND_POINTS
    {
        return Err(invalid(id, "samples exceed maximum point count"));
    }
    if p.width.is_some_and(|w| !w.is_finite() || w <= 0.0) {
        return Err(invalid(id, "width must be finite and positive"));
    }

    let (samples, fallback_color, fallback_width, fallback_is_highlighter, found_stroke_id) =
        if let Some(sid) = p.stroke_id {
            let Some(stroke) = session.doc.strokes.iter().find(|s| s.id == sid) else {
                return Err(invalid(id, "stroke does not exist on the active page"));
            };
            let fallback_color = crate::effective_recognized_shape_color(&stroke.pen);
            let fallback_width =
                crate::effective_recognized_shape_width(&stroke.pen, &stroke.smoothed_points);
            let geom_samples = if stroke.raw_points.len() >= 6 {
                stroke.raw_points.as_ref().clone()
            } else {
                stroke.smoothed_points.as_ref().clone()
            };
            (
                geom_samples,
                fallback_color,
                fallback_width,
                stroke.pen.kind == PenKind::Highlighter,
                Some(sid),
            )
        } else if let Some(s) = p.samples {
            (
                s.into_iter().map(|pt| pt.sanitized()).collect(),
                session.active_pen().color,
                session.active_pen().size,
                false,
                None,
            )
        } else {
            return Err(invalid(id, "requires either `stroke_id` or `samples`"));
        };

    let color = p.color.unwrap_or(fallback_color).sanitized();
    let width = p.width.unwrap_or(fallback_width);
    let include_line = p.include_line.unwrap_or(false);
    let Some(mut shape) = recognize_drawn_shape(&samples, color, width, include_line) else {
        return Ok(json!({ "recognized": false }));
    };
    shape.is_highlighter = fallback_is_highlighter;

    if p.replace_stroke.unwrap_or(true)
        && let Some(sid) = found_stroke_id
    {
        if session.doc.shapes.len() >= MAX_PAGE_SHAPES {
            return Err(invalid(id, "active page shape limit reached"));
        }
        let before = Arc::clone(&session.doc);
        let mut next = (*session.doc).clone();
        let replaced_z = next.strokes.iter().find(|s| s.id == sid).map(|s| s.z_order);
        let replaced_group = next
            .strokes
            .iter()
            .find(|s| s.id == sid)
            .map_or(0, |s| s.group_id);
        next.strokes.retain(|s| s.id != sid);
        let mut shape = shape;
        shape.group_id = replaced_group;
        shape.z_order = replaced_z
            .filter(|&z| z > 0)
            .unwrap_or_else(|| next.alloc_z_order());
        let shape_index = next.shapes.len();
        next.shapes.push(Arc::new(shape.clone()));
        next.sync_active_to_pages();
        session.history.record("Recognize Shape", before);
        session.doc = Arc::new(next);
        session.mark_active_dirty();
        session.bump_revision();
        return Ok(json!({
            "recognized": true,
            "shape": shape,
            "shape_index": shape_index,
        }));
    }

    Ok(json!({
        "recognized": true,
        "shape": shape,
    }))
}

#[derive(Deserialize)]
struct ScribbleEraseParams {
    samples: Vec<StrokeSample>,
    kind: Option<PenKind>,
    size: Option<f32>,
    zoom: Option<f32>,
}

fn cmd_stroke_scribble_erase(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: ScribbleEraseParams = parse_params(id, params)?;
    if p.samples.is_empty() {
        return Err(invalid(id, "samples must not be empty"));
    }
    if p.samples.len() > MAX_COMMAND_POINTS {
        return Err(invalid(id, "samples exceed maximum point count"));
    }
    if p.size.is_some_and(|s| !s.is_finite() || s <= 0.0) {
        return Err(invalid(id, "size must be finite and positive"));
    }
    if p.zoom.is_some_and(|z| !z.is_finite() || z <= 0.0) {
        return Err(invalid(id, "zoom must be finite and positive"));
    }

    let kind = p.kind.unwrap_or_else(|| session.active_pen_kind());
    let size = p.size.unwrap_or_else(|| session.pen(kind).size);
    let zoom = p.zoom.unwrap_or(session.zoom);
    let clean_samples: Vec<StrokeSample> = p.samples.into_iter().map(|s| s.sanitized()).collect();

    let Some(plan) = evaluate_scribble_erase(
        &clean_samples,
        kind,
        size,
        zoom,
        &session.doc.strokes,
        &session.doc.shapes,
    ) else {
        return Ok(json!({
            "erased": false,
            "erasedStrokeIds": [],
            "erasedShapeIndices": [],
            "strokeCount": session.doc.strokes.len(),
            "shapeCount": session.doc.shapes.len(),
        }));
    };

    let Some(erased) = session.apply_scribble_erase_plan(plan) else {
        return Ok(json!({
            "erased": false,
            "erasedStrokeIds": [],
            "erasedShapeIndices": [],
            "strokeCount": session.doc.strokes.len(),
            "shapeCount": session.doc.shapes.len(),
        }));
    };

    Ok(json!({
        "erased": true,
        "erasedStrokeIds": erased.stroke_ids,
        "erasedShapeIndices": erased.shape_indices,
        "strokeCount": session.doc.strokes.len(),
        "shapeCount": session.doc.shapes.len(),
    }))
}

#[derive(Deserialize)]
struct ToggleCheckboxParams {
    index: usize,
    paragraph_index: usize,
}

fn cmd_text_toggle_checkbox(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: ToggleCheckboxParams = parse_params(id, params)?;
    let Some(current) = session.doc.texts.get(p.index) else {
        return Err(invalid(id, "text item does not exist on the active page"));
    };
    let mut updated = current.as_ref().clone();
    if !updated.toggle_checkbox_at_paragraph(p.paragraph_index) {
        return Err(invalid(
            id,
            "target paragraph does not contain a checkbox item",
        ));
    }
    updated = updated.sanitized();

    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    if let Some(slot) = next.texts.get_mut(p.index) {
        *slot = Arc::new(updated.clone());
    }
    next.sync_active_to_pages();
    session.history.record("Toggle Checkbox", before);
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();
    Ok(json!({ "textIndex": p.index, "text": updated.text }))
}

struct ValidatedSelectionIds {
    stroke_ids: Vec<StrokeId>,
    shape_indices: Vec<usize>,
    text_indices: Vec<usize>,
    image_indices: Vec<usize>,
}

fn validate_targets_list(
    doc: &Document,
    id: &str,
    targets: &[TransformTarget],
) -> Result<ValidatedSelectionIds, EngineError> {
    if targets.is_empty() || targets.len() > 8192 {
        return Err(invalid(
            id,
            "selection must contain between 1 and 8192 objects",
        ));
    }
    let stroke_set: HashSet<StrokeId> = doc.strokes.iter().map(|s| s.id).collect();
    let mut seen = HashSet::with_capacity(targets.len());
    let mut out = ValidatedSelectionIds {
        stroke_ids: Vec::new(),
        shape_indices: Vec::new(),
        text_indices: Vec::new(),
        image_indices: Vec::new(),
    };
    for &t in targets {
        if !seen.insert(t) {
            return Err(invalid(id, "selection contains a duplicate object"));
        }
        match t {
            TransformTarget::Stroke { id: sid } if stroke_set.contains(&sid) => {
                out.stroke_ids.push(sid);
            }
            TransformTarget::Shape { index } if index < doc.shapes.len() => {
                out.shape_indices.push(index);
            }
            TransformTarget::Text { index } if index < doc.texts.len() => {
                out.text_indices.push(index);
            }
            TransformTarget::Image { index } if index < doc.images.len() => {
                out.image_indices.push(index);
            }
            _ => {
                return Err(invalid(
                    id,
                    "a selected object no longer exists on the active page",
                ));
            }
        }
    }
    Ok(out)
}

fn set_selected_group_id(next: &mut Document, sel: &ValidatedSelectionIds, group_id: u64) -> usize {
    let stroke_ids: HashSet<StrokeId> = sel.stroke_ids.iter().copied().collect();
    let shape_indices: HashSet<usize> = sel.shape_indices.iter().copied().collect();
    let text_indices: HashSet<usize> = sel.text_indices.iter().copied().collect();
    let image_indices: HashSet<usize> = sel.image_indices.iter().copied().collect();
    let mut changed = 0_usize;

    for item in &mut next.strokes {
        if stroke_ids.contains(&item.id) {
            let item = Arc::make_mut(item);
            if item.group_id != group_id {
                item.group_id = group_id;
                changed += 1;
            }
        }
    }
    for (index, item) in next.shapes.iter_mut().enumerate() {
        if shape_indices.contains(&index) {
            let item = Arc::make_mut(item);
            if item.group_id != group_id {
                item.group_id = group_id;
                changed += 1;
            }
        }
    }
    for (index, item) in next.texts.iter_mut().enumerate() {
        if text_indices.contains(&index) {
            let item = Arc::make_mut(item);
            if item.group_id != group_id {
                item.group_id = group_id;
                changed += 1;
            }
        }
    }
    for (index, item) in next.images.iter_mut().enumerate() {
        if image_indices.contains(&index) {
            let item = Arc::make_mut(item);
            if item.group_id != group_id {
                item.group_id = group_id;
                changed += 1;
            }
        }
    }
    changed
}

fn cmd_group_selection(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: DeleteSelectionParams = parse_params(id, params)?;
    if p.targets.len() < 2 {
        return Err(invalid(id, "select at least two objects to create a group"));
    }
    let sel = validate_targets_list(&session.doc, id, &p.targets)?;
    let group_id = session.doc.alloc_group_id();
    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let changed = set_selected_group_id(&mut next, &sel, group_id);
    if changed == 0 {
        return Err(invalid(id, "selection could not be grouped"));
    }
    next.sync_active_to_pages();
    session.history.record("Group Selection", before);
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();
    Ok(json!({ "group_id": group_id, "objectCount": changed }))
}

fn cmd_ungroup_selection(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: DeleteSelectionParams = parse_params(id, params)?;
    let sel = validate_targets_list(&session.doc, id, &p.targets)?;
    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let changed = set_selected_group_id(&mut next, &sel, 0);
    if changed == 0 {
        return Err(invalid(id, "selection does not contain a grouped object"));
    }
    next.sync_active_to_pages();
    session.history.record("Ungroup Selection", before);
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();
    Ok(json!({ "group_id": 0, "objectCount": changed }))
}

fn expand_bbox_with_pt(bounds: &mut (f64, f64, f64, f64), has_pt: &mut bool, x: f64, y: f64) {
    if !x.is_finite() || !y.is_finite() {
        return;
    }
    if !*has_pt {
        *bounds = (x, y, x, y);
        *has_pt = true;
    } else {
        bounds.0 = bounds.0.min(x);
        bounds.1 = bounds.1.min(y);
        bounds.2 = bounds.2.max(x);
        bounds.3 = bounds.3.max(y);
    }
}

fn build_clipboard_from_selection(
    doc: &Document,
    sel: &ValidatedSelectionIds,
) -> PageSelectionClipboard {
    let mut bounds = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    let mut has_pt = false;
    let stroke_map: HashMap<StrokeId, &InkStroke> =
        doc.strokes.iter().map(|s| (s.id, s.as_ref())).collect();

    let mut raw_strokes = Vec::with_capacity(sel.stroke_ids.len());
    for &sid in &sel.stroke_ids {
        if let Some(&st) = stroke_map.get(&sid) {
            let clean = st.sanitized();
            for p in clean.smoothed_points.iter() {
                expand_bbox_with_pt(&mut bounds, &mut has_pt, p.x, p.y);
            }
            raw_strokes.push(clean);
        }
    }

    let mut raw_shapes = Vec::with_capacity(sel.shape_indices.len());
    for &idx in &sel.shape_indices {
        if let Some(sh) = doc.shapes.get(idx) {
            let clean = sh.sanitized();
            for (seg_pts, _) in clean.path_segments() {
                for p in seg_pts {
                    expand_bbox_with_pt(&mut bounds, &mut has_pt, p.x, p.y);
                }
            }
            raw_shapes.push(clean);
        }
    }

    let mut raw_texts = Vec::with_capacity(sel.text_indices.len());
    for &idx in &sel.text_indices {
        if let Some(tx) = doc.texts.get(idx) {
            let clean = tx.sanitized();
            let est_w = f64::from(clean.effective_max_width(doc.width)).min(360.0);
            let lines = clean.text.split('\n').count().max(1) as f64;
            let est_h = lines * f64::from(clean.size * clean.line_spacing);
            expand_bbox_with_pt(&mut bounds, &mut has_pt, clean.x, clean.y);
            expand_bbox_with_pt(&mut bounds, &mut has_pt, clean.x + est_w, clean.y + est_h);
            raw_texts.push(clean);
        }
    }

    let mut raw_images = Vec::with_capacity(sel.image_indices.len());
    for &idx in &sel.image_indices {
        if let Some(im) = doc.images.get(idx) {
            let clean = im.sanitized();
            for corner in clean.corners() {
                expand_bbox_with_pt(&mut bounds, &mut has_pt, corner.x, corner.y);
            }
            raw_images.push(clean);
        }
    }

    let (ox, oy, max_x, max_y) = if has_pt {
        bounds
    } else {
        (0.0, 0.0, 120.0, 120.0)
    };
    let shift_stroke = |st: &InkStroke| -> InkStroke {
        let shift_pts = |pts: &[StrokeSample]| -> Vec<StrokeSample> {
            pts.iter()
                .map(|s| StrokeSample {
                    x: s.x - ox,
                    y: s.y - oy,
                    ..*s
                })
                .collect()
        };
        InkStroke::new(
            st.id,
            st.pen.clone(),
            shift_pts(st.raw_points.as_slice()),
            shift_pts(st.smoothed_points.as_slice()),
        )
        .with_z_order(st.z_order)
        .with_group_id(st.group_id)
    };
    let strokes = raw_strokes.iter().map(shift_stroke).collect();
    let shapes = raw_shapes
        .into_iter()
        .map(|mut s| {
            s.x1 -= ox;
            s.y1 -= oy;
            s.x2 -= ox;
            s.y2 -= oy;
            for pt in &mut s.points {
                pt.x -= ox;
                pt.y -= oy;
            }
            s.sanitized()
        })
        .collect();
    let texts = raw_texts
        .into_iter()
        .map(|mut t| {
            t.x -= ox;
            t.y -= oy;
            t.sanitized()
        })
        .collect();
    let images = raw_images
        .into_iter()
        .map(|mut im| {
            im.x -= ox;
            im.y -= oy;
            im.sanitized()
        })
        .collect();

    PageSelectionClipboard {
        origin_x: ox,
        origin_y: oy,
        width: (max_x - ox).max(8.0),
        height: (max_y - oy).max(8.0),
        strokes,
        shapes,
        texts,
        images,
    }
}

struct StampedResult {
    stroke_ids: Vec<StrokeId>,
    shape_indices: Vec<usize>,
    text_indices: Vec<usize>,
    image_indices: Vec<usize>,
}

fn stamp_clipboard_onto_doc(
    next: &mut Document,
    bundle: &PageSelectionClipboard,
    dst_x: f64,
    dst_y: f64,
    scale: f64,
    id: &str,
) -> Result<StampedResult, EngineError> {
    if !dst_x.is_finite() || !dst_y.is_finite() || !scale.is_finite() || scale <= 0.0 {
        return Err(invalid(id, "stamp position and scale must be finite"));
    }
    let scale = scale.clamp(0.1, 10.0);
    if next.shapes.len().saturating_add(bundle.shapes.len()) > MAX_PAGE_SHAPES {
        return Err(invalid(id, "active page shape limit reached"));
    }
    if next.texts.len().saturating_add(bundle.texts.len()) > MAX_PAGE_TEXT_ITEMS {
        return Err(invalid(id, "active page text item limit reached"));
    }
    if next.images.len().saturating_add(bundle.images.len()) > MAX_PAGE_IMAGES {
        return Err(invalid(id, "active page image limit reached"));
    }
    let existing_image_bytes: usize = next
        .images
        .iter()
        .map(|image| image.payload_byte_len())
        .sum();
    let added_image_bytes: usize = bundle
        .images
        .iter()
        .map(|image| image.payload_byte_len())
        .sum();
    if existing_image_bytes.saturating_add(added_image_bytes) > MAX_PAGE_IMAGE_BYTES {
        return Err(invalid(id, "active page total image payload limit reached"));
    }
    let existing_chars: usize = next.texts.iter().map(|t| t.text.chars().count()).sum();
    let added_chars: usize = bundle.texts.iter().map(|t| t.text.chars().count()).sum();
    if existing_chars.saturating_add(added_chars) > MAX_PAGE_TEXT_CHARS {
        return Err(invalid(id, "active page text character limit reached"));
    }

    let mut old_group_ids: Vec<u64> = bundle
        .strokes
        .iter()
        .map(|item| item.group_id)
        .chain(bundle.shapes.iter().map(|item| item.group_id))
        .chain(bundle.texts.iter().map(|item| item.group_id))
        .chain(bundle.images.iter().map(|item| item.group_id))
        .filter(|group_id| *group_id > 0)
        .collect();
    old_group_ids.sort_unstable();
    old_group_ids.dedup();
    let new_group_ids = next.alloc_group_ids(old_group_ids.len());
    let mut group_remap = HashMap::with_capacity(old_group_ids.len());
    for (old_group_id, new_group_id) in old_group_ids.into_iter().zip(new_group_ids) {
        group_remap.insert(old_group_id, new_group_id);
    }
    let remap_group = |old_group_id: u64| {
        if old_group_id == 0 {
            0
        } else {
            group_remap.get(&old_group_id).copied().unwrap_or(0)
        }
    };

    let mut out = StampedResult {
        stroke_ids: Vec::with_capacity(bundle.strokes.len()),
        shape_indices: Vec::with_capacity(bundle.shapes.len()),
        text_indices: Vec::with_capacity(bundle.texts.len()),
        image_indices: Vec::with_capacity(bundle.images.len()),
    };

    #[derive(Clone, Copy)]
    enum BundleSlot {
        Stroke(usize),
        Shape(usize),
        Text(usize),
        Image(usize),
    }

    let mut ranked_slots: Vec<(papercraft_doc::LayerPaintRank, BundleSlot)> = Vec::with_capacity(
        bundle.strokes.len() + bundle.shapes.len() + bundle.texts.len() + bundle.images.len(),
    );
    for (idx, st) in bundle.strokes.iter().enumerate() {
        let kind = if st.pen.kind == PenKind::Highlighter {
            papercraft_doc::LayerElementKind::Highlighter
        } else {
            papercraft_doc::LayerElementKind::Ink
        };
        ranked_slots.push((
            papercraft_doc::element_layer_rank(kind, st.z_order, idx),
            BundleSlot::Stroke(idx),
        ));
    }
    for (idx, sh) in bundle.shapes.iter().enumerate() {
        let kind = if sh.is_highlighter {
            papercraft_doc::LayerElementKind::Highlighter
        } else {
            papercraft_doc::LayerElementKind::Shape
        };
        ranked_slots.push((
            papercraft_doc::element_layer_rank(kind, sh.z_order, idx),
            BundleSlot::Shape(idx),
        ));
    }
    for (idx, tx) in bundle.texts.iter().enumerate() {
        ranked_slots.push((
            papercraft_doc::element_layer_rank(
                papercraft_doc::LayerElementKind::Text,
                tx.z_order,
                idx,
            ),
            BundleSlot::Text(idx),
        ));
    }
    for (idx, im) in bundle.images.iter().enumerate() {
        ranked_slots.push((
            papercraft_doc::element_layer_rank(
                papercraft_doc::LayerElementKind::Image,
                im.z_order,
                idx,
            ),
            BundleSlot::Image(idx),
        ));
    }
    ranked_slots.sort_unstable_by_key(|a| a.0);

    let base_z = next.max_z_order_on_page();
    let mut stroke_z = vec![0_u64; bundle.strokes.len()];
    let mut shape_z = vec![0_u64; bundle.shapes.len()];
    let mut text_z = vec![0_u64; bundle.texts.len()];
    let mut image_z = vec![0_u64; bundle.images.len()];
    for (offset, (_, slot)) in ranked_slots.into_iter().enumerate() {
        let z = base_z.saturating_add(offset as u64 + 1).max(1);
        match slot {
            BundleSlot::Stroke(i) => stroke_z[i] = z,
            BundleSlot::Shape(i) => shape_z[i] = z,
            BundleSlot::Text(i) => text_z[i] = z,
            BundleSlot::Image(i) => image_z[i] = z,
        }
    }

    for (idx, st) in bundle.strokes.iter().enumerate() {
        let new_id = next.alloc_stroke_id();
        let xform = |pts: &[StrokeSample]| -> Vec<StrokeSample> {
            pts.iter()
                .map(|s| StrokeSample {
                    x: dst_x + s.x * scale,
                    y: dst_y + s.y * scale,
                    ..*s
                })
                .collect()
        };
        let mut pen = st.pen.clone();
        pen.size = (f64::from(pen.size) * scale) as f32;
        let stroke = InkStroke::new(
            new_id,
            pen.sanitized(),
            xform(st.raw_points.as_slice()),
            xform(st.smoothed_points.as_slice()),
        )
        .with_z_order(stroke_z[idx])
        .with_group_id(remap_group(st.group_id));
        next.strokes.push(Arc::new(stroke));
        out.stroke_ids.push(new_id);
    }

    for (b_idx, sh) in bundle.shapes.iter().enumerate() {
        let mut shape = sh.clone();
        shape.x1 = dst_x + shape.x1 * scale;
        shape.y1 = dst_y + shape.y1 * scale;
        shape.x2 = dst_x + shape.x2 * scale;
        shape.y2 = dst_y + shape.y2 * scale;
        for pt in &mut shape.points {
            pt.x = dst_x + pt.x * scale;
            pt.y = dst_y + pt.y * scale;
        }
        shape.width = (f64::from(shape.width) * scale) as f32;
        shape.curve *= scale;
        shape.z_order = shape_z[b_idx];
        shape.group_id = remap_group(shape.group_id);
        let idx = next.shapes.len();
        next.shapes.push(Arc::new(shape.sanitized()));
        out.shape_indices.push(idx);
    }

    for (b_idx, tx) in bundle.texts.iter().enumerate() {
        let mut text = tx.clone();
        text.x = dst_x + text.x * scale;
        text.y = dst_y + text.y * scale;
        text.size = (f64::from(text.size) * scale).clamp(6.0, 120.0) as f32;
        text.max_width = text.max_width.map(|w| (f64::from(w) * scale) as f32);
        text.z_order = text_z[b_idx];
        text.group_id = remap_group(text.group_id);
        let idx = next.texts.len();
        next.texts.push(Arc::new(text.sanitized()));
        out.text_indices.push(idx);
    }

    for (b_idx, im) in bundle.images.iter().enumerate() {
        let mut img = im.clone();
        img.x = dst_x + img.x * scale;
        img.y = dst_y + img.y * scale;
        img.width = (img.width * scale).max(16.0);
        img.height = (img.height * scale).max(16.0);
        img.z_order = image_z[b_idx];
        img.group_id = remap_group(img.group_id);
        let idx = next.images.len();
        next.images.push(Arc::new(img.sanitized()));
        out.image_indices.push(idx);
    }

    Ok(out)
}

#[derive(Deserialize)]
struct CopySelectionParams {
    targets: Vec<TransformTarget>,
    cut: Option<bool>,
}

fn cmd_selection_copy(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: CopySelectionParams = parse_params(id, params)?;
    let sel = validate_targets_list(&session.doc, id, &p.targets)?;
    let clip = build_clipboard_from_selection(&session.doc, &sel);
    let counts = (
        clip.strokes.len(),
        clip.shapes.len(),
        clip.texts.len(),
        clip.images.len(),
    );
    session.clipboard = Some(clip);

    let do_cut = p.cut.unwrap_or(false);
    if do_cut {
        let before = Arc::clone(&session.doc);
        let mut next = (*session.doc).clone();
        let stroke_set: HashSet<StrokeId> = sel.stroke_ids.into_iter().collect();
        if !stroke_set.is_empty() {
            next.strokes.retain(|s| !stroke_set.contains(&s.id));
        }
        let mut shape_indices = sel.shape_indices;
        shape_indices.sort_unstable_by(|a, b| b.cmp(a));
        for idx in shape_indices {
            next.shapes.remove(idx);
        }
        let mut text_indices = sel.text_indices;
        text_indices.sort_unstable_by(|a, b| b.cmp(a));
        for idx in text_indices {
            next.texts.remove(idx);
        }
        let mut image_indices = sel.image_indices;
        image_indices.sort_unstable_by(|a, b| b.cmp(a));
        for idx in image_indices {
            next.images.remove(idx);
        }
        next.sync_active_to_pages();
        session.history.record("Cut Selection", before);
        session.doc = Arc::new(next);
        session.mark_active_dirty();
        session.bump_revision();
    }

    Ok(json!({
        "cut": do_cut,
        "copied": {
            "strokes": counts.0,
            "shapes": counts.1,
            "texts": counts.2,
            "images": counts.3,
        }
    }))
}

#[derive(Deserialize)]
struct PasteSelectionParams {
    target_x: Option<f64>,
    target_y: Option<f64>,
    offset_x: Option<f64>,
    offset_y: Option<f64>,
}

fn cmd_selection_paste(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: PasteSelectionParams = parse_params(id, params)?;
    let Some(clip) = session.clipboard.clone() else {
        return Err(invalid(id, "workspace selection clipboard is empty"));
    };
    if clip.is_empty() {
        return Err(invalid(id, "workspace selection clipboard is empty"));
    }
    if p.target_x.is_some_and(|v| !v.is_finite())
        || p.target_y.is_some_and(|v| !v.is_finite())
        || p.offset_x.is_some_and(|v| !v.is_finite())
        || p.offset_y.is_some_and(|v| !v.is_finite())
    {
        return Err(invalid(id, "paste coordinates must be finite"));
    }

    let dst_x = p
        .target_x
        .unwrap_or_else(|| clip.origin_x + p.offset_x.unwrap_or(28.0));
    let dst_y = p
        .target_y
        .unwrap_or_else(|| clip.origin_y + p.offset_y.unwrap_or(28.0));

    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let res = stamp_clipboard_onto_doc(&mut next, &clip, dst_x, dst_y, 1.0, id)?;
    next.sync_active_to_pages();
    session.history.record("Paste Selection", before);
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();

    Ok(json!({
        "stroke_ids": res.stroke_ids.iter().map(|s| s.0).collect::<Vec<_>>(),
        "shape_indices": res.shape_indices,
        "text_indices": res.text_indices,
        "image_indices": res.image_indices,
    }))
}

#[derive(Deserialize)]
struct DuplicateSelectionParams {
    targets: Vec<TransformTarget>,
    offset_x: Option<f64>,
    offset_y: Option<f64>,
}

fn cmd_selection_duplicate(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: DuplicateSelectionParams = parse_params(id, params)?;
    if p.offset_x.is_some_and(|v| !v.is_finite()) || p.offset_y.is_some_and(|v| !v.is_finite()) {
        return Err(invalid(id, "duplicate offset must be finite"));
    }
    let sel = validate_targets_list(&session.doc, id, &p.targets)?;
    let bundle = build_clipboard_from_selection(&session.doc, &sel);
    let dst_x = bundle.origin_x + p.offset_x.unwrap_or(28.0);
    let dst_y = bundle.origin_y + p.offset_y.unwrap_or(28.0);

    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let res = stamp_clipboard_onto_doc(&mut next, &bundle, dst_x, dst_y, 1.0, id)?;
    next.sync_active_to_pages();
    session.history.record("Duplicate Selection", before);
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();

    Ok(json!({
        "stroke_ids": res.stroke_ids.iter().map(|s| s.0).collect::<Vec<_>>(),
        "shape_indices": res.shape_indices,
        "text_indices": res.text_indices,
        "image_indices": res.image_indices,
    }))
}

#[derive(Deserialize)]
struct SaveElementParams {
    #[serde(default)]
    name: Option<String>,
    targets: Vec<TransformTarget>,
    #[serde(default)]
    folder_path: Option<String>,
}

fn build_saved_element_from_targets(
    doc: &Document,
    cmd_id: &str,
    element_id: String,
    name: Option<&str>,
    targets: &[TransformTarget],
) -> Result<SavedElement, EngineError> {
    let sel = validate_targets_list(doc, cmd_id, targets)?;
    if sel.stroke_ids.len() > MAX_ELEMENT_STROKES
        || sel.shape_indices.len() > MAX_ELEMENT_SHAPES
        || sel.text_indices.len() > MAX_ELEMENT_TEXTS
        || sel.image_indices.len() > MAX_ELEMENT_IMAGES
    {
        return Err(invalid(
            cmd_id,
            "selection exceeds saved element object limit",
        ));
    }
    let bundle = build_clipboard_from_selection(doc, &sel);
    if bundle.strokes.is_empty()
        && bundle.shapes.is_empty()
        && bundle.texts.is_empty()
        && bundle.images.is_empty()
    {
        return Err(invalid(
            cmd_id,
            "select at least one stroke, shape, text item, or image to save an element",
        ));
    }
    let clean_name: String = name
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_ELEMENT_NAME_LEN)
        .collect::<String>()
        .trim()
        .to_string();
    let candidate = SavedElement {
        id: element_id,
        name: clean_name,
        built_in: false,
        width: bundle.width,
        height: bundle.height,
        strokes: bundle.strokes,
        shapes: bundle.shapes,
        texts: bundle.texts,
        images: bundle.images,
        folder_path: None,
        updated_at_ms: 0,
    };
    candidate
        .sanitized()
        .ok_or_else(|| invalid(cmd_id, "saved element cannot be empty"))
}

pub(crate) fn preview_element_from_targets(
    doc: &Document,
    targets: &[Value],
) -> Option<SavedElement> {
    if targets.is_empty() || targets.len() > 8192 {
        return None;
    }
    let parsed: Vec<TransformTarget> =
        serde_json::from_value(Value::Array(targets.to_vec())).ok()?;
    build_saved_element_from_targets(doc, "element.preview", String::new(), None, &parsed).ok()
}

const MAX_STUDIO_PREFS_JSON_BYTES: usize = 16 * 1024 * 1024;

fn validate_studio_prefs_storage(prefs: &UserStudioConfig, id: &str) -> Result<(), EngineError> {
    let serialized = serde_json::to_vec(&prefs.sanitized()).map_err(|err| {
        invalid(
            id,
            format!("failed to validate sticker library storage: {err}"),
        )
    })?;
    if serialized.len() > MAX_STUDIO_PREFS_JSON_BYTES {
        return Err(invalid(
            id,
            "sticker library exceeds the 16 MiB portable storage limit; delete unused stickers to free space",
        ));
    }
    Ok(())
}

fn store_saved_element(
    session: &mut Session,
    id: &str,
    clean_el: SavedElement,
) -> Result<usize, EngineError> {
    if session.prefs.saved_elements.len() >= MAX_SAVED_ELEMENTS {
        return Err(invalid(id, "saved elements limit reached"));
    }
    let mut next_prefs = session.prefs.clone();
    next_prefs.saved_elements.push(clean_el);
    next_prefs.sticker_folders = normalize_sticker_folders_and_elements(
        &next_prefs.sticker_folders,
        &mut next_prefs.saved_elements,
    );
    validate_studio_prefs_storage(&next_prefs, id)?;
    session.prefs = next_prefs;
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(session.prefs.saved_elements.len())
}

fn cmd_element_save(session: &mut Session, id: &str, params: &Value) -> Result<Value, EngineError> {
    let p: SaveElementParams = parse_params(id, params)?;
    let existing_ids: Vec<&str> = session
        .prefs
        .saved_elements
        .iter()
        .map(|el| el.id.as_str())
        .collect();
    let new_id = allocate_unique_id(&existing_ids, None, "el");
    let mut clean_el =
        build_saved_element_from_targets(&session.doc, id, new_id, p.name.as_deref(), &p.targets)?;
    clean_el.folder_path = p
        .folder_path
        .as_deref()
        .map(sanitize_folder_path)
        .filter(|path| !path.is_empty());
    clean_el.updated_at_ms = papercraft_sync_protocol::now_unix_ms();
    let count = store_saved_element(session, id, clean_el.clone())?;
    Ok(json!({
        "element": clean_el,
        "count": count,
    }))
}

#[derive(Deserialize)]
struct PlaceElementParams {
    id: String,
    x: Option<f64>,
    y: Option<f64>,
    scale: Option<f64>,
}

fn cmd_element_place(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: PlaceElementParams = parse_params(id, params)?;
    if p.x.is_some_and(|v| !v.is_finite())
        || p.y.is_some_and(|v| !v.is_finite())
        || p.scale.is_some_and(|v| !v.is_finite() || v <= 0.0)
    {
        return Err(invalid(
            id,
            "placement coordinates and scale must be finite",
        ));
    }
    let req_id = sanitize_preset_id(&p.id);
    let found = SavedElement::built_ins()
        .into_iter()
        .chain(session.prefs.saved_elements.iter().cloned())
        .find(|el| el.id == req_id)
        .ok_or_else(|| invalid(id, format!("unknown saved element `{}`", p.id)))?;

    let scale = p.scale.unwrap_or(1.0).clamp(0.2, 4.0);
    let page_w = f64::from(session.doc.width);
    let page_h = f64::from(session.doc.height);
    let center_x = p.x.unwrap_or(page_w * 0.5);
    let center_y = p.y.unwrap_or(page_h * 0.5);
    let dst_x = center_x - found.width * 0.5 * scale;
    let dst_y = center_y - found.height * 0.5 * scale;

    let bundle = PageSelectionClipboard {
        origin_x: dst_x,
        origin_y: dst_y,
        width: found.width * scale,
        height: found.height * scale,
        strokes: found.strokes,
        shapes: found.shapes,
        texts: found.texts,
        images: found.images,
    };

    let before = Arc::clone(&session.doc);
    let mut next = (*session.doc).clone();
    let res = stamp_clipboard_onto_doc(&mut next, &bundle, dst_x, dst_y, scale, id)?;
    next.sync_active_to_pages();
    session.history.record("Place Element", before);
    session.doc = Arc::new(next);
    session.mark_active_dirty();
    session.bump_revision();

    Ok(json!({
        "element_id": found.id,
        "stroke_ids": res.stroke_ids.iter().map(|s| s.0).collect::<Vec<_>>(),
        "shape_indices": res.shape_indices,
        "text_indices": res.text_indices,
        "image_indices": res.image_indices,
    }))
}

#[derive(Deserialize)]
struct DeleteElementParams {
    id: String,
}

fn cmd_element_delete(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: DeleteElementParams = parse_params(id, params)?;
    let req_id = sanitize_preset_id(&p.id);
    if SavedElement::built_ins().iter().any(|b| b.id == req_id) {
        return Err(invalid(id, "built-in starter elements cannot be deleted"));
    }
    let Some(pos) = session
        .prefs
        .saved_elements
        .iter()
        .position(|e| e.id == req_id)
    else {
        return Err(invalid(id, format!("unknown saved element `{}`", p.id)));
    };
    session.prefs.saved_elements.remove(pos);
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "deleted_id": req_id,
        "count": session.prefs.saved_elements.len(),
    }))
}

#[derive(Deserialize)]
struct RenameElementParams {
    id: String,
    name: String,
}

fn cmd_element_rename(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: RenameElementParams = parse_params(id, params)?;
    let req_id = sanitize_preset_id(&p.id);
    if SavedElement::built_ins().iter().any(|b| b.id == req_id) {
        return Err(invalid(id, "built-in starter elements cannot be renamed"));
    }
    let clean_name: String = p
        .name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_ELEMENT_NAME_LEN)
        .collect::<String>()
        .trim()
        .to_string();
    let Some(existing) = session.prefs.saved_elements.iter().find(|e| e.id == req_id) else {
        return Err(invalid(id, format!("unknown saved element `{}`", p.id)));
    };
    if existing.name == clean_name {
        return Ok(json!({
            "id": req_id,
            "name": clean_name,
            "changed": false,
        }));
    }
    let mut next_prefs = session.prefs.clone();
    if let Some(target) = next_prefs
        .saved_elements
        .iter_mut()
        .find(|e| e.id == req_id)
    {
        target.name = clean_name.clone();
        target.updated_at_ms = papercraft_sync_protocol::now_unix_ms();
    }
    validate_studio_prefs_storage(&next_prefs, id)?;
    session.prefs = next_prefs;
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "id": req_id,
        "name": clean_name,
        "changed": true,
    }))
}

fn sanitize_optional_sticker_folder(raw: Option<&str>) -> Option<String> {
    raw.map(sanitize_folder_path)
        .filter(|path| !path.is_empty())
}

#[derive(Deserialize)]
struct StickerFolderPathParams {
    path: String,
}

#[derive(Deserialize)]
struct RenameStickerFolderParams {
    old_path: String,
    new_path: String,
}

#[derive(Deserialize)]
struct SetElementViewPrefsParams {
    show_names: bool,
}

fn cmd_element_folder_create(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: StickerFolderPathParams = parse_params(id, params)?;
    let clean = sanitize_folder_path(&p.path);
    if clean.is_empty() {
        return Err(invalid(id, "folder name must not be empty"));
    }
    if session
        .prefs
        .sticker_folders
        .iter()
        .any(|folder| folder.eq_ignore_ascii_case(&clean))
    {
        return Ok(json!({ "path": clean, "created": false }));
    }
    let mut folders = session.prefs.sticker_folders.clone();
    folders.push(clean.clone());
    session.prefs.sticker_folders = sanitize_library_folders(&folders);
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({ "path": clean, "created": true }))
}

fn cmd_element_folder_rename(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: RenameStickerFolderParams = parse_params(id, params)?;
    let old_clean = sanitize_folder_path(&p.old_path);
    let new_clean = sanitize_folder_path(&p.new_path);
    if old_clean.is_empty() || new_clean.is_empty() {
        return Err(invalid(id, "old_path and new_path must not be empty"));
    }
    let folder_existed = session
        .prefs
        .sticker_folders
        .iter()
        .any(|folder| folder_path_suffix(folder, &old_clean).is_some())
        || session.prefs.saved_elements.iter().any(|el| {
            el.folder_path
                .as_deref()
                .is_some_and(|folder| folder_path_suffix(folder, &old_clean).is_some())
        });
    if !folder_existed {
        return Err(invalid(id, format!("unknown sticker folder `{old_clean}`")));
    }
    if old_clean == new_clean {
        return Ok(json!({
            "oldPath": old_clean,
            "newPath": new_clean,
            "updatedStickers": 0,
            "folders": session.prefs.sticker_folders,
            "changed": false,
        }));
    }
    let collides = session.prefs.sticker_folders.iter().any(|folder| {
        folder.eq_ignore_ascii_case(&new_clean) && folder_path_suffix(folder, &old_clean).is_none()
    });
    if collides {
        return Err(invalid(
            id,
            format!("a sticker folder named `{new_clean}` already exists"),
        ));
    }

    let rewrite = |candidate: &str| -> Option<String> {
        let suffix = folder_path_suffix(candidate, &old_clean)?;
        Some(if suffix.is_empty() {
            new_clean.clone()
        } else {
            format!("{new_clean}/{suffix}")
        })
    };

    let mut next_prefs = session.prefs.clone();
    let mut updated_folders = Vec::with_capacity(next_prefs.sticker_folders.len() + 1);
    for folder in &next_prefs.sticker_folders {
        updated_folders.push(rewrite(folder).unwrap_or_else(|| folder.clone()));
    }
    updated_folders.push(new_clean.clone());
    let now = papercraft_sync_protocol::now_unix_ms();
    let mut updated_stickers = 0usize;
    for el in &mut next_prefs.saved_elements {
        if let Some(ref cur) = el.folder_path
            && let Some(replaced) = rewrite(cur)
        {
            let clean_replaced = sanitize_folder_path(&replaced);
            if !clean_replaced.is_empty() {
                el.folder_path = Some(clean_replaced);
                el.updated_at_ms = now;
                updated_stickers += 1;
            }
        }
    }
    next_prefs.sticker_folders =
        normalize_sticker_folders_and_elements(&updated_folders, &mut next_prefs.saved_elements);
    validate_studio_prefs_storage(&next_prefs, id)?;
    session.prefs = next_prefs;
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "oldPath": old_clean,
        "newPath": new_clean,
        "updatedStickers": updated_stickers,
        "folders": session.prefs.sticker_folders,
        "changed": true,
    }))
}

fn cmd_element_folder_delete(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: StickerFolderPathParams = parse_params(id, params)?;
    let clean = sanitize_folder_path(&p.path);
    if clean.is_empty() {
        return Err(invalid(id, "folder name must not be empty"));
    }
    let folder_existed = session
        .prefs
        .sticker_folders
        .iter()
        .any(|folder| folder_path_suffix(folder, &clean).is_some());
    let now = papercraft_sync_protocol::now_unix_ms();
    let mut moved = 0usize;
    for element in &mut session.prefs.saved_elements {
        if element
            .folder_path
            .as_deref()
            .is_some_and(|folder| folder_path_suffix(folder, &clean).is_some())
        {
            element.folder_path = None;
            element.updated_at_ms = now;
            moved += 1;
        }
    }
    if !folder_existed && moved == 0 {
        return Err(invalid(id, format!("unknown sticker folder `{clean}`")));
    }
    session
        .prefs
        .sticker_folders
        .retain(|folder| folder_path_suffix(folder, &clean).is_none());
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({ "path": clean, "moved_to_unfiled": moved }))
}

#[derive(Deserialize)]
struct SetStickerFolderParams {
    id: String,
    #[serde(default)]
    folder_path: Option<String>,
}

fn cmd_element_set_folder(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetStickerFolderParams = parse_params(id, params)?;
    let req_id = sanitize_preset_id(&p.id);
    let folder_path = sanitize_optional_sticker_folder(p.folder_path.as_deref());
    let now = papercraft_sync_protocol::now_unix_ms();
    let Some(element) = session
        .prefs
        .saved_elements
        .iter_mut()
        .find(|element| element.id == req_id)
    else {
        return Err(invalid(id, format!("unknown saved element `{}`", p.id)));
    };
    if element.folder_path == folder_path {
        return Ok(json!({ "id": req_id, "folder_path": folder_path, "changed": false }));
    }
    element.folder_path = folder_path.clone();
    element.updated_at_ms = now;
    session.prefs.sticker_folders = normalize_sticker_folders_and_elements(
        &session.prefs.sticker_folders,
        &mut session.prefs.saved_elements,
    );
    session.persist_prefs_best_effort();
    session.bump_revision();
    let canonical_folder = session
        .prefs
        .saved_elements
        .iter()
        .find(|element| element.id == req_id)
        .and_then(|element| element.folder_path.clone());
    Ok(json!({ "id": req_id, "folder_path": canonical_folder, "changed": true }))
}

fn cmd_element_set_view_prefs(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SetElementViewPrefsParams = parse_params(id, params)?;
    session.prefs.show_sticker_names = p.show_names;
    session.prefs = session.prefs.sanitized();
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "show_names": session.prefs.show_sticker_names,
    }))
}

fn cmd_element_export_pack(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: ExportStickerPackParams = parse_optional_params(id, params)?;
    let (bytes, count) = session.export_sticker_pack_with_count(
        p.folder_path.as_deref(),
        p.unfiled_only.unwrap_or(false),
    )?;
    if p.in_memory == Some(true) {
        return Ok(json!({ "data": bytes, "count": count }));
    }
    let written = write_export_bytes(id, p.path.as_deref(), &bytes)?;
    session.last_export_status = Some(format!("Saved {count} stickers to `{written}`."));
    Ok(json!({ "path": written, "bytes": bytes.len(), "count": count }))
}

#[derive(Deserialize)]
struct ImportStickerPackParams {
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    bytes: Option<Vec<u8>>,
    #[serde(default)]
    base64_bytes: Option<String>,
    #[serde(default)]
    folder_path: Option<String>,
}

fn cmd_element_import_pack(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: ImportStickerPackParams = parse_params(id, params)?;
    let raw = if let Some(path) = p.path.as_deref() {
        let clean = sanitize_io_path(id, path)?;
        std::fs::read(clean)
            .map_err(|err| invalid(id, format!("failed to read sticker pack: {err}")))?
    } else {
        extract_image_raw_parts(id, p.bytes.as_ref(), p.base64_bytes.as_ref())?
    };
    let pack = load_sticker_pack_bytes(&raw)
        .map_err(|err| invalid(id, format!("invalid sticker pack: {err}")))?;
    let imported_count = pack.elements.len();
    if session
        .prefs
        .saved_elements
        .len()
        .saturating_add(imported_count)
        > MAX_SAVED_ELEMENTS
    {
        return Err(invalid(
            id,
            format!("importing this pack would exceed the {MAX_SAVED_ELEMENTS} sticker limit"),
        ));
    }
    let target_folder = sanitize_optional_sticker_folder(p.folder_path.as_deref());
    let mut next_prefs = session.prefs.clone();
    let now = papercraft_sync_protocol::now_unix_ms();
    let mut used_ids: Vec<String> = next_prefs
        .saved_elements
        .iter()
        .map(|element| element.id.clone())
        .collect();
    if target_folder.is_none() {
        next_prefs.sticker_folders.extend(pack.folders);
    }
    for mut element in pack.elements {
        let id_refs: Vec<&str> = used_ids.iter().map(String::as_str).collect();
        let new_id = allocate_unique_id(&id_refs, None, "el");
        used_ids.push(new_id.clone());
        element.id = new_id;
        element.built_in = false;
        element.updated_at_ms = now;
        element.folder_path = target_folder
            .clone()
            .or_else(|| sanitize_optional_sticker_folder(element.folder_path.as_deref()));
        next_prefs.saved_elements.push(element);
    }
    next_prefs.sticker_folders = normalize_sticker_folders_and_elements(
        &next_prefs.sticker_folders,
        &mut next_prefs.saved_elements,
    );
    validate_studio_prefs_storage(&next_prefs, id)?;
    session.prefs = next_prefs;
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "imported": imported_count,
        "count": session.prefs.saved_elements.len(),
        "sourceName": pack.source_name,
    }))
}

#[derive(Deserialize)]
struct SaveStyleFavoriteParams {
    kind: Option<PenKind>,
    color: Option<Color>,
    size: Option<f32>,
}

fn cmd_style_favorite_save(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: SaveStyleFavoriteParams = parse_params(id, params)?;
    if p.size.is_some_and(|s| !s.is_finite() || s <= 0.0) {
        return Err(invalid(id, "favorite size must be finite and positive"));
    }
    let kind = p.kind.unwrap_or_else(|| session.active_pen_kind());
    let base_pen = session.pen(kind);
    let color = p.color.unwrap_or(base_pen.color).sanitized();
    let size = p.size.unwrap_or(base_pen.size).clamp(0.5, 120.0);

    if let Some(existing) = session.prefs.style_favorites.iter().find(|f| {
        f.kind == kind
            && f.color.to_hex_rgba() == color.to_hex_rgba()
            && (f.size - size).abs() < 0.05
    }) {
        return Ok(json!({
            "favorite": existing,
            "count": session.prefs.style_favorites.len(),
        }));
    }
    if session.prefs.style_favorites.len() >= MAX_STYLE_FAVORITES {
        return Err(invalid(id, "toolbar style favorites limit reached (max 8)"));
    }

    let existing_ids: Vec<&str> = session
        .prefs
        .style_favorites
        .iter()
        .map(|f| f.id.as_str())
        .collect();
    let fav_id = allocate_unique_id(&existing_ids, None, "fav");
    let fav = StyleFavorite {
        id: fav_id,
        kind,
        color,
        size,
    }
    .sanitized();
    session.prefs.style_favorites.push(fav.clone());
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "favorite": fav,
        "count": session.prefs.style_favorites.len(),
    }))
}

#[derive(Deserialize)]
struct StyleFavoriteIdParams {
    id: String,
}

fn cmd_style_favorite_apply(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: StyleFavoriteIdParams = parse_params(id, params)?;
    let req_id = sanitize_preset_id(&p.id);
    let Some(fav) = session
        .prefs
        .style_favorites
        .iter()
        .find(|f| f.id == req_id)
        .cloned()
    else {
        return Err(invalid(id, format!("unknown style favorite `{}`", p.id)));
    };
    {
        let pen = session.pen_mut(fav.kind);
        pen.color = fav.color;
        pen.size = fav.size;
        *pen = pen.sanitized();
    }
    remember_pen_size(session, fav.kind, fav.size);
    session.set_active_tool(ToolKind::Pen(fav.kind));
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({ "favorite": fav }))
}

fn cmd_style_favorite_delete(
    session: &mut Session,
    id: &str,
    params: &Value,
) -> Result<Value, EngineError> {
    let p: StyleFavoriteIdParams = parse_params(id, params)?;
    let req_id = sanitize_preset_id(&p.id);
    let Some(pos) = session
        .prefs
        .style_favorites
        .iter()
        .position(|f| f.id == req_id)
    else {
        return Err(invalid(id, format!("unknown style favorite `{}`", p.id)));
    };
    session.prefs.style_favorites.remove(pos);
    session.persist_prefs_best_effort();
    session.bump_revision();
    Ok(json!({
        "deleted_id": req_id,
        "count": session.prefs.style_favorites.len(),
    }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn preview_element_from_targets_matches_saved_element_and_rejects_invalid() {
        let mut session = Session::default();
        assert!(preview_element_from_targets(&session.doc, &[]).is_none());
        assert!(
            preview_element_from_targets(&session.doc, &[json!({ "kind": "shape", "index": 99 })],)
                .is_none()
        );

        session
            .execute(
                "shape.insert",
                &json!({ "kind": "Rectangle", "x1": 100.0, "y1": 120.0, "x2": 220.0, "y2": 200.0 }),
            )
            .unwrap();
        session
            .execute(
                "stroke.draw",
                &json!({
                    "kind": "BallPen",
                    "points": [
                        { "x": 110.0, "y": 130.0, "pressure": 0.6 },
                        { "x": 180.0, "y": 170.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        let stroke_id = session.doc.strokes[0].id.0;
        let targets = vec![
            json!({ "kind": "shape", "index": 0 }),
            json!({ "kind": "stroke", "id": stroke_id }),
        ];

        let preview = session
            .preview_element_from_targets(&targets)
            .expect("valid targets should build a preview element");
        let saved = session
            .execute(
                "element.save",
                &json!({ "name": "Combo", "targets": targets }),
            )
            .unwrap();
        let saved_el: SavedElement = serde_json::from_value(saved["element"].clone()).unwrap();
        let stored_el = &session.prefs.saved_elements[0];

        assert_eq!(preview.width, stored_el.width);
        assert_eq!(preview.height, stored_el.height);
        assert_eq!(preview.shapes, stored_el.shapes);
        assert_eq!(preview.strokes, stored_el.strokes);
        assert_eq!(preview.width, saved_el.width);
        assert_eq!(preview.height, saved_el.height);
        assert_eq!(preview.shapes, saved_el.shapes);
        assert_eq!(preview.strokes.len(), saved_el.strokes.len());
        assert_eq!(
            preview.strokes[0].smoothed_points,
            saved_el.strokes[0].smoothed_points
        );
        assert_eq!(session.prefs.saved_elements.len(), 1);
    }

    #[test]
    fn load_notebook_bytes_rejects_overflow_at_max_notebooks_unless_replace_active() {
        let mut session = Session::default();
        while session.notebooks.len() < MAX_NOTEBOOKS {
            let idx = session.notebooks.len();
            let doc = Document {
                id: format!("nb-full-{idx}"),
                title: format!("Existing {idx}"),
                ..Document::default()
            };
            session.notebooks.push(Arc::new(doc));
        }
        session.active_notebook = 0;
        session.doc = Arc::clone(&session.notebooks[0]);
        let initial_title = session.doc.title.clone();
        session.sync_reconcile_slots();

        let incoming = Document {
            id: "incoming-new".to_string(),
            title: "Incoming Notebook".to_string(),
            ..Document::default()
        };
        let bytes = papercraft_format::save_document_bytes(&incoming).unwrap();

        let err = session
            .load_notebook_bytes(&bytes, Some("incoming.pcraft"), false)
            .expect_err("must reject adding beyond MAX_NOTEBOOKS when replace_active is false");
        assert!(err.to_string().contains(&MAX_NOTEBOOKS.to_string()));
        assert_eq!(session.notebooks.len(), MAX_NOTEBOOKS);
        assert_eq!(session.doc.title, initial_title);

        let ok = session
            .load_notebook_bytes(&bytes, Some("incoming.pcraft"), true)
            .unwrap();
        assert_eq!(ok["title"], "Incoming Notebook");
        assert_eq!(session.notebooks.len(), MAX_NOTEBOOKS);
        assert_eq!(session.doc.title, "Incoming Notebook");
    }

    #[test]
    fn write_export_bytes_replaces_existing_file_atomically_without_temp_residue() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "papercraft_export_atomic_{}_{}",
            std::process::id(),
            nanos
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let out_path = dir.join("nested").join("backup.pcraft");

        write_export_bytes(
            "export.pcraft",
            Some(out_path.to_str().unwrap()),
            b"first-v1",
        )
        .unwrap();
        assert_eq!(std::fs::read(&out_path).unwrap(), b"first-v1");

        write_export_bytes(
            "export.pcraft",
            Some(out_path.to_str().unwrap()),
            b"second-v2",
        )
        .unwrap();
        assert_eq!(std::fs::read(&out_path).unwrap(), b"second-v2");

        let entries: Vec<_> = std::fs::read_dir(out_path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["backup.pcraft".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_package_bytes_tracks_skipped_readonly_and_capacity_and_sanitizes_trash() {
        use papercraft_format::{PackagedTrashEntry, WorkspacePackage, save_package_bytes};

        let mut session = Session::default();
        let ro_doc = Document {
            id: "ro-existing".to_string(),
            title: "Locked Local".to_string(),
            ..Document::default()
        };
        session.notebooks[0] = Arc::new(ro_doc);
        session.doc = Arc::clone(&session.notebooks[0]);
        session
            .execute("editor.setReadOnly", &json!({ "readOnly": true }))
            .unwrap();

        while session.notebooks.len() < MAX_NOTEBOOKS {
            let idx = session.notebooks.len();
            let doc = Document {
                id: format!("slot-{idx}"),
                title: format!("Slot {idx}"),
                ..Document::default()
            };
            session.notebooks.push(Arc::new(doc));
        }
        session.sync_reconcile_slots();

        let pkg_ro_override = Document {
            id: "ro-existing".to_string(),
            title: "Should Not Overwrite".to_string(),
            ..Document::default()
        };

        let pkg_overflow = Document {
            id: "overflow-nb".to_string(),
            title: "Overflow Book".to_string(),
            ..Document::default()
        };

        let trashed_doc = Document {
            id: "trash-clean".to_string(),
            title: "  \x00Weird\x07Trash  ".to_string(),
            ..Document::default()
        };

        let pkg_bytes = save_package_bytes(&WorkspacePackage {
            exported_at_ms: 1_700_000_000_000,
            source_name: "Tester".to_string(),
            prefs: UserStudioConfig::default(),
            notebooks: vec![pkg_ro_override, pkg_overflow],
            trashed_notebooks: vec![PackagedTrashEntry {
                deleted_at_ms: i64::MAX,
                document: trashed_doc,
            }],
        })
        .unwrap();

        let now_before = papercraft_sync_protocol::now_unix_ms().max(0);
        let summary = session.import_package_bytes(&pkg_bytes).unwrap();
        let now_after = papercraft_sync_protocol::now_unix_ms().max(now_before);

        assert_eq!(summary.imported_notebooks, 0);
        assert_eq!(summary.updated_notebooks, 0);
        assert_eq!(summary.skipped_notebooks, 2);
        assert_eq!(summary.imported_trashed, 1);
        assert_eq!(session.notebooks[0].title, "Locked Local");
        assert_eq!(session.notebooks.len(), MAX_NOTEBOOKS);
        assert_eq!(session.trashed_notebooks.len(), 1);
        assert_eq!(session.trashed_notebooks[0].doc.title, "WeirdTrash");
        assert!(session.trashed_notebooks[0].deleted_at_ms <= now_after);
        assert!(session.trashed_notebooks[0].deleted_at_ms >= 0);
    }

    #[test]
    fn sanitize_io_path_rejects_windows_reserved_device_names() {
        for bad in ["CON", "con.txt", "NUL.pcraft", "com1.pdf", "LPT9"] {
            assert!(
                super::sanitize_io_path("export.pdf", bad).is_err(),
                "expected `{bad}` to be rejected"
            );
        }
        for good in ["console.pcraft", "common.pdf", "notes_com10.pcraft"] {
            assert!(
                super::sanitize_io_path("export.pdf", good).is_ok(),
                "expected `{good}` to be accepted"
            );
        }
    }

    #[test]
    fn math_commands_insert_resize_edit_and_recolor() {
        let mut session = Session::default();
        let blue = Color::from_rgba8(37, 99, 235, 255);
        let red = Color::from_rgba8(220, 38, 38, 255);

        let inserted = session
            .execute(
                "math.insert",
                &json!({
                    "latex": r"\frac{a}{b}",
                    "color": blue,
                    "display_mode": true,
                    "center_x": 300.0,
                    "center_y": 400.0,
                }),
            )
            .expect("math.insert succeeds");
        assert_eq!(inserted["imageIndex"], 0);
        assert_eq!(inserted["imageCount"], 1);
        assert_eq!(session.doc.images.len(), 1);
        let initial = session.doc.images[0].clone();
        assert!(initial.is_math());
        assert!(initial.is_svg());
        assert_eq!(initial.math_equation().unwrap().latex, r"\frac{a}{b}");
        assert!((initial.center().x - 300.0).abs() < 1e-6);
        assert!((initial.center().y - 400.0).abs() < 1e-6);

        // Resize equation block 2x, then edit formula: center & scale factor survive.
        session
            .execute(
                "image.update",
                &json!({
                    "index": 0,
                    "width": initial.width * 2.0,
                    "height": initial.height * 2.0,
                    "x": initial.center().x - initial.width,
                    "y": initial.center().y - initial.height,
                }),
            )
            .expect("image.update scales math");
        let scaled = session.doc.images[0].clone();

        session
            .execute(
                "math.update",
                &json!({
                    "index": 0,
                    "latex": r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}",
                    "display_mode": false,
                }),
            )
            .expect("math.update edits latex");
        let edited = session.doc.images[0].clone();
        assert_eq!(
            edited.math_equation().unwrap().latex,
            r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}"
        );
        assert!(!edited.math_equation().unwrap().display_mode);
        assert!((edited.center().x - scaled.center().x).abs() < 1e-6);
        assert!((edited.center().y - scaled.center().y).abs() < 1e-6);
        assert!(edited.width > scaled.width);

        // Color-only math.update preserves exact bounding box & SVG payload updates.
        session
            .execute("math.update", &json!({ "index": 0, "color": red }))
            .expect("math.update recolors");
        let recolored = session.doc.images[0].clone();
        assert_eq!(recolored.width, edited.width);
        assert_eq!(recolored.height, edited.height);
        assert_eq!(recolored.x, edited.x);
        assert_eq!(recolored.y, edited.y);
        assert_ne!(recolored.svg_bytes, edited.svg_bytes);
        assert_eq!(
            recolored.math_equation().unwrap().color.to_rgba8(),
            red.to_rgba8()
        );
    }

    #[test]
    fn math_commands_duplicate_mixed_selection_recolor_undo_and_reject_non_math() {
        let mut session = Session::default();
        let red = Color::from_rgba8(220, 38, 38, 255);
        let green = Color::from_rgba8(22, 163, 74, 255);

        session
            .execute(
                "math.insert",
                &json!({
                    "latex": r"E = mc^2",
                    "color": red,
                    "display_mode": true,
                    "center_x": 300.0,
                    "center_y": 400.0,
                }),
            )
            .expect("math.insert succeeds");

        // Duplicate & copy/paste preserve math metadata.
        session
            .execute(
                "selection.duplicate",
                &json!({ "targets": [{ "kind": "image", "index": 0 }] }),
            )
            .expect("duplicate math");
        assert_eq!(session.doc.images.len(), 2);
        assert_eq!(
            session.doc.images[1].math_equation(),
            session.doc.images[0].math_equation()
        );

        // Mixed selection.update recolors math equation + text while leaving plain SVG image intact.
        let plain_svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="#000"/></svg>"##;
        session
            .execute(
                "image.insert",
                &json!({ "bytes": plain_svg.to_vec(), "x": 10.0, "y": 10.0 }),
            )
            .expect("plain SVG inserts");
        session
            .execute(
                "text.insert",
                &json!({ "text": "Title", "x": 20.0, "y": 20.0 }),
            )
            .expect("text inserts");
        session
            .execute(
                "selection.update",
                &json!({
                    "targets": [
                        { "kind": "image", "index": 0 },
                        { "kind": "image", "index": 2 },
                        { "kind": "text", "index": 0 },
                    ],
                    "color": green,
                }),
            )
            .expect("mixed selection.update succeeds");
        assert_eq!(
            session.doc.images[0]
                .math_equation()
                .unwrap()
                .color
                .to_rgba8(),
            green.to_rgba8()
        );
        assert_eq!(session.doc.images[2].svg_bytes.as_slice(), plain_svg);
        assert_eq!(session.doc.texts[0].color.to_rgba8(), green.to_rgba8());

        // math.update rejects non-math image.
        assert!(
            session
                .execute("math.update", &json!({ "index": 2, "color": red }))
                .is_err()
        );

        // Undo reverts selection.update back to red.
        session.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(
            session.doc.images[0]
                .math_equation()
                .unwrap()
                .color
                .to_rgba8(),
            red.to_rgba8()
        );
    }

    #[test]
    fn math_insert_replace_text_index_converts_atomically_with_single_undo() {
        let mut session = Session::default();
        let color = Color::from_rgba8(30, 64, 175, 255);
        session
            .execute(
                "text.insert",
                &json!({
                    "text": r"\frac{a}{b}",
                    "x": 180.0,
                    "y": 220.0,
                    "color": color,
                    "angle_degrees": 12.5,
                }),
            )
            .expect("insert source text");
        assert_eq!(session.doc.texts.len(), 1);
        assert!(session.doc.images.is_empty());

        // Out-of-bounds replace_text_index is cleanly rejected without inserting an image.
        assert!(
            session
                .execute(
                    "math.insert",
                    &json!({
                        "latex": "x^2",
                        "replace_text_index": 99,
                    }),
                )
                .is_err()
        );
        assert_eq!(session.doc.texts.len(), 1);
        assert!(session.doc.images.is_empty());

        let result = session
            .execute(
                "math.insert",
                &json!({
                    "latex": r"\frac{a}{b}",
                    "color": color,
                    "display_mode": true,
                    "replace_text_index": 0,
                }),
            )
            .expect("convert text to math");
        assert_eq!(result["imageIndex"], 0);
        assert_eq!(result["replacedTextIndex"], 0);
        assert!(session.doc.texts.is_empty());
        assert_eq!(session.doc.images.len(), 1);
        let converted = &session.doc.images[0];
        assert!(converted.is_math());
        assert!((converted.x - 180.0).abs() < 1e-6);
        assert!((converted.y - 220.0).abs() < 1e-6);
        assert!((converted.angle_degrees - 12.5).abs() < 1e-6);

        // Single undo restores the original TextItem and removes the converted math block.
        session.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(session.doc.texts.len(), 1);
        assert!(session.doc.images.is_empty());
    }

    #[test]
    fn text_insert_replace_image_index_converts_math_atomically_with_single_undo() {
        let mut session = Session::default();
        let color = Color::from_rgba8(29, 78, 216, 255);
        session
            .execute(
                "math.insert",
                &json!({
                    "latex": r"\frac{a}{b}",
                    "color": color,
                    "display_mode": true,
                    "x": 160.0,
                    "y": 210.0,
                }),
            )
            .expect("insert math image");
        assert_eq!(session.doc.images.len(), 1);
        assert!(session.doc.texts.is_empty());

        // Out-of-bounds replace_image_index is rejected cleanly without mutating doc.
        assert!(
            session
                .execute(
                    "text.insert",
                    &json!({
                        "text": r"$$\frac{a}{b}$$",
                        "x": 160.0,
                        "y": 210.0,
                        "replace_image_index": 99,
                    }),
                )
                .is_err()
        );
        assert_eq!(session.doc.images.len(), 1);
        assert!(session.doc.texts.is_empty());

        let result = session
            .execute(
                "text.insert",
                &json!({
                    "text": r"$$\frac{a}{b}$$",
                    "x": 160.0,
                    "y": 210.0,
                    "color": color,
                    "replace_image_index": 0,
                }),
            )
            .expect("replace math image with editable text");
        assert_eq!(result["textIndex"], 0);
        assert_eq!(result["replacedImageIndex"], 0);
        assert!(session.doc.images.is_empty());
        assert_eq!(session.doc.texts.len(), 1);
        assert_eq!(session.doc.texts[0].text, r"$$\frac{a}{b}$$");

        session.execute("edit.undo", &json!({})).unwrap();
        assert!(session.doc.texts.is_empty());
        assert_eq!(session.doc.images.len(), 1);
        assert!(session.doc.images[0].is_math());

        // Group membership is also preserved across math -> text replacement and undo.
        let mut grouped_doc = (*session.doc).clone();
        let mut grouped_img = (*grouped_doc.images[0]).clone();
        grouped_img.group_id = 77;
        grouped_doc.images[0] = Arc::new(grouped_img);
        grouped_doc.sync_active_to_pages();
        session.doc = Arc::new(grouped_doc);

        session
            .execute(
                "text.insert",
                &json!({
                    "text": r"$$\frac{a}{b}$$",
                    "x": 160.0,
                    "y": 210.0,
                    "color": color,
                    "replace_image_index": 0,
                }),
            )
            .expect("replace grouped math image with text");
        assert_eq!(session.doc.texts[0].group_id, 77);
        session.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(session.doc.images[0].group_id, 77);
    }
}
