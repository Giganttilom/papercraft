//! L6 thin egui/eframe application shell for PaperCraft.

#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod account_modal;
mod bottom_hud;
pub mod canvas;
mod clipboard_images;
pub mod color_picker;
pub mod customization_modals;
pub mod data_privacy_modal;
pub mod export_modal;
pub mod folder_modals;
pub(crate) mod gpu_ink;
pub mod home;
pub mod icons;
pub mod infinite_preset_modal;
pub mod infinite_theme_modal;
pub mod inspector;
pub mod library_folders;
pub mod licenses_modal;
pub(crate) mod math_highlight;
pub mod modal;
pub mod motion;
pub mod new_notebook_modal;
mod notebook_import;
pub mod page_format_picker;
pub mod pages_sidebar;
pub mod pdf_view;
pub mod profile_drawer;
pub(crate) mod selection_popup;
pub mod shortcuts_modal;
pub(crate) mod snap;
pub mod sticker_modal;
pub mod stylus;
pub mod sync_worker;
pub mod tab_strip;
pub mod theme;
pub mod toolbar;
pub(crate) mod touch_drag;
#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
pub mod update_modal;
pub mod welcome_modal;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc;

use papercraft_doc::{
    Document, InkStroke, MAX_TEXT_CHARS, PenKind, ShapeKind, StrokeId, TextItem,
    base64_encode_bytes, sanitize_link_url,
};
use papercraft_engine::{PdfExportJob, PdfExportStep, Session};
use papercraft_paint::RibbonMesh;
use serde_json::json;

pub use pdf_view::{WebPdfRenderRequest, WebPdfRenderResult, WebPdfWorkerHooks};

/// Official PaperCraft website URL displayed in the Home sidebar footer.
pub(crate) const WEBSITE_URL: &str = "https://papercraft.ink/";
/// Public source repository URL displayed in Profile download links.
pub(crate) const GITHUB_REPO_URL: &str = "https://github.com/Alyx-Labs/papercraft";
/// Plain-English explanation shown when hovering over the version label.
pub(crate) fn version_status_tooltip(raw_version: &str) -> &'static str {
    if papercraft_doc::is_dev_prerelease(raw_version) {
        return "Development pre-release build — intended for testing only, not a public release.";
    }
    match papercraft_doc::release_stage(raw_version) {
        papercraft_doc::ReleaseStage::Alpha => {
            "PaperCraft is still an alpha build — expect rough edges and breaking changes."
        }
        papercraft_doc::ReleaseStage::Beta => {
            "PaperCraft is in beta — core features are in place while stability and polish continue ahead of 1.0."
        }
        papercraft_doc::ReleaseStage::Stable => "Stable release of PaperCraft.",
    }
}

/// Plain-English status tooltip for the compiled workspace version.
pub(crate) fn display_version_tooltip() -> &'static str {
    version_status_tooltip(env!("CARGO_PKG_VERSION"))
}

/// Formats the user-visible application version (e.g. `"v0.10.0-alpha"`, `"v0.11.0-beta"`, `"v1.0.0"`).
pub(crate) fn display_version_label() -> String {
    papercraft_doc::format_release_version(env!("CARGO_PKG_VERSION"))
}

/// Top-level workspace screen mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppScreen {
    #[default]
    Home,
    Editor,
}

/// Active section tab inside the Settings studio drawer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsTab {
    #[default]
    Pen,
    Appearance,
    System,
}

/// Active tab inside the Appearance Infinite Theme Presets card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InfinitePresetTab {
    #[default]
    Starter,
    Custom,
}

/// Which drawer occupies the unified side slot when the toolbar is docked vertically.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SideDrawerKind {
    #[default]
    Pages,
    Settings,
}

/// Non-negative logical-pixel safe-area insets reported by the host platform (system bars,
/// display cutouts, rounded corners, and the software keyboard / IME).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SafeAreaInsets {
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
    /// Bottom inset contributed specifically by an active software keyboard / IME.
    pub ime_bottom: f32,
}

impl SafeAreaInsets {
    pub const ZERO: Self = Self {
        top: 0.0,
        bottom: 0.0,
        left: 0.0,
        right: 0.0,
        ime_bottom: 0.0,
    };

    /// Sanitizes finite, non-negative inset bounds.
    #[must_use]
    pub fn sanitized(self) -> Self {
        let clean = |v: f32| if v.is_finite() && v > 0.0 { v } else { 0.0 };
        let ime_bottom = clean(self.ime_bottom);
        let bottom = clean(self.bottom).max(ime_bottom);
        Self {
            top: clean(self.top),
            bottom,
            left: clean(self.left),
            right: clean(self.right),
            ime_bottom,
        }
    }

    #[must_use]
    pub fn is_zero(self) -> bool {
        self.top <= 0.0
            && self.bottom <= 0.0
            && self.left <= 0.0
            && self.right <= 0.0
            && self.ime_bottom <= 0.0
    }

    /// Shrinks `full_rect` by these insets while guaranteeing a usable non-empty workspace.
    #[must_use]
    pub fn apply_to(self, full_rect: egui::Rect) -> egui::Rect {
        let s = self.sanitized();
        if s.is_zero() || !full_rect.is_positive() {
            return full_rect;
        }
        let max_horiz = (full_rect.width() - 120.0).max(0.0);
        let horiz_sum = s.left + s.right;
        let horiz_scale = if horiz_sum > max_horiz && horiz_sum > 0.0 {
            max_horiz / horiz_sum
        } else {
            1.0
        };
        let max_vert = (full_rect.height() - 120.0).max(0.0);
        let vert_sum = s.top + s.bottom;
        let vert_scale = if vert_sum > max_vert && vert_sum > 0.0 {
            max_vert / vert_sum
        } else {
            1.0
        };
        let left = full_rect.left() + s.left * horiz_scale;
        let right = full_rect.right() - s.right * horiz_scale;
        let top = full_rect.top() + s.top * vert_scale;
        let bottom = full_rect.bottom() - s.bottom * vert_scale;
        if right > left + 1.0 && bottom > top + 1.0 {
            egui::Rect::from_min_max(egui::pos2(left, top), egui::pos2(right, bottom))
        } else {
            full_rect
        }
    }
}

/// Pending drag-and-drop page reorder awaiting modal confirmation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingPageReorder {
    pub notebook_index: usize,
    pub from: usize,
    pub to: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulerDragMode {
    Move,
    Rotate,
}

/// Object highlighted by the non-editing Select arrow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SelectedObject {
    Stroke(StrokeId),
    Shape(usize),
    Text(usize),
    Image(usize),
}

/// Returns the persistent group membership of an object on the active page (`0` means ungrouped).
pub(crate) fn selected_object_group_id(doc: &Document, object: SelectedObject) -> u64 {
    match object {
        SelectedObject::Stroke(id) => doc
            .strokes
            .iter()
            .find(|stroke| stroke.id == id)
            .map_or(0, |stroke| stroke.group_id),
        SelectedObject::Shape(index) => doc.shapes.get(index).map_or(0, |shape| shape.group_id),
        SelectedObject::Text(index) => doc.texts.get(index).map_or(0, |text| text.group_id),
        SelectedObject::Image(index) => doc.images.get(index).map_or(0, |image| image.group_id),
    }
}

/// Expands a selection so every member of each touched persistent group is included exactly once.
pub(crate) fn expand_selection_for_groups(
    doc: &Document,
    objects: &[SelectedObject],
) -> Vec<SelectedObject> {
    let needs_stroke_groups = objects
        .iter()
        .any(|object| matches!(object, SelectedObject::Stroke(_)));
    let stroke_group_ids: HashMap<StrokeId, u64> = if needs_stroke_groups {
        doc.strokes
            .iter()
            .map(|stroke| (stroke.id, stroke.group_id))
            .collect()
    } else {
        HashMap::new()
    };
    let mut group_ids = HashSet::new();
    let mut expanded = Vec::with_capacity(objects.len());
    let mut seen = HashSet::with_capacity(objects.len());
    for &object in objects {
        let group_id = match object {
            SelectedObject::Stroke(id) => stroke_group_ids.get(&id).copied().unwrap_or(0),
            _ => selected_object_group_id(doc, object),
        };
        if group_id > 0 {
            group_ids.insert(group_id);
        }
        if seen.insert(object) {
            expanded.push(object);
        }
    }
    if group_ids.is_empty() {
        return expanded;
    }

    let mut push_if_new = |object: SelectedObject, group_id: u64| {
        if group_ids.contains(&group_id) && seen.insert(object) {
            expanded.push(object);
        }
    };
    for stroke in &doc.strokes {
        push_if_new(SelectedObject::Stroke(stroke.id), stroke.group_id);
    }
    for (index, shape) in doc.shapes.iter().enumerate() {
        push_if_new(SelectedObject::Shape(index), shape.group_id);
    }
    for (index, text) in doc.texts.iter().enumerate() {
        push_if_new(SelectedObject::Text(index), text.group_id);
    }
    for (index, image) in doc.images.iter().enumerate() {
        push_if_new(SelectedObject::Image(index), image.group_id);
    }
    expanded
}

/// Target channel when adjusting geometric shape colors in the floating color dock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShapeColorTarget {
    #[default]
    Border,
    Fill,
}

#[derive(Clone, Debug)]
pub enum SelectionDragMode {
    Marquee {
        start: [f32; 2],
        current: [f32; 2],
        additive: bool,
    },
    Lasso {
        points: Vec<[f32; 2]>,
        additive: bool,
        dragged: bool,
    },
    Move {
        start_pointer_page: [f64; 2],
        start_bounds_page: Option<[f64; 4]>,
        applied_translation: [f64; 2],
        snap_targets: snap::AlignmentTargets,
        last_pointer: [f32; 2],
        last_bypass_snap: bool,
        record_history: bool,
    },
    Resize {
        pivot: [f32; 2],
        start_last: [f32; 2],
        start_bounds_page: Option<[f64; 4]>,
        snap_targets: snap::AlignmentTargets,
        last_pointer: [f32; 2],
        applied_scale: [f64; 2],
        last_constrained: bool,
        last_bypass_snap: bool,
        sign: [f32; 2],
        resize_x: bool,
        resize_y: bool,
        proportional: bool,
        cursor: egui::CursorIcon,
        record_history: bool,
    },
    ResizeTextWidth {
        index: usize,
        from_left: bool,
        start_pointer_page: [f64; 2],
        start_origin: [f64; 2],
        start_width: f64,
        angle_degrees: f64,
        snap_targets: snap::AlignmentTargets,
        last_pointer: [f32; 2],
        last_bypass_snap: bool,
        record_history: bool,
    },
    Rotate {
        pivot: [f32; 2],
        start_angle: f32,
        start_base_degrees: f64,
        applied_delta_degrees: f64,
        last_pointer: [f32; 2],
        last_snapped: bool,
        record_history: bool,
    },
}

#[derive(Clone, Debug)]
pub struct SelectionDragState {
    pub mode: SelectionDragMode,
    pub touch_id: Option<egui::TouchId>,
}

/// Persistent UI viewport & panel state.
/// Placement mode requested when opening a PDF file from the UI or drag-and-drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PdfImportTarget {
    #[default]
    NewNotebook,
    InsertIntoActive,
}

/// Destination context when importing an image or PDF file as a reusable custom paper template.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingTemplateImport {
    Image {
        apply_to_page: bool,
        apply_to_new_notebook: bool,
    },
    Pdf {
        apply_to_page: bool,
        apply_to_new_notebook: bool,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct LaserPoint {
    pub x: f64,
    pub y: f64,
    pub time_s: f64,
    pub stroke_break: bool,
}

#[derive(Clone, Debug)]
pub struct ScribbleEraseGhost {
    pub page_key: (usize, usize),
    pub polylines: Vec<(Vec<papercraft_geom::Point>, f32)>,
    pub color: papercraft_color::Color,
    pub started_s: Option<f64>,
}

pub(crate) fn effective_doc_ink_context(app: &PaperCraftApp) -> (bool, papercraft_doc::PaperColor) {
    if app.session.doc.pdf_backdrop.is_some() {
        (false, papercraft_doc::PaperColor::PureWhite)
    } else {
        (
            app.session.prefs.auto_contrast_with_theme,
            app.session.doc.paper_color,
        )
    }
}

pub(crate) fn effective_page_ink_context(
    page: &papercraft_doc::NotebookPage,
    prefs: &papercraft_doc::UserStudioConfig,
) -> (bool, papercraft_doc::PaperColor) {
    if page.pdf_backdrop.is_some() {
        (false, papercraft_doc::PaperColor::PureWhite)
    } else {
        (prefs.auto_contrast_with_theme, page.paper_color)
    }
}

fn is_pdf_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

fn is_package_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pcraftpkg") || e.eq_ignore_ascii_case("ncraftpkg"))
}

fn is_picked_pdf(picked: &PickedOpenFile) -> bool {
    match picked {
        PickedOpenFile::Path(path) => is_pdf_path(path),
        PickedOpenFile::Bytes { name, bytes } => {
            !bytes.starts_with(b"PK\x03\x04")
                && (papercraft_doc::looks_like_pdf_bytes(bytes)
                    || is_pdf_path(std::path::Path::new(name)))
        }
    }
}

fn is_picked_package(picked: &PickedOpenFile) -> bool {
    match picked {
        PickedOpenFile::Path(path) => is_package_path(path),
        PickedOpenFile::Bytes { name, bytes } => {
            papercraft_engine::looks_like_package_bytes(bytes)
                || is_package_path(std::path::Path::new(name))
        }
    }
}

fn is_sticker_pack_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pcraftstickers"))
}

fn is_picked_sticker_pack(picked: &PickedOpenFile) -> bool {
    match picked {
        PickedOpenFile::Path(path) => is_sticker_pack_path(path),
        PickedOpenFile::Bytes { name, bytes } => {
            papercraft_engine::looks_like_sticker_pack_bytes(bytes)
                || is_sticker_pack_path(std::path::Path::new(name))
        }
    }
}

/// Quick page scope selection shown inside the Export Notebook modal for multi-page formats.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportPageScope {
    #[default]
    AllPages,
    CurrentPage,
    AnnotatedOnly,
    PageRange,
    SidebarSelection,
}

/// Live progress snapshot exposed to the Export modal while a non-blocking PDF export runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfExportProgressView {
    pub pages_done: usize,
    pub pages_total: usize,
    pub separate_files: bool,
    pub file_index: usize,
    pub file_total: usize,
    pub cancelling: bool,
}

/// Active phase of a non-blocking direct print job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintPhase {
    PreparingPages,
    SendingToPrinter,
}

/// Live progress snapshot exposed to the Print Notebook modal while a print job runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrintProgressView {
    pub phase: PrintPhase,
    pub pages_done: usize,
    pub pages_total: usize,
    pub cancelling: bool,
}

#[derive(Clone, Debug)]
pub struct ViewState {
    pub screen: AppScreen,
    pub open_tabs: Vec<tab_strip::OpenTab>,
    pub library_search: String,
    pub library_show_trash: bool,
    pub last_autosave_s: f64,
    pub last_view_dirty_sync_s: f64,
    pub autosave_backoff_s: f64,
    pub last_trash_cleanup_s: f64,
    pub zoom: f32,
    pub pan: [f64; 2],
    pub fit_requested: bool,
    pub pages_sidebar_open: bool,
    pub inspector_open: bool,
    pub active_modal: Option<modal::ActiveModal>,
    pub text_insert_mode: bool,
    pub text_editing: bool,
    pub text_editor_needs_focus: bool,
    pub text_insert_position: [f64; 2],
    pub text_draft: String,
    pub text_edit_index: Option<usize>,
    pub text_size_draft: f32,
    pub text_color_draft: papercraft_color::Color,
    pub text_font_draft: papercraft_doc::TextFont,
    pub text_line_spacing_draft: f32,
    pub text_letter_spacing_draft: f32,
    pub text_max_width_draft: Option<f32>,
    pub text_link_draft: Option<String>,
    pub text_link_input: String,
    pub text_link_editor_open: bool,
    pub copied_text_item: Option<TextItem>,
    pub last_canvas_page_pos: Option<[f64; 2]>,
    pub text_insert_error: Option<String>,
    pub image_insert_error: Option<String>,
    pub pdf_import_error: Option<String>,
    pub pdf_import_in_flight: Option<String>,
    /// Progress and summary of the running or last notebook archive import.
    pub notebook_import: Option<notebook_import::NotebookImportView>,
    pub pdf_import_target: PdfImportTarget,
    pub selected_text: Option<usize>,
    pub selected_object: Option<SelectedObject>,
    pub selected_objects: Vec<SelectedObject>,
    pub selection_drag: Option<SelectionDragState>,
    pub text_style_open: bool,
    pub paste_requested: bool,
    pub shape_insert_mode: bool,
    pub selected_shape_kind: ShapeKind,
    pub shape_angle_degrees: f64,
    pub shape_curve: f64,
    pub shape_drag_start: Option<[f64; 2]>,
    pub shape_drag_end: Option<[f64; 2]>,
    pub shape_drag_touch_id: Option<egui::TouchId>,
    pub ruler_active: bool,
    pub ruler_initialized: bool,
    pub ruler_center: [f64; 2],
    pub ruler_angle: f64,
    pub ruler_length: f64,
    pub ruler_depth: f64,
    pub ruler_drag_mode: Option<RulerDragMode>,
    pub ruler_drag_touch_id: Option<egui::TouchId>,
    pub ruler_drag_anchor: Option<[f64; 2]>,
    pub ruler_drag_origin_center: [f64; 2],
    pub ruler_drag_origin_angle: f64,
    pub ruler_stroke_edge: Option<f64>,
    pub pending_delete_notebook: Option<Arc<papercraft_doc::Document>>,
    pub library_folder_filter: Option<String>,
    pub library_favorites_only: bool,
    pub library_tag_filter: Option<String>,
    /// Lower-cased folder paths whose subfolders are hidden in the Library sidebar tree.
    pub library_collapsed_folders: Vec<String>,
    /// Existing folder path targeted by the Rename / Delete Folder dialogs.
    pub folder_dialog_target: String,
    /// Single-segment folder name typed into the New / Rename Folder dialogs.
    pub folder_dialog_name: String,
    /// Parent location chosen in the New / Rename Folder dialogs (`""` = top level).
    pub folder_dialog_parent: String,
    /// Notebook to move into the folder once the New Folder dialog creates it.
    pub folder_dialog_move_notebook: Option<usize>,
    pub folder_dialog_focus_pending: bool,
    /// Notebook index targeted by the Rename Notebook dialog.
    pub rename_notebook_index: Option<usize>,
    /// Draft title typed into the Rename Notebook dialog.
    pub rename_notebook_draft: String,
    pub rename_notebook_focus_pending: bool,
    /// Optional custom color selected in the New / Rename / Color Folder dialogs.
    pub folder_dialog_color: Option<papercraft_color::Color>,
    pub folder_color_draft: folder_modals::FolderColorDraftState,
    /// Existing tag targeted by the Tag Color dialog.
    pub tag_dialog_target: String,
    /// Optional custom color selected in the Tag Color dialog.
    pub tag_dialog_color: Option<papercraft_color::Color>,
    pub tag_color_draft: folder_modals::FolderColorDraftState,
    /// Inline "New folder" field state of the notebook folder picker.
    pub folder_picker_new_open: bool,
    pub folder_picker_new_name: String,
    pub notebook_folder_draft: String,
    pub notebook_favorite_draft: bool,
    pub notebook_tags_draft: Vec<String>,
    pub notebook_tag_input_draft: String,
    pub new_notebook_folder: String,
    pub new_notebook_favorite: bool,
    pub new_notebook_tags: Vec<String>,
    pub new_notebook_tag_input: String,
    pub new_notebook_custom_template_id: Option<String>,
    pub tag_edit_index: Option<usize>,
    pub tag_edit_draft: String,
    pub tag_edit_focus_pending: bool,
    pub pages_bookmarked_only: bool,
    pub pages_select_mode: bool,
    pub selected_page_indices: Vec<usize>,
    pub pages_drag_source: Option<usize>,
    pub pending_page_reorder: Option<PendingPageReorder>,
    pub transfer_pages_list: Vec<usize>,
    pub transfer_move_mode: bool,
    pub transfer_create_new_notebook: bool,
    pub transfer_target_notebook: usize,
    pub transfer_new_title: String,
    pub transfer_merge_whole_notebook: Option<usize>,
    pub transfer_merge_delete_source: bool,
    pub pending_template_import: Option<PendingTemplateImport>,
    pub template_import_name: String,
    pub template_import_pdf_page: usize,
    pub template_import_error: Option<String>,
    pub settings_tab: SettingsTab,
    pub pan_dragging: bool,
    pub finger_pan_touch_id: Option<egui::TouchId>,
    pub finger_pan_start: Option<egui::Pos2>,
    pub finger_pan_last: Option<egui::Pos2>,
    pub finger_pan_started_s: Option<f64>,
    pub finger_pan_origin_pan: Option<[f64; 2]>,
    pub finger_pan_engaged: bool,
    pub active_touch_id: Option<egui::TouchId>,
    pub active_pointer_stroke: bool,
    pub(crate) tap_gesture: canvas::CanvasTapGestureState,
    pub(crate) multi_touch_camera: canvas::MultiTouchCameraState,
    pub(crate) live_action_started_s: Option<f64>,
    pub(crate) live_action_start_pos: Option<egui::Pos2>,
    pub(crate) live_action_is_pen: bool,
    pub(crate) constraint_arm_touch_seq: Option<u64>,
    pub(crate) touch_constraint_active: bool,
    pub(crate) pre_drag_selection: Option<Vec<SelectedObject>>,
    pub(crate) pre_drag_laser_len: Option<usize>,
    pub straighten_reference_point: Option<papercraft_geom::Point>,
    pub straighten_candidate_since_s: Option<f64>,
    pub export_path_stem: String,
    pub export_format: FileDialogKind,
    pub export_target_pages: Option<Vec<usize>>,
    pub export_page_scope: ExportPageScope,
    pub export_page_range_draft: String,
    pub export_separate_files: bool,
    pub export_print_mode: bool,
    pub export_feedback: Option<(bool, String)>,
    pub pdf_export_progress: Option<PdfExportProgressView>,
    pub print_progress: Option<PrintProgressView>,
    pub notebook_title_draft: String,
    pub notebook_cover_draft: papercraft_doc::NotebookCover,
    pub new_notebook_step: usize,
    pub new_notebook_preset: papercraft_doc::NotebookPreset,
    pub new_notebook_title: String,
    pub new_notebook_cover: papercraft_doc::NotebookCover,
    pub new_notebook_template: papercraft_doc::PaperTemplate,
    pub new_notebook_color: papercraft_doc::PaperColor,
    pub new_notebook_format: page_format_picker::PageFormatDraft,
    pub notebook_settings_step: usize,
    pub page_setup_format: page_format_picker::PageFormatDraft,
    pub page_setup_template: papercraft_doc::PaperTemplate,
    pub page_setup_color: papercraft_doc::PaperColor,
    pub page_setup_custom_template_id: Option<String>,
    pub page_setup_clear_custom: bool,
    pub page_setup_quarter_turns: i32,
    pub page_setup_apply_all: bool,
    pub cover_color_draft: customization_modals::CoverColorDraftState,
    pub cached_page_key: (usize, usize),
    pub cached_color_key: Option<(papercraft_doc::UiTheme, bool, papercraft_doc::PaperColor)>,
    pub motion: motion::MotionState,
    pub(crate) context_tray: toolbar::ContextTrayTransition,
    pub(crate) color_dock: toolbar::ColorDockState,
    pub color_picker: color_picker::ColorPickerState,
    pub account: account_modal::AccountDraftState,
    pub last_ctx_zoom: Option<f32>,
    pub freeform_lasso_mode: bool,
    pub shape_color_target: ShapeColorTarget,
    pub shape_border_enabled: bool,
    pub shape_border_color: Option<papercraft_color::Color>,
    pub shape_fill_enabled: bool,
    pub shape_fill_color: Option<papercraft_color::Color>,
    pub shape_line_style: papercraft_doc::ShapeLineStyle,
    pub laser_trail_mode: bool,
    pub laser_color: papercraft_color::Color,
    pub laser_points: Vec<LaserPoint>,
    pub scribble_erase_ghosts: Vec<ScribbleEraseGhost>,
    pub elements_popover_open: bool,
    pub elements_popover_anchor: Option<egui::Rect>,
    pub smoothing_popover_open: bool,
    pub smoothing_popover_anchor: Option<egui::Rect>,
    pub snap_popover_open: bool,
    pub snap_popover_anchor: Option<egui::Rect>,
    pub active_snap_guides: snap::ActiveSnapGuides,
    pub shape_snap_targets: Option<snap::AlignmentTargets>,
    pub stickers_tab: StickersTab,
    pub sticker_folder_filter: StickerFolderFilter,
    pub sticker_search: String,
    pub sticker_rename_id: Option<String>,
    pub sticker_rename_draft: String,
    pub sticker_rename_focus_pending: bool,
    pub sticker_folder_rename_target: Option<String>,
    pub sticker_folder_rename_draft: String,
    pub sticker_folder_rename_focus_pending: bool,
    pub pending_sticker_pack_import: bool,
    pub sticker_import_error: Option<String>,
    pub modal_open_seq: u64,
    pub(crate) save_sticker_step: SaveStickerStep,
    pub(crate) sticker_collection_name_draft: String,
    pub(crate) last_selection_anchor: Option<selection_popup::SelectionAnchorGeometry>,
    pub(crate) selection_popup: selection_popup::SelectionPopupState,
    pub(crate) save_sticker_targets: Vec<SelectedObject>,
    pub(crate) save_sticker_preview: Option<papercraft_doc::SavedElement>,
    pub(crate) save_sticker_focus_pending: bool,
    pub(crate) save_sticker_error: Option<String>,
    pub text_alignment_draft: papercraft_doc::TextAlignment,
    pub text_spans_draft: Vec<papercraft_doc::TextSpan>,
    pub text_prev_draft: String,
    pub text_edit_history_recorded: bool,
    pub text_edit_created_by_checkpoint: bool,
    pub text_draft_last_edit_ms: f64,
    pub text_draft_dirty_since_ms: f64,
    pub text_selection_bytes: Option<[usize; 2]>,
    pub text_selection_needs_restore: bool,
    pub text_editor_page_size: Option<[f32; 2]>,
    pub last_copied_plain_text: Option<String>,
    pub rich_fonts_installed: bool,
    pub last_canvas_rect: Option<egui::Rect>,
    pub last_home_rect: Option<egui::Rect>,
    pub last_tray_rect: Option<egui::Rect>,
    pub last_mobile_tool_dock_rect: Option<egui::Rect>,
    pub(crate) last_bottom_hud_rect: Option<egui::Rect>,
    pub(crate) last_pages_rect: Option<egui::Rect>,
    pub(crate) last_inspector_rect: Option<egui::Rect>,
    pub desktop_shortcut_feedback: Option<(bool, String)>,
    pub(crate) last_side_drawer: SideDrawerKind,
    pub safe_insets: SafeAreaInsets,
    pub last_viewport_width: f32,
    pub touch_ergonomics_active: bool,
    pub fullscreen_fallback: bool,
    pub infinite_presets_tab: InfinitePresetTab,
    pub infinite_preset_editor: infinite_preset_modal::InfinitePresetEditorDraft,
}

impl Default for ViewState {
    fn default() -> Self {
        let default_preset = papercraft_doc::NotebookPreset::EverydayLined;
        Self {
            screen: AppScreen::Home,
            open_tabs: Vec::new(),
            library_search: String::new(),
            library_show_trash: false,
            last_autosave_s: 0.0,
            last_view_dirty_sync_s: 0.0,
            autosave_backoff_s: 0.0,
            last_trash_cleanup_s: 0.0,
            zoom: 1.0,
            pan: [40.0, 24.0],
            fit_requested: true,
            pages_sidebar_open: true,
            inspector_open: false,
            active_modal: None,
            text_insert_mode: false,
            text_editing: false,
            text_editor_needs_focus: false,
            text_insert_position: [0.0, 0.0],
            text_draft: String::new(),
            text_edit_index: None,
            text_size_draft: 24.0,
            text_color_draft: papercraft_color::INK_PALETTE[1].color,
            text_font_draft: papercraft_doc::TextFont::Sans,
            text_line_spacing_draft: papercraft_doc::DEFAULT_TEXT_LINE_SPACING,
            text_letter_spacing_draft: papercraft_doc::DEFAULT_TEXT_LETTER_SPACING,
            text_max_width_draft: None,
            text_link_draft: None,
            text_link_input: String::new(),
            text_link_editor_open: false,
            copied_text_item: None,
            last_canvas_page_pos: None,
            text_insert_error: None,
            image_insert_error: None,
            pdf_import_error: None,
            pdf_import_in_flight: None,
            notebook_import: None,
            pdf_import_target: PdfImportTarget::NewNotebook,
            selected_text: None,
            selected_object: None,
            selected_objects: Vec::new(),
            selection_drag: None,
            text_style_open: false,
            paste_requested: false,
            shape_insert_mode: false,
            selected_shape_kind: ShapeKind::Rectangle,
            shape_angle_degrees: 0.0,
            shape_curve: papercraft_doc::GeometricShape::DEFAULT_SOFT_CORNER_CURVE,
            shape_drag_start: None,
            shape_drag_end: None,
            shape_drag_touch_id: None,
            ruler_active: false,
            ruler_initialized: false,
            ruler_center: [0.0, 0.0],
            ruler_angle: 0.0,
            ruler_length: 0.0,
            ruler_depth: 0.0,
            ruler_drag_mode: None,
            ruler_drag_touch_id: None,
            ruler_drag_anchor: None,
            ruler_drag_origin_center: [0.0, 0.0],
            ruler_drag_origin_angle: 0.0,
            ruler_stroke_edge: None,
            pending_delete_notebook: None,
            library_folder_filter: None,
            library_favorites_only: false,
            library_tag_filter: None,
            library_collapsed_folders: Vec::new(),
            folder_dialog_target: String::new(),
            folder_dialog_name: String::new(),
            folder_dialog_parent: String::new(),
            folder_dialog_move_notebook: None,
            folder_dialog_focus_pending: false,
            rename_notebook_index: None,
            rename_notebook_draft: String::new(),
            rename_notebook_focus_pending: false,
            folder_dialog_color: None,
            folder_color_draft: folder_modals::FolderColorDraftState::default(),
            tag_dialog_target: String::new(),
            tag_dialog_color: None,
            tag_color_draft: folder_modals::FolderColorDraftState::default(),
            folder_picker_new_open: false,
            folder_picker_new_name: String::new(),
            notebook_folder_draft: String::new(),
            notebook_favorite_draft: false,
            notebook_tags_draft: Vec::new(),
            notebook_tag_input_draft: String::new(),
            new_notebook_folder: String::new(),
            new_notebook_favorite: false,
            new_notebook_tags: Vec::new(),
            new_notebook_tag_input: String::new(),
            new_notebook_custom_template_id: None,
            tag_edit_index: None,
            tag_edit_draft: String::new(),
            tag_edit_focus_pending: false,
            pages_bookmarked_only: false,
            pages_select_mode: false,
            selected_page_indices: Vec::new(),
            pages_drag_source: None,
            pending_page_reorder: None,
            transfer_pages_list: Vec::new(),
            transfer_move_mode: false,
            transfer_create_new_notebook: false,
            transfer_target_notebook: 0,
            transfer_new_title: String::new(),
            transfer_merge_whole_notebook: None,
            transfer_merge_delete_source: false,
            pending_template_import: None,
            template_import_name: String::new(),
            template_import_pdf_page: 0,
            template_import_error: None,
            settings_tab: SettingsTab::Pen,
            pan_dragging: false,
            finger_pan_touch_id: None,
            finger_pan_start: None,
            finger_pan_last: None,
            finger_pan_started_s: None,
            finger_pan_origin_pan: None,
            finger_pan_engaged: false,
            active_touch_id: None,
            active_pointer_stroke: false,
            tap_gesture: canvas::CanvasTapGestureState::default(),
            multi_touch_camera: canvas::MultiTouchCameraState::default(),
            live_action_started_s: None,
            live_action_start_pos: None,
            live_action_is_pen: false,
            constraint_arm_touch_seq: None,
            touch_constraint_active: false,
            pre_drag_selection: None,
            pre_drag_laser_len: None,
            straighten_reference_point: None,
            straighten_candidate_since_s: None,
            export_path_stem: "exports/Quick_Notes".to_string(),
            export_format: FileDialogKind::Pdf,
            export_target_pages: None,
            export_page_scope: ExportPageScope::AllPages,
            export_page_range_draft: String::new(),
            export_separate_files: false,
            export_print_mode: false,
            export_feedback: None,
            pdf_export_progress: None,
            print_progress: None,
            notebook_title_draft: "Quick Notes".to_string(),
            notebook_cover_draft: papercraft_doc::NotebookCover::ClassicNavy,
            new_notebook_step: 0,
            new_notebook_preset: default_preset,
            new_notebook_title: default_preset.default_title().to_string(),
            new_notebook_cover: default_preset.cover(),
            new_notebook_template: default_preset.template(),
            new_notebook_color: default_preset.paper_color(),
            new_notebook_format: page_format_picker::PageFormatDraft::default_standard(),
            notebook_settings_step: 0,
            page_setup_format: page_format_picker::PageFormatDraft::default_standard(),
            page_setup_template: default_preset.template(),
            page_setup_color: default_preset.paper_color(),
            page_setup_custom_template_id: None,
            page_setup_clear_custom: false,
            page_setup_quarter_turns: 0,
            page_setup_apply_all: false,
            cover_color_draft: customization_modals::CoverColorDraftState::from_cover(
                default_preset.cover(),
            ),
            cached_page_key: (0, 0),
            cached_color_key: None,
            motion: motion::MotionState::default(),
            context_tray: toolbar::ContextTrayTransition::default(),
            color_dock: toolbar::ColorDockState::default(),
            color_picker: color_picker::ColorPickerState::default(),
            account: account_modal::AccountDraftState::default(),
            last_ctx_zoom: None,
            freeform_lasso_mode: false,
            shape_color_target: ShapeColorTarget::Border,
            shape_border_enabled: true,
            shape_border_color: None,
            shape_fill_enabled: false,
            shape_fill_color: None,
            shape_line_style: papercraft_doc::ShapeLineStyle::Solid,
            laser_trail_mode: true,
            laser_color: papercraft_color::Color::from_rgba8(0xEF, 0x44, 0x44, 255),
            laser_points: Vec::new(),
            scribble_erase_ghosts: Vec::new(),
            elements_popover_open: false,
            elements_popover_anchor: None,
            smoothing_popover_open: false,
            smoothing_popover_anchor: None,
            snap_popover_open: false,
            snap_popover_anchor: None,
            active_snap_guides: snap::ActiveSnapGuides::default(),
            shape_snap_targets: None,
            stickers_tab: StickersTab::Starter,
            sticker_folder_filter: StickerFolderFilter::All,
            sticker_search: String::new(),
            sticker_rename_id: None,
            sticker_rename_draft: String::new(),
            sticker_rename_focus_pending: false,
            sticker_folder_rename_target: None,
            sticker_folder_rename_draft: String::new(),
            sticker_folder_rename_focus_pending: false,
            pending_sticker_pack_import: false,
            sticker_import_error: None,
            modal_open_seq: 0,
            save_sticker_step: SaveStickerStep::default(),
            sticker_collection_name_draft: String::new(),
            last_selection_anchor: None,
            selection_popup: selection_popup::SelectionPopupState::default(),
            save_sticker_targets: Vec::new(),
            save_sticker_preview: None,
            save_sticker_focus_pending: false,
            save_sticker_error: None,
            text_alignment_draft: papercraft_doc::TextAlignment::Left,
            text_spans_draft: Vec::new(),
            text_prev_draft: String::new(),
            text_edit_history_recorded: false,
            text_edit_created_by_checkpoint: false,
            text_draft_last_edit_ms: 0.0,
            text_draft_dirty_since_ms: 0.0,
            text_selection_bytes: None,
            text_selection_needs_restore: false,
            text_editor_page_size: None,
            last_copied_plain_text: None,
            rich_fonts_installed: false,
            last_canvas_rect: None,
            last_home_rect: None,
            last_tray_rect: None,
            last_mobile_tool_dock_rect: None,
            last_bottom_hud_rect: None,
            last_pages_rect: None,
            last_inspector_rect: None,
            desktop_shortcut_feedback: None,
            last_side_drawer: SideDrawerKind::default(),
            safe_insets: SafeAreaInsets::ZERO,
            last_viewport_width: 0.0,
            touch_ergonomics_active: false,
            fullscreen_fallback: false,
            infinite_presets_tab: InfinitePresetTab::default(),
            infinite_preset_editor: infinite_preset_modal::InfinitePresetEditorDraft::default(),
        }
    }
}

impl ViewState {
    pub fn clear_selection(&mut self) {
        self.selected_text = None;
        self.selected_object = None;
        self.selected_objects.clear();
        self.selection_drag = None;
        self.pre_drag_selection = None;
        self.last_selection_anchor = None;
        self.selection_popup.reset();
        self.active_snap_guides.clear();
    }

    pub(crate) fn clear_sticker_renames(&mut self) {
        self.sticker_rename_id = None;
        self.sticker_rename_draft.clear();
        self.sticker_rename_focus_pending = false;
        self.sticker_folder_rename_target = None;
        self.sticker_folder_rename_draft.clear();
        self.sticker_folder_rename_focus_pending = false;
    }

    pub fn clear_shape_drag(&mut self) {
        self.shape_drag_start = None;
        self.shape_drag_end = None;
        self.shape_drag_touch_id = None;
        self.shape_snap_targets = None;
        self.live_action_started_s = None;
        self.live_action_start_pos = None;
        self.live_action_is_pen = false;
        self.constraint_arm_touch_seq = None;
        self.touch_constraint_active = false;
        self.active_snap_guides.clear();
    }
}

/// Active tab inside the Stickers & Elements popover.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StickersTab {
    #[default]
    Starter,
    Saved,
}

/// Active step inside the Save Sticker modal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SaveStickerStep {
    #[default]
    ChooseCollection,
    CreateCollection,
}

/// Folder filter used by the custom sticker library.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum StickerFolderFilter {
    #[default]
    All,
    Unfiled,
    Folder(String),
}

impl StickerFolderFilter {
    pub(crate) fn matches(&self, element: &papercraft_doc::SavedElement) -> bool {
        match self {
            Self::All => true,
            Self::Unfiled => element.folder_path.is_none(),
            Self::Folder(path) => element
                .folder_path
                .as_deref()
                .is_some_and(|folder| folder.eq_ignore_ascii_case(path)),
        }
    }

    pub(crate) fn compact_label(&self) -> &str {
        match self {
            Self::All => "All",
            Self::Unfiled => "Unfiled",
            Self::Folder(path) => path.as_str(),
        }
    }
}

/// File format selected in native Desktop or browser Open/Save dialogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileDialogKind {
    Pdf,
    Svg,
    Png,
    Pcraft,
    Package,
    StickerPack,
}

impl FileDialogKind {
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Svg => "svg",
            Self::Png => "png",
            Self::Pcraft => "pcraft",
            Self::Package => "pcraftpkg",
            Self::StickerPack => "pcraftstickers",
        }
    }

    pub const fn open_extensions(self) -> &'static [&'static str] {
        match self {
            Self::Pdf => &["pdf"],
            Self::Svg => &["svg"],
            Self::Png => &["png"],
            Self::Pcraft => &["pcraft", "ncraft", "goodnotes", "zip"],
            Self::Package => &["pcraftpkg", "ncraftpkg"],
            Self::StickerPack => &["pcraftstickers"],
        }
    }

    pub const fn filter_label(self) -> &'static str {
        match self {
            Self::Pdf => "PDF Document",
            Self::Svg => "SVG Vector Artwork",
            Self::Png => "PNG Image",
            Self::Pcraft => "PaperCraft Notebook",
            Self::Package => "PaperCraft Complete Package",
            Self::StickerPack => "PaperCraft Sticker Pack",
        }
    }

    pub const fn mime_type(self) -> &'static str {
        match self {
            Self::Pdf => "application/pdf",
            Self::Svg => "image/svg+xml",
            Self::Png => "image/png",
            Self::Pcraft | Self::Package | Self::StickerPack => "application/octet-stream",
        }
    }
}

/// File payload returned by an Open File picker or drag-and-drop operation.
#[derive(Clone, Debug)]
pub enum PickedOpenFile {
    Path(PathBuf),
    Bytes { name: String, bytes: Vec<u8> },
}

/// Completion event emitted by asynchronous file pickers or OS external open intents.
#[derive(Clone, Debug)]
pub enum AsyncFileEvent {
    Opened(PickedOpenFile),
    OpenedExternal(PickedOpenFile),
    /// A large notebook archive is being copied into app storage; the file follows as
    /// `Opened`/`OpenedExternal` with a path, or as `Error`.
    Preparing {
        name: String,
    },
    Saved {
        message: String,
    },
    Printed {
        message: String,
    },
    Cancelled,
    Error(String),
}

/// Image payload read from the OS clipboard by a platform hook.
#[derive(Clone, Debug)]
pub enum ClipboardImagePayload {
    EncodedBytes(Vec<u8>),
    FilePath(PathBuf),
}

/// Active browser persistence backend reported by the WebAssembly shell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WebStorageBackend {
    #[default]
    IndexedDb,
    LocalStorageFallback,
    MemoryOnly,
}

/// Live browser storage status, quota metrics, error state, and cross-tab sync activity.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebStorageStatus {
    pub backend: WebStorageBackend,
    pub persisted: Option<bool>,
    pub usage_bytes: Option<u64>,
    pub quota_bytes: Option<u64>,
    pub in_flight: bool,
    pub has_unsaved_error: bool,
    pub quota_exceeded: bool,
    pub storage_locked: bool,
    pub decode_error_count: usize,
    pub decode_error_summary: Option<String>,
    pub last_error: Option<String>,
    pub other_tab_active: bool,
    pub cross_tab_syncing: bool,
    pub cross_tab_error: Option<String>,
}

impl WebStorageStatus {
    /// Returns the fraction of estimated storage quota currently consumed (`0.0..=1.0`).
    #[must_use]
    pub fn usage_ratio(&self) -> Option<f64> {
        let usage = self.usage_bytes?;
        let quota = self.quota_bytes.filter(|&q| q > 0)?;
        Some((usage as f64 / quota as f64).clamp(0.0, 1.0))
    }

    /// Returns the estimated free storage capacity in bytes.
    #[must_use]
    pub fn remaining_bytes(&self) -> Option<u64> {
        let usage = self.usage_bytes?;
        let quota = self.quota_bytes?;
        Some(quota.saturating_sub(usage))
    }

    /// Returns `true` when browser storage usage reaches 80% or less than 50 MiB remains.
    #[must_use]
    pub fn is_low_quota(&self) -> bool {
        let ratio_high = self.usage_ratio().is_some_and(|r| r >= 0.80);
        let free_low = self
            .quota_bytes
            .filter(|&q| q > 0)
            .and(self.remaining_bytes())
            .is_some_and(|rem| rem < 50 * 1024 * 1024);
        ratio_high || free_low
    }
}

/// Browser visibility, focus, connectivity, and peer-sync lifecycle triggers emitted by the Web shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebSyncTriggerReason {
    TabVisible,
    TabHidden,
    WindowFocused,
    NetworkOnline,
    NetworkOffline,
    PeerSyncFinished,
}

/// Asynchronous storage status update, cross-tab patch, or sync lifecycle trigger emitted by the
/// WebAssembly persistence controller.
#[derive(Clone, Debug)]
pub enum WebStorageEvent {
    Status(WebStorageStatus),
    CommitAck(Box<papercraft_engine::web_storage::WebStorageCommitAck>),
    RemotePatch(Box<papercraft_engine::web_storage::WebStorageRemotePatch>),
    SyncTrigger(WebSyncTriggerReason),
}

pub type TabletPollFn = Box<dyn FnMut() -> Vec<stylus::PenSample>>;
pub type PenPointerIdFn = Box<dyn Fn() -> Option<u64>>;
pub type PenInProximityFn = Box<dyn Fn() -> bool>;
pub type PenInContactFn = Box<dyn Fn() -> bool>;
pub type HoverPenPointerIdFn = Box<dyn Fn() -> Option<u64>>;
pub type PointerDeviceKindFn = Box<dyn Fn() -> stylus::PointerDeviceKind>;
pub type TouchTransitionsFn = Box<dyn FnMut() -> Vec<stylus::PlatformTouchTransition>>;
pub type PenEndFn = Box<dyn Fn() -> Option<bool>>;
pub type BarrelDownFn = Box<dyn Fn() -> bool>;
pub type ButtonPressCountFn = Box<dyn FnMut() -> u32>;
pub type PenContactEventsFn = Box<dyn FnMut() -> Vec<stylus::PenContactEvent>>;
pub type StylusPointEventsFn = Box<dyn FnMut() -> Vec<stylus::PlatformStylusPointEvent>>;
pub type ConnectedPenDevicesFn = Box<dyn FnMut() -> Vec<stylus::ConnectedStylusInfo>>;
pub type PenDevicesDirtyFn = Box<dyn FnMut() -> bool>;
pub type PickSavePathFn = Box<dyn FnMut(FileDialogKind, &str) -> Option<PathBuf>>;
pub type SaveBytesDialogFn = Box<dyn FnMut(FileDialogKind, &str, Vec<u8>)>;
pub type PickOpenFileFn = Box<dyn FnMut(FileDialogKind) -> Option<PickedOpenFile>>;
pub type PollFileEventsFn = Box<dyn FnMut() -> Vec<AsyncFileEvent>>;
pub type OpenDroppedFileFn = Box<dyn FnMut(Arc<dyn egui::DroppedFile + Send + Sync>)>;
pub type SaveWebCacheFn = Box<dyn FnMut(&str)>;
pub type FlushWebStorageDeltaFn = Box<dyn FnMut(papercraft_engine::web_storage::WebStorageDelta)>;
pub type PollWebStorageEventsFn = Box<dyn FnMut() -> Vec<WebStorageEvent>>;
pub type RetryWebStorageWriteFn = Box<dyn FnMut()>;
pub type PickImageFileFn = Box<dyn FnMut() -> Option<PickedOpenFile>>;
pub type ClipboardImageFn = Box<dyn FnMut() -> Option<ClipboardImagePayload>>;
pub type ClipboardImageCandidatesFn = Box<dyn FnMut() -> Vec<ClipboardImagePayload>>;
pub type ClipboardTextFn = Box<dyn FnMut() -> Option<String>>;
pub type SetClipboardTextFn = Box<dyn FnMut(&str)>;
pub type OpenUrlFn = Box<dyn FnMut(&str)>;
pub type PastePollFn = Box<dyn FnMut() -> bool>;
pub type SyncDesktopShortcutFn = Box<dyn FnMut(bool) -> Result<String, String>>;
pub type NotifyWritingActiveFn = Box<dyn FnMut(bool)>;
pub type SafeInsetsFn = Box<dyn Fn() -> SafeAreaInsets>;
pub type PollBackPressedFn = Box<dyn FnMut() -> bool>;
pub type PollLifecycleFlushFn = Box<dyn FnMut() -> bool>;
pub type NotifyLifecycleFlushCompleteFn = Box<dyn FnMut()>;

/// Rasterized PNG payload for a single page handed off to browser direct printing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedPrintPage {
    pub width: u32,
    pub height: u32,
    pub png_bytes: Vec<u8>,
}

/// Multi-page PDF payload dispatched to a native desktop or Android print backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrintPdfPayload {
    pub job_title: String,
    pub pdf_bytes: Vec<u8>,
    pub page_count: usize,
    pub default_landscape: bool,
}

/// Native destination mode shown in the Export Notebook modal when Print Pages is selected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrintDestinationKind {
    #[default]
    SystemPrintDialog,
    BrowserPrintDialog,
    AndroidPrintService,
}

/// Native OS print destination prepared synchronously on the UI thread prior to worker execution.
pub struct PreparedPrintSession {
    pub page_subselection: Option<Vec<usize>>,
    pub execute: PrintPdfFn,
}

pub type PrintPdfFn = Arc<
    dyn Fn(
            PrintPdfPayload,
            Arc<AtomicBool>,
            Arc<AtomicUsize>,
            Arc<dyn Fn() + Send + Sync>,
        ) -> Result<String, String>
        + Send
        + Sync,
>;
pub type PreparePrintSessionFn =
    Box<dyn FnMut(&str, usize) -> Result<Option<PreparedPrintSession>, String>>;
pub type PrintPdfMainThreadFn = Box<dyn FnMut(PrintPdfPayload) -> Result<Option<String>, String>>;
pub type PrintWebPagesFn = Box<dyn FnMut(&str, Vec<PreparedPrintPage>) -> Result<String, String>>;

/// Incremental platform text-input event injected into the focused `egui::TextEdit`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlatformTextEditEvent {
    InsertText(String),
    Backspace(usize),
    DeleteForward(usize),
    MoveCaret(isize),
    SelectRight(usize),
    Enter,
    KeyboardDismissed,
}

/// Snapshot of the focused text widget sent to platform IME hosts when focus changes.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PlatformImeSession {
    pub text: String,
    pub selection_start_char: usize,
    pub selection_end_char: usize,
    pub is_password: bool,
    pub is_multiline: bool,
}

pub type PollTextEditEventsFn = Box<dyn FnMut() -> Vec<PlatformTextEditEvent>>;
pub type SyncImeSessionFn = Box<dyn FnMut(&PlatformImeSession)>;
pub type ShowSoftKeyboardFn = Box<dyn FnMut()>;
pub type HideSoftKeyboardFn = Box<dyn FnMut()>;
pub type SmallestScreenWidthDpFn = Box<dyn Fn() -> u32>;
pub type FullscreenSupportedFn = Box<dyn Fn() -> bool>;
pub type IsFullscreenFn = Box<dyn Fn() -> bool>;
pub type SetFullscreenFn = Box<dyn FnMut(bool)>;

#[derive(Default)]
pub struct PlatformHooks {
    pub tablet_poll: Option<TabletPollFn>,
    pub pen_pointer_id: Option<PenPointerIdFn>,
    pub pen_in_proximity: Option<PenInProximityFn>,
    pub pen_in_contact: Option<PenInContactFn>,
    pub hover_pen_pointer_id: Option<HoverPenPointerIdFn>,
    pub pointer_device_kind: Option<PointerDeviceKindFn>,
    pub touch_transitions: Option<TouchTransitionsFn>,
    pub pen_end: Option<PenEndFn>,
    pub barrel_down: Option<BarrelDownFn>,
    pub secondary_barrel_down: Option<BarrelDownFn>,
    pub barrel_press_count: Option<ButtonPressCountFn>,
    pub secondary_barrel_press_count: Option<ButtonPressCountFn>,
    pub pen_contact_events: Option<PenContactEventsFn>,
    pub stylus_point_events: Option<StylusPointEventsFn>,
    pub connected_pen_devices: Option<ConnectedPenDevicesFn>,
    pub pen_devices_dirty: Option<PenDevicesDirtyFn>,
    pub pick_save_path: Option<PickSavePathFn>,
    pub save_bytes_dialog: Option<SaveBytesDialogFn>,
    pub pick_open_file: Option<PickOpenFileFn>,
    pub poll_file_events: Option<PollFileEventsFn>,
    pub open_dropped_file: Option<OpenDroppedFileFn>,
    pub save_web_cache: Option<SaveWebCacheFn>,
    pub flush_web_storage_delta: Option<FlushWebStorageDeltaFn>,
    pub poll_web_storage_events: Option<PollWebStorageEventsFn>,
    pub retry_web_storage_write: Option<RetryWebStorageWriteFn>,
    pub notify_writing_active: Option<NotifyWritingActiveFn>,
    pub web_pdf_worker: Option<WebPdfWorkerHooks>,
    pub web_sync_dispatch: Option<sync_worker::WebSyncDispatchFn>,
    pub pick_image_file: Option<PickImageFileFn>,
    pub clipboard_image: Option<ClipboardImageFn>,
    pub clipboard_image_candidates: Option<ClipboardImageCandidatesFn>,
    pub clipboard_text: Option<ClipboardTextFn>,
    pub set_clipboard_text: Option<SetClipboardTextFn>,
    pub open_url: Option<OpenUrlFn>,
    pub paste_poll: Option<PastePollFn>,
    pub sync_desktop_shortcut: Option<SyncDesktopShortcutFn>,
    pub enable_auto_update_check: bool,
    pub safe_insets: Option<SafeInsetsFn>,
    pub poll_back_pressed: Option<PollBackPressedFn>,
    pub poll_lifecycle_flush: Option<PollLifecycleFlushFn>,
    pub notify_lifecycle_flush_complete: Option<NotifyLifecycleFlushCompleteFn>,
    pub poll_text_edit_events: Option<PollTextEditEventsFn>,
    pub sync_ime_session: Option<SyncImeSessionFn>,
    pub show_soft_keyboard: Option<ShowSoftKeyboardFn>,
    pub hide_soft_keyboard: Option<HideSoftKeyboardFn>,
    pub prefer_touch_layout: bool,
    pub prefer_compact_phone_layout: bool,
    pub smallest_screen_width_dp: Option<SmallestScreenWidthDpFn>,
    pub print_destination: PrintDestinationKind,
    pub prepare_print_session: Option<PreparePrintSessionFn>,
    pub print_pdf: Option<PrintPdfFn>,
    pub print_pdf_on_main_thread: Option<PrintPdfMainThreadFn>,
    pub print_web_pages: Option<PrintWebPagesFn>,
    pub fullscreen_supported: Option<FullscreenSupportedFn>,
    pub is_fullscreen: Option<IsFullscreenFn>,
    pub set_fullscreen: Option<SetFullscreenFn>,
}

use papercraft_engine::AutosaveJob;

#[cfg(not(target_arch = "wasm32"))]
struct BackgroundAutosave {
    tx: Option<mpsc::Sender<Vec<AutosaveJob>>>,
    failed_rx: mpsc::Receiver<(usize, PathBuf, String)>,
    completed_ok_count: Arc<AtomicU64>,
    last_seen_ok: u64,
    handle: Option<std::thread::JoinHandle<()>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl BackgroundAutosave {
    fn start(path_io: Arc<papercraft_engine::PathIoCoordinator>) -> Result<Self, Vec<AutosaveJob>> {
        let (tx, rx) = mpsc::channel::<Vec<AutosaveJob>>();
        let (failed_tx, failed_rx) = mpsc::channel::<(usize, PathBuf, String)>();
        let completed_ok_count = Arc::new(AtomicU64::new(0));
        let worker_ok_count = Arc::clone(&completed_ok_count);
        let handle = std::thread::Builder::new()
            .name("papercraft-autosave".to_string())
            .spawn(move || {
                while let Ok(mut batch) = rx.recv() {
                    while let Ok(more) = rx.try_recv() {
                        batch.extend(more);
                    }
                    flush_autosave_batch(batch, &path_io, &failed_tx, &worker_ok_count);
                }
            })
            .ok();
        match handle {
            Some(handle) => Ok(Self {
                tx: Some(tx),
                failed_rx,
                completed_ok_count,
                last_seen_ok: 0,
                handle: Some(handle),
            }),
            None => Err(Vec::new()),
        }
    }

    fn enqueue(&mut self, jobs: Vec<AutosaveJob>) -> Result<(), Vec<AutosaveJob>> {
        if jobs.is_empty() {
            return Ok(());
        }
        if let Some(tx) = &self.tx {
            match tx.send(jobs) {
                Ok(()) => Ok(()),
                Err(mpsc::SendError(unsent)) => {
                    self.tx = None;
                    Err(unsent)
                }
            }
        } else {
            Err(jobs)
        }
    }

    fn requeue_failures(&mut self, session: &mut Session) -> (bool, bool) {
        let current_ok = self.completed_ok_count.load(Ordering::Relaxed);
        let had_ok = current_ok > self.last_seen_ok;
        self.last_seen_ok = current_ok;
        let mut had_err = false;
        while let Ok((slot_idx, path, err)) = self.failed_rx.try_recv() {
            had_err = true;
            session.mark_slot_dirty_if_matching(slot_idx, &path);
            session.record_local_write_error(err);
        }
        (had_ok, had_err)
    }

    fn shutdown(&mut self, session: &mut Session) {
        self.tx = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        let _ = self.requeue_failures(session);
    }
}

#[cfg(target_arch = "wasm32")]
struct BackgroundAutosave;

#[cfg(target_arch = "wasm32")]
impl BackgroundAutosave {
    fn start(
        _path_io: Arc<papercraft_engine::PathIoCoordinator>,
    ) -> Result<Self, Vec<AutosaveJob>> {
        Err(Vec::new())
    }

    fn enqueue(&mut self, _jobs: Vec<AutosaveJob>) -> Result<(), Vec<AutosaveJob>> {
        Err(_jobs)
    }

    fn requeue_failures(&mut self, _session: &mut Session) -> (bool, bool) {
        (false, false)
    }

    fn shutdown(&mut self, _session: &mut Session) {}
}

#[cfg(not(target_arch = "wasm32"))]
fn flush_autosave_batch(
    jobs: Vec<AutosaveJob>,
    path_io: &papercraft_engine::PathIoCoordinator,
    failed_tx: &mpsc::Sender<(usize, PathBuf, String)>,
    completed_ok_count: &AtomicU64,
) {
    // Keep only the latest epoch snapshot per file path when multiple edits accumulated.
    let mut latest_by_path: HashMap<PathBuf, (usize, u64, Arc<Document>)> = HashMap::new();
    for job in jobs {
        match latest_by_path.entry(job.path) {
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                if entry.get().1 <= job.epoch {
                    entry.insert((job.slot_idx, job.epoch, job.doc));
                }
            }
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert((job.slot_idx, job.epoch, job.doc));
            }
        }
    }
    for (path, (slot_idx, epoch, doc)) in latest_by_path {
        match path_io.write_document_if_current(&path, epoch, &doc) {
            Ok(true) => {
                completed_ok_count.fetch_add(1, Ordering::Relaxed);
            }
            Ok(false) => {}
            Err(err) => {
                let _ = failed_tx.send((slot_idx, path, err));
            }
        }
    }
}

fn write_jobs_sync(session: &mut Session, jobs: Vec<AutosaveJob>) -> bool {
    let path_io = session.path_io_coordinator();
    let mut had_err = false;
    for job in jobs {
        if let Err(err) = path_io.write_document_if_current(&job.path, job.epoch, &job.doc) {
            had_err = true;
            session.mark_slot_dirty_if_matching(job.slot_idx, &job.path);
            session.record_local_write_error(err);
        }
    }
    if !had_err && !session.has_dirty_notebooks() {
        session.clear_local_write_error();
    }
    had_err
}

#[cfg(not(target_arch = "wasm32"))]
struct PendingPdfImportState {
    target: PdfImportTarget,
    rx: mpsc::Receiver<Result<papercraft_engine::PreparedPdfImport, String>>,
}

#[cfg(not(target_arch = "wasm32"))]
struct DesktopPdfExportState {
    cancel_flag: Arc<AtomicBool>,
    pages_done: Arc<AtomicUsize>,
    pages_total: usize,
    file_index: Arc<AtomicUsize>,
    file_total: usize,
    separate_files: bool,
    cancelling: bool,
    rx: mpsc::Receiver<Result<String, String>>,
}

#[cfg(not(target_arch = "wasm32"))]
struct DesktopPdfWorkerArgs<'a> {
    doc: Arc<Document>,
    path: &'a std::path::Path,
    pages: &'a [usize],
    separate_files: bool,
    cancel_flag: &'a AtomicBool,
    pages_done: &'a AtomicUsize,
    file_index: &'a AtomicUsize,
    ctx: &'a egui::Context,
}

#[cfg(not(target_arch = "wasm32"))]
fn write_pdf_file_bytes(dest: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to prepare export folder: {err}"))?;
    }
    std::fs::write(dest, bytes).map_err(|err| format!("Failed to write PDF file: {err}"))
}

#[cfg(not(target_arch = "wasm32"))]
fn run_desktop_pdf_export_worker(args: DesktopPdfWorkerArgs<'_>) -> Result<String, String> {
    if !args.separate_files {
        let mut job = PdfExportJob::new(args.doc, Some(args.pages.to_vec()));
        let bytes = loop {
            if args.cancel_flag.load(Ordering::Relaxed) {
                return Err("Export cancelled.".to_string());
            }
            match job.step_one() {
                PdfExportStep::InProgress { done, .. } => {
                    args.pages_done.store(done, Ordering::Relaxed);
                    args.ctx.request_repaint();
                }
                PdfExportStep::Finished(bytes) => break bytes,
            }
        };
        if args.cancel_flag.load(Ordering::Relaxed) {
            return Err("Export cancelled.".to_string());
        }
        write_pdf_file_bytes(args.path, &bytes)?;
        let count = args.pages.len().max(1);
        return Ok(format!(
            "Exported {count}-page PDF to `{}` ({} bytes).",
            args.path.to_string_lossy(),
            bytes.len()
        ));
    }

    for (order_idx, &page_idx) in args.pages.iter().enumerate() {
        if args.cancel_flag.load(Ordering::Relaxed) {
            return Err("Export cancelled.".to_string());
        }
        args.file_index.store(order_idx, Ordering::Relaxed);
        let mut job = PdfExportJob::new(Arc::clone(&args.doc), Some(vec![page_idx]));
        let bytes = loop {
            if args.cancel_flag.load(Ordering::Relaxed) {
                return Err("Export cancelled.".to_string());
            }
            if let PdfExportStep::Finished(bytes) = job.step_one() {
                break bytes;
            }
        };
        if args.cancel_flag.load(Ordering::Relaxed) {
            return Err("Export cancelled.".to_string());
        }
        let dest = export_modal::numbered_export_path(
            args.path,
            order_idx,
            page_idx,
            FileDialogKind::Pdf.extension(),
        );
        write_pdf_file_bytes(&dest, &bytes)?;
        args.pages_done.store(order_idx + 1, Ordering::Relaxed);
        args.ctx.request_repaint();
    }
    Ok(format!(
        "Exported {} separate {} files in selection order.",
        args.pages.len(),
        FileDialogKind::Pdf.extension()
    ))
}

enum ChunkedPdfExportState {
    Single {
        job: PdfExportJob,
        file_name: String,
        total_pages: usize,
    },
    Separate {
        doc: Arc<Document>,
        pages: Vec<usize>,
        next_idx: usize,
        current_job: Option<PdfExportJob>,
        title_stem: String,
    },
}

enum ActivePdfExport {
    #[cfg(not(target_arch = "wasm32"))]
    DesktopThread(DesktopPdfExportState),
    Chunked(Box<ChunkedPdfExportState>),
}

#[cfg(not(target_arch = "wasm32"))]
enum DesktopPrintWorkerMode {
    Execute(PrintPdfFn),
    ReturnToMainThread,
}

#[cfg(not(target_arch = "wasm32"))]
enum DesktopPrintWorkerOutcome {
    Completed(Result<String, String>),
    ReadyForMainThread(PrintPdfPayload),
}

#[cfg(not(target_arch = "wasm32"))]
struct DesktopPrintState {
    cancel_flag: Arc<AtomicBool>,
    phase: Arc<AtomicUsize>,
    pages_done: Arc<AtomicUsize>,
    pages_total: usize,
    cancelling: bool,
    rx: mpsc::Receiver<DesktopPrintWorkerOutcome>,
}

#[cfg(not(target_arch = "wasm32"))]
struct DesktopPrintWorkerArgs {
    doc: Arc<Document>,
    job_title: String,
    pages: Vec<usize>,
    mode: DesktopPrintWorkerMode,
    cancel_flag: Arc<AtomicBool>,
    phase: Arc<AtomicUsize>,
    pages_done: Arc<AtomicUsize>,
    ctx: egui::Context,
}

#[cfg(not(target_arch = "wasm32"))]
fn run_desktop_print_worker(args: DesktopPrintWorkerArgs) -> DesktopPrintWorkerOutcome {
    let mut job = PdfExportJob::new(Arc::clone(&args.doc), Some(args.pages.clone()));
    let pdf_bytes = loop {
        if args.cancel_flag.load(Ordering::Relaxed) {
            return DesktopPrintWorkerOutcome::Completed(Err("Print cancelled.".to_string()));
        }
        match job.step_one() {
            PdfExportStep::InProgress { done, .. } => {
                args.pages_done.store(done, Ordering::Relaxed);
                args.ctx.request_repaint();
            }
            PdfExportStep::Finished(bytes) => break bytes,
        }
    };
    if args.cancel_flag.load(Ordering::Relaxed) {
        return DesktopPrintWorkerOutcome::Completed(Err("Print cancelled.".to_string()));
    }
    let default_landscape = args
        .pages
        .first()
        .and_then(|&idx| args.doc.with_resolved_page(idx, |p| p.width > p.height))
        .unwrap_or(false);
    args.phase.store(1, Ordering::Relaxed);
    args.pages_done.store(0, Ordering::Relaxed);
    args.ctx.request_repaint();

    let payload = PrintPdfPayload {
        job_title: args.job_title,
        pdf_bytes,
        page_count: args.pages.len().max(1),
        default_landscape,
    };
    match args.mode {
        DesktopPrintWorkerMode::Execute(print_fn) => {
            let repaint_ctx = args.ctx.clone();
            let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                repaint_ctx.request_repaint();
            });
            DesktopPrintWorkerOutcome::Completed((print_fn)(
                payload,
                args.cancel_flag,
                args.pages_done,
                repaint,
            ))
        }
        DesktopPrintWorkerMode::ReturnToMainThread => {
            DesktopPrintWorkerOutcome::ReadyForMainThread(payload)
        }
    }
}

enum ChunkedWebPrintState {
    BuildingPdf {
        job: Box<PdfExportJob>,
        job_title: String,
        total_pages: usize,
    },
    RasterizingPages {
        pdf_bytes: Arc<Vec<u8>>,
        job_title: String,
        next_page: usize,
        total_pages: usize,
        rendered: Vec<PreparedPrintPage>,
    },
}

enum ActivePrintJob {
    #[cfg(not(target_arch = "wasm32"))]
    DesktopThread(DesktopPrintState),
    ChunkedWeb(Box<ChunkedWebPrintState>),
}

/// Top-level `eframe::App` wrapping the headless [`Session`].
pub(crate) enum PendingWebStorageApply {
    CommitAck(Box<papercraft_engine::web_storage::WebStorageCommitAck>),
    RemotePatch(Box<papercraft_engine::web_storage::WebStorageRemotePatch>),
}

pub struct PaperCraftApp {
    pub session: Session,
    pub stylus: stylus::Stylus,
    pub view: ViewState,
    pub hooks: PlatformHooks,
    pub mesh_cache: HashMap<StrokeId, (Arc<InkStroke>, f32, RibbonMesh)>,
    pub(crate) image_textures: HashMap<usize, canvas::CachedPageImageTexture>,
    pub(crate) canvas_cache: canvas::CanvasRenderCache,
    autosave: Option<BackgroundAutosave>,
    pub(crate) sync_worker: sync_worker::BackgroundSyncWorker,
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    pub(crate) updater: papercraft_updater::UpdateWorker,
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    startup_update_checked: bool,
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    startup_desktop_shortcut_synced: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pdf_import_job: Option<PendingPdfImportState>,
    notebook_import_job: Option<notebook_import::NotebookImportJob>,
    /// Drop the next staged archive: its import was cancelled while it was still copying.
    notebook_import_discard: bool,
    active_pdf_export: Option<ActivePdfExport>,
    pub(crate) pdf_export_stepped_in_show_ui: bool,
    active_print_job: Option<ActivePrintJob>,
    pub(crate) print_job_stepped_in_show_ui: bool,
    last_ctx: Option<egui::Context>,
    frame_counter: u64,
    last_saved_cache_state: Option<WebCacheStateKey>,
    last_writing_activity_ms: f64,
    last_web_pending_check_ms: f64,
    last_notified_writing_active: bool,
    last_stylus_device_poll_s: f64,
    stylus_synced_in_raw_hook: bool,
    pub(crate) wgpu_enabled: bool,
    pub web_storage_status: Option<WebStorageStatus>,
    web_storage_low_quota_dismissed: bool,
    web_storage_cross_tab_error_dismissed: bool,
    web_storage_decode_error_dismissed: bool,
    local_storage_prefs_warning_dismissed: bool,
    local_storage_decode_warning_dismissed: bool,
    pending_web_storage_updates: VecDeque<PendingWebStorageApply>,
    pub(crate) web_tab_visible: bool,
    pub(crate) last_viewport_focused: bool,
    ime_focused_widget: Option<egui::Id>,
    ime_last_synced: Option<PlatformImeSession>,
    ime_events_injected_this_frame: bool,
    ime_dismissed_this_frame: bool,
    last_default_toolbar_check_rev: u64,
    last_compact_phone_observed: bool,
    last_egui_copy_text: Option<String>,
    suppress_next_page_paste: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct WebCacheStateKey {
    revision: u64,
    notebook_count: usize,
    trashed_count: usize,
    signed_in: bool,
    viewing_cloud: bool,
    local_profile_count: usize,
    remembered_server_count: usize,
    pending_changes: usize,
    needs_initial_nickname: bool,
    last_sync_at_ms: Option<i64>,
    active_notebook: usize,
}

impl WebCacheStateKey {
    fn same_except_revision(self, other: Self) -> bool {
        self.notebook_count == other.notebook_count
            && self.trashed_count == other.trashed_count
            && self.signed_in == other.signed_in
            && self.viewing_cloud == other.viewing_cloud
            && self.local_profile_count == other.local_profile_count
            && self.remembered_server_count == other.remembered_server_count
            && self.pending_changes == other.pending_changes
            && self.needs_initial_nickname == other.needs_initial_nickname
            && self.last_sync_at_ms == other.last_sync_at_ms
            && self.active_notebook == other.active_notebook
    }
}

impl Default for PaperCraftApp {
    fn default() -> Self {
        Self::new(Session::default(), PlatformHooks::default())
    }
}

pub(crate) const BRAND_DISPLAY_FAMILY: &str = "BrandDisplay";
pub(crate) const BRAND_DISPLAY_BOLD_TTF: &[u8] =
    include_bytes!("../assets/fonts/BricolageGrotesque-Bold.ttf");

impl PaperCraftApp {
    pub fn new(session: Session, mut hooks: PlatformHooks) -> Self {
        let mut account = account_modal::AccountDraftState {
            server_url: session.preferred_server_url().to_string(),
            ..Default::default()
        };
        let initial_modal = if session.should_show_welcome_banner() {
            Some(modal::ActiveModal::WelcomeBanner)
        } else if session.needs_initial_nickname() && !session.has_any_saved_accounts() {
            account.select_local_focus_pending = true;
            Some(modal::ActiveModal::FirstAccessNickname)
        } else if session.should_show_startup_account_picker() {
            account.profile_probe_pending = true;
            Some(modal::ActiveModal::SelectLocalAccount)
        } else {
            None
        };
        let prefer_touch_layout = hooks.prefer_touch_layout;
        let view = ViewState {
            notebook_title_draft: session.doc.title.clone(),
            notebook_cover_draft: session.doc.cover,
            export_path_stem: inspector::title_to_export_stem(&session.doc.title),
            pages_sidebar_open: !prefer_touch_layout,
            touch_ergonomics_active: prefer_touch_layout,
            account,
            active_modal: initial_modal,
            ..Default::default()
        };
        let mut stylus = stylus::Stylus::default();
        if let Some(query) = hooks.connected_pen_devices.as_mut() {
            stylus.set_connected_devices(query());
        }
        let mut app = Self {
            session,
            stylus,
            view,
            hooks,
            mesh_cache: HashMap::new(),
            image_textures: HashMap::new(),
            canvas_cache: canvas::CanvasRenderCache::default(),
            autosave: None,
            sync_worker: sync_worker::BackgroundSyncWorker::new(),
            #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
            updater: papercraft_updater::UpdateWorker::new(
                papercraft_updater::AppId::PaperCraft,
                env!("CARGO_PKG_VERSION"),
            ),
            #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
            startup_update_checked: false,
            #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
            startup_desktop_shortcut_synced: false,
            #[cfg(not(target_arch = "wasm32"))]
            pdf_import_job: None,
            notebook_import_job: None,
            notebook_import_discard: false,
            active_pdf_export: None,
            pdf_export_stepped_in_show_ui: false,
            active_print_job: None,
            print_job_stepped_in_show_ui: false,
            last_ctx: None,
            frame_counter: 0,
            last_saved_cache_state: None,
            last_writing_activity_ms: -10_000.0,
            last_web_pending_check_ms: -10_000.0,
            last_notified_writing_active: false,
            last_stylus_device_poll_s: -10.0,
            stylus_synced_in_raw_hook: false,
            wgpu_enabled: false,
            web_storage_status: None,
            web_storage_low_quota_dismissed: false,
            web_storage_cross_tab_error_dismissed: false,
            web_storage_decode_error_dismissed: false,
            local_storage_prefs_warning_dismissed: false,
            local_storage_decode_warning_dismissed: false,
            pending_web_storage_updates: VecDeque::new(),
            web_tab_visible: true,
            last_viewport_focused: true,
            ime_focused_widget: None,
            ime_last_synced: None,
            ime_events_injected_this_frame: false,
            ime_dismissed_this_frame: false,
            last_default_toolbar_check_rev: 0,
            last_compact_phone_observed: false,
            last_egui_copy_text: None,
            suppress_next_page_paste: false,
        };
        app.apply_platform_default_toolbar_position_if_needed();
        app.last_default_toolbar_check_rev = app.session.revision;
        app.last_compact_phone_observed = app.is_compact_phone();
        app
    }

    /// True when the host reports a compact smartphone form factor (`smallestScreenWidthDp < 600`).
    #[must_use]
    pub(crate) fn is_compact_phone(&self) -> bool {
        if let Some(query) = self.hooks.smallest_screen_width_dp.as_ref() {
            let sw = query();
            if sw > 0 {
                return sw < 600;
            }
        }
        self.hooks.prefer_compact_phone_layout
    }

    /// True when compact smartphone layout adaptations should activate (Android smartphones
    /// `< 600dp`, explicit `prefer_compact_phone_layout`, or touch-first compact viewports
    /// whose shorter screen dimension is `< 600` when no `smallestScreenWidthDp` hook exists).
    /// Tablets (`>= 600dp`) and desktop windows always return `false`.
    #[must_use]
    pub(crate) fn is_mobile_layout(&self, ctx: &egui::Context) -> bool {
        if let Some(query) = self.hooks.smallest_screen_width_dp.as_ref() {
            let sw = query();
            if sw > 0 {
                return sw < 600;
            }
        }
        if self.hooks.prefer_compact_phone_layout {
            return true;
        }
        if self.view.touch_ergonomics_active {
            let vp = ctx.content_rect();
            let short_side = vp.width().min(vp.height());
            return vp.is_positive()
                && short_side.is_finite()
                && short_side > 0.0
                && short_side < 600.0;
        }
        false
    }

    /// True when horizontal editor toolbars (`Top` / `Bottom`) split on mobile so the primary
    /// chrome stays on its configured edge and tools sit in a single scrollable opposite-edge strip.
    #[must_use]
    pub(crate) fn uses_mobile_split_horizontal_toolbar(&self, ctx: &egui::Context) -> bool {
        self.session.prefs.toolbar_position.is_horizontal()
            && self.is_mobile_layout(ctx)
            && !toolbar::is_compact_ime_single_bar_mode(self, ctx)
    }

    /// Applies `ToolbarPosition::Left` as the initial platform default on smartphones when the
    /// user has not yet persisted or chosen an explicit toolbar edge.
    pub(crate) fn apply_platform_default_toolbar_position_if_needed(&mut self) {
        if self.is_compact_phone() && !self.session.prefs.has_explicit_toolbar_position() {
            let _ = self.session.execute(
                "theme.set",
                &json!({
                    "toolbar_position": "Left",
                    "mark_toolbar_position_customized": false,
                    "persist": false
                }),
            );
        }
    }

    /// True when a hardware stylus or pen digitizer has been detected or seen in this session.
    #[must_use]
    pub fn is_stylus_connected(&self) -> bool {
        self.stylus.is_connected()
    }

    /// Initializes the GPU-retained stroke rendering pipelines when running under `eframe`'s `wgpu` backend.
    pub fn init_wgpu(&mut self, render_state: Option<&eframe::egui_wgpu::RenderState>) {
        gpu_ink::init_wgpu_state(self, render_state);
    }

    pub(crate) fn load_picked_open_file(&mut self, picked: PickedOpenFile) -> bool {
        if is_picked_package(&picked) {
            return self.import_package_from_picked(picked);
        }
        if is_picked_sticker_pack(&picked) {
            return finish_sticker_pack_import_from_picked(self, picked);
        }
        if is_picked_pdf(&picked) {
            let target = self.view.pdf_import_target;
            return self.import_pdf_from_picked(picked, target);
        }
        if notebook_import::is_notebook_archive(&picked) {
            return notebook_import::start(self, picked);
        }
        let result = match picked {
            PickedOpenFile::Path(path) => self
                .session
                .execute("notebook.load", &json!({ "path": path.to_string_lossy() })),
            PickedOpenFile::Bytes { name, bytes } => {
                if papercraft_engine::looks_like_package_bytes(&bytes) {
                    return self.import_package_from_picked(PickedOpenFile::Bytes { name, bytes });
                }
                if papercraft_engine::looks_like_sticker_pack_bytes(&bytes) {
                    return finish_sticker_pack_import_from_picked(
                        self,
                        PickedOpenFile::Bytes { name, bytes },
                    );
                }
                self.session.load_notebook_bytes(&bytes, Some(&name), false)
            }
        };
        match result {
            Ok(_) => {
                sync_view_to_active_notebook(self);
                self.view.inspector_open = false;
                self.view.screen = AppScreen::Editor;
                tab_strip::sync_open_tabs(self);
                if self.view.active_modal == Some(modal::ActiveModal::Export) {
                    modal::close(self);
                }
                true
            }
            Err(err) => {
                self.session.last_export_status = Some(err.to_string());
                false
            }
        }
    }

    pub(crate) fn import_package_from_picked(&mut self, picked: PickedOpenFile) -> bool {
        let res = match picked {
            PickedOpenFile::Path(path) => self
                .session
                .execute("package.import", &json!({ "path": path.to_string_lossy() }))
                .map(|_| ()),
            PickedOpenFile::Bytes { bytes, .. } => {
                self.session.import_package_bytes(&bytes).map(|_| ())
            }
        };
        match res {
            Ok(()) => {
                sync_view_to_active_notebook(self);
                self.mesh_cache.clear();
                self.view.inspector_open = false;
                tab_strip::sync_open_tabs(self);
                if self.view.active_modal == Some(modal::ActiveModal::Export) {
                    modal::close(self);
                }
                true
            }
            Err(err) => {
                self.session.last_export_status = Some(err.to_string());
                false
            }
        }
    }

    pub(crate) fn trigger_export_package_dialog(&mut self) -> bool {
        let default_name = "PaperCraft_Complete_Package.pcraftpkg".to_string();
        if let Some(pick_save) = self.hooks.pick_save_path.as_mut() {
            let Some(path) = pick_save(FileDialogKind::Package, &default_name) else {
                self.session.last_export_status = Some("Package export cancelled.".to_string());
                return false;
            };
            return match self
                .session
                .execute("package.export", &json!({ "path": path.to_string_lossy() }))
            {
                Ok(_) => true,
                Err(err) => {
                    self.session.last_export_status = Some(err.to_string());
                    false
                }
            };
        }
        if let Some(save_bytes) = self.hooks.save_bytes_dialog.as_mut() {
            return match self.session.export_package_bytes() {
                Ok(bytes) => {
                    save_bytes(FileDialogKind::Package, &default_name, bytes);
                    true
                }
                Err(err) => {
                    self.session.last_export_status = Some(err.to_string());
                    false
                }
            };
        }
        let path = inspector::export_target_with_ext(&self.view.export_path_stem, "pcraftpkg");
        match self
            .session
            .execute("package.export", &json!({ "path": path }))
        {
            Ok(_) => true,
            Err(err) => {
                self.session.last_export_status = Some(err.to_string());
                false
            }
        }
    }

    pub(crate) fn trigger_import_package_dialog(&mut self) -> bool {
        if let Some(pick) = self.hooks.pick_open_file.as_mut() {
            return match pick(FileDialogKind::Package) {
                Some(picked) => self.import_package_from_picked(picked),
                None => false,
            };
        }
        let path = inspector::export_target_with_ext(&self.view.export_path_stem, "pcraftpkg");
        self.import_package_from_picked(PickedOpenFile::Path(PathBuf::from(path)))
    }

    fn apply_prepared_pdf_result(
        &mut self,
        res: Result<papercraft_engine::PreparedPdfImport, String>,
        target: PdfImportTarget,
        persist_now: bool,
    ) -> bool {
        match res.and_then(|prepared| {
            self.session
                .apply_prepared_pdf_import(prepared, false, persist_now)
                .map_err(|err| err.to_string())
        }) {
            Ok(_) => {
                self.view.pdf_import_error = None;
                match target {
                    PdfImportTarget::NewNotebook => {
                        sync_view_to_active_notebook(self);
                        self.view.inspector_open = false;
                    }
                    PdfImportTarget::InsertIntoActive => {
                        self.mesh_cache.clear();
                        self.view.clear_selection();
                        self.view.fit_requested = true;
                    }
                }
                self.view.screen = AppScreen::Editor;
                tab_strip::sync_open_tabs(self);
                if self.view.active_modal == Some(modal::ActiveModal::Export) {
                    modal::close(self);
                }
                // Trigger background autosave promptly on the next frame instead of freezing the UI.
                if !persist_now {
                    self.view.last_autosave_s = -10.0;
                }
                true
            }
            Err(msg) => {
                self.session.last_export_status = Some(msg.clone());
                self.view.pdf_import_error = Some(msg);
                false
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn start_async_pdf_import(
        &mut self,
        picked: PickedOpenFile,
        target: PdfImportTarget,
        ctx: egui::Context,
    ) -> bool {
        let mode = match target {
            PdfImportTarget::NewNotebook => papercraft_engine::PdfImportMode::NewNotebook,
            PdfImportTarget::InsertIntoActive => papercraft_engine::PdfImportMode::InsertPages,
        };
        let display_name = match &picked {
            PickedOpenFile::Path(path) => path
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("PDF")
                .to_string(),
            PickedOpenFile::Bytes { name, .. } => {
                if name.eq_ignore_ascii_case("dropped.pcraft")
                    || name.eq_ignore_ascii_case("dropped.ncraft")
                {
                    "Imported.pdf".to_string()
                } else {
                    name.clone()
                }
            }
        };
        let (tx, rx) = mpsc::channel();
        let spawn_name = display_name.clone();
        let spawned = std::thread::Builder::new()
            .name("papercraft-pdf-import".to_string())
            .spawn(move || {
                let res = match picked {
                    PickedOpenFile::Path(path) => papercraft_engine::prepare_pdf_import_from_path(
                        &path,
                        Some(spawn_name),
                        mode,
                    ),
                    PickedOpenFile::Bytes { bytes, .. } => {
                        papercraft_engine::prepare_pdf_import_from_bytes(
                            bytes,
                            Some(spawn_name),
                            mode,
                        )
                    }
                }
                .map_err(|err| err.to_string());
                let _ = tx.send(res);
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.view.pdf_import_error = None;
                self.view.pdf_import_in_flight = Some(display_name);
                self.pdf_import_job = Some(PendingPdfImportState { target, rx });
                true
            }
            Err(_) => false,
        }
    }

    pub(crate) fn is_pdf_export_active(&self) -> bool {
        self.active_pdf_export.is_some()
    }

    pub(crate) fn cancel_active_pdf_export_silently(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(ActivePdfExport::DesktopThread(state)) = self.active_pdf_export.take() {
            state.cancel_flag.store(true, Ordering::Relaxed);
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.active_pdf_export = None;
        }
        self.view.pdf_export_progress = None;
    }

    pub(crate) fn cancel_active_pdf_export(&mut self) {
        self.cancel_active_pdf_export_silently();
        let msg = "Export cancelled.".to_string();
        self.session.last_export_status = Some(msg.clone());
        self.view.export_feedback = Some((false, msg));
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn start_desktop_pdf_export(
        &mut self,
        path: PathBuf,
        pages: Option<Vec<usize>>,
        separate_files: bool,
        ctx: egui::Context,
    ) -> Result<(), String> {
        let doc = self.session.snapshot_for_pdf_export();
        let page_list = pages.unwrap_or_else(|| (0..doc.page_count().max(1)).collect());
        if page_list.is_empty() {
            return Err("No pages selected for export.".to_string());
        }
        let pages_total = page_list.len();
        let file_total = if separate_files { pages_total } else { 1 };
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let pages_done = Arc::new(AtomicUsize::new(0));
        let file_index = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = mpsc::channel();

        let t_cancel = Arc::clone(&cancel_flag);
        let t_done = Arc::clone(&pages_done);
        let t_file_idx = Arc::clone(&file_index);
        let spawned = std::thread::Builder::new()
            .name("papercraft-pdf-export".to_string())
            .spawn(move || {
                let res = run_desktop_pdf_export_worker(DesktopPdfWorkerArgs {
                    doc,
                    path: &path,
                    pages: &page_list,
                    separate_files,
                    cancel_flag: &t_cancel,
                    pages_done: &t_done,
                    file_index: &t_file_idx,
                    ctx: &ctx,
                });
                let _ = tx.send(res);
                ctx.request_repaint();
            });
        if spawned.is_err() {
            return Err("Could not start background PDF export worker.".to_string());
        }
        self.active_pdf_export = Some(ActivePdfExport::DesktopThread(DesktopPdfExportState {
            cancel_flag,
            pages_done,
            pages_total,
            file_index,
            file_total,
            separate_files,
            cancelling: false,
            rx,
        }));
        self.view.pdf_export_progress = Some(PdfExportProgressView {
            pages_done: 0,
            pages_total,
            separate_files,
            file_index: 0,
            file_total,
            cancelling: false,
        });
        self.view.export_feedback = None;
        Ok(())
    }

    pub(crate) fn start_chunked_pdf_export_single(
        &mut self,
        file_name: String,
        pages: Option<&[usize]>,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let job = self
            .session
            .start_pdf_export_job(pages)
            .map_err(|err| err.to_string())?;
        let total_pages = job.total_pages().max(1);
        self.active_pdf_export = Some(ActivePdfExport::Chunked(Box::new(
            ChunkedPdfExportState::Single {
                job,
                file_name,
                total_pages,
            },
        )));
        self.view.pdf_export_progress = Some(PdfExportProgressView {
            pages_done: 0,
            pages_total: total_pages,
            separate_files: false,
            file_index: 0,
            file_total: 1,
            cancelling: false,
        });
        self.view.export_feedback = None;
        ctx.request_repaint();
        Ok(())
    }

    pub(crate) fn start_chunked_pdf_export_separate(
        &mut self,
        title_stem: String,
        pages: Vec<usize>,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        if pages.is_empty() {
            return Err("No pages selected for export.".to_string());
        }
        let doc = self.session.snapshot_for_pdf_export();
        let total = pages.len();
        self.active_pdf_export = Some(ActivePdfExport::Chunked(Box::new(
            ChunkedPdfExportState::Separate {
                doc,
                pages,
                next_idx: 0,
                current_job: None,
                title_stem,
            },
        )));
        self.view.pdf_export_progress = Some(PdfExportProgressView {
            pages_done: 0,
            pages_total: total,
            separate_files: true,
            file_index: 0,
            file_total: total,
            cancelling: false,
        });
        self.view.export_feedback = None;
        ctx.request_repaint();
        Ok(())
    }

    pub(crate) fn poll_async_pdf_export(&mut self, ctx: &egui::Context) {
        let Some(active) = self.active_pdf_export.take() else {
            return;
        };
        match active {
            #[cfg(not(target_arch = "wasm32"))]
            ActivePdfExport::DesktopThread(mut state) => match state.rx.try_recv() {
                Ok(Ok(status)) => {
                    self.view.pdf_export_progress = None;
                    if state.cancelling || state.cancel_flag.load(Ordering::Relaxed) {
                        return;
                    }
                    self.session.last_export_status = Some(status);
                    self.view.export_feedback = None;
                    if self.view.active_modal == Some(modal::ActiveModal::Export) {
                        modal::close(self);
                    }
                }
                Ok(Err(err)) => {
                    self.view.pdf_export_progress = None;
                    if state.cancelling || state.cancel_flag.load(Ordering::Relaxed) {
                        return;
                    }
                    self.session.last_export_status = Some(err.clone());
                    self.view.export_feedback = Some((true, err));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    let done = state.pages_done.load(Ordering::Relaxed);
                    let file_idx = state.file_index.load(Ordering::Relaxed);
                    if state.cancel_flag.load(Ordering::Relaxed) {
                        state.cancelling = true;
                    }
                    self.view.pdf_export_progress = Some(PdfExportProgressView {
                        pages_done: done.min(state.pages_total),
                        pages_total: state.pages_total,
                        separate_files: state.separate_files,
                        file_index: file_idx.min(state.file_total),
                        file_total: state.file_total,
                        cancelling: state.cancelling,
                    });
                    self.active_pdf_export = Some(ActivePdfExport::DesktopThread(state));
                    ctx.request_repaint_after(std::time::Duration::from_millis(60));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.view.pdf_export_progress = None;
                    if !state.cancelling && !state.cancel_flag.load(Ordering::Relaxed) {
                        let msg = "PDF export stopped unexpectedly.".to_string();
                        self.session.last_export_status = Some(msg.clone());
                        self.view.export_feedback = Some((true, msg));
                    }
                }
            },
            ActivePdfExport::Chunked(mut state) => {
                const FRAME_BUDGET_MS: i64 = 12;
                const MAX_STEPS_PER_FRAME: usize = 16;
                let start_ms = papercraft_sync_protocol::now_unix_ms();
                let mut steps = 0usize;

                loop {
                    steps += 1;
                    let mut yield_frame = false;
                    match state.as_mut() {
                        ChunkedPdfExportState::Single {
                            job,
                            file_name,
                            total_pages,
                        } => match job.step_one() {
                            PdfExportStep::InProgress { done, total } => {
                                self.view.pdf_export_progress = Some(PdfExportProgressView {
                                    pages_done: done,
                                    pages_total: total.max(1),
                                    separate_files: false,
                                    file_index: 0,
                                    file_total: 1,
                                    cancelling: false,
                                });
                            }
                            PdfExportStep::Finished(bytes) => {
                                let name = file_name.clone();
                                let count = *total_pages;
                                let byte_len = bytes.len();
                                if let Some(save_bytes) = self.hooks.save_bytes_dialog.as_mut() {
                                    save_bytes(FileDialogKind::Pdf, &name, bytes);
                                }
                                self.view.pdf_export_progress = None;
                                self.session.last_export_status =
                                    Some(format!("Prepared {count}-page PDF ({byte_len} bytes)."));
                                self.view.export_feedback = None;
                                if self.view.active_modal == Some(modal::ActiveModal::Export) {
                                    modal::close(self);
                                }
                                return;
                            }
                        },
                        ChunkedPdfExportState::Separate {
                            doc,
                            pages,
                            next_idx,
                            current_job,
                            title_stem,
                        } => {
                            let total = pages.len().max(1);
                            let idx = *next_idx;
                            if idx >= pages.len() {
                                self.view.pdf_export_progress = None;
                                self.session.last_export_status = Some(format!(
                                    "Prepared {} separate {} files in selection order.",
                                    pages.len(),
                                    FileDialogKind::Pdf.extension()
                                ));
                                self.view.export_feedback = None;
                                if self.view.active_modal == Some(modal::ActiveModal::Export) {
                                    modal::close(self);
                                }
                                return;
                            }
                            let page_idx = pages[idx];
                            let job = current_job.get_or_insert_with(|| {
                                PdfExportJob::new(Arc::clone(doc), Some(vec![page_idx]))
                            });
                            if let PdfExportStep::Finished(bytes) = job.step_one() {
                                let file_name = export_modal::numbered_export_filename(
                                    title_stem,
                                    idx,
                                    page_idx,
                                    FileDialogKind::Pdf.extension(),
                                );
                                if let Some(save_bytes) = self.hooks.save_bytes_dialog.as_mut() {
                                    save_bytes(FileDialogKind::Pdf, &file_name, bytes);
                                }
                                *current_job = None;
                                *next_idx = idx + 1;
                                if *next_idx >= pages.len() {
                                    self.view.pdf_export_progress = None;
                                    self.session.last_export_status = Some(format!(
                                        "Prepared {} separate {} files in selection order.",
                                        pages.len(),
                                        FileDialogKind::Pdf.extension()
                                    ));
                                    self.view.export_feedback = None;
                                    if self.view.active_modal == Some(modal::ActiveModal::Export) {
                                        modal::close(self);
                                    }
                                    return;
                                }
                                self.view.pdf_export_progress = Some(PdfExportProgressView {
                                    pages_done: *next_idx,
                                    pages_total: total,
                                    separate_files: true,
                                    file_index: *next_idx,
                                    file_total: total,
                                    cancelling: false,
                                });
                                // Yield to the browser after each separate download so Cancel stays responsive.
                                yield_frame = true;
                            }
                        }
                    }

                    let elapsed_ms =
                        papercraft_sync_protocol::now_unix_ms().saturating_sub(start_ms);
                    if yield_frame || steps >= MAX_STEPS_PER_FRAME || elapsed_ms >= FRAME_BUDGET_MS
                    {
                        break;
                    }
                }

                self.active_pdf_export = Some(ActivePdfExport::Chunked(state));
                ctx.request_repaint();
            }
        }
    }

    /// Returns `true` when a background or chunked direct print job is currently active.
    #[must_use]
    pub fn is_print_active(&self) -> bool {
        self.active_print_job.is_some()
    }

    pub(crate) fn cancel_active_print_silently(&mut self) {
        if let Some(job) = self.active_print_job.take() {
            match job {
                #[cfg(not(target_arch = "wasm32"))]
                ActivePrintJob::DesktopThread(state) => {
                    state.cancel_flag.store(true, Ordering::Relaxed);
                }
                ActivePrintJob::ChunkedWeb(_) => {}
            }
        }
        self.view.print_progress = None;
    }

    pub(crate) fn cancel_active_print(&mut self) {
        self.cancel_active_print_silently();
        let msg = "Print cancelled.".to_string();
        self.session.last_export_status = Some(msg.clone());
        self.view.export_feedback = Some((false, msg));
    }

    pub(crate) fn start_print_job(
        &mut self,
        pages: Option<Vec<usize>>,
        ctx: &egui::Context,
    ) -> Result<bool, String> {
        if self.is_print_active() || self.is_pdf_export_active() {
            return Err("A print or export job is already in progress.".to_string());
        }
        let doc = self.session.snapshot_for_pdf_export();
        let page_count = doc.page_count().max(1);
        let page_list = pages
            .map(|raw| {
                raw.into_iter()
                    .filter(|&idx| idx < page_count)
                    .collect::<Vec<_>>()
            })
            .filter(|list| !list.is_empty())
            .unwrap_or_else(|| (0..page_count).collect());
        if page_list.is_empty() {
            return Err("No pages selected to print.".to_string());
        }
        let job_title = {
            let trimmed = doc.title.trim();
            if trimmed.is_empty() {
                "PaperCraft Notebook".to_string()
            } else {
                trimmed.to_string()
            }
        };

        #[cfg(not(target_arch = "wasm32"))]
        if self.hooks.prepare_print_session.is_some()
            || self.hooks.print_pdf.is_some()
            || self.hooks.print_pdf_on_main_thread.is_some()
        {
            let mut page_list = page_list;
            let mode = if let Some(prepare_fn) = self.hooks.prepare_print_session.as_mut() {
                let Some(session) = prepare_fn(&job_title, page_list.len())? else {
                    let msg = "Print cancelled.".to_string();
                    self.session.last_export_status = Some(msg.clone());
                    self.view.export_feedback = Some((false, msg));
                    return Ok(false);
                };
                if let Some(sub) = session.page_subselection {
                    let filtered: Vec<usize> = sub
                        .into_iter()
                        .filter_map(|i| page_list.get(i).copied())
                        .collect();
                    if filtered.is_empty() {
                        return Err("No valid pages were selected in the print dialog.".to_string());
                    }
                    page_list = filtered;
                }
                DesktopPrintWorkerMode::Execute(session.execute)
            } else if let Some(print_fn) = self.hooks.print_pdf.as_ref().map(Arc::clone) {
                DesktopPrintWorkerMode::Execute(print_fn)
            } else {
                DesktopPrintWorkerMode::ReturnToMainThread
            };

            let pages_total = page_list.len();
            let cancel_flag = Arc::new(AtomicBool::new(false));
            let phase = Arc::new(AtomicUsize::new(0));
            let pages_done = Arc::new(AtomicUsize::new(0));
            let (tx, rx) = mpsc::channel();

            let t_cancel = Arc::clone(&cancel_flag);
            let t_phase = Arc::clone(&phase);
            let t_done = Arc::clone(&pages_done);
            let t_ctx = ctx.clone();
            let spawned = std::thread::Builder::new()
                .name("papercraft-print".to_string())
                .spawn(move || {
                    let res = run_desktop_print_worker(DesktopPrintWorkerArgs {
                        doc,
                        job_title,
                        pages: page_list,
                        mode,
                        cancel_flag: t_cancel,
                        phase: t_phase,
                        pages_done: t_done,
                        ctx: t_ctx.clone(),
                    });
                    let _ = tx.send(res);
                    t_ctx.request_repaint();
                });
            if spawned.is_err() {
                return Err("Could not start background print worker.".to_string());
            }
            self.active_print_job = Some(ActivePrintJob::DesktopThread(DesktopPrintState {
                cancel_flag,
                phase,
                pages_done,
                pages_total,
                cancelling: false,
                rx,
            }));
            self.view.print_progress = Some(PrintProgressView {
                phase: PrintPhase::PreparingPages,
                pages_done: 0,
                pages_total,
                cancelling: false,
            });
            self.view.export_feedback = None;
            ctx.request_repaint();
            return Ok(true);
        }

        if self.hooks.print_web_pages.is_some() {
            let total_pages = page_list.len();
            let job = PdfExportJob::new(doc, Some(page_list));
            self.active_print_job = Some(ActivePrintJob::ChunkedWeb(Box::new(
                ChunkedWebPrintState::BuildingPdf {
                    job: Box::new(job),
                    job_title,
                    total_pages,
                },
            )));
            self.view.print_progress = Some(PrintProgressView {
                phase: PrintPhase::PreparingPages,
                pages_done: 0,
                pages_total: total_pages,
                cancelling: false,
            });
            self.view.export_feedback = None;
            ctx.request_repaint();
            return Ok(true);
        }

        Err("Direct printing is not supported on this platform.".to_string())
    }

    pub(crate) fn poll_async_print_job(&mut self, ctx: &egui::Context) {
        let Some(active) = self.active_print_job.take() else {
            return;
        };
        match active {
            #[cfg(not(target_arch = "wasm32"))]
            ActivePrintJob::DesktopThread(state) => self.poll_desktop_print_job(state, ctx),
            ActivePrintJob::ChunkedWeb(state) => self.poll_chunked_web_print_job(state, ctx),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn finish_print_result(&mut self, status_res: Result<Option<String>, String>) {
        match status_res {
            Ok(Some(status)) => {
                self.session.last_export_status = Some(status);
                self.view.export_feedback = None;
                if self.view.active_modal == Some(modal::ActiveModal::Export)
                    && self.view.export_print_mode
                {
                    modal::close(self);
                }
            }
            Ok(None) => {
                let msg = "Print cancelled.".to_string();
                self.session.last_export_status = Some(msg.clone());
                self.view.export_feedback = Some((false, msg));
            }
            Err(err) => {
                let is_error = err != "Print cancelled.";
                self.session.last_export_status = Some(err.clone());
                self.view.export_feedback = Some((is_error, err));
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn poll_desktop_print_job(&mut self, mut state: DesktopPrintState, ctx: &egui::Context) {
        match state.rx.try_recv() {
            Ok(DesktopPrintWorkerOutcome::Completed(res)) => {
                self.view.print_progress = None;
                if state.cancelling || state.cancel_flag.load(Ordering::Relaxed) {
                    return;
                }
                self.finish_print_result(res.map(Some));
            }
            Ok(DesktopPrintWorkerOutcome::ReadyForMainThread(payload)) => {
                self.view.print_progress = None;
                if state.cancelling || state.cancel_flag.load(Ordering::Relaxed) {
                    return;
                }
                let res = if let Some(main_fn) = self.hooks.print_pdf_on_main_thread.as_mut() {
                    main_fn(payload)
                } else {
                    Err("Main-thread print hook is unavailable.".to_string())
                };
                self.finish_print_result(res);
            }
            Err(mpsc::TryRecvError::Empty) => {
                let done = state.pages_done.load(Ordering::Relaxed);
                let phase = if state.phase.load(Ordering::Relaxed) == 0 {
                    PrintPhase::PreparingPages
                } else {
                    PrintPhase::SendingToPrinter
                };
                if state.cancel_flag.load(Ordering::Relaxed) {
                    state.cancelling = true;
                }
                self.view.print_progress = Some(PrintProgressView {
                    phase,
                    pages_done: done.min(state.pages_total),
                    pages_total: state.pages_total,
                    cancelling: state.cancelling,
                });
                self.active_print_job = Some(ActivePrintJob::DesktopThread(state));
                ctx.request_repaint_after(std::time::Duration::from_millis(60));
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.view.print_progress = None;
                if !state.cancelling && !state.cancel_flag.load(Ordering::Relaxed) {
                    let msg = "Print job stopped unexpectedly.".to_string();
                    self.session.last_export_status = Some(msg.clone());
                    self.view.export_feedback = Some((true, msg));
                }
            }
        }
    }

    fn finish_chunked_web_print(&mut self, job_title: &str, rendered: Vec<PreparedPrintPage>) {
        self.view.print_progress = None;
        let outcome = if let Some(print_web) = self.hooks.print_web_pages.as_mut() {
            print_web(job_title, rendered)
        } else {
            Err("Browser printing hook is unavailable.".to_string())
        };
        match outcome {
            Ok(status) => {
                self.session.last_export_status = Some(status);
                self.view.export_feedback = None;
                if self.view.active_modal == Some(modal::ActiveModal::Export)
                    && self.view.export_print_mode
                {
                    modal::close(self);
                }
            }
            Err(err) => {
                self.session.last_export_status = Some(err.clone());
                self.view.export_feedback = Some((true, err));
            }
        }
    }

    fn poll_chunked_web_print_job(
        &mut self,
        mut state: Box<ChunkedWebPrintState>,
        ctx: &egui::Context,
    ) {
        const FRAME_BUDGET_MS: i64 = 12;
        const MAX_STEPS_PER_FRAME: usize = 8;
        let start_ms = papercraft_sync_protocol::now_unix_ms();
        let mut steps = 0usize;

        loop {
            steps += 1;
            let mut yield_frame = false;
            enum NextStep {
                Continue,
                Transition(ChunkedWebPrintState),
                Finish(String, Vec<PreparedPrintPage>),
                Failed(String),
            }

            let step = match state.as_mut() {
                ChunkedWebPrintState::BuildingPdf {
                    job,
                    job_title,
                    total_pages,
                } => match job.step_one() {
                    PdfExportStep::InProgress { done, total } => {
                        self.view.print_progress = Some(PrintProgressView {
                            phase: PrintPhase::PreparingPages,
                            pages_done: done,
                            pages_total: total.max(1),
                            cancelling: false,
                        });
                        NextStep::Continue
                    }
                    PdfExportStep::Finished(bytes) => {
                        let count = (*total_pages).max(1);
                        NextStep::Transition(ChunkedWebPrintState::RasterizingPages {
                            pdf_bytes: Arc::new(bytes),
                            job_title: job_title.clone(),
                            next_page: 0,
                            total_pages: count,
                            rendered: Vec::with_capacity(count),
                        })
                    }
                },
                ChunkedWebPrintState::RasterizingPages {
                    pdf_bytes,
                    job_title,
                    next_page,
                    total_pages,
                    rendered,
                } => {
                    if *next_page >= *total_pages {
                        NextStep::Finish(job_title.clone(), std::mem::take(rendered))
                    } else {
                        match papercraft_engine::render_pdf_page_png(
                            Arc::clone(pdf_bytes),
                            *next_page,
                            2400,
                            2400,
                        ) {
                            Ok((width, height, png_bytes)) => {
                                rendered.push(PreparedPrintPage {
                                    width,
                                    height,
                                    png_bytes,
                                });
                                *next_page += 1;
                                self.view.print_progress = Some(PrintProgressView {
                                    phase: PrintPhase::PreparingPages,
                                    pages_done: *next_page,
                                    pages_total: (*total_pages).max(1),
                                    cancelling: false,
                                });
                                if *next_page >= *total_pages {
                                    NextStep::Finish(job_title.clone(), std::mem::take(rendered))
                                } else {
                                    yield_frame = true;
                                    NextStep::Continue
                                }
                            }
                            Err(err) => NextStep::Failed(format!(
                                "Failed rendering page {}: {err}",
                                *next_page + 1
                            )),
                        }
                    }
                }
            };

            match step {
                NextStep::Continue => {}
                NextStep::Transition(next) => *state = next,
                NextStep::Finish(title, pages) => {
                    self.finish_chunked_web_print(&title, pages);
                    return;
                }
                NextStep::Failed(err) => {
                    self.view.print_progress = None;
                    self.session.last_export_status = Some(err.clone());
                    self.view.export_feedback = Some((true, err));
                    return;
                }
            }

            let elapsed_ms = papercraft_sync_protocol::now_unix_ms().saturating_sub(start_ms);
            if yield_frame || steps >= MAX_STEPS_PER_FRAME || elapsed_ms >= FRAME_BUDGET_MS {
                break;
            }
        }

        self.active_print_job = Some(ActivePrintJob::ChunkedWeb(state));
        ctx.request_repaint();
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn poll_async_pdf_import(&mut self, ctx: &egui::Context) {
        let Some(job) = self.pdf_import_job.take() else {
            return;
        };
        match job.rx.try_recv() {
            Ok(res) => {
                self.view.pdf_import_in_flight = None;
                let _ = self.apply_prepared_pdf_result(res, job.target, false);
                ctx.request_repaint();
            }
            Err(mpsc::TryRecvError::Empty) => {
                self.pdf_import_job = Some(job);
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.view.pdf_import_in_flight = None;
                let msg = "PDF import stopped unexpectedly.".to_string();
                self.session.last_export_status = Some(msg.clone());
                self.view.pdf_import_error = Some(msg);
            }
        }
    }

    pub(crate) fn import_pdf_from_picked(
        &mut self,
        picked: PickedOpenFile,
        target: PdfImportTarget,
    ) -> bool {
        let mode = match target {
            PdfImportTarget::NewNotebook => papercraft_engine::PdfImportMode::NewNotebook,
            PdfImportTarget::InsertIntoActive => papercraft_engine::PdfImportMode::InsertPages,
        };
        if target == PdfImportTarget::InsertIntoActive {
            canvas::commit_pending_text(self);
        }

        #[cfg(not(target_arch = "wasm32"))]
        if let Some(ctx) = self.last_ctx.clone() {
            let should_async = match &picked {
                PickedOpenFile::Path(_) => true,
                PickedOpenFile::Bytes { bytes, .. } => bytes.len() > 256 * 1024,
            };
            if should_async && self.start_async_pdf_import(picked.clone(), target, ctx) {
                return true;
            }
        }

        let res = match picked {
            PickedOpenFile::Path(path) => {
                let source_name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(str::to_string);
                papercraft_engine::prepare_pdf_import_from_path(&path, source_name, mode)
            }
            PickedOpenFile::Bytes { name, bytes } => {
                let clean_name = if name.eq_ignore_ascii_case("dropped.pcraft")
                    || name.eq_ignore_ascii_case("dropped.ncraft")
                {
                    "Imported.pdf"
                } else {
                    name.as_str()
                };
                papercraft_engine::prepare_pdf_import_from_bytes(
                    bytes,
                    Some(clean_name.to_string()),
                    mode,
                )
            }
        }
        .map_err(|err| err.to_string());
        let persist_now = self.last_ctx.is_none();
        self.apply_prepared_pdf_result(res, target, persist_now)
    }

    pub(crate) fn trigger_import_pdf_dialog(&mut self, target: PdfImportTarget) -> bool {
        self.view.pdf_import_target = target;
        self.view.pdf_import_error = None;
        if let Some(pick) = self.hooks.pick_open_file.as_mut() {
            return match pick(FileDialogKind::Pdf) {
                Some(picked) => self.import_pdf_from_picked(picked, target),
                None => false,
            };
        }
        let msg = "No file picker hook available to browse for a PDF file.".to_string();
        self.session.last_export_status = Some(msg.clone());
        self.view.pdf_import_error = Some(msg);
        false
    }

    pub(crate) fn trigger_open_notebook_dialog(&mut self) -> bool {
        if let Some(pick) = self.hooks.pick_open_file.as_mut() {
            return match pick(FileDialogKind::Pcraft) {
                Some(picked) => self.load_picked_open_file(picked),
                None => false,
            };
        }
        let path = inspector::export_target_with_ext(&self.view.export_path_stem, "pcraft");
        match self
            .session
            .execute("notebook.load", &json!({ "path": path }))
        {
            Ok(_) => {
                sync_view_to_active_notebook(self);
                self.view.inspector_open = false;
                self.view.screen = AppScreen::Editor;
                tab_strip::sync_open_tabs(self);
                true
            }
            Err(err) => {
                self.session.last_export_status = Some(err.to_string());
                false
            }
        }
    }

    pub(crate) fn trigger_import_custom_template(&mut self, target: PendingTemplateImport) -> bool {
        self.view.template_import_error = None;
        self.view.pending_template_import = Some(target);
        match target {
            PendingTemplateImport::Image { .. } => {
                if let Some(pick) = self.hooks.pick_image_file.as_mut() {
                    if let Some(picked) = pick() {
                        self.view.pending_template_import = None;
                        return self.finish_template_import_from_picked(picked, target);
                    }
                    return true;
                }
                self.view.pending_template_import = None;
                let msg =
                    "No image picker hook available to browse for a template image.".to_string();
                self.view.template_import_error = Some(msg.clone());
                self.session.last_export_status = Some(msg);
                false
            }
            PendingTemplateImport::Pdf { .. } => {
                if let Some(pick) = self.hooks.pick_open_file.as_mut() {
                    if let Some(picked) = pick(FileDialogKind::Pdf) {
                        self.view.pending_template_import = None;
                        return self.finish_template_import_from_picked(picked, target);
                    }
                    return true;
                }
                self.view.pending_template_import = None;
                let msg = "No file picker hook available to browse for a PDF template.".to_string();
                self.view.template_import_error = Some(msg.clone());
                self.session.last_export_status = Some(msg);
                false
            }
        }
    }

    pub(crate) fn finish_template_import_from_picked(
        &mut self,
        picked: PickedOpenFile,
        target: PendingTemplateImport,
    ) -> bool {
        let (file_name, bytes_res) = match picked {
            PickedOpenFile::Path(path) => {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Custom Template")
                    .to_string();
                (stem, std::fs::read(&path).map_err(|e| e.to_string()))
            }
            PickedOpenFile::Bytes { name, bytes } => {
                let stem = std::path::Path::new(&name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Custom Template")
                    .to_string();
                (stem, Ok(bytes))
            }
        };
        let bytes = match bytes_res {
            Ok(b) => b,
            Err(err) => {
                let msg = format!("Failed reading template file: {err}");
                self.view.template_import_error = Some(msg.clone());
                self.session.last_export_status = Some(msg);
                return false;
            }
        };
        let tpl_name = if !self.view.template_import_name.trim().is_empty() {
            self.view.template_import_name.trim().to_string()
        } else {
            file_name
        };
        let (cmd, payload, apply_to_page, apply_to_new_notebook) = match target {
            PendingTemplateImport::Image {
                apply_to_page,
                apply_to_new_notebook,
            } => (
                "template.saveFromImage",
                json!({ "name": tpl_name, "bytes": bytes }),
                apply_to_page,
                apply_to_new_notebook,
            ),
            PendingTemplateImport::Pdf {
                apply_to_page,
                apply_to_new_notebook,
            } => (
                "template.saveFromPdf",
                json!({
                    "name": tpl_name,
                    "bytes": bytes,
                    "page_index": self.view.template_import_pdf_page,
                }),
                apply_to_page,
                apply_to_new_notebook,
            ),
        };
        match self.session.execute(cmd, &payload) {
            Ok(val) => {
                self.view.template_import_name.clear();
                self.view.template_import_error = None;
                if let Some(id) = val["id"].as_str() {
                    if apply_to_page {
                        canvas::commit_pending_text(self);
                        let _ = self
                            .session
                            .execute("page.setTemplate", &json!({ "custom_template_id": id }));
                        self.mesh_cache.clear();
                        self.view.fit_requested = true;
                    }
                    if apply_to_new_notebook {
                        self.view.new_notebook_custom_template_id = Some(id.to_string());
                        if let Some(tpl) = self
                            .session
                            .prefs
                            .custom_templates
                            .iter()
                            .find(|t| t.id == id)
                        {
                            self.view.new_notebook_format =
                                page_format_picker::PageFormatDraft::from_dimensions(
                                    tpl.width, tpl.height,
                                );
                        }
                    }
                    if self.view.active_modal == Some(modal::ActiveModal::NotebookSettings) {
                        self.view.page_setup_custom_template_id = Some(id.to_string());
                        self.view.page_setup_clear_custom = false;
                        if let Some(tpl) = self
                            .session
                            .prefs
                            .custom_templates
                            .iter()
                            .find(|t| t.id == id)
                        {
                            self.view.page_setup_format =
                                page_format_picker::PageFormatDraft::from_dimensions(
                                    tpl.width, tpl.height,
                                );
                            self.view.page_setup_quarter_turns = 0;
                        }
                    }
                }
                true
            }
            Err(err) => {
                let msg = err.to_string();
                self.view.template_import_error = Some(msg.clone());
                self.session.last_export_status = Some(msg);
                false
            }
        }
    }

    fn handle_opened_file_event(&mut self, picked: PickedOpenFile) {
        if self.view.pending_sticker_pack_import {
            self.view.pending_sticker_pack_import = false;
            let _ = finish_sticker_pack_import_from_picked(self, picked);
            return;
        }
        if let Some(target) = self.view.pending_template_import.take() {
            let _ = self.finish_template_import_from_picked(picked, target);
            return;
        }
        if is_picked_pdf(&picked) {
            let target = self.view.pdf_import_target;
            let _ = self.import_pdf_from_picked(picked, target);
            return;
        }
        let is_image = match &picked {
            PickedOpenFile::Path(p) => {
                is_supported_image_path(p) || looks_like_raster_image_path(p)
            }
            PickedOpenFile::Bytes { name, bytes } => {
                is_supported_image_path(std::path::Path::new(name))
                    || looks_like_raster_image(bytes)
            }
        };
        if is_image {
            if let PickedOpenFile::Bytes { bytes, .. } = picked {
                let _ = self.insert_image_from_bytes(&bytes);
            } else if let PickedOpenFile::Path(path) = picked {
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        let _ = self.insert_image_from_bytes(&bytes);
                    }
                    Err(err) => {
                        let msg = format!("Failed to read image: {err}");
                        self.session.last_export_status = Some(msg.clone());
                        self.view.image_insert_error = Some(msg);
                    }
                }
            }
        } else {
            let _ = self.load_picked_open_file(picked);
        }
    }

    fn handle_external_open_file_event(&mut self, picked: PickedOpenFile) {
        self.view.pending_sticker_pack_import = false;
        self.view.pending_template_import = None;
        self.view.pdf_import_error = None;
        if is_picked_pdf(&picked) {
            let _ = self.import_pdf_from_picked(picked, PdfImportTarget::NewNotebook);
            return;
        }
        if !self.load_picked_open_file(picked)
            && let Some(err) = self.session.last_export_status.clone()
        {
            self.view.pdf_import_error = Some(err);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn handle_native_dropped_bytes(&mut self, bytes: Vec<u8>, drop_pdf_target: PdfImportTarget) {
        if bytes.starts_with(b"PK\x03\x04") {
            let _ = self.load_picked_open_file(PickedOpenFile::Bytes {
                name: "Imported notebooks.zip".to_string(),
                bytes,
            });
        } else if papercraft_doc::looks_like_pdf_bytes(&bytes) {
            if self.view.screen == AppScreen::Editor && self.session.is_read_only() {
                self.session.last_export_status = Some(
                    "Read-Only mode is active — unlock the notebook to insert files.".to_string(),
                );
                return;
            }
            let _ = self.import_pdf_from_picked(
                PickedOpenFile::Bytes {
                    name: "Imported.pdf".to_string(),
                    bytes,
                },
                drop_pdf_target,
            );
        } else if papercraft_engine::looks_like_package_bytes(&bytes) {
            let _ = self.import_package_from_picked(PickedOpenFile::Bytes {
                name: "dropped.pcraftpkg".to_string(),
                bytes,
            });
        } else if papercraft_engine::looks_like_sticker_pack_bytes(&bytes) {
            let _ = finish_sticker_pack_import_from_picked(
                self,
                PickedOpenFile::Bytes {
                    name: "dropped.pcraftstickers".to_string(),
                    bytes,
                },
            );
        } else if self.view.screen == AppScreen::Editor {
            if self.session.is_read_only() {
                self.session.last_export_status = Some(
                    "Read-Only mode is active — unlock the notebook to insert files.".to_string(),
                );
            } else {
                let _ = self.insert_image_from_bytes(&bytes);
            }
        }
    }

    fn poll_async_file_events_and_drops(&mut self, ctx: &egui::Context) {
        if let Some(poll) = self.hooks.poll_file_events.as_mut() {
            let events = poll();
            for event in events {
                match event {
                    AsyncFileEvent::Opened(picked) => self.handle_opened_file_event(picked),
                    AsyncFileEvent::OpenedExternal(picked) => {
                        self.handle_external_open_file_event(picked);
                    }
                    AsyncFileEvent::Preparing { name } => notebook_import::preparing(self, name),
                    AsyncFileEvent::Saved { message } | AsyncFileEvent::Printed { message } => {
                        self.session.last_export_status = Some(message);
                    }
                    AsyncFileEvent::Cancelled => {
                        self.view.pending_sticker_pack_import = false;
                        self.view.pending_template_import = None;
                        self.session.last_export_status =
                            Some("File dialog cancelled.".to_string());
                    }
                    AsyncFileEvent::Error(msg) if notebook_import::owns_pending_error(self) => {
                        notebook_import::fail_preparing(self, msg);
                    }
                    AsyncFileEvent::Error(msg) => {
                        let had_sticker_import =
                            std::mem::take(&mut self.view.pending_sticker_pack_import);
                        let had_template_import =
                            self.view.pending_template_import.take().is_some();
                        if had_sticker_import {
                            self.view.sticker_import_error = Some(msg.clone());
                        } else if had_template_import {
                            self.view.template_import_error = Some(msg.clone());
                        } else {
                            self.view.pdf_import_error = Some(msg.clone());
                        }
                        self.session.last_export_status = Some(msg);
                    }
                }
            }
        }

        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        let drop_pdf_target = if self.view.screen == AppScreen::Editor {
            PdfImportTarget::InsertIntoActive
        } else {
            PdfImportTarget::NewNotebook
        };
        for file in dropped {
            let path = file.path();
            let is_notebook = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                FileDialogKind::Pcraft
                    .open_extensions()
                    .iter()
                    .any(|ext| e.eq_ignore_ascii_case(ext))
            });
            let is_pkg = is_package_path(path);
            if is_notebook || is_pkg {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let path_buf = path.to_path_buf();
                    if path_buf.as_os_str().is_empty() {
                        if let Ok(bytes) = file.bytes() {
                            let default_name = if is_pkg {
                                "dropped.pcraftpkg"
                            } else {
                                "dropped.pcraft"
                            };
                            let _ = self.load_picked_open_file(PickedOpenFile::Bytes {
                                name: default_name.to_string(),
                                bytes,
                            });
                        }
                    } else {
                        let _ = self.load_picked_open_file(PickedOpenFile::Path(path_buf));
                    }
                }
                #[cfg(target_arch = "wasm32")]
                if let Some(open_drop) = self.hooks.open_dropped_file.as_mut() {
                    open_drop(file);
                }
                continue;
            }

            let is_pdf = is_pdf_path(path);
            if is_pdf {
                if self.view.screen == AppScreen::Editor && self.session.is_read_only() {
                    self.session.last_export_status = Some(
                        "Read-Only mode is active — unlock the notebook to insert files."
                            .to_string(),
                    );
                    continue;
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let path_buf = path.to_path_buf();
                    if path_buf.as_os_str().is_empty() {
                        if let Ok(bytes) = file.bytes() {
                            let _ = self.import_pdf_from_picked(
                                PickedOpenFile::Bytes {
                                    name: "Imported.pdf".to_string(),
                                    bytes,
                                },
                                drop_pdf_target,
                            );
                        }
                    } else {
                        let _ = self.import_pdf_from_picked(
                            PickedOpenFile::Path(path_buf),
                            drop_pdf_target,
                        );
                    }
                }
                #[cfg(target_arch = "wasm32")]
                if let Some(open_drop) = self.hooks.open_dropped_file.as_mut() {
                    self.view.pdf_import_target = drop_pdf_target;
                    open_drop(file);
                }
                continue;
            }

            #[cfg(target_arch = "wasm32")]
            if let Some(open_drop) = self.hooks.open_dropped_file.as_mut() {
                self.view.pdf_import_target = drop_pdf_target;
                open_drop(file);
                continue;
            }

            #[cfg(not(target_arch = "wasm32"))]
            if let Ok(bytes) = file.bytes() {
                self.handle_native_dropped_bytes(bytes, drop_pdf_target);
            } else if is_sticker_pack_path(path) {
                let _ = finish_sticker_pack_import_from_picked(
                    self,
                    PickedOpenFile::Path(path.to_path_buf()),
                );
            } else if self.view.screen == AppScreen::Editor
                && (is_supported_image_path(path) || looks_like_raster_image_path(path))
                && let Ok(bytes) = std::fs::read(path)
            {
                if self.session.is_read_only() {
                    self.session.last_export_status = Some(
                        "Read-Only mode is active — unlock the notebook to insert files."
                            .to_string(),
                    );
                } else {
                    let _ = self.insert_image_from_bytes(&bytes);
                }
            }
        }
    }

    fn sync_writing_activity(&mut self, ctx: &egui::Context) {
        let now_ms = papercraft_sync_protocol::now_unix_ms() as f64;
        let text_recently_typed = self.view.text_editing
            && self.view.text_draft_last_edit_ms > 0.0
            && now_ms >= self.view.text_draft_last_edit_ms
            && (now_ms - self.view.text_draft_last_edit_ms) < 600.0;
        let stroke_or_eraser =
            self.session.live_stroke.is_some() || self.session.live_eraser.is_some();
        let active = stroke_or_eraser
            || text_recently_typed
            || self.view.shape_drag_start.is_some()
            || self.view.selection_drag.is_some()
            || self.view.ruler_drag_mode.is_some();
        let was_active = self.last_notified_writing_active;
        pdf_view::set_writing_active(ctx, stroke_or_eraser);
        if active || was_active {
            self.last_writing_activity_ms = now_ms;
        }
        if active != was_active {
            self.last_notified_writing_active = active;
            if let Some(cb) = self.hooks.notify_writing_active.as_mut() {
                cb(active);
            }
        }
    }
}

const LIVE_WRITING_SYNC_COOLDOWN_MS: f64 = 350.0;

pub(crate) fn can_apply_live_document_updates(app: &PaperCraftApp) -> bool {
    app.session.live_stroke.is_none()
        && app.session.live_eraser.is_none()
        && !app.view.text_editing
        && app.view.shape_drag_start.is_none()
        && app.view.selection_drag.is_none()
        && app.view.ruler_drag_mode.is_none()
}

pub(crate) fn can_apply_live_document_updates_now(app: &PaperCraftApp) -> bool {
    if !can_apply_live_document_updates(app) {
        return false;
    }
    let now_ms = papercraft_sync_protocol::now_unix_ms() as f64;
    !(app.last_writing_activity_ms.is_finite()
        && now_ms >= app.last_writing_activity_ms
        && (now_ms - app.last_writing_activity_ms) < LIVE_WRITING_SYNC_COOLDOWN_MS)
}

pub(crate) fn can_checkpoint_and_sync_during_idle_text_edit(app: &PaperCraftApp) -> bool {
    app.view.text_editing
        && app.session.live_stroke.is_none()
        && app.session.live_eraser.is_none()
        && app.view.shape_drag_start.is_none()
        && app.view.selection_drag.is_none()
        && app.view.ruler_drag_mode.is_none()
        && {
            let now_ms = papercraft_sync_protocol::now_unix_ms() as f64;
            app.view.text_draft_last_edit_ms <= 0.0
                || now_ms < app.view.text_draft_last_edit_ms
                || (now_ms - app.view.text_draft_last_edit_ms) >= 600.0
        }
}

impl PaperCraftApp {
    fn web_cache_state_key(&self) -> WebCacheStateKey {
        WebCacheStateKey {
            revision: self.session.revision,
            notebook_count: self.session.notebooks.len(),
            trashed_count: self.session.trashed_notebooks.len(),
            signed_in: self.session.is_signed_in(),
            viewing_cloud: self.session.is_viewing_cloud(),
            local_profile_count: self.session.saved_local_profiles().len(),
            remembered_server_count: self.session.remembered_server_accounts().len(),
            pending_changes: self.session.cloud_pending_changes_count(),
            needs_initial_nickname: self.session.needs_initial_nickname(),
            last_sync_at_ms: self.session.sync_status_summary().last_sync_at_ms,
            active_notebook: self.session.active_notebook,
        }
    }

    pub(crate) fn flush_web_cache_if_needed(&mut self) {
        self.flush_web_storage(false);
    }

    /// Returns `true` when the UI session has active strokes, uncommitted inline text, active
    /// shape/selection drags, or un-drained web storage deltas (including within the 350ms cooldown).
    #[must_use]
    pub fn has_unflushed_web_session_work(&self) -> bool {
        self.session.live_stroke.is_some()
            || self.session.live_eraser.is_some()
            || self.view.text_editing
            || self.view.shape_drag_start.is_some()
            || self.view.selection_drag.is_some()
            || self.view.ruler_drag_mode.is_some()
            || self.session.has_queued_web_delta()
            || self.last_saved_cache_state != Some(self.web_cache_state_key())
    }

    /// Commits any pending inline text or active stroke and drains the session's pending
    /// web storage delta synchronously for `pagehide` unload persistence.
    pub fn drain_pending_web_session_for_unload(
        &mut self,
    ) -> papercraft_engine::web_storage::WebStorageDelta {
        canvas::commit_pending_text(self);
        canvas::finish_active_stroke(self);
        let delta = self.session.take_web_storage_delta(true);
        self.last_saved_cache_state = Some(self.web_cache_state_key());
        self.last_web_pending_check_ms = papercraft_sync_protocol::now_unix_ms() as f64;
        delta
    }

    /// Returns `true` when the active canvas is ready to receive an external clipboard paste
    /// (Editor view without modals, active inline text/link editors, read-only lock, or widget focus).
    #[must_use]
    pub fn can_accept_canvas_clipboard_paste(&self) -> bool {
        self.view.screen == AppScreen::Editor
            && self.view.active_modal.is_none()
            && !self.view.text_editing
            && !self.view.text_link_editor_open
            && !self.session.is_read_only()
            && !self
                .last_ctx
                .as_ref()
                .is_some_and(egui::Context::egui_wants_keyboard_input)
    }

    /// Marks the next keyboard-triggered canvas paste to be skipped once because a platform
    /// clipboard image paste listener already claimed the event asynchronously.
    pub fn suppress_next_canvas_paste(&mut self) {
        self.suppress_next_page_paste = true;
    }

    pub(crate) fn flush_web_storage(&mut self, force_urgent: bool) {
        let now_ms = papercraft_sync_protocol::now_unix_ms() as f64;
        if self.session.live_stroke.is_some() || self.session.live_eraser.is_some() {
            self.last_writing_activity_ms = now_ms;
            return;
        }
        let state_key = self.web_cache_state_key();
        if self.hooks.flush_web_storage_delta.is_some() {
            if !force_urgent
                && self.last_saved_cache_state == Some(state_key)
                && !self.session.has_queued_web_delta()
            {
                if (now_ms - self.last_web_pending_check_ms) < 1_000.0 {
                    return;
                }
                self.last_web_pending_check_ms = now_ms;
                if !self.session.has_pending_web_storage_changes() {
                    return;
                }
            }
            if !force_urgent
                && let Some(prev) = self.last_saved_cache_state
                && prev.same_except_revision(state_key)
                && (now_ms - self.last_writing_activity_ms) < 350.0
            {
                if let Some(ctx) = self.last_ctx.as_ref() {
                    ctx.request_repaint_after(std::time::Duration::from_millis(400));
                }
                return;
            }
            let delta = self.session.take_web_storage_delta(force_urgent);
            if !delta.is_empty()
                && let Some(flush) = self.hooks.flush_web_storage_delta.as_mut()
            {
                flush(delta);
            }
            self.last_saved_cache_state = Some(self.web_cache_state_key());
            self.last_web_pending_check_ms = now_ms;
            return;
        }
        if self.hooks.save_web_cache.is_none() || self.last_saved_cache_state == Some(state_key) {
            return;
        }
        if let Ok(json) = self.session.export_web_cache_json()
            && let Some(save) = self.hooks.save_web_cache.as_mut()
        {
            save(&json);
            self.last_saved_cache_state = Some(state_key);
        }
    }

    pub(crate) fn poll_web_storage_events(&mut self, ctx: &egui::Context) {
        let events = if let Some(poll) = self.hooks.poll_web_storage_events.as_mut() {
            poll()
        } else {
            Vec::new()
        };
        for event in events {
            match event {
                WebStorageEvent::Status(status) => {
                    let prev_low = self
                        .web_storage_status
                        .as_ref()
                        .is_some_and(WebStorageStatus::is_low_quota);
                    let prev_err = self
                        .web_storage_status
                        .as_ref()
                        .and_then(|s| s.cross_tab_error.as_ref());
                    let prev_decode_count = self
                        .web_storage_status
                        .as_ref()
                        .map_or(0, |s| s.decode_error_count);
                    let prev_decode_summary = self
                        .web_storage_status
                        .as_ref()
                        .and_then(|s| s.decode_error_summary.as_ref());
                    if status.is_low_quota() && !prev_low {
                        self.web_storage_low_quota_dismissed = false;
                    }
                    if status.cross_tab_error.is_some()
                        && status.cross_tab_error.as_ref() != prev_err
                    {
                        self.web_storage_cross_tab_error_dismissed = false;
                    }
                    if status.decode_error_count > prev_decode_count
                        || (status.decode_error_count > 0
                            && status.decode_error_summary.as_ref() != prev_decode_summary)
                    {
                        self.web_storage_decode_error_dismissed = false;
                    }
                    self.web_storage_status = Some(status);
                }
                WebStorageEvent::CommitAck(ack) => {
                    self.pending_web_storage_updates
                        .push_back(PendingWebStorageApply::CommitAck(ack));
                }
                WebStorageEvent::RemotePatch(patch) => {
                    if let Some(PendingWebStorageApply::RemotePatch(last)) =
                        self.pending_web_storage_updates.back_mut()
                    {
                        last.merge(*patch);
                    } else {
                        self.pending_web_storage_updates
                            .push_back(PendingWebStorageApply::RemotePatch(patch));
                    }
                }
                WebStorageEvent::SyncTrigger(reason) => {
                    sync_worker::handle_web_sync_trigger(self, ctx, reason);
                }
            }
        }

        while matches!(
            self.pending_web_storage_updates.front(),
            Some(PendingWebStorageApply::CommitAck(_))
        ) {
            if let Some(PendingWebStorageApply::CommitAck(ack)) =
                self.pending_web_storage_updates.pop_front()
            {
                self.session.acknowledge_web_storage_commit(*ack);
            }
        }

        if can_apply_live_document_updates_now(self)
            || can_checkpoint_and_sync_during_idle_text_edit(self)
        {
            while let Some(update) = self.pending_web_storage_updates.pop_front() {
                match update {
                    PendingWebStorageApply::CommitAck(ack) => {
                        self.session.acknowledge_web_storage_commit(*ack);
                    }
                    PendingWebStorageApply::RemotePatch(patch) => {
                        if self.view.text_editing {
                            canvas::checkpoint_inline_text_draft(self);
                            let prev_nb_id = self.session.doc.id.clone();
                            let prev_page = self.session.doc.current_page;
                            let anchor = self.view.text_insert_position;
                            let prev_draft = self.view.text_draft.clone();
                            self.apply_web_storage_remote_patch_to_ui(*patch, ctx);
                            canvas::reconcile_live_text_editor_after_sync(
                                self,
                                ctx,
                                &prev_nb_id,
                                prev_page,
                                anchor,
                                &prev_draft,
                            );
                        } else {
                            self.apply_web_storage_remote_patch_to_ui(*patch, ctx);
                        }
                    }
                }
            }
        } else if !self.pending_web_storage_updates.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    fn apply_web_storage_remote_patch_to_ui(
        &mut self,
        patch: papercraft_engine::web_storage::WebStorageRemotePatch,
        ctx: &egui::Context,
    ) {
        let prev_theme = self.session.prefs.theme;
        let prev_infinite = self.session.prefs.infinite_theme;
        let prev_active_title = self.session.doc.title.clone();
        let prev_active_cover = self.session.doc.cover;
        let prev_rev = self.session.revision;

        let res = self.session.apply_web_storage_remote_patch(patch);
        tab_strip::sync_open_tabs(self);

        if res.rotated_tokens_adopted {
            self.view
                .account
                .sync_identity_from_session(self.session.active_account_session());
        }
        if self.session.revision != prev_rev {
            self.mesh_cache.clear();
        }
        if self.session.prefs.theme != prev_theme
            || self.session.prefs.infinite_theme != prev_infinite
        {
            theme::apply_prefs_visuals(ctx, &self.session.prefs);
        }
        if self.session.doc.title != prev_active_title
            || self.session.doc.cover != prev_active_cover
        {
            self.view.notebook_title_draft = self.session.doc.title.clone();
            self.view.notebook_cover_draft = self.session.doc.cover;
        }
        if !res.needs_writeback {
            self.last_saved_cache_state = Some(self.web_cache_state_key());
            self.last_web_pending_check_ms = papercraft_sync_protocol::now_unix_ms() as f64;
        }
        if res.changed_ui {
            ctx.request_repaint();
        }
    }

    fn try_handle_modal_escape(&mut self) -> bool {
        let Some(modal) = self.view.active_modal else {
            return false;
        };
        if modal == modal::ActiveModal::SelectLocalAccount {
            if self.view.account.pending_unsynced_switch.is_some() {
                self.view.account.clear_pending_unsynced_switch();
                return true;
            }
            if self.view.account.selector_other_server_open {
                if !self.view.account.auth_busy && !self.view.account.password_reset.busy {
                    self.view.account.selector_other_server_open = false;
                    self.view.account.exit_password_reset_flow();
                    self.view.account.error_message = None;
                    self.view.account.status_message = None;
                }
                return true;
            }
            if modal::is_account_picker_dismissible(self) {
                modal::close(self);
                return true;
            }
            return false;
        }
        let non_dismissible = matches!(
            modal,
            modal::ActiveModal::FirstAccessNickname
                | modal::ActiveModal::WelcomeBanner
                | modal::ActiveModal::FirstNotebookDataNotice
        ) || (modal == modal::ActiveModal::InfiniteTheme
            && self.session.should_show_infinite_theme_notice())
            || (modal == modal::ActiveModal::ConvertLocalAccount && self.view.account.convert_busy);
        if non_dismissible {
            return false;
        }
        if self.view.tag_edit_index.is_some() {
            self.view.tag_edit_index = None;
            self.view.tag_edit_draft.clear();
            self.view.tag_edit_focus_pending = false;
        } else if matches!(
            modal,
            modal::ActiveModal::AccountSync | modal::ActiveModal::AddAccount
        ) && (self.view.account.pending_delete_profile_id.is_some()
            || self.view.account.pending_forget_server_key.is_some()
            || self.view.account.pending_unsynced_switch.is_some())
        {
            self.view.account.clear_pending_delete_profile();
            self.view.account.clear_pending_forget_server();
            self.view.account.clear_pending_unsynced_switch();
        } else if modal == modal::ActiveModal::AddAccount && self.view.account.password_reset.active
        {
            if !self.view.account.password_reset.busy {
                self.view.account.exit_password_reset_flow();
            }
        } else if modal == modal::ActiveModal::Export && self.is_pdf_export_active() {
            self.cancel_active_pdf_export();
        } else if modal == modal::ActiveModal::Export && self.is_print_active() {
            self.cancel_active_print();
        } else {
            modal::close(self);
        }
        true
    }

    /// Handles a tablet/mobile OS back navigation event; returns `true` when consumed in-app.
    pub fn handle_system_back(&mut self, _ctx: &egui::Context) -> bool {
        if self.view.active_modal.is_some() {
            return self.try_handle_modal_escape();
        }
        if self.close_open_popovers() {
            return true;
        }
        if self.handle_editor_escape_shortcut() {
            return true;
        }
        if self.view.selected_text.is_some()
            || self.view.selected_object.is_some()
            || !self.view.selected_objects.is_empty()
        {
            self.view.clear_selection();
            return true;
        }
        match self.view.screen {
            AppScreen::Editor => {
                if self.view.inspector_open {
                    self.view.inspector_open = false;
                } else if self.view.pages_sidebar_open && self.view.touch_ergonomics_active {
                    self.view.pages_sidebar_open = false;
                } else {
                    return_to_home(self);
                }
                true
            }
            AppScreen::Home => {
                if self.view.inspector_open {
                    self.view.inspector_open = false;
                    true
                } else if !self.view.library_search.is_empty() {
                    self.view.library_search.clear();
                    true
                } else {
                    false
                }
            }
        }
    }

    fn close_open_popovers(&mut self) -> bool {
        let any_open = self.view.color_picker.open
            || self.view.elements_popover_open
            || self.view.smoothing_popover_open
            || self.view.snap_popover_open
            || self.view.text_style_open
            || self.view.text_link_editor_open;
        if !any_open {
            return false;
        }
        self.view.color_picker.close();
        self.view.elements_popover_open = false;
        self.view.smoothing_popover_open = false;
        self.view.snap_popover_open = false;
        self.view.text_style_open = false;
        self.view.text_link_editor_open = false;
        true
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.view.active_modal.is_some() {
            if self.view.active_modal == Some(modal::ActiveModal::KeyboardShortcuts)
                && ctx.input(is_shortcuts_toggle_pressed)
            {
                modal::close(self);
                return;
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                let _ = self.try_handle_modal_escape();
            }
            return;
        }
        let popover_handles_escape = self.view.color_picker.open
            || self.view.elements_popover_open
            || self.view.smoothing_popover_open
            || self.view.snap_popover_open;
        if popover_handles_escape && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            return;
        }
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let popup_open = egui::Popup::is_any_open(ctx);
        // Extract shortcut actions inside `ctx.input` first so dispatching never runs while holding ContextImpl's RwLock.
        let action = ctx.input(|i| self.detect_keyboard_shortcut(i, popup_open));
        if let Some(action) = action {
            self.execute_keyboard_shortcut(ctx, action);
        }
    }

    fn handle_editor_escape_shortcut(&mut self) -> bool {
        if self.view.text_editing {
            canvas::commit_pending_text(self);
            self.view.text_insert_mode = false;
            let _ = self
                .session
                .execute("tool.select", &json!({ "tool": "Select" }));
            return true;
        }
        if self.view.text_insert_mode {
            self.view.text_insert_mode = false;
            self.view.text_link_editor_open = false;
            self.view.text_link_draft = None;
            self.view.text_link_input.clear();
            let _ = self
                .session
                .execute("tool.select", &json!({ "tool": "Select" }));
            return true;
        }
        if self.view.shape_insert_mode {
            self.view.shape_insert_mode = false;
            self.view.clear_shape_drag();
            return true;
        }
        if self.view.ruler_active {
            self.view.ruler_active = false;
            self.view.ruler_drag_mode = None;
            self.view.ruler_drag_touch_id = None;
            self.view.ruler_drag_anchor = None;
            return true;
        }
        false
    }

    fn detect_home_shortcut(
        &self,
        i: &egui::InputState,
        popup_open: bool,
    ) -> Option<KeyboardShortcutAction> {
        if i.modifiers.command && i.key_pressed(egui::Key::N) {
            Some(KeyboardShortcutAction::HomeNewNotebook)
        } else if i.key_pressed(egui::Key::Escape) && !popup_open && self.view.inspector_open {
            Some(KeyboardShortcutAction::HomeCloseInspector)
        } else if i.key_pressed(egui::Key::Escape) && !self.view.library_search.is_empty() {
            Some(KeyboardShortcutAction::HomeClearSearch)
        } else {
            None
        }
    }

    fn detect_keyboard_shortcut(
        &self,
        i: &egui::InputState,
        popup_open: bool,
    ) -> Option<KeyboardShortcutAction> {
        if is_shortcuts_toggle_pressed(i) {
            return Some(KeyboardShortcutAction::ToggleKeyboardShortcuts);
        }
        if i.modifiers.command && i.key_pressed(egui::Key::O) {
            return Some(KeyboardShortcutAction::OpenNotebookDialog);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if is_fullscreen_shortcut_pressed(i) {
            return Some(KeyboardShortcutAction::ToggleFullscreen);
        }
        if self.view.screen == AppScreen::Home {
            if i.key_pressed(egui::Key::Escape)
                && self.view.inspector_open
                && (self.view.account.pending_delete_profile_id.is_some()
                    || self.view.account.pending_forget_server_key.is_some()
                    || self.view.account.pending_unsynced_switch.is_some())
            {
                return Some(KeyboardShortcutAction::HomeClearPendingAccountConfirm);
            }
            return self.detect_home_shortcut(i, popup_open);
        }
        let has_escape_target = self.view.text_editing
            || self.view.text_insert_mode
            || self.view.shape_insert_mode
            || self.view.ruler_active;
        if i.key_pressed(egui::Key::Escape) && has_escape_target {
            return Some(KeyboardShortcutAction::EditorEscape);
        }
        if i.key_pressed(egui::Key::V) && !i.modifiers.command {
            return Some(KeyboardShortcutAction::ActivateSelectTool);
        }
        if i.modifiers.command && i.key_pressed(egui::Key::Z) {
            return Some(if i.modifiers.shift {
                KeyboardShortcutAction::Redo
            } else {
                KeyboardShortcutAction::Undo
            });
        }
        if i.modifiers.command && i.key_pressed(egui::Key::Y) {
            return Some(KeyboardShortcutAction::Redo);
        }
        if !self.view.text_editing && i.modifiers.command && i.key_pressed(egui::Key::W) {
            return Some(KeyboardShortcutAction::CloseActiveTab);
        }
        if !self.view.text_editing
            && i.modifiers.command
            && !i.modifiers.alt
            && i.key_pressed(egui::Key::P)
        {
            return Some(KeyboardShortcutAction::OpenPrintModal);
        }
        if !self.view.text_editing && i.modifiers.command && i.key_pressed(egui::Key::V) {
            return Some(KeyboardShortcutAction::RequestPaste);
        }
        self.detect_selection_or_tool_shortcut(i)
    }

    fn detect_selection_or_tool_shortcut(
        &self,
        i: &egui::InputState,
    ) -> Option<KeyboardShortcutAction> {
        let has_selection =
            self.view.selected_object.is_some() || !self.view.selected_objects.is_empty();
        if !self.view.text_editing
            && !self.view.text_link_editor_open
            && i.modifiers.command
            && has_selection
        {
            if i.key_pressed(egui::Key::G) {
                return Some(if i.modifiers.shift {
                    KeyboardShortcutAction::UngroupSelection
                } else {
                    KeyboardShortcutAction::GroupSelection
                });
            }
            if i.key_pressed(egui::Key::D) {
                return Some(KeyboardShortcutAction::DuplicateSelection);
            }
            if i.key_pressed(egui::Key::C) || i.key_pressed(egui::Key::X) {
                return Some(KeyboardShortcutAction::CopySelection {
                    cut: i.key_pressed(egui::Key::X),
                });
            }
        }
        if !self.view.text_editing
            && !i.modifiers.command
            && (i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace))
            && has_selection
        {
            return Some(KeyboardShortcutAction::DeleteSelection);
        }

        let tool_keys = [
            (egui::Key::Num1, "FountainPen"),
            (egui::Key::Num2, "BallPen"),
            (egui::Key::Num3, "BrushPen"),
            (egui::Key::Num4, "Highlighter"),
            (egui::Key::Num5, "Eraser"),
            (egui::Key::Num6, "Pencil"),
            (egui::Key::Num7, "LaserPointer"),
        ];
        for (key, tool) in tool_keys {
            if i.key_pressed(key) {
                return Some(KeyboardShortcutAction::SelectTool(tool));
            }
        }

        if i.key_pressed(egui::Key::OpenBracket) {
            Some(KeyboardShortcutAction::AdjustPenSize(-0.5))
        } else if i.key_pressed(egui::Key::CloseBracket) {
            Some(KeyboardShortcutAction::AdjustPenSize(0.5))
        } else if i.key_pressed(egui::Key::S) && !i.modifiers.command {
            Some(KeyboardShortcutAction::ToggleInspector)
        } else if i.key_pressed(egui::Key::P) && !i.modifiers.command {
            Some(KeyboardShortcutAction::TogglePagesSidebar)
        } else if i.key_pressed(egui::Key::H) && !i.modifiers.command {
            Some(KeyboardShortcutAction::ReturnToHome)
        } else if i.key_pressed(egui::Key::PageUp) {
            Some(KeyboardShortcutAction::StepPage(-1))
        } else if i.key_pressed(egui::Key::PageDown) {
            Some(KeyboardShortcutAction::StepPage(1))
        } else {
            None
        }
    }

    fn execute_keyboard_shortcut(&mut self, ctx: &egui::Context, action: KeyboardShortcutAction) {
        let editor_read_only = self.view.screen == AppScreen::Editor && self.session.is_read_only();
        match action {
            KeyboardShortcutAction::OpenNotebookDialog => {
                let _ = self.trigger_open_notebook_dialog();
            }
            KeyboardShortcutAction::HomeNewNotebook => {
                modal::open(self, modal::ActiveModal::NewNotebook);
            }
            KeyboardShortcutAction::HomeClearPendingAccountConfirm => {
                self.view.account.clear_pending_delete_profile();
                self.view.account.clear_pending_forget_server();
                self.view.account.clear_pending_unsynced_switch();
            }
            KeyboardShortcutAction::HomeCloseInspector => {
                self.view.inspector_open = false;
            }
            KeyboardShortcutAction::HomeClearSearch => {
                self.view.library_search.clear();
            }
            KeyboardShortcutAction::EditorEscape => {
                let _ = self.handle_editor_escape_shortcut();
            }
            KeyboardShortcutAction::ActivateSelectTool => {
                if !editor_read_only {
                    activate_select_tool(self);
                }
            }
            KeyboardShortcutAction::Undo => {
                if !editor_read_only {
                    let _ = self.execute_history_step(false);
                }
            }
            KeyboardShortcutAction::Redo => {
                if !editor_read_only {
                    let _ = self.execute_history_step(true);
                }
            }
            KeyboardShortcutAction::RequestPaste => {
                if !editor_read_only {
                    self.view.paste_requested = true;
                }
            }
            KeyboardShortcutAction::DuplicateSelection => {
                if !editor_read_only {
                    let _ = duplicate_selection(self);
                }
            }
            KeyboardShortcutAction::GroupSelection => {
                if !editor_read_only {
                    let _ = set_selection_grouped(self, true);
                }
            }
            KeyboardShortcutAction::UngroupSelection => {
                if !editor_read_only {
                    let _ = set_selection_grouped(self, false);
                }
            }
            KeyboardShortcutAction::CopySelection { cut } => {
                if !(cut && editor_read_only) {
                    let _ = copy_selection(self, Some(ctx), cut);
                }
            }
            KeyboardShortcutAction::DeleteSelection => {
                if !editor_read_only {
                    let _ = delete_selection(self);
                }
            }
            KeyboardShortcutAction::SelectTool(tool) => {
                if !editor_read_only || tool == "LaserPointer" {
                    let target_tool = if editor_read_only
                        && tool == "LaserPointer"
                        && self.session.active_tool == papercraft_engine::ToolKind::LaserPointer
                    {
                        if self.view.color_picker.is_laser_wildcard_mode() {
                            self.view.color_picker.close();
                        }
                        tool_command_name(papercraft_engine::ToolKind::Pen(
                            self.session.last_pen_kind,
                        ))
                    } else {
                        tool
                    };
                    canvas::commit_pending_text(self);
                    self.view.text_insert_mode = false;
                    self.view.clear_selection();
                    self.view.text_style_open = false;
                    self.view.text_link_editor_open = false;
                    self.view.text_link_draft = None;
                    self.view.text_link_input.clear();
                    self.view.shape_insert_mode = false;
                    self.view.clear_shape_drag();
                    self.view.smoothing_popover_open = false;
                    self.view.elements_popover_open = false;
                    self.view.snap_popover_open = false;
                    color_picker::commit_palette_name_draft(self);
                    self.view.color_picker.close();
                    let _ = self
                        .session
                        .execute("tool.select", &json!({ "tool": target_tool }));
                }
            }
            KeyboardShortcutAction::AdjustPenSize(delta) => {
                if !editor_read_only {
                    let kind = self.session.active_pen_kind();
                    let next = (self.session.pen(kind).size + delta).clamp(0.5, 80.0);
                    let _ = self
                        .session
                        .execute("pen.setSettings", &json!({ "kind": kind, "size": next }));
                }
            }
            KeyboardShortcutAction::ToggleInspector => {
                toggle_inspector_sidebar(self, safe_viewport_rect(self, ctx).width());
            }
            KeyboardShortcutAction::TogglePagesSidebar => {
                toggle_pages_sidebar(self, safe_viewport_rect(self, ctx).width());
            }
            KeyboardShortcutAction::ReturnToHome => {
                return_to_home(self);
            }
            KeyboardShortcutAction::CloseActiveTab => {
                tab_strip::close_active_tab(self);
            }
            KeyboardShortcutAction::OpenPrintModal => {
                export_modal::open_for_print(self);
            }
            KeyboardShortcutAction::ToggleKeyboardShortcuts => {
                if self.view.active_modal == Some(modal::ActiveModal::KeyboardShortcuts) {
                    modal::close(self);
                } else {
                    modal::open(self, modal::ActiveModal::KeyboardShortcuts);
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            KeyboardShortcutAction::ToggleFullscreen => {
                self.toggle_fullscreen(ctx);
            }
            KeyboardShortcutAction::StepPage(delta) => {
                let idx = self.session.doc.active_page_index();
                let target = if delta < 0 {
                    idx.checked_sub(1)
                } else {
                    let next = idx + 1;
                    (next < self.session.doc.page_count()).then_some(next)
                };
                if let Some(next_idx) = target {
                    canvas::commit_pending_text(self);
                    self.view.clear_selection();
                    self.view.clear_shape_drag();
                    self.view.text_link_editor_open = false;
                    self.view.text_link_draft = None;
                    self.view.text_link_input.clear();
                    let _ = self.close_open_popovers();
                    if self
                        .session
                        .execute("page.select", &json!({ "index": next_idx }))
                        .is_ok()
                    {
                        self.mesh_cache.clear();
                    }
                }
            }
        }
    }
}

enum KeyboardShortcutAction {
    OpenNotebookDialog,
    HomeNewNotebook,
    HomeClearPendingAccountConfirm,
    HomeCloseInspector,
    HomeClearSearch,
    EditorEscape,
    ActivateSelectTool,
    Undo,
    Redo,
    RequestPaste,
    DuplicateSelection,
    GroupSelection,
    UngroupSelection,
    CopySelection {
        cut: bool,
    },
    DeleteSelection,
    SelectTool(&'static str),
    AdjustPenSize(f32),
    ToggleInspector,
    TogglePagesSidebar,
    ReturnToHome,
    CloseActiveTab,
    OpenPrintModal,
    ToggleKeyboardShortcuts,
    #[cfg(not(target_arch = "wasm32"))]
    ToggleFullscreen,
    StepPage(isize),
}

#[cfg(not(target_arch = "wasm32"))]
fn is_fullscreen_shortcut_pressed(i: &egui::InputState) -> bool {
    !i.modifiers.command
        && !i.modifiers.ctrl
        && !i.modifiers.alt
        && !i.modifiers.shift
        && i.key_pressed(egui::Key::F11)
}

fn is_shortcuts_toggle_pressed(i: &egui::InputState) -> bool {
    if i.events
        .iter()
        .any(|ev| matches!(ev, egui::Event::Text(text) if text == "?"))
    {
        return true;
    }
    !i.modifiers.command
        && !i.modifiers.alt
        && (i.key_pressed(egui::Key::Questionmark)
            || (i.modifiers.shift && i.key_pressed(egui::Key::Slash)))
}

impl PaperCraftApp {
    pub(crate) fn is_fullscreen_supported(&self) -> bool {
        self.hooks.fullscreen_supported.as_ref().is_none_or(|f| f())
    }

    pub(crate) fn is_fullscreen(&self, ctx: &egui::Context) -> bool {
        if let Some(check) = self.hooks.is_fullscreen.as_ref() {
            return check();
        }
        ctx.input(|i| i.viewport().fullscreen)
            .unwrap_or(self.view.fullscreen_fallback)
    }

    pub(crate) fn set_fullscreen(&mut self, ctx: &egui::Context, enabled: bool) {
        if !self.is_fullscreen_supported() {
            return;
        }
        self.view.fullscreen_fallback = enabled;
        if let Some(set_fn) = self.hooks.set_fullscreen.as_mut() {
            set_fn(enabled);
            ctx.request_repaint();
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(enabled));
        ctx.request_repaint();
    }

    pub(crate) fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        let next = !self.is_fullscreen(ctx);
        self.set_fullscreen(ctx, next);
    }

    pub(crate) fn drain_background_autosave(&mut self) {
        if let Some(mut worker) = self.autosave.take() {
            worker.shutdown(&mut self.session);
        }
    }

    pub(crate) fn retry_local_storage_writes(&mut self) {
        self.drain_background_autosave();
        self.view.autosave_backoff_s = 0.0;
        self.view.last_autosave_s = -100.0;
        if let Err(err) = self.session.retry_local_storage_writes() {
            self.session.record_local_write_error(err);
        }
    }

    pub(crate) fn flush_pending_autosaves(&mut self) {
        self.drain_background_autosave();
        self.session.flush_for_exit();
    }

    /// Flushes committed state without interrupting an in-progress drawing gesture.
    fn flush_for_periodic_save(&mut self) {
        canvas::commit_pending_text(self);
        self.flush_pending_autosaves();
        self.flush_web_storage(true);
    }

    /// Commits active transient input and flushes dirty data safely across pause/suspend transitions.
    pub fn flush_for_suspend(&mut self) {
        canvas::commit_pending_text(self);
        canvas::finish_active_stroke(self);
        self.flush_pending_autosaves();
        self.flush_web_storage(true);
        sync_worker::trigger_suspend_sync_if_dirty(self);
    }

    fn update_touch_ergonomics(&mut self, events: &[egui::Event]) {
        if self.hooks.prefer_touch_layout {
            self.view.touch_ergonomics_active = true;
            return;
        }
        if events
            .iter()
            .any(|ev| matches!(ev, egui::Event::Touch { .. }))
        {
            self.view.touch_ergonomics_active = true;
        }
    }

    pub(crate) fn reconcile_responsive_drawers(&mut self, workspace_outer_w: f32) {
        if !workspace_outer_w.is_finite() || workspace_outer_w <= 0.0 {
            return;
        }
        let crossed_below_dual = (self.view.last_viewport_width <= 0.0
            || self.view.last_viewport_width >= DUAL_SIDEBAR_MIN_VIEWPORT)
            && workspace_outer_w < DUAL_SIDEBAR_MIN_VIEWPORT;
        self.view.last_viewport_width = workspace_outer_w;
        if crossed_below_dual && self.view.pages_sidebar_open && self.view.inspector_open {
            match self.view.last_side_drawer {
                SideDrawerKind::Settings => self.view.pages_sidebar_open = false,
                SideDrawerKind::Pages => self.view.inspector_open = false,
            }
        }
    }

    fn pump_background_autosave(&mut self, now_s: f64) {
        if let Some(worker) = self.autosave.as_mut() {
            let (had_ok, had_err) = worker.requeue_failures(&mut self.session);
            if had_err {
                self.view.autosave_backoff_s = if self.view.autosave_backoff_s <= 0.0 {
                    3.0
                } else {
                    (self.view.autosave_backoff_s * 2.0).min(15.0)
                };
                self.view.last_autosave_s = now_s;
            } else if had_ok && !self.session.has_dirty_notebooks() {
                self.session.clear_local_write_error();
                self.view.autosave_backoff_s = 0.0;
            }
        }
        if self.session.is_local_storage_locked() {
            return;
        }
        let min_interval = if self.view.autosave_backoff_s > 0.0 {
            self.view.autosave_backoff_s
        } else {
            1.5
        };
        if self.session.has_dirty_notebooks()
            && self.session.live_stroke.is_none()
            && self.session.live_eraser.is_none()
            && now_s - self.view.last_autosave_s >= min_interval
        {
            if let Ok(jobs) = self.session.take_dirty_notebook_snapshots()
                && !jobs.is_empty()
            {
                if self.autosave.is_none()
                    && let Ok(worker) =
                        BackgroundAutosave::start(self.session.path_io_coordinator())
                {
                    self.autosave = Some(worker);
                }
                let sync_err = if let Some(worker) = &mut self.autosave {
                    match worker.enqueue(jobs) {
                        Ok(()) => false,
                        Err(unsent) => {
                            self.autosave = None;
                            write_jobs_sync(&mut self.session, unsent)
                        }
                    }
                } else {
                    write_jobs_sync(&mut self.session, jobs)
                };
                if sync_err {
                    self.view.autosave_backoff_s = if self.view.autosave_backoff_s <= 0.0 {
                        3.0
                    } else {
                        (self.view.autosave_backoff_s * 2.0).min(15.0)
                    };
                }
            }
            self.view.last_autosave_s = now_s;
        }
    }

    fn sync_ui_scale_before_render(&mut self, ctx: &egui::Context) {
        let ctx_zoom = ctx.zoom_factor();
        let prefs_scale =
            papercraft_doc::UserStudioConfig::sanitize_ui_scale(self.session.prefs.ui_scale);
        match self.view.last_ctx_zoom {
            None => {
                if !ctx_zoom.is_finite() || (ctx_zoom - prefs_scale).abs() > 0.005 {
                    ctx.set_zoom_factor(prefs_scale);
                }
                self.view.last_ctx_zoom = Some(prefs_scale);
            }
            Some(prev_zoom) => {
                if !ctx_zoom.is_finite() || (ctx_zoom - prev_zoom).abs() > 0.005 {
                    let clamped = papercraft_doc::UserStudioConfig::sanitize_ui_scale(ctx_zoom);
                    if !ctx_zoom.is_finite() || (ctx_zoom - clamped).abs() > 0.005 {
                        ctx.set_zoom_factor(clamped);
                    }
                    if (prefs_scale - clamped).abs() > 0.005 {
                        let _ = self
                            .session
                            .execute("theme.set", &json!({ "ui_scale": clamped }));
                    }
                    self.view.last_ctx_zoom = Some(clamped);
                } else if (prefs_scale - prev_zoom).abs() > 0.005 {
                    ctx.set_zoom_factor(prefs_scale);
                    self.view.last_ctx_zoom = Some(prefs_scale);
                }
            }
        }
    }

    fn sync_ui_scale_after_render(&mut self, ctx: &egui::Context) {
        let prefs_scale =
            papercraft_doc::UserStudioConfig::sanitize_ui_scale(self.session.prefs.ui_scale);
        if self
            .view
            .last_ctx_zoom
            .is_some_and(|prev| (prefs_scale - prev).abs() > 0.005)
        {
            ctx.set_zoom_factor(prefs_scale);
            self.view.last_ctx_zoom = Some(prefs_scale);
        }
    }

    pub(crate) fn install_rich_fonts_if_needed(&mut self, ctx: &egui::Context) {
        if self.view.rich_fonts_installed {
            return;
        }
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert(
            "bricolage_bold".to_owned(),
            std::sync::Arc::new(egui::FontData::from_static(BRAND_DISPLAY_BOLD_TTF)),
        );
        fonts.font_data.insert(
            "roboto_regular".to_owned(),
            std::sync::Arc::new(egui::FontData::from_static(
                papercraft_engine::ROBOTO_REGULAR_TTF,
            )),
        );
        fonts.font_data.insert(
            "roboto_bold".to_owned(),
            std::sync::Arc::new(egui::FontData::from_static(
                papercraft_engine::ROBOTO_BOLD_TTF,
            )),
        );
        fonts.font_data.insert(
            "roboto_italic".to_owned(),
            std::sync::Arc::new(egui::FontData::from_static(
                papercraft_engine::ROBOTO_ITALIC_TTF,
            )),
        );
        fonts.font_data.insert(
            "roboto_bold_italic".to_owned(),
            std::sync::Arc::new(egui::FontData::from_static(
                papercraft_engine::ROBOTO_BOLD_ITALIC_TTF,
            )),
        );
        let prop_fallback = fonts
            .families
            .get(&egui::FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        let mono_fallback = fonts
            .families
            .get(&egui::FontFamily::Monospace)
            .cloned()
            .unwrap_or_default();
        let mut brand_list = vec!["bricolage_bold".to_owned()];
        brand_list.extend(prop_fallback.iter().cloned());
        fonts.families.insert(
            egui::FontFamily::Name(BRAND_DISPLAY_FAMILY.into()),
            brand_list,
        );
        for (name, primary) in [
            ("RichSansRegular", "roboto_regular"),
            ("RichSansBold", "roboto_bold"),
            ("RichSansItalic", "roboto_italic"),
            ("RichSansBoldItalic", "roboto_bold_italic"),
        ] {
            let mut list = vec![primary.to_owned()];
            list.extend(prop_fallback.iter().cloned());
            fonts
                .families
                .insert(egui::FontFamily::Name(name.into()), list);
        }
        for (name, primary) in [
            ("RichMonoBold", "roboto_bold"),
            ("RichMonoItalic", "roboto_italic"),
            ("RichMonoBoldItalic", "roboto_bold_italic"),
        ] {
            let mut list = mono_fallback.clone();
            list.push(primary.to_owned());
            list.extend(prop_fallback.iter().cloned());
            fonts
                .families
                .insert(egui::FontFamily::Name(name.into()), list);
        }
        ctx.set_fonts(fonts);
        self.view.rich_fonts_installed = true;
    }

    /// Renders one complete UI frame including screen, sidebar, canvas, and modal transitions.
    pub fn show_ui(&mut self, ui: &mut egui::Ui) {
        self.frame_counter = self.frame_counter.saturating_add(1);
        let ctx = ui.ctx().clone();
        self.last_ctx = Some(ctx.clone());
        let _ = clear_frame_ime_temps(&ctx);
        self.view.safe_insets = self
            .hooks
            .safe_insets
            .as_ref()
            .map_or(SafeAreaInsets::ZERO, |f| f().sanitized());
        let safe_rect = safe_viewport_rect(self, &ctx);
        let prev_safe_h = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique(SAFE_VIEWPORT_DATA_ID)))
            .filter(|r| r.is_positive())
            .map_or(safe_rect.height(), |r| r.height());
        let safe_h_changed = (safe_rect.height() - prev_safe_h).abs() > 1.0;
        let ime_open = self.view.safe_insets.ime_bottom > 0.5;
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::unique(SAFE_VIEWPORT_DATA_ID), safe_rect);
            d.insert_temp(
                egui::Id::unique(SAFE_VIEWPORT_IME_STATE_ID),
                (ime_open, safe_h_changed),
            );
        });
        self.install_rich_fonts_if_needed(&ctx);
        self.sync_ui_scale_before_render(&ctx);
        self.sync_writing_activity(&ctx);
        if self
            .hooks
            .poll_lifecycle_flush
            .as_mut()
            .is_some_and(|poll| poll())
        {
            self.flush_for_suspend();
            if let Some(notify) = self.hooks.notify_lifecycle_flush_complete.as_mut() {
                notify();
            }
        }
        pdf_view::pump_completed_renders_with_worker(&ctx, self.hooks.web_pdf_worker.as_mut());
        #[cfg(not(target_arch = "wasm32"))]
        self.poll_async_pdf_import(&ctx);
        notebook_import::poll(self, &ctx);
        self.poll_async_pdf_export(&ctx);
        self.pdf_export_stepped_in_show_ui = true;
        self.poll_async_print_job(&ctx);
        self.print_job_stepped_in_show_ui = true;
        #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
        self.pump_updater(&ctx);
        let (events, now_s, raw_dt) = ctx.input(|i| (i.events.clone(), i.time, i.stable_dt));
        let dt = motion::sanitize_dt(raw_dt);
        let now_ms = now_s * 1000.0;
        if now_s - self.view.last_trash_cleanup_s >= 60.0 {
            let _ = self
                .session
                .execute("notebook.trash.cleanupExpired", &serde_json::Value::Null);
            self.view.last_trash_cleanup_s = now_s;
        }
        if now_s - self.view.last_view_dirty_sync_s >= 30.0 {
            self.session.promote_view_dirty_for_autosave();
            self.view.last_view_dirty_sync_s = now_s;
        }
        self.stylus
            .update_for_frame(self.frame_counter, &events, now_ms);
        self.poll_connected_stylus_devices(now_s);
        if !std::mem::take(&mut self.stylus_synced_in_raw_hook) {
            self.apply_stylus_shortcuts(&ctx);
        }
        self.handle_shortcuts(&ctx);
        if self
            .hooks
            .poll_back_pressed
            .as_mut()
            .is_some_and(|poll| poll())
        {
            let _ = self.handle_system_back(&ctx);
        }
        self.handle_page_clipboard_events(&ctx, &events);
        self.poll_async_file_events_and_drops(&ctx);
        self.poll_web_storage_events(&ctx);
        sync_worker::poll_and_tick(self, &ctx, now_ms);
        let compact_phone_now = self.is_compact_phone();
        if self.session.revision != self.last_default_toolbar_check_rev
            || (!self.last_compact_phone_observed && compact_phone_now)
        {
            self.apply_platform_default_toolbar_position_if_needed();
            self.last_default_toolbar_check_rev = self.session.revision;
        }
        self.last_compact_phone_observed = compact_phone_now;
        self.pump_background_autosave(now_s);

        if self.session.tick_live_catch_up(now_ms) {
            ctx.request_repaint();
        }
        if self.session.live_stroke.is_some() || self.session.live_eraser.is_some() {
            ctx.request_repaint();
        }

        theme::apply_prefs_visuals(ui.ctx(), &self.session.prefs);
        if self.view.motion.screen.tick(self.view.screen, dt) {
            ctx.request_repaint();
        }

        let tokens = theme::Tokens::for_prefs(&self.session.prefs);
        let mobile_split_dock_edge = if self.view.motion.screen.rendered == AppScreen::Editor
            && self.uses_mobile_split_horizontal_toolbar(&ctx)
            && (!self.session.prefs.toolbar_auto_hide
                || self.view.motion.toolbar_auto_hide.reveal > 0.5)
        {
            Some(toolbar::opposite_horizontal_pos(
                self.session.prefs.toolbar_position,
            ))
        } else {
            None
        };
        reserve_safe_area_panels(
            ui,
            self.view.safe_insets,
            self.session.prefs.toolbar_position,
            mobile_split_dock_edge,
            &tokens,
        );
        let exiting_screen = self.view.motion.screen.is_exiting();
        let mut editor_tray_rect = None;
        match self.view.motion.screen.rendered {
            AppScreen::Home => {
                let tab_out = tab_strip::show(self, ui);
                self.view.last_tray_rect = None;
                self.view.last_mobile_tool_dock_rect = None;
                self.view.last_pages_rect = None;
                self.view.last_inspector_rect = None;
                self.view.motion.toolbar_auto_hide.last_handle_rect = egui::Rect::NOTHING;
                self.view.motion.toolbar_auto_hide.last_toolbar_rect = egui::Rect::NOTHING;
                self.view
                    .motion
                    .toolbar_auto_hide
                    .last_secondary_toolbar_rect = egui::Rect::NOTHING;
                self.view.motion.toolbar_auto_hide.last_avail_rect = egui::Rect::NOTHING;
                self.view.motion.toolbar_auto_hide.last_edge_click_rects = [egui::Rect::NOTHING; 3];
                self.view.motion.toolbar_auto_hide.hover_open = false;
                self.view.motion.toolbar_auto_hide.activated_by_stylus = false;
                self.view.motion.toolbar_auto_hide.position_menu_open = false;
                self.view.motion.toolbar_auto_hide.tab_strip_hold = false;
                self.view.motion.toolbar_auto_hide.pinned_by_click = false;
                self.view.motion.toolbar_auto_hide.was_hovered_in_toolbar = false;
                self.view.motion.toolbar_auto_hide.linger_remaining_s = 0.0;
                self.view.motion.toolbar_auto_hide.reveal = 0.0;
                home::show(self, ui);
                tab_strip::paint_active_tab_bridge(ui, &tab_out, &tokens);
                let home_rect = self
                    .view
                    .last_home_rect
                    .unwrap_or_else(|| ui.available_rect_before_wrap());
                bottom_hud::show_home(self, ui, home_rect, &tokens);
            }
            AppScreen::Editor => {
                let toolbar_pos = self.session.prefs.toolbar_position;
                let header_rect = toolbar::show_editor_chrome(self, ui, &tokens);
                let workspace_outer_w = ui.available_rect_before_wrap().width();
                if !toolbar_pos.is_vertical() {
                    self.reconcile_responsive_drawers(workspace_outer_w);
                }
                let valid_rect = |r: egui::Rect| (r.is_finite() && r.is_positive()).then_some(r);
                match toolbar_pos {
                    papercraft_doc::ToolbarPosition::Top
                    | papercraft_doc::ToolbarPosition::Bottom => {
                        let pages_m = pages_sidebar::show_inner(self, ui);
                        self.view.last_pages_rect = valid_rect(pages_m.panel_rect);
                        let inspector_r = inspector::show_inner(self, ui);
                        self.view.last_inspector_rect = valid_rect(inspector_r);
                    }
                    papercraft_doc::ToolbarPosition::Left => {
                        let drawer_r = show_unified_editor_side_drawer(
                            self,
                            ui,
                            icons::SidebarEdge::Left,
                            workspace_outer_w,
                        );
                        match self.view.last_side_drawer {
                            SideDrawerKind::Pages => {
                                self.view.last_pages_rect = valid_rect(drawer_r);
                                self.view.last_inspector_rect = None;
                            }
                            SideDrawerKind::Settings => {
                                self.view.last_inspector_rect = valid_rect(drawer_r);
                                self.view.last_pages_rect = None;
                            }
                        }
                    }
                    papercraft_doc::ToolbarPosition::Right => {
                        let drawer_r = show_unified_editor_side_drawer(
                            self,
                            ui,
                            icons::SidebarEdge::Right,
                            workspace_outer_w,
                        );
                        match self.view.last_side_drawer {
                            SideDrawerKind::Pages => {
                                self.view.last_pages_rect = valid_rect(drawer_r);
                                self.view.last_inspector_rect = None;
                            }
                            SideDrawerKind::Settings => {
                                self.view.last_inspector_rect = valid_rect(drawer_r);
                                self.view.last_pages_rect = None;
                            }
                        }
                    }
                }
                let canvas_rect = ui.available_rect_before_wrap();
                toolbar::paint_editor_header_outer_edge(
                    ui,
                    header_rect,
                    canvas_rect,
                    toolbar_pos,
                    &tokens,
                );
                if let Some(dock_rect) = self.view.last_mobile_tool_dock_rect {
                    toolbar::paint_editor_header_outer_edge(
                        ui,
                        dock_rect,
                        canvas_rect,
                        toolbar::opposite_horizontal_pos(toolbar_pos),
                        &tokens,
                    );
                }
                toolbar::show_auto_hide_reveal_handle(self, ui, canvas_rect, &tokens);
                let tray_rect =
                    toolbar::show_context_tray_in_rect(self, ui, header_rect, canvas_rect);
                self.view.last_tray_rect = tray_rect;
                editor_tray_rect = tray_rect;
                bottom_hud::show_editor(self, ui, canvas_rect, tray_rect, &tokens);
                canvas::show(self, ui);
                selection_popup::show(self, ui, canvas_rect, tray_rect);
                color_picker::show_popover(self, ui);
                toolbar::show_elements_popover(self, ui);
                toolbar::show_smoothing_popover(self, ui);
                toolbar::show_snap_popover(self, ui);
            }
        }
        if self.view.motion.screen.rendered != self.view.screen
            || self.view.motion.screen.is_animating()
        {
            ctx.request_repaint();
        }
        if exiting_screen && self.view.motion.modal.rendered.is_none() {
            let viewport = ctx.content_rect();
            let guard_id = ui.make_persistent_id("papercraft_screen_transition_guard");
            egui::Area::new(guard_id)
                .order(egui::Order::Middle)
                .fixed_pos(viewport.min)
                .fade_in(false)
                .interactable(true)
                .show(&ctx, |ui| {
                    let _ = ui.allocate_exact_size(viewport.size(), egui::Sense::click_and_drag());
                });
        }
        motion::paint_screen_veil(ui, self.view.motion.screen.veil_alpha(), tokens.panel_bg);
        modal::show(self, ui);
        self.print_job_stepped_in_show_ui = false;
        if self.view.motion.modal.rendered.is_none() {
            infinite_theme_modal::maybe_open_release_notice(self);
        }
        let banner_bounds = active_banner_bounds(self, &ctx, editor_tray_rect);
        if let Some(name) = self.view.pdf_import_in_flight.as_deref() {
            render_importing_pdf_banner(&ctx, banner_bounds, name, &tokens);
        }
        render_storage_banner(self, &ctx, banner_bounds, &tokens);
        if ctx.output(|o| o.cursor_icon != egui::CursorIcon::None && o.cursor_image.is_some()) {
            ctx.set_cursor_image(None);
        }
        self.sync_ui_scale_after_render(&ctx);
        self.forward_output_commands(&ctx);
        self.sync_writing_activity(&ctx);
        pdf_view::dispatch_pending_web_worker_job(&ctx, self.hooks.web_pdf_worker.as_mut());
        self.sync_platform_ime_session(&ctx);
        self.flush_web_cache_if_needed();
    }

    fn handle_page_clipboard_events(&mut self, ctx: &egui::Context, events: &[egui::Event]) {
        let suppress_paste = std::mem::take(&mut self.suppress_next_page_paste);
        let can_use_canvas_clipboard = self.view.screen == AppScreen::Editor
            && self.view.active_modal.is_none()
            && !self.view.text_editing
            && !self.view.text_link_editor_open
            && !ctx.egui_wants_keyboard_input();
        let paste_triggered = self.view.paste_requested
            || events
                .iter()
                .any(|event| matches!(event, egui::Event::PasteImage(_) | egui::Event::Paste(_)));
        self.view.paste_requested = false;
        if !can_use_canvas_clipboard {
            return;
        }
        let read_only = self.session.is_read_only();
        if events.iter().any(|e| matches!(e, egui::Event::Copy)) {
            let _ = copy_selection(self, Some(ctx), false);
        }
        if !read_only && events.iter().any(|e| matches!(e, egui::Event::Cut)) {
            let _ = copy_selection(self, Some(ctx), true);
        }
        if !read_only && paste_triggered && !suppress_paste {
            let _ = trigger_paste_on_page(self, events);
        }
    }

    fn forward_output_commands(&mut self, ctx: &egui::Context) {
        let forwarded: Vec<(bool, String)> = ctx.output(|o| {
            o.commands
                .iter()
                .filter_map(|cmd| match cmd {
                    egui::OutputCommand::CopyText(text) => Some((true, text.clone())),
                    egui::OutputCommand::OpenUrl(open_url) => Some((false, open_url.url.clone())),
                    _ => None,
                })
                .collect()
        });
        for (is_copy, payload) in forwarded {
            if is_copy {
                self.last_egui_copy_text = Some(payload.clone());
                if let Some(set_cb) = self.hooks.set_clipboard_text.as_mut() {
                    set_cb(&payload);
                }
            } else if let Some(clean) = sanitize_link_url(&payload)
                && let Some(open) = self.hooks.open_url.as_mut()
            {
                open(&clean);
            }
        }
    }

    fn poll_connected_stylus_devices(&mut self, now_s: f64) {
        let dirty = self
            .hooks
            .pen_devices_dirty
            .as_mut()
            .is_some_and(|poll| poll());
        let interval_due = if now_s.is_finite() {
            !self.last_stylus_device_poll_s.is_finite()
                || (now_s - self.last_stylus_device_poll_s).abs() >= 1.5
        } else {
            false
        };
        if !dirty && !interval_due {
            return;
        }
        if now_s.is_finite() {
            self.last_stylus_device_poll_s = now_s;
        }
        if let Some(query) = self.hooks.connected_pen_devices.as_mut() {
            let prev_connected = self.stylus.is_connected();
            let devices = query();
            self.stylus.set_connected_devices(devices);
            if prev_connected != self.stylus.is_connected()
                && let Some(ctx) = self.last_ctx.as_ref()
            {
                ctx.request_repaint();
            }
        }
    }

    fn cancel_active_editor_modes(&mut self) {
        self.view.text_insert_mode = false;
        self.view.text_style_open = false;
        self.view.text_link_editor_open = false;
        self.view.shape_insert_mode = false;
        self.view.clear_shape_drag();
        self.view.snap_popover_open = false;
        self.view.ruler_drag_mode = None;
        self.view.ruler_drag_touch_id = None;
        self.view.ruler_drag_anchor = None;
        self.view.color_picker.close();
    }

    fn apply_stylus_shortcuts(&mut self, ctx: &egui::Context) {
        let platform_end = self.hooks.pen_end.as_ref().and_then(|f| f());
        let platform_barrel = self.hooks.barrel_down.as_ref().is_some_and(|f| f());
        let platform_secondary_barrel = self
            .hooks
            .secondary_barrel_down
            .as_ref()
            .is_some_and(|f| f());
        let barrel_presses = self.hooks.barrel_press_count.as_mut().map_or(0, |f| f());
        let secondary_barrel_presses = self
            .hooks
            .secondary_barrel_press_count
            .as_mut()
            .map_or(0, |f| f());

        let allow_shortcuts = self.view.screen == AppScreen::Editor
            && self.view.active_modal.is_none()
            && !self.view.text_editing
            && !self.session.is_read_only();
        let allow_instant_actions = allow_shortcuts && !ctx.egui_wants_keyboard_input();

        let outcome = self.stylus.evaluate_button_shortcuts(
            &self.session,
            self.view.freeform_lasso_mode,
            stylus::StylusButtonInput {
                platform_end,
                platform_barrel,
                platform_secondary_barrel,
                barrel_presses,
                secondary_barrel_presses,
                allow_shortcuts,
                allow_instant_actions,
                selection_drag_active: self.view.selection_drag.is_some(),
            },
        );

        let mut changed = outcome.pan_override_changed;
        if outcome.cancel_modes {
            self.cancel_active_editor_modes();
            changed = true;
        }
        if outcome.clear_selection {
            self.view.clear_selection();
            changed = true;
        }
        if let Some(tool) = outcome.switch_tool {
            let _ = self
                .session
                .execute("tool.select", &json!({ "tool": tool_command_name(tool) }));
            changed = true;
        }
        if let Some(pen_kind) = outcome.restore_last_pen_kind {
            self.session.last_pen_kind = pen_kind;
            changed = true;
        }
        if let Some(lasso) = outcome.set_freeform_lasso {
            self.view.freeform_lasso_mode = lasso;
            changed = true;
        }
        if let Some(cmd) = outcome.execute_command {
            match cmd {
                "edit.undo" => {
                    let _ = self.execute_history_step(false);
                }
                "edit.redo" => {
                    let _ = self.execute_history_step(true);
                }
                _ => {
                    self.view.selection_drag = None;
                    self.view.active_snap_guides.clear();
                    let _ = self.session.execute(cmd, &json!({}));
                }
            }
            changed = true;
        }
        if changed {
            ctx.request_repaint();
        }
    }

    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    fn pump_updater(&mut self, ctx: &egui::Context) {
        if !self.startup_desktop_shortcut_synced {
            self.startup_desktop_shortcut_synced = true;
            #[cfg(not(debug_assertions))]
            if self.session.prefs.auto_create_desktop_shortcut
                && let Some(sync_fn) = self.hooks.sync_desktop_shortcut.as_mut()
                && let Err(err) = sync_fn(true)
            {
                log::warn!("Startup Desktop shortcut sync failed: {err}");
                self.view.desktop_shortcut_feedback = Some((true, err));
            }
        }
        if self.updater.poll() {
            ctx.request_repaint();
        }
        if !self.startup_update_checked && self.hooks.enable_auto_update_check {
            self.startup_update_checked = true;
            if self.session.prefs.auto_check_updates {
                self.trigger_update_check(true, ctx);
            }
        }
        if self.updater.is_busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }

    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    pub(crate) fn set_desktop_shortcut_enabled(&mut self, enabled: bool) {
        let _ = self
            .session
            .execute("updates.setDesktopShortcut", &json!({ "enabled": enabled }));
        self.view.desktop_shortcut_feedback = None;
        if let Some(sync_fn) = self.hooks.sync_desktop_shortcut.as_mut()
            && let Err(err) = sync_fn(enabled)
        {
            self.view.desktop_shortcut_feedback = Some((true, err));
        }
    }

    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    pub(crate) fn trigger_update_check(&mut self, silent: bool, ctx: &egui::Context) {
        let repaint_ctx = ctx.clone();
        self.updater
            .check_now(silent, Arc::new(move || repaint_ctx.request_repaint()));
    }

    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    pub(crate) fn start_update_download(&mut self, ctx: &egui::Context) {
        let repaint_ctx = ctx.clone();
        self.updater
            .start_download(Arc::new(move || repaint_ctx.request_repaint()));
    }

    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    pub(crate) fn cancel_update_download(&mut self) {
        self.updater.cancel_download();
    }

    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    pub(crate) fn apply_ready_update_and_restart(
        &mut self,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        canvas::commit_pending_text(self);
        self.session.cancel_live_stroke();
        self.session.cancel_live_eraser();
        self.flush_pending_autosaves();
        self.sync_worker.shutdown();
        self.updater
            .apply_ready_update_and_relaunch_with_shortcut(true)?;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        Ok(())
    }

    /// Executes one undo or redo step on the active notebook, cancelling any uncommitted
    /// live canvas interaction and reconciling selection, texture caches, and open tabs.
    pub(crate) fn execute_history_step(&mut self, redo: bool) -> bool {
        if self.session.is_read_only() {
            return false;
        }
        let can_step = if redo {
            self.session.history.can_redo()
        } else {
            self.session.history.can_undo()
        };
        if !can_step {
            return false;
        }
        canvas::cancel_active_stroke(self);
        self.view.clear_shape_drag();
        self.view.selection_drag = None;
        self.view.pre_drag_selection = None;
        self.view.active_snap_guides.clear();
        let prev_page = self.session.doc.active_page_index();
        let prev_dims = (self.session.doc.width, self.session.doc.height);
        let cmd = if redo { "edit.redo" } else { "edit.undo" };
        let key = if redo { "redone" } else { "undone" };
        let Ok(value) = self.session.execute(cmd, &json!({})) else {
            return false;
        };
        let applied = value.get(key).and_then(|v| v.as_bool()).unwrap_or(false);
        if applied {
            self.image_textures.clear();
            canvas::reconcile_selection_after_history(self, prev_page);
            if self.session.doc.width != prev_dims.0 || self.session.doc.height != prev_dims.1 {
                canvas::sync_ruler_dimensions_for_camera(self);
            }
            tab_strip::sync_open_tabs(self);
        }
        applied
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn open_external_url(&mut self, url: &str) {
        if let Some(clean) = sanitize_link_url(url)
            && let Some(open) = self.hooks.open_url.as_mut()
        {
            open(&clean);
        }
    }
}

fn tool_command_name(tool: papercraft_engine::ToolKind) -> &'static str {
    match tool {
        papercraft_engine::ToolKind::Select => "Select",
        papercraft_engine::ToolKind::Pen(PenKind::FountainPen) => "FountainPen",
        papercraft_engine::ToolKind::Pen(PenKind::BallPen) => "BallPen",
        papercraft_engine::ToolKind::Pen(PenKind::BrushPen) => "BrushPen",
        papercraft_engine::ToolKind::Pen(PenKind::Highlighter) => "Highlighter",
        papercraft_engine::ToolKind::Pen(PenKind::Pencil) => "Pencil",
        papercraft_engine::ToolKind::Eraser => "Eraser",
        papercraft_engine::ToolKind::LaserPointer => "LaserPointer",
    }
}

fn effective_pixels_per_point(ctx: &egui::Context, raw_input: &egui::RawInput) -> f32 {
    let native = raw_input
        .viewport()
        .native_pixels_per_point
        .or_else(|| ctx.native_pixels_per_point())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(1.0);
    let zoom = ctx.zoom_factor();
    let clean_zoom = if zoom.is_finite() && zoom > 0.0 {
        zoom
    } else {
        1.0
    };
    let ppp = native * clean_zoom;
    if ppp.is_finite() && ppp > 0.0 {
        ppp
    } else {
        1.0
    }
}

/// Returns whether `ev` represents a platform paste shortcut or dedicated paste key press.
fn is_paste_key_event(ev: &egui::Event) -> bool {
    matches!(
        ev,
        egui::Event::Key {
            pressed: true,
            key,
            modifiers,
            ..
        } if *key == egui::Key::Paste
            || (*key == egui::Key::V && modifiers.command_only())
            || (*key == egui::Key::Insert
                && modifiers.shift
                && !modifiers.ctrl
                && !modifiers.command
                && !modifiers.alt)
    )
}

/// Normalizes CRLF/CR line endings and drops empty clipboard payloads.
fn normalize_clipboard_text(raw: String) -> Option<String> {
    let normalized = if raw.contains('\r') {
        raw.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        raw
    };
    (!normalized.is_empty()).then_some(normalized)
}

impl PaperCraftApp {
    /// Replaces internal fallback `egui::Event::Paste` payloads with live OS clipboard text when
    /// platform clipboard hooks are active so text fields always paste current system text.
    fn sync_os_clipboard_paste_events(&mut self, raw_input: &mut egui::RawInput) {
        let polled_paste = self.hooks.paste_poll.as_mut().is_some_and(|poll| poll());
        let has_paste_image = raw_input
            .events
            .iter()
            .any(|e| matches!(e, egui::Event::PasteImage(_)));
        let has_paste_text_event = raw_input
            .events
            .iter()
            .any(|e| matches!(e, egui::Event::Paste(_)));
        let has_raw_paste_key = raw_input.events.iter().any(is_paste_key_event);

        if !(polled_paste || has_paste_text_event || has_raw_paste_key) {
            return;
        }

        self.view.paste_requested = true;
        if has_paste_image {
            return;
        }

        let Some(read_clipboard) = self.hooks.clipboard_text.as_mut() else {
            return;
        };

        if let Some(os_text) = read_clipboard().and_then(normalize_clipboard_text) {
            raw_input
                .events
                .retain(|ev| !matches!(ev, egui::Event::Paste(_)));
            raw_input.events.push(egui::Event::Paste(os_text));
            return;
        }

        let stale_copy = self.last_egui_copy_text.as_deref();
        let os_writer_active = self.hooks.set_clipboard_text.is_some()
            && cfg!(any(
                target_os = "windows",
                target_os = "macos",
                target_os = "android"
            ));
        raw_input.events.retain(|ev| match ev {
            egui::Event::Paste(s) => {
                !s.is_empty() && !(os_writer_active && stale_copy == Some(s.as_str()))
            }
            _ => true,
        });
    }
}

impl eframe::App for PaperCraftApp {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        let os_pen_id = self.hooks.pen_pointer_id.as_ref().and_then(|f| f());
        let pen_in_proximity = self
            .hooks
            .pen_in_proximity
            .as_ref()
            .map_or(os_pen_id.is_some(), |f| f());
        let pen_in_contact = self
            .hooks
            .pen_in_contact
            .as_ref()
            .map_or(os_pen_id.is_some(), |f| f());
        let hover_pen_id = self.hooks.hover_pen_pointer_id.as_ref().and_then(|f| f());
        let pointer_kind = self
            .hooks
            .pointer_device_kind
            .as_ref()
            .map_or(stylus::PointerDeviceKind::Unknown, |f| f());
        self.stylus.set_pointer_device_kind(pointer_kind);
        self.stylus.set_platform_contact_state(
            pen_in_contact,
            hover_pen_id,
            self.hooks.pen_in_contact.is_some(),
        );
        if let Some(poll_transitions) = self.hooks.touch_transitions.as_mut() {
            let transitions = poll_transitions();
            if !transitions.is_empty() {
                let ppp = effective_pixels_per_point(ctx, raw_input);
                self.stylus.push_touch_transitions(&transitions, ppp);
            }
        }
        self.update_touch_ergonomics(&raw_input.events);
        self.stylus.sanitize_raw_input_with_proximity(
            raw_input,
            os_pen_id,
            pen_in_proximity,
            self.hooks.pen_pointer_id.is_some(),
        );
        if let Some(poll) = self.hooks.tablet_poll.as_mut() {
            let samples = poll();
            if !samples.is_empty() {
                self.stylus.feed.push_batch(samples);
            }
        }
        self.apply_stylus_shortcuts(ctx);
        self.stylus.remap_barrel_contact_events(raw_input);
        if let Some(poll_contacts) = self.hooks.pen_contact_events.as_mut() {
            let contacts = poll_contacts();
            self.stylus.apply_pen_contact_events(raw_input, &contacts);
        }
        if let Some(poll_points) = self.hooks.stylus_point_events.as_mut() {
            let point_events = poll_points();
            if !point_events.is_empty() {
                let ppp = effective_pixels_per_point(ctx, raw_input);
                self.stylus
                    .apply_platform_stylus_point_events(raw_input, ppp, &point_events);
            }
        }
        #[cfg(any(target_os = "android", target_arch = "wasm32"))]
        if self.stylus.is_pen_hovering_without_contact() {
            ctx.request_repaint_after(std::time::Duration::from_millis(160));
        }
        self.stylus_synced_in_raw_hook = true;
        self.sync_os_clipboard_paste_events(raw_input);
        self.poll_and_inject_ime_events(ctx, raw_input);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.show_ui(ui);
    }

    fn save(&mut self, _storage: &mut dyn eframe::Storage) {
        self.flush_for_periodic_save();
    }

    fn on_exit(&mut self) {
        self.cancel_active_pdf_export_silently();
        canvas::commit_pending_text(self);
        canvas::finish_active_stroke(self);
        self.sync_worker.shutdown();
        if let Some(mut worker) = self.autosave.take() {
            worker.shutdown(&mut self.session);
        }
        self.session.flush_for_exit();
        self.flush_web_storage(true);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StorageRetryTarget {
    None,
    Web,
    Local,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StorageDismissTarget {
    WebCrossTab,
    WebLowQuota,
    WebDecode,
    LocalPrefs,
    LocalDecode,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum StorageBannerKind {
    Error {
        message: String,
        retry: StorageRetryTarget,
    },
    Warning {
        message: String,
        dismiss: StorageDismissTarget,
    },
}

fn resolve_storage_error_banner(app: &PaperCraftApp) -> Option<StorageBannerKind> {
    let local = app.session.local_storage_status();
    if local.storage_locked {
        let message = local
            .lock_reason
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map_or_else(
                || "Local storage is in read-only recovery mode to protect existing files. Export a .pcraftpkg backup before making changes.".to_string(),
                |s| format!("Local storage is read-only ({s}). Export a .pcraftpkg backup if needed."),
            );
        return Some(StorageBannerKind::Error {
            message,
            retry: StorageRetryTarget::None,
        });
    }
    if local.has_unsaved_write_error {
        let detail = local
            .last_write_error
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map_or_else(String::new, |s| format!(" ({s})"));
        return Some(StorageBannerKind::Error {
            message: format!(
                "Could not save changes to local storage{detail}. Retry or export a .pcraftpkg backup before closing."
            ),
            retry: StorageRetryTarget::Local,
        });
    }
    let status = app.web_storage_status.as_ref()?;
    if status.storage_locked {
        let detail = status
            .last_error
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map_or_else(String::new, |s| format!(" ({s})"));
        return Some(StorageBannerKind::Error {
            message: format!(
                "Browser storage is in read-only recovery mode to protect existing data{detail}. Export a .pcraftpkg backup or reload after updating."
            ),
            retry: StorageRetryTarget::None,
        });
    }
    if status.has_unsaved_error {
        let message = if status.quota_exceeded {
            "Could not save changes — browser storage is full. Clear Trash or export a .pcraftpkg backup before closing this tab.".to_string()
        } else {
            "Could not save changes to browser storage. Export a .pcraftpkg backup before closing this tab.".to_string()
        };
        let retry = if app.hooks.retry_web_storage_write.is_some() {
            StorageRetryTarget::Web
        } else {
            StorageRetryTarget::None
        };
        return Some(StorageBannerKind::Error { message, retry });
    }
    if status.backend == WebStorageBackend::MemoryOnly {
        return Some(StorageBannerKind::Error {
            message: "Browser storage is unavailable (private mode or blocked). Export a .pcraftpkg backup before closing this tab.".to_string(),
            retry: StorageRetryTarget::None,
        });
    }
    None
}

fn resolve_storage_warning_banner(app: &PaperCraftApp) -> Option<StorageBannerKind> {
    let local = app.session.local_storage_status();
    if local.prefs_locked && !app.local_storage_prefs_warning_dismissed {
        let detail = local
            .prefs_error
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map_or_else(String::new, |s| format!(" ({s})"));
        return Some(StorageBannerKind::Warning {
            message: format!(
                "Preferences file could not be loaded{detail}; original file was preserved untouched and settings are read-only."
            ),
            dismiss: StorageDismissTarget::LocalPrefs,
        });
    }
    let decode_issues = local.total_decode_issue_count();
    if decode_issues > 0 && !app.local_storage_decode_warning_dismissed {
        return Some(StorageBannerKind::Warning {
            message: format!(
                "Some local library files ({decode_issues}) could not be loaded and were left untouched on disk. Export a .pcraftpkg backup if needed."
            ),
            dismiss: StorageDismissTarget::LocalDecode,
        });
    }
    let status = app.web_storage_status.as_ref()?;
    if let Some(ref err_msg) = status.cross_tab_error
        && !app.web_storage_cross_tab_error_dismissed
    {
        return Some(StorageBannerKind::Warning {
            message: format!(
                "Live cross-tab sync hit a storage error ({err_msg}). Reload this tab or export a .pcraftpkg backup if changes look out of date."
            ),
            dismiss: StorageDismissTarget::WebCrossTab,
        });
    }
    if status.decode_error_count > 0 && !app.web_storage_decode_error_dismissed {
        return Some(StorageBannerKind::Warning {
            message: format!(
                "Some stored browser records ({}) could not be decoded and were preserved untouched. Export a .pcraftpkg backup.",
                status.decode_error_count
            ),
            dismiss: StorageDismissTarget::WebDecode,
        });
    }
    if status.is_low_quota() && !app.web_storage_low_quota_dismissed {
        let pct = status
            .usage_ratio()
            .map_or(80u64, |r| (r * 100.0).round() as u64);
        let free = status
            .remaining_bytes()
            .map(inspector::format_storage_bytes)
            .unwrap_or_else(|| "low space".to_string());
        return Some(StorageBannerKind::Warning {
            message: format!(
                "Browser storage is running low ({pct}% used · {free} free). Clear Trash or export a .pcraftpkg backup."
            ),
            dismiss: StorageDismissTarget::WebLowQuota,
        });
    }
    None
}

fn resolve_storage_banner(app: &PaperCraftApp) -> Option<StorageBannerKind> {
    resolve_storage_error_banner(app).or_else(|| resolve_storage_warning_banner(app))
}

fn active_banner_bounds(
    app: &PaperCraftApp,
    ctx: &egui::Context,
    editor_tray_rect: Option<egui::Rect>,
) -> egui::Rect {
    let fallback = safe_viewport_rect(app, ctx);
    let ws = match app.view.motion.screen.rendered {
        AppScreen::Editor => app.view.last_canvas_rect,
        AppScreen::Home => app.view.last_home_rect,
    }
    .filter(|r| r.is_positive() && r.width() >= 240.0)
    .unwrap_or(fallback);
    match editor_tray_rect {
        Some(tr) if tr.is_positive() && tr.center().y <= ws.center().y => {
            egui::Rect::from_min_max(egui::pos2(ws.left(), tr.bottom().max(ws.top())), ws.max)
        }
        _ => ws,
    }
}

fn render_storage_banner(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    rect: egui::Rect,
    t: &theme::Tokens,
) {
    let Some(banner) = resolve_storage_banner(app) else {
        return;
    };

    let top_offset = if app.view.pdf_import_in_flight.is_some() {
        56.0
    } else {
        14.0
    };
    let max_w = (rect.width() - 32.0).clamp(240.0, 620.0);

    egui::Area::new(egui::Id::unique("papercraft_storage_banner"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::CENTER_TOP)
        .fixed_pos(egui::pos2(rect.center().x, rect.top() + top_offset))
        .fade_in(false)
        .show(ctx, |ui| {
            ui.set_max_width(max_w);
            let (fill, border_color, icon_color) = match &banner {
                StorageBannerKind::Error { .. } => (t.danger_bg, t.danger_border, t.danger_fg),
                StorageBannerKind::Warning { .. } => (t.panel_bg, t.warning_fg, t.warning_fg),
            };
            egui::Frame::NONE
                .fill(fill)
                .stroke(egui::Stroke::new(1.0, border_color))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let (icon_rect, _) =
                            ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                        icons::paint_icon(
                            ui.painter(),
                            icon_rect,
                            icons::Icon::AlertCircle,
                            icon_color,
                        );
                        let msg = match &banner {
                            StorageBannerKind::Error { message, .. }
                            | StorageBannerKind::Warning { message, .. } => message,
                        };
                        ui.add(
                            egui::Label::new(egui::RichText::new(msg).size(12.0).color(t.text))
                                .wrap(),
                        );
                        match banner {
                            StorageBannerKind::Error { retry, .. } => {
                                let can_retry = match retry {
                                    StorageRetryTarget::None => false,
                                    StorageRetryTarget::Web => {
                                        app.hooks.retry_web_storage_write.is_some()
                                    }
                                    StorageRetryTarget::Local => true,
                                };
                                let hover = match retry {
                                    StorageRetryTarget::Local => {
                                        "Retry saving pending changes to local storage"
                                    }
                                    _ => "Retry saving pending changes to browser storage",
                                };
                                if can_retry
                                    && icons::compact_icon_button(
                                        ui,
                                        icons::Icon::RotateCw,
                                        Some("Retry"),
                                        false,
                                        true,
                                        t,
                                    )
                                    .on_hover_text(hover)
                                    .clicked()
                                {
                                    match retry {
                                        StorageRetryTarget::Web => {
                                            if let Some(cb) =
                                                app.hooks.retry_web_storage_write.as_mut()
                                            {
                                                cb();
                                            }
                                        }
                                        StorageRetryTarget::Local => {
                                            app.retry_local_storage_writes();
                                        }
                                        StorageRetryTarget::None => {}
                                    }
                                }
                            }
                            StorageBannerKind::Warning { dismiss, .. } => {
                                if icons::compact_icon_button(
                                    ui,
                                    icons::Icon::Close,
                                    None,
                                    false,
                                    true,
                                    t,
                                )
                                .on_hover_text("Dismiss notice")
                                .clicked()
                                {
                                    match dismiss {
                                        StorageDismissTarget::WebCrossTab => {
                                            app.web_storage_cross_tab_error_dismissed = true;
                                        }
                                        StorageDismissTarget::WebDecode => {
                                            app.web_storage_decode_error_dismissed = true;
                                        }
                                        StorageDismissTarget::WebLowQuota => {
                                            app.web_storage_low_quota_dismissed = true;
                                        }
                                        StorageDismissTarget::LocalPrefs => {
                                            app.local_storage_prefs_warning_dismissed = true;
                                        }
                                        StorageDismissTarget::LocalDecode => {
                                            app.local_storage_decode_warning_dismissed = true;
                                        }
                                    }
                                }
                            }
                        }
                    });
                });
        });
}

fn render_importing_pdf_banner(
    ctx: &egui::Context,
    rect: egui::Rect,
    name: &str,
    t: &theme::Tokens,
) {
    let max_w = (rect.width() - 24.0).clamp(160.0, 420.0);
    egui::Area::new(egui::Id::unique("papercraft_pdf_importing_banner"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::CENTER_TOP)
        .fixed_pos(egui::pos2(rect.center().x, rect.top() + 14.0))
        .constrain_to(rect.shrink(6.0))
        .interactable(false)
        .show(ctx, |ui| {
            ui.set_max_width(max_w);
            egui::Frame::NONE
                .fill(t.panel_bg)
                .stroke(egui::Stroke::new(1.0, t.accent))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.add(egui::Spinner::new().size(14.0).color(t.accent));
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(format!("Importing \"{name}\"..."))
                                    .size(12.5)
                                    .color(t.text),
                            )
                            .truncate(),
                        );
                    });
                });
        });
}

pub(crate) fn sync_view_to_active_notebook(app: &mut PaperCraftApp) {
    app.view.text_insert_mode = false;
    app.view.text_editing = false;
    app.view.text_edit_index = None;
    app.view.text_max_width_draft = None;
    app.view.text_link_draft = None;
    app.view.text_link_input.clear();
    app.view.text_link_editor_open = false;
    app.view.text_alignment_draft = papercraft_doc::TextAlignment::Left;
    app.view.text_spans_draft.clear();
    app.view.text_prev_draft.clear();
    app.view.text_edit_history_recorded = false;
    app.view.text_edit_created_by_checkpoint = false;
    app.view.text_draft_last_edit_ms = 0.0;
    app.view.text_draft_dirty_since_ms = 0.0;
    app.view.text_selection_bytes = None;
    app.view.text_selection_needs_restore = false;
    app.view.text_editor_page_size = None;
    app.view.elements_popover_open = false;
    app.view.laser_points.clear();
    app.view.last_canvas_page_pos = None;
    app.view.text_insert_error = None;
    app.view.image_insert_error = None;
    app.view.clear_selection();
    app.view.paste_requested = false;
    app.image_textures.clear();
    app.view.text_style_open = false;
    app.view.shape_insert_mode = false;
    app.view.clear_shape_drag();
    app.view.smoothing_popover_open = false;
    app.view.snap_popover_open = false;
    app.view.color_picker.close();
    app.view.ruler_active = false;
    app.view.ruler_initialized = false;
    app.view.ruler_depth = 0.0;
    app.view.ruler_drag_mode = None;
    app.view.ruler_drag_touch_id = None;
    app.view.ruler_drag_anchor = None;
    app.view.ruler_stroke_edge = None;
    app.view.motion.math_render_reveal = None;
    app.mesh_cache.clear();
    app.image_textures.clear();
    app.view.paste_requested = false;
    app.view.fit_requested = true;
    app.view.motion.camera_glide = None;
    app.view.motion.fit_glide_requested = false;
    app.view.cached_page_key = (
        app.session.active_notebook,
        app.session.doc.active_page_index(),
    );
    app.view.notebook_title_draft = app.session.doc.title.clone();
    app.view.notebook_cover_draft = app.session.doc.cover;
    app.view.notebook_folder_draft = app.session.doc.folder_path.clone();
    app.view.notebook_favorite_draft = app.session.doc.favorite;
    app.view.notebook_tags_draft = app.session.doc.tags.clone();
    app.view.notebook_tag_input_draft.clear();
    app.view.pages_bookmarked_only = false;
    app.view.pages_select_mode = false;
    app.view.selected_page_indices.clear();
    app.view.export_target_pages = None;
    app.view.pages_drag_source = None;
    app.view.pending_page_reorder = None;
    app.view.export_path_stem = inspector::title_to_export_stem(&app.session.doc.title);
}

pub(crate) fn open_notebook_in_editor(app: &mut PaperCraftApp, index: usize) {
    canvas::commit_pending_text(app);
    if app
        .session
        .execute("notebook.select", &json!({ "index": index }))
        .is_ok()
    {
        sync_view_to_active_notebook(app);
        app.view.inspector_open = false;
        if app.hooks.prefer_touch_layout {
            app.view.pages_sidebar_open = false;
        }
        app.view.screen = AppScreen::Editor;
        tab_strip::sync_open_tabs(app);
        infinite_theme_modal::maybe_open_release_notice(app);
    }
}

pub(crate) fn activate_select_tool(app: &mut PaperCraftApp) {
    canvas::commit_pending_text(app);
    app.view.text_insert_mode = false;
    app.view.text_style_open = false;
    app.view.text_link_editor_open = false;
    app.view.selection_drag = None;
    app.view.shape_insert_mode = false;
    app.view.clear_shape_drag();
    app.view.smoothing_popover_open = false;
    app.view.snap_popover_open = false;
    app.view.ruler_active = false;
    app.view.ruler_drag_mode = None;
    app.view.ruler_drag_touch_id = None;
    app.view.ruler_drag_anchor = None;
    app.view.color_picker.close();
    let _ = app
        .session
        .execute("tool.select", &json!({ "tool": "Select" }));
}

fn is_supported_image_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png"
                    | "svg"
                    | "svgz"
                    | "jpg"
                    | "jpeg"
                    | "jfif"
                    | "webp"
                    | "gif"
                    | "bmp"
                    | "dib"
                    | "ico"
                    | "tif"
                    | "tiff"
                    | "tga"
                    | "pnm"
                    | "ppm"
                    | "pgm"
                    | "pbm"
                    | "qoi"
            )
        })
}

fn looks_like_raster_image(bytes: &[u8]) -> bool {
    image::guess_format(bytes).is_ok()
        || (bytes.len() >= 26 && &bytes[bytes.len() - 18..bytes.len() - 2] == b"TRUEVISION-XFILE")
}

#[cfg(not(target_arch = "wasm32"))]
fn looks_like_raster_image_path(path: &std::path::Path) -> bool {
    use std::io::Read;
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() == 0 || meta.len() > 64 * 1024 * 1024 {
        return false;
    }
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut header = [0_u8; 64];
    let Ok(n) = file.read(&mut header) else {
        return false;
    };
    image::guess_format(&header[..n]).is_ok()
}

#[cfg(target_arch = "wasm32")]
fn looks_like_raster_image_path(_path: &std::path::Path) -> bool {
    false
}

impl PaperCraftApp {
    pub(crate) fn active_camera_viewport(&self) -> Option<(egui::Rect, f32, [f64; 2])> {
        if self.view.fit_requested {
            return None;
        }
        let rect = self.view.last_canvas_rect?;
        if !(rect.is_finite() && rect.width() > 1.0 && rect.height() > 1.0) {
            return None;
        }
        let (zoom, pan) = match self.view.motion.camera_glide {
            Some(glide) => (glide.target_zoom, glide.target_pan),
            None => (self.view.zoom, self.view.pan),
        };
        if !(zoom.is_finite() && zoom > 1e-6 && pan[0].is_finite() && pan[1].is_finite()) {
            return None;
        }
        Some((rect, zoom, pan))
    }

    pub(crate) fn camera_center_page_point(&self) -> papercraft_geom::Point {
        let page_w = f64::from(self.session.doc.width);
        let page_h = f64::from(self.session.doc.height);
        let fallback = papercraft_geom::Point::new(page_w * 0.5, page_h * 0.5);
        let Some((rect, zoom, pan)) = self.active_camera_viewport() else {
            return fallback;
        };
        let xf = papercraft_geom::Affine2::new(f64::from(zoom), pan[0], pan[1]);
        let center_screen = rect.center();
        let pt = xf.to_page(papercraft_geom::Point::new(
            f64::from(center_screen.x),
            f64::from(center_screen.y),
        ));
        if !pt.is_finite() {
            return fallback;
        }
        papercraft_geom::Point::new(pt.x.clamp(-1e6, 1e6), pt.y.clamp(-1e6, 1e6))
    }

    pub(crate) fn insert_image_from_bytes(&mut self, bytes: &[u8]) -> bool {
        if bytes.is_empty() {
            let msg = "Selected image file is empty.".to_string();
            self.session.last_export_status = Some(msg.clone());
            self.view.image_insert_error = Some(msg);
            return false;
        }
        if bytes.len() > MAX_EXTERNAL_IMAGE_BYTES {
            let msg = "Image exceeds the 64 MiB maximum file size.".to_string();
            self.session.last_export_status = Some(msg.clone());
            self.view.image_insert_error = Some(msg);
            return false;
        }
        let center = self.camera_center_page_point();
        let payload = json!({
            "base64_bytes": base64_encode_bytes(bytes),
            "center_x": center.x,
            "center_y": center.y,
        });
        match self.session.execute("image.insert", &payload) {
            Ok(result) => {
                canvas::commit_pending_text(self);
                self.view.text_insert_mode = false;
                self.view.text_style_open = false;
                self.view.shape_insert_mode = false;
                self.view.clear_shape_drag();
                self.view.ruler_active = false;
                self.view.image_insert_error = None;
                self.view.clear_selection();
                let _ = self
                    .session
                    .execute("tool.select", &json!({ "tool": "Select" }));
                if let Some(index) = result["imageIndex"]
                    .as_u64()
                    .and_then(|idx| usize::try_from(idx).ok())
                {
                    let obj = SelectedObject::Image(index);
                    self.view.selected_object = Some(obj);
                    self.view.selected_objects = vec![obj];
                }
                self.view.screen = AppScreen::Editor;
                true
            }
            Err(err) => {
                let msg = err.to_string();
                self.session.last_export_status = Some(msg.clone());
                self.view.image_insert_error = Some(msg);
                false
            }
        }
    }
}

fn sticker_pack_bytes_from_picked(picked: PickedOpenFile) -> Result<Vec<u8>, String> {
    match picked {
        PickedOpenFile::Path(path) => clipboard_images::read_bounded_file(&path),
        PickedOpenFile::Bytes { bytes, .. } => Ok(bytes),
    }
}

pub(crate) fn finish_sticker_pack_import_from_picked(
    app: &mut PaperCraftApp,
    picked: PickedOpenFile,
) -> bool {
    let bytes = match sticker_pack_bytes_from_picked(picked) {
        Ok(bytes) => bytes,
        Err(message) => {
            app.view.sticker_import_error = Some(message.clone());
            app.session.last_export_status = Some(message);
            return false;
        }
    };
    let count_before = app.session.prefs.saved_elements.len();
    match app
        .session
        .execute("element.importPack", &json!({ "bytes": bytes }))
    {
        Ok(result) => {
            let imported = result["imported"].as_u64().unwrap_or(0);
            app.view.pending_sticker_pack_import = false;
            app.view.sticker_import_error = None;
            app.view.stickers_tab = StickersTab::Saved;
            app.view.elements_popover_open = true;
            if app.view.sticker_folder_filter != StickerFolderFilter::All {
                let imported_slice = app
                    .session
                    .prefs
                    .saved_elements
                    .get(count_before..)
                    .unwrap_or(&[]);
                if imported_slice
                    .iter()
                    .any(|el| !app.view.sticker_folder_filter.matches(el))
                {
                    app.view.sticker_folder_filter = StickerFolderFilter::All;
                }
            }
            app.session.last_export_status =
                Some(format!("Imported {imported} stickers into My Stickers."));
            true
        }
        Err(err) => {
            let message = err.to_string();
            app.view.sticker_import_error = Some(message.clone());
            app.session.last_export_status = Some(message);
            false
        }
    }
}

pub(crate) fn trigger_import_sticker_pack_dialog(app: &mut PaperCraftApp) -> bool {
    app.view.sticker_import_error = None;
    app.view.pending_sticker_pack_import = true;
    let picked = app
        .hooks
        .pick_open_file
        .as_mut()
        .and_then(|pick| pick(FileDialogKind::StickerPack));
    match picked {
        Some(picked) => {
            app.view.pending_sticker_pack_import = false;
            finish_sticker_pack_import_from_picked(app, picked)
        }
        None if app.hooks.pick_open_file.is_some() => true,
        None => {
            app.view.pending_sticker_pack_import = false;
            let message = "No file picker is available to import a sticker pack.".to_string();
            app.view.sticker_import_error = Some(message.clone());
            app.session.last_export_status = Some(message);
            false
        }
    }
}

fn sticker_pack_export_scope(filter: &StickerFolderFilter) -> (String, Option<String>, bool) {
    match filter {
        StickerFolderFilter::All => ("My_Stickers.pcraftstickers".to_string(), None, false),
        StickerFolderFilter::Unfiled => ("Unfiled_Stickers.pcraftstickers".to_string(), None, true),
        StickerFolderFilter::Folder(path) => (
            inspector::title_to_default_filename(path, "pcraftstickers"),
            Some(path.clone()),
            false,
        ),
    }
}

pub(crate) fn trigger_export_sticker_pack_dialog(app: &mut PaperCraftApp) -> bool {
    let (default_name, folder_path, unfiled_only) =
        sticker_pack_export_scope(&app.view.sticker_folder_filter);
    let build_params = |path: Option<String>, in_memory: bool| {
        let mut obj = serde_json::Map::new();
        if let Some(p) = path {
            obj.insert("path".to_string(), json!(p));
        }
        if in_memory {
            obj.insert("in_memory".to_string(), json!(true));
        }
        if let Some(ref folder) = folder_path {
            obj.insert("folder_path".to_string(), json!(folder));
        }
        if unfiled_only {
            obj.insert("unfiled_only".to_string(), json!(true));
        }
        serde_json::Value::Object(obj)
    };
    if let Some(pick_save) = app.hooks.pick_save_path.as_mut() {
        let Some(path) = pick_save(FileDialogKind::StickerPack, &default_name) else {
            return false;
        };
        let params = build_params(Some(path.to_string_lossy().into_owned()), false);
        return match app.session.execute("element.exportPack", &params) {
            Ok(_) => {
                app.view.sticker_import_error = None;
                true
            }
            Err(err) => {
                app.view.sticker_import_error = Some(err.to_string());
                false
            }
        };
    }
    if let Some(save_bytes) = app.hooks.save_bytes_dialog.as_mut() {
        let params = build_params(None, true);
        return match app.session.execute("element.exportPack", &params) {
            Ok(result) => match serde_json::from_value::<Vec<u8>>(result["data"].clone()) {
                Ok(bytes) => {
                    save_bytes(FileDialogKind::StickerPack, &default_name, bytes);
                    app.view.sticker_import_error = None;
                    true
                }
                Err(err) => {
                    app.view.sticker_import_error = Some(err.to_string());
                    false
                }
            },
            Err(err) => {
                app.view.sticker_import_error = Some(err.to_string());
                false
            }
        };
    }
    let stem = default_name
        .strip_suffix(".pcraftstickers")
        .unwrap_or("My_Stickers");
    let path = inspector::export_target_with_ext(&format!("exports/{stem}"), "pcraftstickers");
    let params = build_params(Some(path), false);
    match app.session.execute("element.exportPack", &params) {
        Ok(_) => {
            app.view.sticker_import_error = None;
            true
        }
        Err(err) => {
            app.view.sticker_import_error = Some(err.to_string());
            false
        }
    }
}

pub(crate) fn trigger_open_image_dialog(app: &mut PaperCraftApp) -> bool {
    app.view.pending_sticker_pack_import = false;
    let picked = app.hooks.pick_image_file.as_mut().and_then(|pick| pick());
    match picked {
        Some(PickedOpenFile::Path(path)) => match std::fs::read(&path) {
            Ok(bytes) => app.insert_image_from_bytes(&bytes),
            Err(err) => {
                let msg = format!("Failed to read image: {err}");
                app.session.last_export_status = Some(msg.clone());
                app.view.image_insert_error = Some(msg);
                false
            }
        },
        Some(PickedOpenFile::Bytes { bytes, .. }) => app.insert_image_from_bytes(&bytes),
        None => false,
    }
}

const MAX_EXTERNAL_IMAGE_BYTES: usize = 64 * 1024 * 1024;

fn collect_clipboard_image_candidates(app: &mut PaperCraftApp) -> Vec<ClipboardImagePayload> {
    if let Some(get_all) = app.hooks.clipboard_image_candidates.as_mut() {
        let candidates = get_all();
        if !candidates.is_empty() {
            return candidates;
        }
    }
    app.hooks
        .clipboard_image
        .as_mut()
        .and_then(|f| f())
        .into_iter()
        .collect()
}

pub(crate) fn trigger_paste_image(app: &mut PaperCraftApp, events: &[egui::Event]) -> bool {
    let candidates = collect_clipboard_image_candidates(app);
    for candidate in candidates {
        let inserted = match candidate {
            ClipboardImagePayload::EncodedBytes(bytes) => app.insert_image_from_bytes(&bytes),
            ClipboardImagePayload::FilePath(path) => {
                match clipboard_images::read_bounded_file(&path) {
                    Ok(bytes) => app.insert_image_from_bytes(&bytes),
                    Err(message) => clipboard_images::report_file_error(app, message),
                }
            }
        };
        if inserted {
            return true;
        }
    }

    for event in events {
        if let egui::Event::PasteImage(color_image) = event {
            let w = u32::try_from(color_image.width()).unwrap_or(0);
            let h = u32::try_from(color_image.height()).unwrap_or(0);
            if w > 0 && h > 0 {
                let mut rgba = Vec::with_capacity(color_image.pixels.len().saturating_mul(4));
                for pixel in &color_image.pixels {
                    rgba.extend_from_slice(&pixel.to_srgba_unmultiplied());
                }
                if let Ok(png) = papercraft_raster::png_encode(w, h, &rgba)
                    && app.insert_image_from_bytes(&png)
                {
                    return true;
                }
            }
        }
    }
    false
}

fn clean_clipboard_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_TEXT_CHARS));
    let mut count = 0usize;
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if count >= MAX_TEXT_CHARS {
            break;
        }
        let mapped = match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                '\n'
            }
            '\u{2028}' | '\u{2029}' => '\n',
            '\u{00A0}' | '\u{2007}' | '\u{202F}' | '\u{2009}' | '\u{200A}' | '\u{2002}'
            | '\u{2003}' | '\u{3000}' => ' ',
            '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' | '\u{00AD}' => continue,
            c if c.is_control() && !matches!(c, '\n' | '\t') => continue,
            c => c,
        };
        out.push(mapped);
        count += 1;
    }
    papercraft_engine::normalize_math_delimiters(&out)
}

pub(crate) fn selected_text_copy_payload(app: &mut PaperCraftApp) -> Option<String> {
    let mut indices = Vec::new();
    if app.view.selected_objects.is_empty() {
        if let Some(SelectedObject::Text(index)) = app.view.selected_object {
            indices.push(index);
        }
    } else {
        for obj in &app.view.selected_objects {
            if let SelectedObject::Text(index) = *obj {
                indices.push(index);
            }
        }
    }
    if indices.is_empty() {
        return None;
    }
    let mut texts = Vec::with_capacity(indices.len());
    for index in indices {
        if let Some(item) = app.session.doc.texts.get(index) {
            let clean = item.as_ref().sanitized();
            if app.view.copied_text_item.is_none() || texts.is_empty() {
                app.view.copied_text_item = Some(clean.clone());
            }
            texts.push(clean.text);
        }
    }
    (!texts.is_empty()).then(|| texts.join("\n"))
}

pub(crate) fn open_external_url(app: &mut PaperCraftApp, ctx: &egui::Context, url: &str) -> bool {
    let Some(clean) = sanitize_link_url(url) else {
        return false;
    };
    if let Some(open) = app.hooks.open_url.as_mut() {
        open(&clean);
    } else {
        ctx.open_url(egui::OpenUrl::new_tab(clean));
    }
    true
}

fn centered_paste_text_geometry(app: &PaperCraftApp, cleaned: &str) -> (f64, f64, Option<f32>) {
    let center = app.camera_center_page_point();
    let page_w = f64::from(app.session.doc.width.max(64));
    let page_cap = (page_w - 48.0).max(240.0);
    let raw_cap = if let Some((rect, zoom, _)) = app.active_camera_viewport() {
        let visible_w = f64::from(rect.width()) / f64::from(zoom.max(0.05));
        (visible_w * 0.78)
            .clamp(180.0, f64::from(papercraft_doc::MAX_TEXT_BOX_WIDTH))
            .min(page_cap)
    } else {
        (page_w * 0.72).clamp(240.0, page_cap)
    };
    let wrap_cap = (raw_cap as f32).clamp(
        papercraft_doc::MIN_TEXT_BOX_WIDTH,
        papercraft_doc::MAX_TEXT_BOX_WIDTH,
    );

    let mut probe = papercraft_doc::TextItem {
        text: cleaned.to_string(),
        size: app.view.text_size_draft,
        color: app.view.text_color_draft,
        font: app.view.text_font_draft,
        line_spacing: app.view.text_line_spacing_draft,
        letter_spacing: app.view.text_letter_spacing_draft,
        max_width: Some(wrap_cap),
        ..papercraft_doc::TextItem::default()
    };
    let (content_w, content_h) =
        papercraft_engine::measure_text_item_size(app.session.doc.width, &probe);

    probe.max_width = Some(papercraft_doc::MAX_TEXT_BOX_WIDTH);
    let (unwrapped_w, _) = papercraft_engine::measure_text_item_size(app.session.doc.width, &probe);
    let wrapped_by_cap = unwrapped_w > f64::from(wrap_cap) + 1.0;

    let provisional_x = (center.x - content_w * 0.5).clamp(-1e6, 1e6);
    let default_avail_w = f64::from(papercraft_doc::text_max_page_width(
        app.session.doc.width,
        provisional_x,
    ));

    let (max_width, center_w) = if wrapped_by_cap {
        let raw_mw = if content_w <= f64::from(wrap_cap) {
            ((content_w + 8.0).ceil() as f32).min(wrap_cap)
        } else {
            (content_w + 4.0).ceil() as f32
        };
        let mw = raw_mw.clamp(
            papercraft_doc::MIN_TEXT_BOX_WIDTH,
            papercraft_doc::MAX_TEXT_BOX_WIDTH,
        );
        (Some(mw), f64::from(mw).max(content_w))
    } else if content_w + 4.0 > default_avail_w {
        let mw = ((content_w + 8.0).ceil() as f32).clamp(
            papercraft_doc::MIN_TEXT_BOX_WIDTH,
            papercraft_doc::MAX_TEXT_BOX_WIDTH,
        );
        (Some(mw), f64::from(mw).max(content_w))
    } else {
        (None, content_w)
    };

    let x = (center.x - center_w * 0.5).clamp(-1e6, 1e6);
    let y = (center.y - content_h * 0.5).clamp(-1e6, 1e6);
    (x, y, max_width)
}

pub(crate) fn insert_text_on_page(
    app: &mut PaperCraftApp,
    raw_text: &str,
    explicit_link: Option<String>,
) -> bool {
    let cleaned = clean_clipboard_text(raw_text);
    if cleaned.trim().is_empty() {
        return false;
    }
    let copied_match = app
        .view
        .copied_text_item
        .as_ref()
        .filter(|item| item.text == cleaned)
        .cloned();

    let mut payload = if let Some(mut item) = copied_match {
        let next_x = item.x + 18.0;
        let next_y = item.y + 18.0;
        item.x = next_x;
        item.y = next_y;
        app.view.copied_text_item = Some(item.clone());
        let resolved_link = explicit_link
            .as_deref()
            .and_then(sanitize_link_url)
            .or(item.link_url);
        let mut p = json!({
            "text": cleaned,
            "x": next_x,
            "y": next_y,
            "size": item.size,
            "angle_degrees": item.angle_degrees,
            "color": item.color,
            "font": item.font,
            "line_spacing": item.line_spacing,
            "letter_spacing": item.letter_spacing,
            "max_width": item.max_width,
        });
        if let Some(link) = resolved_link {
            p["link_url"] = json!(link);
        }
        p
    } else {
        let (x, y, max_width) = centered_paste_text_geometry(app, &cleaned);
        let auto_link = sanitize_link_url(cleaned.trim());
        let resolved_link = explicit_link
            .as_deref()
            .and_then(sanitize_link_url)
            .or_else(|| {
                if app.view.text_insert_mode {
                    app.view
                        .text_link_draft
                        .as_deref()
                        .and_then(sanitize_link_url)
                } else {
                    None
                }
            })
            .or(auto_link);
        let mut p = json!({
            "text": cleaned,
            "x": x,
            "y": y,
            "size": app.view.text_size_draft,
            "color": app.view.text_color_draft,
            "font": app.view.text_font_draft,
            "line_spacing": app.view.text_line_spacing_draft,
            "letter_spacing": app.view.text_letter_spacing_draft,
        });
        if let Some(mw) = max_width {
            p["max_width"] = json!(mw);
        }
        if let Some(link) = resolved_link {
            p["link_url"] = json!(link);
        }
        p
    };
    let _ = &mut payload;

    match app.session.execute("text.insert", &payload) {
        Ok(result) => {
            canvas::commit_pending_text(app);
            app.view.text_insert_mode = false;
            app.view.text_style_open = false;
            app.view.text_link_editor_open = false;
            app.view.text_link_draft = None;
            app.view.text_link_input.clear();
            app.view.shape_insert_mode = false;
            app.view.clear_shape_drag();
            app.view.ruler_active = false;
            app.view.clear_selection();
            let _ = app
                .session
                .execute("tool.select", &json!({ "tool": "Select" }));
            if let Some(index) = result["textIndex"]
                .as_u64()
                .and_then(|idx| usize::try_from(idx).ok())
                .or_else(|| app.session.doc.texts.len().checked_sub(1))
            {
                let obj = SelectedObject::Text(index);
                app.view.selected_object = Some(obj);
                app.view.selected_objects = vec![obj];
                app.view.selected_text = Some(index);
                canvas::trigger_math_render_reveal_if_needed(app, index);
            }
            app.view.screen = AppScreen::Editor;
            true
        }
        Err(err) => {
            app.session.last_export_status = Some(err.to_string());
            false
        }
    }
}

pub(crate) fn active_selection_list(app: &PaperCraftApp) -> Vec<SelectedObject> {
    let objects = if !app.view.selected_objects.is_empty() {
        app.view.selected_objects.clone()
    } else {
        app.view.selected_object.into_iter().collect()
    };
    expand_selection_for_groups(&app.session.doc, &objects)
}

pub(crate) fn select_stamped_result(app: &mut PaperCraftApp, res: &serde_json::Value) {
    let mut selected = Vec::new();
    if let Some(arr) = res["stroke_ids"].as_array() {
        for v in arr {
            if let Some(id) = v.as_u64() {
                selected.push(SelectedObject::Stroke(papercraft_doc::StrokeId(id)));
            }
        }
    }
    if let Some(arr) = res["shape_indices"].as_array() {
        for v in arr {
            if let Some(idx) = v.as_u64() {
                selected.push(SelectedObject::Shape(idx as usize));
            }
        }
    }
    if let Some(arr) = res["text_indices"].as_array() {
        for v in arr {
            if let Some(idx) = v.as_u64() {
                selected.push(SelectedObject::Text(idx as usize));
            }
        }
    }
    if let Some(arr) = res["image_indices"].as_array() {
        for v in arr {
            if let Some(idx) = v.as_u64() {
                selected.push(SelectedObject::Image(idx as usize));
            }
        }
    }
    if !selected.is_empty() {
        let _ = app
            .session
            .execute("tool.select", &json!({ "tool": "Select" }));
        app.view.text_insert_mode = false;
        app.view.shape_insert_mode = false;
        app.view.selected_text = selected.iter().find_map(|o| match o {
            SelectedObject::Text(idx) => Some(*idx),
            _ => None,
        });
        app.view.selected_object = selected.first().copied();
        app.view.selected_objects = selected;
        app.mesh_cache.clear();
    }
}

fn selected_single_svg_copy_payload(app: &PaperCraftApp) -> Option<String> {
    let objects = active_selection_list(app);
    if objects.len() != 1 {
        return None;
    }
    let SelectedObject::Image(index) = objects[0] else {
        return None;
    };
    let image = app.session.doc.images.get(index)?;
    if !image.is_svg() {
        return None;
    }
    std::str::from_utf8(&image.svg_bytes)
        .ok()
        .map(ToString::to_string)
}

pub(crate) fn copy_selection(
    app: &mut PaperCraftApp,
    ctx: Option<&egui::Context>,
    cut: bool,
) -> bool {
    let objects = active_selection_list(app);
    let targets = toolbar::selected_targets_json(&objects);
    if targets.is_empty() {
        return false;
    }
    let text_payload = selected_text_copy_payload(app);
    let os_clipboard_payload = text_payload
        .clone()
        .or_else(|| selected_single_svg_copy_payload(app));
    match app
        .session
        .execute("selection.copy", &json!({ "targets": targets, "cut": cut }))
    {
        Ok(_) => {
            app.view.last_copied_plain_text = os_clipboard_payload.clone();
            // Writing an empty text payload replaces stale platform image formats, ensuring a
            // subsequent paste uses the newer in-app selection instead of an older OS image.
            let os_text = os_clipboard_payload.unwrap_or_default();
            if let Some(set_cb) = app.hooks.set_clipboard_text.as_mut() {
                set_cb(&os_text);
            }
            if let Some(ctx) = ctx {
                ctx.copy_text(os_text);
            }
            if cut {
                app.view.clear_selection();
                app.image_textures.clear();
            }
            true
        }
        Err(err) => {
            app.session.last_export_status = Some(err.to_string());
            false
        }
    }
}

pub(crate) fn duplicate_selection(app: &mut PaperCraftApp) -> bool {
    let objects = active_selection_list(app);
    let targets = toolbar::selected_targets_json(&objects);
    if targets.is_empty() {
        return false;
    }
    match app
        .session
        .execute("selection.duplicate", &json!({ "targets": targets }))
    {
        Ok(val) => {
            select_stamped_result(app, &val);
            true
        }
        Err(err) => {
            app.session.last_export_status = Some(err.to_string());
            false
        }
    }
}

pub(crate) fn set_selection_grouped(app: &mut PaperCraftApp, grouped: bool) -> bool {
    if app.session.is_read_only() {
        return false;
    }
    let objects = active_selection_list(app);
    let targets = toolbar::selected_targets_json(&objects);
    if targets.is_empty() {
        return false;
    }
    let command = if grouped {
        "selection.group"
    } else {
        "selection.ungroup"
    };
    match app.session.execute(command, &json!({ "targets": targets })) {
        Ok(result) => {
            let count = result["objectCount"].as_u64().unwrap_or(0);
            app.view.selected_object = if objects.len() == 1 {
                objects.first().copied()
            } else {
                None
            };
            app.view.selected_text = objects.iter().find_map(|object| match object {
                SelectedObject::Text(index) if objects.len() == 1 => Some(*index),
                _ => None,
            });
            app.view.selected_objects = objects;
            app.session.last_export_status = Some(if grouped {
                format!("Grouped {count} objects.")
            } else {
                format!("Ungrouped {count} objects.")
            });
            true
        }
        Err(err) => {
            app.session.last_export_status = Some(err.to_string());
            false
        }
    }
}

pub(crate) fn trigger_paste_on_page(app: &mut PaperCraftApp, events: &[egui::Event]) -> bool {
    if app.session.is_read_only() {
        return false;
    }
    let has_paste_image_event = events
        .iter()
        .any(|event| matches!(event, egui::Event::PasteImage(_)));
    if has_paste_image_event && trigger_paste_image(app, events) {
        return true;
    }

    let event_paste_text = events.iter().find_map(|event| match event {
        egui::Event::Paste(text) if !text.trim().is_empty() => Some(text.as_str()),
        _ => None,
    });
    let os_paste_text = if event_paste_text.is_none() {
        app.hooks.clipboard_text.as_mut().and_then(|f| f())
    } else {
        None
    };
    let external_text = event_paste_text.or(os_paste_text.as_deref());
    let external_text_override = external_text.is_some_and(|text| {
        app.view
            .last_copied_plain_text
            .as_deref()
            .is_none_or(|last| last != text)
    });

    // Explicit SVG markup, data URLs, and local paths are newer external content and must not be
    // shadowed by an older in-app selection or a stale platform image format.
    if external_text_override
        && let Some(text) = external_text
        && let Some(inserted) = clipboard_images::try_insert_from_text(app, text)
    {
        return inserted;
    }
    if !has_paste_image_event && trigger_paste_image(app, events) {
        return true;
    }

    if app.session.clipboard.is_some()
        && !external_text_override
        && !has_paste_image_event
        && let Ok(val) = app.session.execute("selection.paste", &json!({}))
    {
        select_stamped_result(app, &val);
        return true;
    }

    if let Some(text) = external_text {
        if let Some(inserted) = clipboard_images::try_insert_from_text(app, text) {
            return inserted;
        }
        return insert_text_on_page(app, text, None);
    }
    false
}

pub(crate) fn delete_selection(app: &mut PaperCraftApp) -> bool {
    if app.session.is_read_only() {
        return false;
    }
    let objects = if !app.view.selected_objects.is_empty() {
        app.view.selected_objects.clone()
    } else if let Some(obj) = app.view.selected_object {
        vec![obj]
    } else {
        return false;
    };
    let targets = toolbar::selected_targets_json(&objects);
    if targets.is_empty() {
        return false;
    }
    match app
        .session
        .execute("selection.delete", &json!({ "targets": targets }))
    {
        Ok(_) => {
            app.view.clear_selection();
            app.image_textures.clear();
            true
        }
        Err(err) => {
            app.session.last_export_status = Some(err.to_string());
            false
        }
    }
}

pub(crate) fn return_to_home(app: &mut PaperCraftApp) {
    canvas::commit_pending_text(app);
    app.view.text_insert_mode = false;
    app.view.text_editing = false;
    app.view.text_edit_index = None;
    app.view.text_max_width_draft = None;
    app.view.text_link_draft = None;
    app.view.text_link_input.clear();
    app.view.text_link_editor_open = false;
    app.view.text_alignment_draft = papercraft_doc::TextAlignment::Left;
    app.view.text_spans_draft.clear();
    app.view.text_prev_draft.clear();
    app.view.text_edit_history_recorded = false;
    app.view.text_edit_created_by_checkpoint = false;
    app.view.text_draft_last_edit_ms = 0.0;
    app.view.text_draft_dirty_since_ms = 0.0;
    app.view.text_selection_bytes = None;
    app.view.text_selection_needs_restore = false;
    app.view.text_editor_page_size = None;
    app.view.elements_popover_open = false;
    app.view.laser_points.clear();
    app.view.last_canvas_page_pos = None;
    app.view.text_insert_error = None;
    app.view.image_insert_error = None;
    app.view.clear_selection();
    app.view.paste_requested = false;
    app.image_textures.clear();
    app.view.text_style_open = false;
    app.view.shape_insert_mode = false;
    app.view.clear_shape_drag();
    app.view.smoothing_popover_open = false;
    app.view.snap_popover_open = false;
    app.view.ruler_active = false;
    app.view.ruler_drag_mode = None;
    app.view.ruler_drag_touch_id = None;
    app.view.ruler_drag_anchor = None;
    app.view.ruler_stroke_edge = None;
    app.view.motion.math_render_reveal = None;
    app.view.color_picker.close();
    app.view.tap_gesture.reset_all();
    app.view.multi_touch_camera = canvas::MultiTouchCameraState::default();
    app.view.live_action_started_s = None;
    app.view.live_action_start_pos = None;
    app.view.live_action_is_pen = false;
    app.view.pre_drag_selection = None;
    app.view.pre_drag_laser_len = None;
    app.session.cancel_live_stroke();
    app.session.cancel_live_eraser();
    app.session.sync_active_notebook_slot();
    let _ = app.session.save_library();
    app.flush_web_storage(true);
    app.view.inspector_open = false;
    app.view.screen = AppScreen::Home;
}

pub(crate) fn prepare_profile_drawer(app: &mut PaperCraftApp) {
    canvas::commit_pending_text(app);
    crate::account_modal::sync_draft_from_session(app);
    app.view.account.profile_section = account_modal::ProfileSection::Accounts;
    app.view.account.profile_probe_pending = true;
    app.view.account.quick_login_key = None;
    app.view.account.quick_login_password.clear();
    app.view.account.quick_login_error = None;
    app.view.account.quick_login_focus_pending = false;
    let acct_order = account_modal::ProfileSection::Accounts.flow_order();
    app.view
        .motion
        .profile_section
        .sync((app.session.is_signed_in(), acct_order as u8), acct_order);
    let auth_key = if app.view.account.password_reset.active {
        2
    } else if app.view.account.tab == account_modal::AuthTab::CreateAccount {
        1
    } else {
        0
    };
    app.view
        .motion
        .auth_flow
        .sync(auth_key, isize::from(auth_key));
    app.view.motion.profile_identity.reset();
    app.view.motion.account_banner.reset();
}

pub(crate) fn open_profile_drawer(app: &mut PaperCraftApp) {
    prepare_profile_drawer(app);
    app.view.inspector_open = true;
}

/// Closes any open account modal, opens Home's Profile drawer, and lands directly on the Sync tab.
pub(crate) fn open_profile_sync_drawer(app: &mut PaperCraftApp) {
    crate::modal::close(app);
    if app.view.screen != AppScreen::Home {
        return_to_home(app);
    }
    open_profile_drawer(app);
    app.view.account.profile_section = account_modal::ProfileSection::Sync;
    let sync_order = account_modal::ProfileSection::Sync.flow_order();
    app.view
        .motion
        .profile_section
        .sync((app.session.is_signed_in(), sync_order as u8), sync_order);
}

const SAFE_VIEWPORT_DATA_ID: &str = "papercraft_safe_viewport_rect";
const SAFE_VIEWPORT_IME_STATE_ID: &str = "papercraft_safe_viewport_ime_state";

/// Returns the viewport content rectangle inset by any host safe-area / cutout / IME bounds.
pub(crate) fn safe_viewport_rect(app: &PaperCraftApp, ctx: &egui::Context) -> egui::Rect {
    app.view.safe_insets.apply_to(ctx.content_rect())
}

/// Returns the last-frame safe viewport rectangle stored on `ctx`, falling back to `ctx.content_rect()`.
pub(crate) fn context_safe_viewport(ctx: &egui::Context) -> egui::Rect {
    ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::unique(SAFE_VIEWPORT_DATA_ID)))
        .filter(|r| r.is_positive())
        .unwrap_or_else(|| ctx.content_rect())
}

const FRAME_TEXT_EDITS_DATA_ID: &str = "papercraft_frame_text_edit_snapshots";
const TEXT_EDIT_PROGRAMMATIC_MUTATION_DATA_ID: &str = "papercraft_text_edit_programmatic_mutation";
const SCROLL_CONTAINER_ACTIVATED_DATA_ID: &str = "papercraft_scroll_container_activated";
const MAX_IME_REPEAT_EVENTS: usize = 4_096;

#[derive(Clone)]
struct FrameTextEditSnapshot {
    id: egui::Id,
    text: String,
    rect: egui::Rect,
    clicked: bool,
    gained_focus: bool,
    enabled: bool,
    is_multiline: bool,
    is_password: bool,
}

/// Registers this frame's `egui::TextEdit` state so platform IME hosts know initial text,
/// caret/selection, password mode, multiline mode, and tap bounds.
pub(crate) fn record_text_edit_snapshot(
    ctx: &egui::Context,
    response: &egui::Response,
    text: &str,
    is_multiline: bool,
    is_password: bool,
) {
    if response.has_focus() {
        let (ime_open, safe_h_changed, scroll_activated, safe_opt) = ctx.data(|d| {
            let (ime, sh) = d
                .get_temp::<(bool, bool)>(egui::Id::unique(SAFE_VIEWPORT_IME_STATE_ID))
                .unwrap_or((false, false));
            let scroll_act = d
                .get_temp::<bool>(egui::Id::unique(SCROLL_CONTAINER_ACTIVATED_DATA_ID))
                .unwrap_or(false);
            let safe = d
                .get_temp::<egui::Rect>(egui::Id::unique(SAFE_VIEWPORT_DATA_ID))
                .filter(|r| r.is_positive());
            (ime, sh, scroll_act, safe)
        });
        let safe_rect = safe_opt.unwrap_or_else(|| ctx.content_rect());
        let clipped_bottom = response.rect.bottom() > safe_rect.bottom() - 12.0;
        if safe_h_changed
            || scroll_activated
            || (ime_open && (response.gained_focus() || (response.changed() && clipped_bottom)))
        {
            response.scroll_to_me(Some(egui::Align::Center));
        }
    }
    let entry = FrameTextEditSnapshot {
        id: response.id,
        text: text.to_owned(),
        rect: response.rect,
        clicked: response.clicked(),
        gained_focus: response.gained_focus(),
        enabled: response.enabled(),
        is_multiline,
        is_password,
    };
    ctx.data_mut(|d| {
        let mut list = d
            .get_temp::<Vec<FrameTextEditSnapshot>>(egui::Id::unique(FRAME_TEXT_EDITS_DATA_ID))
            .unwrap_or_default();
        if let Some(existing) = list.iter_mut().find(|s| s.id == entry.id) {
            *existing = entry;
        } else if list.len() < 32 {
            list.push(entry);
        }
        d.insert_temp(egui::Id::unique(FRAME_TEXT_EDITS_DATA_ID), list);
    });
}

/// Marks that application logic modified the active text buffer programmatically this frame so the
/// platform IME buffer is re-synchronized even if IME events were also processed.
pub(crate) fn mark_text_edit_programmatically_mutated(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.insert_temp(
            egui::Id::unique(TEXT_EDIT_PROGRAMMATIC_MUTATION_DATA_ID),
            true,
        );
    });
}

/// Marks that a container transitioned into scroll mode this frame so a focused text field scrolls
/// into view cleanly even when its height already triggered scrolling before IME insets arrived.
pub(crate) fn mark_scroll_container_activated(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::unique(SCROLL_CONTAINER_ACTIVATED_DATA_ID), true);
    });
}

fn clear_frame_ime_temps(ctx: &egui::Context) -> (Vec<FrameTextEditSnapshot>, bool) {
    ctx.data_mut(|d| {
        let id_snaps = egui::Id::unique(FRAME_TEXT_EDITS_DATA_ID);
        let id_mut = egui::Id::unique(TEXT_EDIT_PROGRAMMATIC_MUTATION_DATA_ID);
        let id_scroll = egui::Id::unique(SCROLL_CONTAINER_ACTIVATED_DATA_ID);
        let snaps = d
            .get_temp::<Vec<FrameTextEditSnapshot>>(id_snaps)
            .unwrap_or_default();
        let mutated = d.get_temp::<bool>(id_mut).unwrap_or(false);
        d.remove_temp::<Vec<FrameTextEditSnapshot>>(id_snaps);
        d.remove_temp::<bool>(id_mut);
        d.remove_temp::<bool>(id_scroll);
        (snaps, mutated)
    })
}

fn push_ime_key_tap(events: &mut Vec<egui::Event>, key: egui::Key, modifiers: egui::Modifiers) {
    events.push(egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    });
    events.push(egui::Event::Key {
        key,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers,
    });
}

fn push_ime_key_taps(
    events: &mut Vec<egui::Event>,
    key: egui::Key,
    modifiers: egui::Modifiers,
    count: usize,
) {
    for _ in 0..count.min(MAX_IME_REPEAT_EVENTS) {
        push_ime_key_tap(events, key, modifiers);
    }
}

fn inject_ime_text_with_line_breaks(events: &mut Vec<egui::Event>, text: &str) {
    let mut run = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' || ch == '\n' {
            if !run.is_empty() {
                events.push(egui::Event::Text(std::mem::take(&mut run)));
            }
            push_ime_key_tap(events, egui::Key::Enter, egui::Modifiers::NONE);
            if ch == '\r' && chars.peek().copied() == Some('\n') {
                let _ = chars.next();
            }
        } else {
            run.push(ch);
        }
    }
    if !run.is_empty() {
        events.push(egui::Event::Text(run));
    }
}

fn strip_overlapping_winit_text_events(raw_input: &mut egui::RawInput) {
    raw_input.events.retain(|ev| match ev {
        egui::Event::Text(_) => false,
        egui::Event::Key { key, modifiers, .. }
            if matches!(
                key,
                egui::Key::Backspace | egui::Key::Delete | egui::Key::Enter
            ) && !modifiers.ctrl
                && !modifiers.command
                && !modifiers.alt =>
        {
            false
        }
        _ => true,
    });
}

fn inject_platform_text_edit_events(
    raw_input: &mut egui::RawInput,
    ime_events: Vec<PlatformTextEditEvent>,
    accept_text_edits: bool,
) -> (bool, bool) {
    if accept_text_edits
        && ime_events
            .iter()
            .any(|ev| !matches!(ev, PlatformTextEditEvent::KeyboardDismissed))
    {
        strip_overlapping_winit_text_events(raw_input);
    }
    let mut injected = false;
    let mut dismissed = false;
    for ev in ime_events {
        if matches!(ev, PlatformTextEditEvent::KeyboardDismissed) {
            dismissed = true;
            continue;
        }
        if !accept_text_edits {
            continue;
        }
        injected = true;
        match ev {
            PlatformTextEditEvent::InsertText(text) => {
                inject_ime_text_with_line_breaks(&mut raw_input.events, &text);
            }
            PlatformTextEditEvent::Backspace(count) => {
                push_ime_key_taps(
                    &mut raw_input.events,
                    egui::Key::Backspace,
                    egui::Modifiers::NONE,
                    count,
                );
            }
            PlatformTextEditEvent::DeleteForward(count) => {
                push_ime_key_taps(
                    &mut raw_input.events,
                    egui::Key::Delete,
                    egui::Modifiers::NONE,
                    count,
                );
            }
            PlatformTextEditEvent::MoveCaret(delta) => {
                let key = if delta < 0 {
                    egui::Key::ArrowLeft
                } else {
                    egui::Key::ArrowRight
                };
                push_ime_key_taps(
                    &mut raw_input.events,
                    key,
                    egui::Modifiers::NONE,
                    delta.unsigned_abs(),
                );
            }
            PlatformTextEditEvent::SelectRight(count) => {
                push_ime_key_taps(
                    &mut raw_input.events,
                    egui::Key::ArrowRight,
                    egui::Modifiers::SHIFT,
                    count,
                );
            }
            PlatformTextEditEvent::Enter => {
                push_ime_key_tap(
                    &mut raw_input.events,
                    egui::Key::Enter,
                    egui::Modifiers::NONE,
                );
            }
            PlatformTextEditEvent::KeyboardDismissed => {}
        }
    }
    (injected, dismissed)
}

fn build_platform_ime_session(
    ctx: &egui::Context,
    id: egui::Id,
    snap: Option<&FrameTextEditSnapshot>,
) -> PlatformImeSession {
    let text = snap.map_or_else(String::new, |s| s.text.clone());
    let char_len = text.chars().count();
    let (sel_start, sel_end) = egui::TextEdit::load_state(ctx, id)
        .and_then(|st| st.cursor.char_range())
        .map_or((char_len, char_len), |crange| {
            let [min_c, max_c] = crange.sorted_cursors();
            let s = usize::from(min_c.index).min(char_len);
            let e = usize::from(max_c.index).min(char_len);
            (s, e)
        });
    PlatformImeSession {
        text,
        selection_start_char: sel_start,
        selection_end_char: sel_end,
        is_password: snap.is_some_and(|s| s.is_password),
        is_multiline: snap.is_some_and(|s| s.is_multiline),
    }
}

fn ime_session_diverged(
    prev: &PlatformImeSession,
    curr: &PlatformImeSession,
    sync_selection: bool,
) -> bool {
    prev.text != curr.text
        || prev.is_password != curr.is_password
        || prev.is_multiline != curr.is_multiline
        || (sync_selection
            && (prev.selection_start_char, prev.selection_end_char)
                != (curr.selection_start_char, curr.selection_end_char))
}

fn is_text_edit_tapped(
    ctx: &egui::Context,
    snap: Option<&FrameTextEditSnapshot>,
    pointer_released: bool,
) -> bool {
    snap.is_some_and(|s| {
        s.clicked
            || (pointer_released
                && ctx.input(|i| {
                    i.pointer
                        .latest_pos()
                        .is_some_and(|p| s.rect.expand(4.0).contains(p))
                }))
    })
}

impl PaperCraftApp {
    fn poll_and_inject_ime_events(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.ime_events_injected_this_frame = false;
        self.ime_dismissed_this_frame = false;
        let Some(poll_ime) = self.hooks.poll_text_edit_events.as_mut() else {
            return;
        };
        let events = poll_ime();
        if events.is_empty() {
            return;
        }
        let accept_text_edits =
            self.ime_focused_widget.is_some() || ctx.egui_wants_keyboard_input();
        let (injected, dismissed) =
            inject_platform_text_edit_events(raw_input, events, accept_text_edits);
        self.ime_events_injected_this_frame = injected;
        self.ime_dismissed_this_frame = dismissed;
    }

    fn maybe_surrender_focus_on_ime_dismissal(
        &mut self,
        ctx: &egui::Context,
        snapshots: &[FrameTextEditSnapshot],
        pointer_released: bool,
    ) -> Option<egui::Id> {
        let mut focused_id = ctx.memory(|m| m.focused());
        let pre_snap = focused_id.and_then(|id| snapshots.iter().find(|s| s.id == id && s.enabled));
        if std::mem::take(&mut self.ime_dismissed_this_frame)
            && !self.view.text_editing
            && let Some(id) = focused_id
            && (pre_snap.is_some() || ctx.output(|o| o.ime.is_some()))
        {
            let just_activated = self.ime_focused_widget != Some(id)
                || pre_snap.is_some_and(|s| s.gained_focus)
                || is_text_edit_tapped(ctx, pre_snap, pointer_released);
            if !just_activated {
                ctx.memory_mut(|m| m.surrender_focus(id));
                ctx.output_mut(|o| o.ime = None);
                focused_id = None;
                ctx.request_repaint();
            }
        }
        focused_id
    }

    fn sync_platform_ime_session(&mut self, ctx: &egui::Context) {
        let (snapshots, programmatic_mutation) = clear_frame_ime_temps(ctx);
        if self.hooks.sync_ime_session.is_none()
            && self.hooks.show_soft_keyboard.is_none()
            && self.hooks.hide_soft_keyboard.is_none()
        {
            return;
        }
        let pointer_released = ctx.input(|i| i.pointer.any_released());
        let pointer_down = ctx.input(|i| i.pointer.any_down());
        let focused_id =
            self.maybe_surrender_focus_on_ime_dismissal(ctx, &snapshots, pointer_released);

        let snap = focused_id.and_then(|id| snapshots.iter().find(|s| s.id == id && s.enabled));
        let ime_active =
            snap.is_some() || (focused_id.is_some() && ctx.output(|o| o.ime.is_some()));
        if !ime_active {
            if self.ime_focused_widget.take().is_some() {
                self.ime_last_synced = None;
                if let Some(sync_fn) = self.hooks.sync_ime_session.as_mut() {
                    sync_fn(&PlatformImeSession::default());
                }
                if let Some(hide_kbd) = self.hooks.hide_soft_keyboard.as_mut() {
                    hide_kbd();
                }
            }
            return;
        }
        let Some(id) = focused_id else {
            return;
        };

        if let Some(snap) = snap
            && ctx.output(|o| o.ime.is_none())
        {
            let fallback_rect = if snap.rect.is_finite() {
                snap.rect
            } else {
                safe_viewport_rect(self, ctx)
            };
            ctx.output_mut(|o| {
                o.ime = Some(egui::output::IMEOutput {
                    purpose: if snap.is_password {
                        egui::IMEPurpose::Password
                    } else {
                        egui::IMEPurpose::Normal
                    },
                    rect: fallback_rect,
                    cursor_rect: fallback_rect,
                    should_interrupt_composition: false,
                });
            });
        }

        let current_session = build_platform_ime_session(ctx, id, snap);
        let focus_changed = self.ime_focused_widget != Some(id);
        let sync_selection = pointer_released || !pointer_down;
        let should_sync = focus_changed
            || programmatic_mutation
            || (!self.ime_events_injected_this_frame
                && self.ime_last_synced.as_ref().is_some_and(|prev| {
                    ime_session_diverged(prev, &current_session, sync_selection)
                }));

        self.ime_focused_widget = Some(id);
        if should_sync || self.ime_events_injected_this_frame || self.ime_last_synced.is_none() {
            self.ime_last_synced = Some(current_session.clone());
        }
        if should_sync && let Some(sync_fn) = self.hooks.sync_ime_session.as_mut() {
            sync_fn(&current_session);
        }

        if !focus_changed
            && self.view.safe_insets.ime_bottom <= 0.5
            && is_text_edit_tapped(ctx, snap, pointer_released)
            && let Some(show_kbd) = self.hooks.show_soft_keyboard.as_mut()
        {
            show_kbd();
        }
    }
}

fn paint_safe_gutter_panel(ui: &mut egui::Ui, panel: egui::Panel, size: f32, fill: egui::Color32) {
    if size <= 0.5 {
        return;
    }
    let _ = panel
        .resizable(false)
        .show_separator_line(false)
        .exact_size(size)
        .frame(egui::Frame::NONE.fill(fill))
        .show(ui, |_ui| {});
}

fn reserve_safe_area_panels(
    ui: &mut egui::Ui,
    insets: SafeAreaInsets,
    toolbar_pos: papercraft_doc::ToolbarPosition,
    mobile_split_dock_edge: Option<papercraft_doc::ToolbarPosition>,
    t: &theme::Tokens,
) {
    let s = insets.sanitized();
    if s.is_zero() {
        return;
    }
    let full = ui.ctx().content_rect();
    let safe = s.apply_to(full);
    let top_h = (safe.top() - full.top()).max(0.0);
    let bottom_h = (full.bottom() - safe.bottom()).max(0.0);
    let left_w = (safe.left() - full.left()).max(0.0);
    let right_w = (full.right() - safe.right()).max(0.0);

    let top_fill = if mobile_split_dock_edge == Some(papercraft_doc::ToolbarPosition::Top) {
        t.header_bg
    } else {
        t.tab_strip_bg
    };
    let bottom_fill = if s.ime_bottom <= 0.5 {
        if toolbar_pos == papercraft_doc::ToolbarPosition::Bottom {
            t.tab_strip_bg
        } else if mobile_split_dock_edge == Some(papercraft_doc::ToolbarPosition::Bottom) {
            t.header_bg
        } else {
            t.panel_bg
        }
    } else {
        t.panel_bg
    };
    let left_fill = if toolbar_pos == papercraft_doc::ToolbarPosition::Left {
        t.tab_strip_bg
    } else {
        t.panel_bg
    };
    let right_fill = if toolbar_pos == papercraft_doc::ToolbarPosition::Right {
        t.tab_strip_bg
    } else {
        t.panel_bg
    };

    paint_safe_gutter_panel(ui, egui::Panel::top("papercraft_safe_top"), top_h, top_fill);
    paint_safe_gutter_panel(
        ui,
        egui::Panel::bottom("papercraft_safe_bottom"),
        bottom_h,
        bottom_fill,
    );
    paint_safe_gutter_panel(
        ui,
        egui::Panel::left("papercraft_safe_left"),
        left_w,
        left_fill,
    );
    paint_safe_gutter_panel(
        ui,
        egui::Panel::right("papercraft_safe_right"),
        right_w,
        right_fill,
    );
}

/// Standardized width shared by the left navigation sidebars (Library and Pages)
/// across Home and Editor; the right Settings drawer keeps its wider `DEFAULT_INSPECTOR_WIDTH`.
pub(crate) const STANDARD_SIDEBAR_WIDTH: f32 = 280.0;

/// Minimum viewport width at which interactive Editor drawer toggles keep both
/// left (`STANDARD_SIDEBAR_WIDTH`) and right (`DEFAULT_INSPECTOR_WIDTH`) sidebars
/// open simultaneously instead of auto-collapsing the opposite one.
pub(crate) const DUAL_SIDEBAR_MIN_VIEWPORT: f32 =
    STANDARD_SIDEBAR_WIDTH + inspector::DEFAULT_INSPECTOR_WIDTH + 184.0;

/// Clamps a fixed side-panel width against `workspace_outer_w` (the horizontal width
/// available to sidebars after any vertical tab strip or toolbar has been allocated),
/// shrinking symmetrically when both left and right panels share a narrow viewport.
pub(crate) fn responsive_side_panel_width_in(
    ui: &egui::Ui,
    default_width: f32,
    peer_open: bool,
    workspace_outer_w: f32,
) -> f32 {
    let target = if default_width.is_finite() {
        default_width.max(0.0)
    } else {
        0.0
    };
    let avail = ui.available_rect_before_wrap().width();
    if !avail.is_finite() {
        return target;
    }
    let avail = avail.max(0.0);
    let total_w = if workspace_outer_w.is_finite() && workspace_outer_w > 0.0 {
        workspace_outer_w.max(avail)
    } else {
        avail
    };
    let taken_by_peer = (total_w - avail).max(0.0);
    let dual_active = peer_open || taken_by_peer > 0.5;
    let min_center = if dual_active {
        (total_w * 0.30).clamp(80.0, 184.0).min(total_w * 0.5)
    } else if total_w < 460.0 {
        16.0_f32.min(total_w * 0.2)
    } else {
        (total_w * 0.35).clamp(80.0, 184.0).min(total_w * 0.5)
    };
    let budget = if peer_open && taken_by_peer <= 0.5 {
        // First of two active sidebars: reserve half of the non-center budget.
        (total_w - min_center).max(0.0) * 0.5
    } else {
        // Only active sidebar, or second sidebar subtracting space already taken.
        (total_w - min_center - taken_by_peer).max(0.0)
    };
    target.min(budget.min(avail)).max(0.0)
}

/// Builds a non-resizable side panel locked to `default_width` (clamped against `workspace_outer_w`).
pub(crate) fn fixed_side_panel_with_peer_in(
    ui: &egui::Ui,
    panel: egui::Panel,
    default_width: f32,
    peer_open: bool,
    workspace_outer_w: f32,
    frame: egui::Frame,
) -> egui::Panel {
    let width = responsive_side_panel_width_in(ui, default_width, peer_open, workspace_outer_w);
    panel.resizable(false).exact_size(width).frame(frame)
}

pub(crate) fn toggle_pages_sidebar(app: &mut PaperCraftApp, viewport_w: f32) {
    app.view.pages_sidebar_open = !app.view.pages_sidebar_open;
    if app.view.pages_sidebar_open {
        app.view.notebook_title_draft = app.session.doc.title.clone();
        app.view.last_side_drawer = SideDrawerKind::Pages;
        if app.session.prefs.toolbar_position.is_vertical()
            || viewport_w < DUAL_SIDEBAR_MIN_VIEWPORT
        {
            app.view.inspector_open = false;
        }
    }
}

pub(crate) fn toggle_inspector_sidebar(app: &mut PaperCraftApp, viewport_w: f32) {
    app.view.inspector_open = !app.view.inspector_open;
    if app.view.inspector_open {
        app.view.last_side_drawer = SideDrawerKind::Settings;
        if app.session.prefs.toolbar_position.is_vertical()
            || viewport_w < DUAL_SIDEBAR_MIN_VIEWPORT
        {
            app.view.pages_sidebar_open = false;
        }
    }
}

pub(crate) fn apply_toolbar_position(
    app: &mut PaperCraftApp,
    next: papercraft_doc::ToolbarPosition,
) {
    let _ = app
        .session
        .execute("theme.set", &json!({ "toolbar_position": next }));
    if next.is_vertical() && app.view.pages_sidebar_open && app.view.inspector_open {
        app.view.pages_sidebar_open = false;
        app.view.last_side_drawer = SideDrawerKind::Settings;
    }
    app.view.elements_popover_open = false;
    app.view.smoothing_popover_open = false;
    app.view.snap_popover_open = false;
    app.view.color_picker.close();
}

fn active_unified_side_drawer(app: &mut PaperCraftApp) -> Option<SideDrawerKind> {
    if app.view.pages_sidebar_open && app.view.inspector_open {
        match app.view.last_side_drawer {
            SideDrawerKind::Pages => app.view.inspector_open = false,
            SideDrawerKind::Settings => app.view.pages_sidebar_open = false,
        }
    }
    let active = if app.view.inspector_open {
        Some(SideDrawerKind::Settings)
    } else if app.view.pages_sidebar_open {
        Some(SideDrawerKind::Pages)
    } else {
        None
    };
    if let Some(kind) = active {
        app.view.last_side_drawer = kind;
    }
    active
}

fn animate_side_drawer_width(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    panel_id: egui::Id,
    display_kind: SideDrawerKind,
    target_w: f32,
    panel_open: bool,
) -> f32 {
    let was_open_id = panel_id.with("was_open");
    let prev_open = ctx
        .data(|d| d.get_temp::<bool>(was_open_id))
        .unwrap_or(false);
    ctx.data_mut(|d| d.insert_temp(was_open_id, panel_open));

    let dt = ctx.input(|i| i.stable_dt);
    let morph_id = panel_id.with("morph_w");
    let animated_w = if !prev_open && panel_open {
        app.view.motion.side_drawer_fade.sync(display_kind);
        ctx.animate_value_with_time(morph_id, target_w, 0.0)
    } else if prev_open && panel_open {
        if app.view.motion.side_drawer_fade.advance(display_kind, dt) {
            ctx.request_repaint();
        }
        ctx.animate_value_with_time(morph_id, target_w, motion::STANDARD_DURATION_S)
    } else {
        ctx.animate_value_with_time(morph_id, target_w, motion::STANDARD_DURATION_S)
    };
    if (animated_w - target_w).abs() > 0.25 {
        ctx.request_repaint();
    }
    animated_w
}

/// Renders the unified single-edge side drawer (Pages OR Settings) on `edge` when the
/// editor toolbar is docked vertically, morphing width and cross-fading smoothly on swaps.
pub(crate) fn show_unified_editor_side_drawer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    edge: icons::SidebarEdge,
    workspace_outer_w: f32,
) -> egui::Rect {
    let active_kind = active_unified_side_drawer(app);
    let display_kind = active_kind.unwrap_or(app.view.last_side_drawer);
    let was_open = active_kind.is_some();
    let mut panel_open = was_open;

    let raw_target_w = match display_kind {
        SideDrawerKind::Pages => pages_sidebar::DEFAULT_SIDEBAR_WIDTH,
        SideDrawerKind::Settings => inspector::DEFAULT_INSPECTOR_WIDTH,
    };
    let target_w = responsive_side_panel_width_in(ui, raw_target_w, false, workspace_outer_w);

    let panel_name = match edge {
        icons::SidebarEdge::Left => "papercraft_side_drawer_left",
        icons::SidebarEdge::Right => "papercraft_side_drawer_right",
    };
    let panel_id = ui.make_persistent_id(panel_name);
    let animated_w =
        animate_side_drawer_width(app, ui.ctx(), panel_id, display_kind, target_w, panel_open);

    let t = theme::Tokens::for_prefs(&app.session.prefs);
    let reveal = motion::panel_reveal_factor(ui.ctx(), panel_id.with("reveal"), panel_open);
    let content_opacity =
        motion::panel_content_opacity(reveal) * app.view.motion.side_drawer_fade.opacity();

    let inner_margin = match display_kind {
        SideDrawerKind::Pages => egui::Margin::same(10),
        SideDrawerKind::Settings => egui::Margin::same(12),
    };
    let frame = egui::Frame::NONE
        .fill(t.panel_bg)
        .inner_margin(inner_margin);
    let panel = match edge {
        icons::SidebarEdge::Left => egui::Panel::left(panel_name),
        icons::SidebarEdge::Right => egui::Panel::right(panel_name),
    }
    .drag_to_open(false)
    .resizable(false)
    .show_separator_line(false)
    .exact_size(animated_w)
    .frame(frame);

    let mut drag_drop_target: Option<usize> = None;
    let rect = panel
        .show_collapsible(ui, &mut panel_open, |ui| {
            ui.multiply_opacity(content_opacity);
            match display_kind {
                SideDrawerKind::Pages => {
                    let mut metrics = pages_sidebar::SidebarMetrics::default();
                    drag_drop_target = pages_sidebar::show_contents(app, ui, &t, &mut metrics);
                }
                SideDrawerKind::Settings => {
                    inspector::show_contents(app, ui, &t);
                }
            }
        })
        .map_or(egui::Rect::NOTHING, |resp| resp.response.rect);
    paint_sidebar_inner_edge(ui, rect, edge, &t);

    if was_open && !panel_open {
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;
    }
    if display_kind == SideDrawerKind::Pages {
        pages_sidebar::finish_drag_ghost(app, ui.ctx(), panel_open, drag_drop_target, &t);
    } else {
        app.view.pages_drag_source = None;
    }
    rect
}

/// Paints a single subtle vertical divider along the canvas-facing edge of a sidebar,
/// leaving its top, bottom, and outer window edges borderless so it merges seamlessly
/// with the adjacent toolbar.
pub(crate) fn paint_sidebar_inner_edge(
    ui: &egui::Ui,
    rect: egui::Rect,
    edge: icons::SidebarEdge,
    t: &theme::Tokens,
) {
    if !rect.is_finite() || !rect.is_positive() {
        return;
    }
    let x = match edge {
        icons::SidebarEdge::Left => rect.right() - 0.5,
        icons::SidebarEdge::Right => rect.left() + 0.5,
    };
    ui.painter().line_segment(
        [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
        egui::Stroke::new(1.0, t.border),
    );
}

/// Helper used by tests to inspect default pen kind without importing engine internals.
pub fn default_pen_kind() -> PenKind {
    PenKind::FountainPen
}

#[cfg(test)]
mod tests {
    use eframe::App as _;

    use super::*;

    #[test]
    fn default_view_state_splits_sidebars_and_hides_modals() {
        let view = ViewState::default();
        assert_eq!(view.screen, AppScreen::Home);
        assert!(view.pages_sidebar_open);
        assert!(!view.inspector_open);
        assert_eq!(view.active_modal, None);
        assert_eq!(view.settings_tab, SettingsTab::Pen);
        assert_eq!(default_pen_kind(), PenKind::FountainPen);
    }

    #[test]
    fn async_sticker_pack_import_merges_collection_without_touching_page() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "shape.insert",
                &json!({
                    "kind": "Rectangle",
                    "x1": 40.0,
                    "y1": 40.0,
                    "x2": 120.0,
                    "y2": 120.0
                }),
            )
            .unwrap();
        app.session
            .execute(
                "element.save",
                &json!({ "targets": [{ "kind": "shape", "index": 0 }] }),
            )
            .unwrap();
        let exported = app
            .session
            .execute("element.exportPack", &json!({ "in_memory": true }))
            .unwrap();
        let bytes: Vec<u8> = serde_json::from_value(exported["data"].clone()).unwrap();
        let original_id = app.session.prefs.saved_elements[0].id.clone();

        app.view.pending_sticker_pack_import = true;
        app.handle_opened_file_event(PickedOpenFile::Bytes {
            name: "shared.pcraftstickers".to_string(),
            bytes,
        });

        assert!(!app.view.pending_sticker_pack_import);
        assert!(app.view.sticker_import_error.is_none());
        assert_eq!(app.view.stickers_tab, StickersTab::Saved);
        assert!(app.session.doc.images.is_empty());
        assert_eq!(app.session.prefs.saved_elements.len(), 2);
        assert!(
            app.session
                .prefs
                .saved_elements
                .iter()
                .any(|element| element.id == original_id)
        );
        assert!(
            app.session
                .prefs
                .saved_elements
                .iter()
                .any(|element| element.id != original_id)
        );
        assert_ne!(
            app.session.prefs.saved_elements[0].id,
            app.session.prefs.saved_elements[1].id
        );
    }

    #[test]
    fn sticker_export_respects_filter_and_import_preserves_collections_even_when_filtered() {
        let mut src = PaperCraftApp::default();
        src.session
            .execute(
                "shape.insert",
                &json!({ "kind": "Rectangle", "x1": 20.0, "y1": 20.0, "x2": 100.0, "y2": 80.0 }),
            )
            .unwrap();
        src.session
            .execute(
                "shape.insert",
                &json!({ "kind": "Ellipse", "x1": 120.0, "y1": 20.0, "x2": 180.0, "y2": 80.0 }),
            )
            .unwrap();
        src.session
            .execute(
                "element.save",
                &json!({ "targets": [{ "kind": "shape", "index": 0 }], "folder_path": "Icons", "name": "Box" }),
            )
            .unwrap();
        src.session
            .execute(
                "element.save",
                &json!({ "targets": [{ "kind": "shape", "index": 1 }], "name": "Dot" }),
            )
            .unwrap();

        type CapturedBytes = std::rc::Rc<std::cell::RefCell<Vec<(String, Vec<u8>)>>>;
        let captured: CapturedBytes = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let cap_clone = std::rc::Rc::clone(&captured);
        src.hooks.save_bytes_dialog = Some(Box::new(move |_kind, name, bytes| {
            cap_clone.borrow_mut().push((name.to_string(), bytes));
        }));

        // Exporting with "All" filter preserves both "Icons" and Unfiled.
        src.view.sticker_folder_filter = StickerFolderFilter::All;
        assert!(trigger_export_sticker_pack_dialog(&mut src));
        // Exporting while filtered to "Icons" exports only the "Icons" collection.
        src.view.sticker_folder_filter = StickerFolderFilter::Folder("Icons".to_string());
        assert!(trigger_export_sticker_pack_dialog(&mut src));

        let exports = captured.borrow();
        assert_eq!(exports[0].0, "My_Stickers.pcraftstickers");
        assert_eq!(exports[1].0, "Icons.pcraftstickers");
        let full_bytes = exports[0].1.clone();
        let scoped_bytes = exports[1].1.clone();
        drop(exports);

        let mut scoped_dst = PaperCraftApp::default();
        assert!(finish_sticker_pack_import_from_picked(
            &mut scoped_dst,
            PickedOpenFile::Bytes {
                name: "Icons.pcraftstickers".to_string(),
                bytes: scoped_bytes,
            }
        ));
        assert_eq!(scoped_dst.session.prefs.saved_elements.len(), 1);
        assert_eq!(
            scoped_dst.session.prefs.saved_elements[0]
                .folder_path
                .as_deref(),
            Some("Icons")
        );
        assert_eq!(
            scoped_dst.session.prefs.sticker_folders,
            vec!["Icons".to_string()]
        );

        // Importing the full pack into an app currently filtered to "Existing" preserves "Icons" & Unfiled.
        let mut dst = PaperCraftApp::default();
        dst.session
            .execute("element.folderCreate", &json!({ "path": "Existing" }))
            .unwrap();
        dst.view.sticker_folder_filter = StickerFolderFilter::Folder("Existing".to_string());
        assert!(finish_sticker_pack_import_from_picked(
            &mut dst,
            PickedOpenFile::Bytes {
                name: "My_Stickers.pcraftstickers".to_string(),
                bytes: full_bytes,
            }
        ));
        assert_eq!(dst.view.sticker_folder_filter, StickerFolderFilter::All);
        assert_eq!(dst.session.prefs.saved_elements.len(), 2);
        assert_eq!(
            dst.session.prefs.saved_elements[0].folder_path.as_deref(),
            Some("Icons")
        );
        assert_eq!(dst.session.prefs.saved_elements[1].folder_path, None);
    }

    #[test]
    fn opening_notebook_from_home_and_returning_preserves_state() {
        let mut app = PaperCraftApp::default();
        assert_eq!(app.view.screen, AppScreen::Home);

        let _ = app.session.execute(
            "notebook.create",
            &json!({ "preset": "LectureCornell", "title": "Biology 101" }),
        );
        // Pretend we were back on Home with active notebook 0.
        let _ = app
            .session
            .execute("notebook.select", &json!({ "index": 0 }));
        app.view.screen = AppScreen::Home;

        open_notebook_in_editor(&mut app, 1);
        assert_eq!(app.view.screen, AppScreen::Editor);
        assert_eq!(app.session.active_notebook, 1);
        assert_eq!(app.session.doc.title, "Biology 101");
        assert!(app.view.fit_requested);
        assert_eq!(app.view.export_path_stem, "exports/Biology_101");

        return_to_home(&mut app);
        assert_eq!(app.view.screen, AppScreen::Home);
        assert_eq!(app.session.active_notebook, 1);
        assert_eq!(app.view.open_tabs.len(), 1);
    }

    #[test]
    fn opening_customization_modals_syncs_drafts_cleanly() {
        let mut app = PaperCraftApp::default();
        modal::open(&mut app, modal::ActiveModal::NotebookSettings);
        assert_eq!(
            app.view.active_modal,
            Some(modal::ActiveModal::NotebookSettings)
        );
        assert_eq!(app.view.notebook_title_draft, app.session.doc.title);
        assert_eq!(app.view.notebook_cover_draft, app.session.doc.cover);

        modal::open(&mut app, modal::ActiveModal::NewNotebook);
        modal::sync_new_notebook_from_preset(
            &mut app,
            papercraft_doc::NotebookPreset::MidnightSlate,
        );
        assert_eq!(
            app.view.new_notebook_preset,
            papercraft_doc::NotebookPreset::MidnightSlate
        );
        assert_eq!(
            app.view.new_notebook_color,
            papercraft_doc::PaperColor::DarkSlate
        );

        modal::close(&mut app);
        assert_eq!(app.view.active_modal, None);
    }

    #[test]
    fn export_path_helpers_normalize_stems_and_extensions() {
        assert_eq!(
            inspector::export_target_with_ext("exports/My_Notes.pdf", "png"),
            "exports/My_Notes.png"
        );
        assert_eq!(
            inspector::export_target_with_ext("   ", "pcraft"),
            "exports/Quick_Notes.pcraft"
        );
        assert_eq!(
            inspector::title_to_export_stem("Physics Lab - Term 1!"),
            "exports/Physics_Lab_Term_1"
        );
        assert_eq!(
            inspector::title_to_export_stem("   "),
            "exports/Quick_Notes"
        );
    }

    #[test]
    fn lateral_sidebars_keep_default_widths_and_ignore_border_drags() {
        let mut app = PaperCraftApp::default();
        open_notebook_in_editor(&mut app, 0);
        app.view.inspector_open = true;
        let ctx = egui::Context::default();
        let viewport = egui::vec2(1280.0, 800.0);

        let mut left_rect = egui::Rect::NOTHING;
        let mut right_rect = egui::Rect::NOTHING;
        let run_editor_frame = |ctx: &egui::Context,
                                app: &mut PaperCraftApp,
                                size: egui::Vec2,
                                time: f64,
                                events: Vec<egui::Event>| {
            let mut l_rect = egui::Rect::NOTHING;
            let mut r_rect = egui::Rect::NOTHING;
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                time: Some(time),
                events,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                toolbar::show(app, ui);
                l_rect = pages_sidebar::show_inner(app, ui).panel_rect;
                r_rect = inspector::show_inner(app, ui);
                canvas::show(app, ui);
            });
            let cursor = out.platform_output.cursor_icon;
            out.drop_without_applying_deltas();
            (l_rect, r_rect, cursor)
        };

        for idx in 0..2 {
            (left_rect, right_rect, _) =
                run_editor_frame(&ctx, &mut app, viewport, f64::from(idx) * 0.05, Vec::new());
        }
        assert!((left_rect.width() - pages_sidebar::DEFAULT_SIDEBAR_WIDTH).abs() <= 0.5);
        assert!((right_rect.width() - inspector::DEFAULT_INSPECTOR_WIDTH).abs() <= 0.5);

        // Attempt to hover and drag both inner panel boundaries outward and inward.
        let drag_attempts = [
            (left_rect.right(), left_rect.right() + 70.0),
            (left_rect.right(), left_rect.right() - 70.0),
            (right_rect.left(), right_rect.left() - 70.0),
            (right_rect.left(), right_rect.left() + 70.0),
        ];
        let mid_y = left_rect.center().y;
        let mut t = 0.2;
        for (start_x, end_x) in drag_attempts {
            let start = egui::pos2(start_x, mid_y);
            let mid = egui::pos2((start_x + end_x) * 0.5, mid_y);
            let end = egui::pos2(end_x, mid_y);
            let step_events = [
                vec![egui::Event::PointerMoved(start)],
                vec![
                    egui::Event::PointerMoved(start),
                    egui::Event::PointerButton {
                        pos: start,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                vec![egui::Event::PointerMoved(mid)],
                vec![egui::Event::PointerMoved(end)],
                vec![
                    egui::Event::PointerMoved(end),
                    egui::Event::PointerButton {
                        pos: end,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            ];
            for events in step_events {
                t += 0.05;
                let (l_rect, r_rect, cursor) =
                    run_editor_frame(&ctx, &mut app, viewport, t, events);
                assert!(
                    (l_rect.width() - pages_sidebar::DEFAULT_SIDEBAR_WIDTH).abs() <= 0.5,
                    "left sidebar resized to {} during drag {start_x}->{end_x}",
                    l_rect.width()
                );
                assert!(
                    (r_rect.width() - inspector::DEFAULT_INSPECTOR_WIDTH).abs() <= 0.5,
                    "right sidebar resized to {} during drag {start_x}->{end_x}",
                    r_rect.width()
                );
                assert!(
                    !matches!(
                        cursor,
                        egui::CursorIcon::ResizeHorizontal
                            | egui::CursorIcon::ResizeWest
                            | egui::CursorIcon::ResizeEast
                    ),
                    "unexpected resize cursor {cursor:?} during border interaction {start_x}->{end_x}"
                );
            }
        }

        // Narrow viewport narrower than combined default widths clamps both sidebars
        // without panicking or leaving full 280px panels overflowing the screen.
        let narrow_ctx = egui::Context::default();
        let (l_narrow, r_narrow, _) = run_editor_frame(
            &narrow_ctx,
            &mut app,
            egui::vec2(320.0, 560.0),
            0.1,
            Vec::new(),
        );
        assert!(l_narrow.width() < pages_sidebar::DEFAULT_SIDEBAR_WIDTH);
        assert!(r_narrow.width() < inspector::DEFAULT_INSPECTOR_WIDTH);
        assert!(l_narrow.width() <= 320.0);
        assert!(r_narrow.width() <= 320.0);
    }

    #[test]
    fn home_pages_and_settings_sidebars_keep_expected_widths_and_adapt_responsively() {
        let mut app = PaperCraftApp::default();
        app.view.inspector_open = true;
        let ctx = egui::Context::default();

        // 1. On desktop Home (1280x800), left Library sidebar uses STANDARD_SIDEBAR_WIDTH (280px)
        //    while the right Settings drawer keeps its wider DEFAULT_INSPECTOR_WIDTH (372px).
        let mut home_left = egui::Rect::NOTHING;
        let mut home_right = egui::Rect::NOTHING;
        for f in 0..3 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(f as f64 * 0.08 + 0.1),
                predicted_dt: 0.08,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                let home_m = home::show_inner(&mut app, ui);
                home_left = home_m.sidebar_rect.expect("Home sidebar must be visible");
            });
            out.drop_without_applying_deltas();
        }
        // Verify right Profile drawer width on Home separately via direct panel render at 1280x800.
        let right_ctx = egui::Context::default();
        for f in 0..3 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(f as f64 * 0.08 + 0.1),
                predicted_dt: 0.08,
                ..Default::default()
            };
            let out = right_ctx.run_ui(raw, |ui| {
                theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                home_right = inspector::show_inner(&mut app, ui);
            });
            out.drop_without_applying_deltas();
        }
        assert!((home_left.width() - STANDARD_SIDEBAR_WIDTH).abs() <= 0.5);
        assert!((home_right.width() - inspector::DEFAULT_INSPECTOR_WIDTH).abs() <= 0.5);

        // 2. Opening a notebook in Editor keeps Library/Pages matched at 280px and Settings at 372px.
        open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.view.pages_sidebar_open = true;
        app.view.inspector_open = true;

        let ed_ctx = egui::Context::default();
        let mut ed_left = egui::Rect::NOTHING;
        let mut ed_right = egui::Rect::NOTHING;
        for f in 0..4 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(f as f64 * 0.08 + 0.1),
                predicted_dt: 0.08,
                ..Default::default()
            };
            let out = ed_ctx.run_ui(raw, |ui| {
                theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                toolbar::show_inner(&mut app, ui);
                ed_left = pages_sidebar::show_inner(&mut app, ui).panel_rect;
                ed_right = inspector::show_inner(&mut app, ui);
                canvas::show(&mut app, ui);
            });
            out.drop_without_applying_deltas();
        }
        assert!((ed_left.width() - home_left.width()).abs() <= 0.5);
        assert!((ed_right.width() - home_right.width()).abs() <= 0.5);

        // 3. On a narrow 600px Editor viewport with both panels open, both shrink equally and keep >= 180px canvas.
        let narrow_ctx = egui::Context::default();
        let mut n_left = egui::Rect::NOTHING;
        let mut n_right = egui::Rect::NOTHING;
        for f in 0..4 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 700.0),
                )),
                time: Some(f as f64 * 0.08 + 0.1),
                predicted_dt: 0.08,
                ..Default::default()
            };
            let out = narrow_ctx.run_ui(raw, |ui| {
                theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                toolbar::show_inner(&mut app, ui);
                n_left = pages_sidebar::show_inner(&mut app, ui).panel_rect;
                n_right = inspector::show_inner(&mut app, ui);
                canvas::show(&mut app, ui);
            });
            out.drop_without_applying_deltas();
        }
        assert!((n_left.width() - n_right.width()).abs() <= 0.5);
        assert!((n_left.width() - 210.0).abs() <= 0.5);
        let canvas_w = 600.0 - n_left.width() - n_right.width();
        assert!(
            canvas_w >= 179.0,
            "expected >= 180px canvas, got {canvas_w}"
        );

        // 4. On a compact viewport (< DUAL_SIDEBAR_MIN_VIEWPORT), keyboard toggle opens one drawer and closes the other.
        app.view.pages_sidebar_open = true;
        app.view.inspector_open = false;
        let compact_ctx = egui::Context::default();
        let raw_s = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(600.0, 700.0),
            )),
            events: vec![egui::Event::Key {
                key: egui::Key::S,
                physical_key: Some(egui::Key::S),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let out = compact_ctx.run_ui(raw_s, |ui| app.show_ui(ui));
        out.drop_without_applying_deltas();
        assert!(app.view.inspector_open);
        assert!(!app.view.pages_sidebar_open);
    }

    #[test]
    fn screen_switch_dissolves_smoothly_between_home_and_editor() {
        let mut app = PaperCraftApp::default();
        let ctx = egui::Context::default();
        let viewport = egui::vec2(1280.0, 800.0);
        let run_step = |ctx: &egui::Context, app: &mut PaperCraftApp, t: f64| {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(t),
                predicted_dt: 0.025,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            let repaints = !out.viewport_output.is_empty();
            out.drop_without_applying_deltas();
            repaints
        };

        // Initial Home frame settles cleanly with PaperCraft's standardized animation timing.
        run_step(&ctx, &mut app, 0.0);
        assert_eq!(app.view.motion.screen.rendered, AppScreen::Home);
        assert_eq!(app.view.motion.screen.phase, motion::ScreenPhase::Steady);
        let anim_time = ctx.style_of(ctx.theme()).animation_time;
        assert!((anim_time - motion::STANDARD_DURATION_S).abs() <= 1e-4);

        // Request switch to Editor -> target changes immediately while rendered dissolves out.
        open_notebook_in_editor(&mut app, 0);
        assert_eq!(app.view.screen, AppScreen::Editor);

        let mut t = 0.025;
        run_step(&ctx, &mut app, t);
        assert_eq!(app.view.motion.screen.rendered, AppScreen::Home);
        assert!(app.view.motion.screen.is_exiting());
        assert!(app.view.motion.screen.veil_alpha() > 0.0);

        for _ in 0..4 {
            t += 0.025;
            run_step(&ctx, &mut app, t);
        }
        assert_eq!(app.view.motion.screen.rendered, AppScreen::Editor);
        assert!(matches!(
            app.view.motion.screen.phase,
            motion::ScreenPhase::Entering { .. }
        ));

        for _ in 0..8 {
            t += 0.025;
            run_step(&ctx, &mut app, t);
        }
        assert_eq!(app.view.motion.screen.phase, motion::ScreenPhase::Steady);
        assert_eq!(app.view.motion.screen.veil_alpha(), 0.0);

        return_to_home(&mut app);
        t += 0.025;
        run_step(&ctx, &mut app, t);
        assert!(app.view.motion.screen.is_exiting());
        for _ in 0..12 {
            t += 0.025;
            run_step(&ctx, &mut app, t);
        }
        assert_eq!(app.view.motion.screen.rendered, AppScreen::Home);
        assert_eq!(app.view.motion.screen.phase, motion::ScreenPhase::Steady);
    }

    #[test]
    fn sidebars_collapse_and_expand_smoothly_across_intermediate_frames() {
        let mut app = PaperCraftApp::default();
        open_notebook_in_editor(&mut app, 0);
        app.view.inspector_open = true;
        let ctx = egui::Context::default();
        let viewport = egui::vec2(1280.0, 800.0);

        let run_panels = |ctx: &egui::Context, app: &mut PaperCraftApp, t: f64| {
            let mut l_rect = egui::Rect::NOTHING;
            let mut r_rect = egui::Rect::NOTHING;
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(t),
                predicted_dt: 0.04,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                toolbar::show(app, ui);
                l_rect = pages_sidebar::show_inner(app, ui).panel_rect;
                r_rect = inspector::show_inner(app, ui);
                canvas::show(app, ui);
            });
            out.drop_without_applying_deltas();
            (l_rect, r_rect)
        };

        let viewport_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, viewport);
        let vis_w = |r: egui::Rect| r.intersect(viewport_rect).width();

        let (l0, r0) = run_panels(&ctx, &mut app, 0.0);
        assert!(
            (vis_w(l0) - pages_sidebar::DEFAULT_SIDEBAR_WIDTH).abs() <= 0.5,
            "l0={l0:?} vis_w={}",
            vis_w(l0)
        );
        assert!(
            (vis_w(r0) - inspector::DEFAULT_INSPECTOR_WIDTH).abs() <= 0.5,
            "r0={r0:?} vis_w={} expected={}",
            vis_w(r0),
            inspector::DEFAULT_INSPECTOR_WIDTH
        );

        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;

        // First frames after closing show smooth intermediate slide rather than snapping to zero.
        let (l_mid, r_mid) = run_panels(&ctx, &mut app, 0.04);
        assert!(l_mid != egui::Rect::NOTHING);
        assert!(r_mid != egui::Rect::NOTHING);
        assert!(l_mid.left() < 0.0 && l_mid.right() > 0.0);
        assert!(r_mid.right() > viewport.x && r_mid.left() < viewport.x);
        assert!(vis_w(l_mid) > 0.0 && vis_w(l_mid) < pages_sidebar::DEFAULT_SIDEBAR_WIDTH);
        assert!(vis_w(r_mid) > 0.0 && vis_w(r_mid) < inspector::DEFAULT_INSPECTOR_WIDTH);

        let mut t = 0.04;
        for _ in 0..8 {
            t += 0.04;
            run_panels(&ctx, &mut app, t);
        }
        let (l_done, r_done) = run_panels(&ctx, &mut app, t + 0.04);
        assert_eq!(l_done, egui::Rect::NOTHING);
        assert_eq!(r_done, egui::Rect::NOTHING);

        // Opening again smoothly animates back through intermediate frames to full width.
        app.view.pages_sidebar_open = true;
        app.view.inspector_open = true;
        t += 0.08;
        let (l_open_mid, r_open_mid) = run_panels(&ctx, &mut app, t);
        assert!(
            vis_w(l_open_mid) > 0.0 && vis_w(l_open_mid) < pages_sidebar::DEFAULT_SIDEBAR_WIDTH
        );
        assert!(vis_w(r_open_mid) > 0.0 && vis_w(r_open_mid) < inspector::DEFAULT_INSPECTOR_WIDTH);

        for _ in 0..8 {
            t += 0.04;
            run_panels(&ctx, &mut app, t);
        }
        let (l_restored, r_restored) = run_panels(&ctx, &mut app, t + 0.04);
        assert!((vis_w(l_restored) - pages_sidebar::DEFAULT_SIDEBAR_WIDTH).abs() <= 0.5);
        assert!((vis_w(r_restored) - inspector::DEFAULT_INSPECTOR_WIDTH).abs() <= 0.5);
    }

    #[test]
    fn camera_fit_glide_and_page_turn_veil_run_smoothly_and_cancel_on_draw() {
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute("page.select", &json!({ "index": 0 }));
        open_notebook_in_editor(&mut app, 0);
        // Put screen directly in Editor steady state to test canvas camera & page transitions.
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);

        let ctx = egui::Context::default();
        let viewport = egui::vec2(1280.0, 800.0);
        let run_canvas =
            |ctx: &egui::Context, app: &mut PaperCraftApp, t: f64, events: Vec<egui::Event>| {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(t),
                    predicted_dt: 0.04,
                    events,
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
                out.drop_without_applying_deltas();
            };

        run_canvas(&ctx, &mut app, 0.0, Vec::new());
        let fitted_zoom = app.view.zoom;

        app.view.zoom = fitted_zoom * 2.0;
        app.view.motion.fit_glide_requested = true;
        run_canvas(&ctx, &mut app, 0.04, Vec::new());
        assert!(app.view.motion.camera_glide.is_some());
        assert!(app.view.zoom < fitted_zoom * 2.0 && app.view.zoom > fitted_zoom);

        let mut t = 0.04;
        for _ in 0..6 {
            t += 0.04;
            run_canvas(&ctx, &mut app, t, Vec::new());
        }
        assert!(app.view.motion.camera_glide.is_none());
        assert!((app.view.zoom - fitted_zoom).abs() <= 1e-3);

        // Manual pointer press on canvas immediately cancels an in-flight camera glide.
        app.view.zoom = fitted_zoom * 2.0;
        app.view.motion.fit_glide_requested = true;
        t += 0.04;
        run_canvas(&ctx, &mut app, t, Vec::new());
        assert!(app.view.motion.camera_glide.is_some());
        let press_pos = egui::pos2(640.0, 400.0);
        t += 0.04;
        run_canvas(
            &ctx,
            &mut app,
            t,
            vec![egui::Event::PointerButton {
                pos: press_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(app.view.motion.camera_glide.is_none());
        t += 0.04;
        run_canvas(
            &ctx,
            &mut app,
            t,
            vec![egui::Event::PointerButton {
                pos: press_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );

        // Page turn triggers subtle non-displacing veil reveal and clears smoothly.
        let _ = app.session.execute("page.select", &json!({ "index": 1 }));
        t += 0.04;
        run_canvas(&ctx, &mut app, t, Vec::new());
        assert!(app.view.motion.page_fade.veil_alpha() > 0.0);
        for _ in 0..5 {
            t += 0.04;
            run_canvas(&ctx, &mut app, t, Vec::new());
        }
        assert_eq!(app.view.motion.page_fade.veil_alpha(), 0.0);
    }

    #[test]
    fn image_file_picker_clipboard_paste_selection_and_delete_undo_flow() {
        let png = papercraft_raster::png_encode(4, 3, &[180u8; 4 * 3 * 4]).unwrap();
        let hook_png = png.clone();
        let clip_png = png;

        let hooks = PlatformHooks {
            pick_image_file: Some(Box::new(move || {
                Some(PickedOpenFile::Bytes {
                    name: "picked.png".to_string(),
                    bytes: hook_png.clone(),
                })
            })),
            clipboard_image: Some(Box::new(move || {
                Some(ClipboardImagePayload::EncodedBytes(clip_png.clone()))
            })),
            ..PlatformHooks::default()
        };

        let mut app = PaperCraftApp::new(Session::default(), hooks);
        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);

        // File picker hook inserts image, activates Select, and highlights Image(0).
        assert!(trigger_open_image_dialog(&mut app));
        assert_eq!(app.session.doc.images.len(), 1);
        assert_eq!(app.session.active_tool, papercraft_engine::ToolKind::Select);
        assert_eq!(app.view.selected_object, Some(SelectedObject::Image(0)));

        // Clipboard hook inserts a second image.
        assert!(trigger_paste_image(&mut app, &[]));
        assert_eq!(app.session.doc.images.len(), 2);
        assert_eq!(app.view.selected_object, Some(SelectedObject::Image(1)));

        // Direct egui::Event::PasteImage works even when no platform clipboard hook is present.
        app.hooks.clipboard_image = None;
        let color_img = std::sync::Arc::new(egui::ColorImage::from_rgba_unmultiplied(
            [2, 2],
            &[
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            ],
        ));
        assert!(trigger_paste_image(
            &mut app,
            &[egui::Event::PasteImage(color_img)],
        ));
        assert_eq!(app.session.doc.images.len(), 3);
        assert_eq!(app.view.selected_object, Some(SelectedObject::Image(2)));

        // Render full editor frame (toolbar, sidebar thumbnails, canvas) without panicking.
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            time: Some(0.05),
            predicted_dt: 0.016,
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
        out.drop_without_applying_deltas();

        // Delete removes selected image and Undo restores it.
        assert!(delete_selection(&mut app));
        assert_eq!(app.session.doc.images.len(), 2);
        assert!(app.session.execute("edit.undo", &json!({})).is_ok());
        assert_eq!(app.session.doc.images.len(), 3);
    }

    #[test]
    fn clipboard_text_svg_data_urls_and_local_paths_insert_as_images() {
        let mut app = PaperCraftApp::default();
        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);

        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="16" viewBox="0 0 32 16">
            <rect width="32" height="16" fill="#22cc88"/>
        </svg>"##;
        assert!(trigger_paste_on_page(
            &mut app,
            &[egui::Event::Paste(String::from_utf8_lossy(svg).to_string())],
        ));
        assert_eq!(app.session.doc.images.len(), 1);
        assert!(app.session.doc.texts.is_empty());

        let png =
            papercraft_raster::png_encode(4, 2, &[80u8, 160, 240, 255].repeat(4 * 2)).unwrap();
        let data_url = format!(
            "data:image/png;base64,{}",
            papercraft_doc::base64_encode_bytes(&png)
        );
        assert!(trigger_paste_on_page(
            &mut app,
            &[egui::Event::Paste(data_url)],
        ));
        assert_eq!(app.session.doc.images.len(), 2);
        assert!(app.session.doc.texts.is_empty());

        let local_path = std::env::temp_dir().join(format!(
            "papercraft-clipboard-paste-{}.svg",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&local_path);
        std::fs::write(&local_path, svg).unwrap();
        let path_text = local_path.to_string_lossy().to_string();
        assert!(trigger_paste_on_page(
            &mut app,
            &[egui::Event::Paste(path_text.clone())],
        ));
        assert_eq!(app.session.doc.images.len(), 3);
        assert!(app.session.doc.texts.is_empty());
        let _ = std::fs::remove_file(&local_path);

        assert!(trigger_paste_on_page(
            &mut app,
            &[egui::Event::Paste("Plain pasted note".to_string())],
        ));
        assert_eq!(app.session.doc.images.len(), 3);
        assert_eq!(app.session.doc.texts.len(), 1);
        assert_eq!(app.session.doc.texts[0].text, "Plain pasted note");
    }

    #[test]
    fn clipboard_paste_inserts_latex_and_mhchem_directly_as_inline_renderable_text_items() {
        let mut app = PaperCraftApp::default();
        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        open_notebook_in_editor(&mut app, 0);

        let bare = r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}";
        assert!(trigger_paste_on_page(
            &mut app,
            &[egui::Event::Paste(bare.to_string())],
        ));
        assert_eq!(app.view.active_modal, None);
        assert!(app.session.doc.images.is_empty());
        assert_eq!(app.session.doc.texts.len(), 1);
        assert_eq!(app.session.doc.texts[0].text, bare);
        assert!(
            papercraft_engine::layout_mixed_text_item(
                app.session.doc.width,
                &app.session.doc.texts[0],
                |c| c
            )
            .is_some(),
            "pasted bare LaTeX text item must compile immediately on page"
        );
        assert!(app.view.motion.math_render_reveal.is_some());

        assert!(trigger_paste_on_page(
            &mut app,
            &[egui::Event::Paste(r"\ce{2H2 + O2 -> 2H2O}".to_string())],
        ));
        assert_eq!(app.session.doc.texts.len(), 2);
        let chem_layout = papercraft_engine::layout_mixed_text_item(
            app.session.doc.width,
            &app.session.doc.texts[1],
            |c| c,
        )
        .expect("pasted mhchem formula must compile immediately");
        assert_eq!(chem_layout.math_count, 1);
        assert!(app.view.motion.math_render_reveal.is_some());

        for non_math in [
            "$100",
            r"C:\Users\alpha\notes.txt",
            "Regular pasted paragraph",
            r"Integrate using the formula \int_0^1 x dx",
        ] {
            assert!(trigger_paste_on_page(
                &mut app,
                &[egui::Event::Paste(non_math.to_string())],
            ));
            let last = app.session.doc.texts.last().unwrap();
            assert!(
                papercraft_engine::layout_mixed_text_item(app.session.doc.width, last, |c| c)
                    .is_none(),
                "non-math paste {non_math:?} must stay plain text"
            );
            assert!(app.view.motion.math_render_reveal.is_none());
        }
        assert!(app.session.doc.images.is_empty());
        assert_eq!(app.session.doc.texts.len(), 6);

        assert!(trigger_paste_on_page(
            &mut app,
            &[egui::Event::Paste(
                r"The value is \\( E = mc^2 \\) and \\( \\frac{a}{b} \\).".to_string()
            )],
        ));
        let inline_escaped = app.session.doc.texts.last().unwrap();
        assert_eq!(
            inline_escaped.text,
            r"The value is \( E = mc^2 \) and \( \\frac{a}{b} \)."
        );
        let inline_layout =
            papercraft_engine::layout_mixed_text_item(app.session.doc.width, inline_escaped, |c| c)
                .expect("double-escaped inline paste must compile cleanly");
        assert_eq!(inline_layout.math_count, 2);
        assert!(app.view.motion.math_render_reveal.is_some());
    }

    #[test]
    fn clipboard_paste_recognizes_mixed_prose_and_latex_immediately_on_text_items() {
        let mut app = PaperCraftApp::default();
        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        open_notebook_in_editor(&mut app, 0);

        let mixed = "Ao modelar o traço livre, cada ponto possui coordenadas $(x, y)$ e pressão $p \\in [0, 1]$:\n\n$$B(t) = (1 - t)^3 P_0 + t^3 P_3, \\quad t \\in [0, 1]$$\n\nEspessura $w(p) = w_{\\min} + p^\\gamma$, com $\\gamma \\approx 1.4$ e $\\sqrt{(x_2 - x_1)^2} < \\epsilon$.";
        assert!(trigger_paste_on_page(
            &mut app,
            &[egui::Event::Paste(mixed.to_string())],
        ));
        assert!(app.session.doc.images.is_empty());
        assert_eq!(app.session.doc.texts.len(), 1);
        let pasted_layout = papercraft_engine::layout_mixed_text_item(
            app.session.doc.width,
            &app.session.doc.texts[0],
            |c| c,
        )
        .expect("mixed prose + LaTeX paste should be immediately recognized for visual rendering");
        assert_eq!(pasted_layout.math_count, 6);

        assert!(trigger_paste_on_page(
            &mut app,
            &[egui::Event::Paste("O total é R$50 e $100.".to_string())],
        ));
        assert_eq!(app.session.doc.texts.len(), 2);
        assert!(
            papercraft_engine::layout_mixed_text_item(
                app.session.doc.width,
                &app.session.doc.texts[1],
                |c| c
            )
            .is_none(),
            "currency text must remain literal plain text"
        );
    }

    #[test]
    fn clipboard_svg_preserves_vector_bytes_across_paste_copy_and_zoomed_canvas_render() {
        let copied_slot = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let set_slot = std::sync::Arc::clone(&copied_slot);
        let get_slot = std::sync::Arc::clone(&copied_slot);

        let hooks = PlatformHooks {
            clipboard_text: Some(Box::new(move || {
                let s = get_slot.lock().ok()?.clone();
                (!s.is_empty()).then_some(s)
            })),
            set_clipboard_text: Some(Box::new(move |text| {
                if let Ok(mut guard) = set_slot.lock() {
                    *guard = text.to_string();
                }
            })),
            ..PlatformHooks::default()
        };

        let mut app = PaperCraftApp::new(Session::default(), hooks);
        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        open_notebook_in_editor(&mut app, 0);

        let complex_svg = concat!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 60 30\">",
            "<defs><linearGradient id=\"g0\"><stop offset=\"0%\" stop-color=\"#e76f51\"/>",
            "<stop offset=\"100%\" stop-color=\"#264653\"/></linearGradient></defs>",
            "<rect width=\"60\" height=\"30\" fill=\"url(#g0)\"/>",
            "<svg x=\"10\" y=\"5\" width=\"20\" height=\"20\" viewBox=\"0 0 10 10\">",
            "<circle cx=\"5\" cy=\"5\" r=\"4\" fill=\"#e9c46a\"/></svg></svg>",
        );
        assert!(trigger_paste_on_page(
            &mut app,
            &[egui::Event::Paste(complex_svg.to_string())],
        ));
        assert_eq!(app.session.doc.images.len(), 1);

        let ctx = egui::Context::default();
        app.view.selected_object = Some(SelectedObject::Image(0));
        app.view.selected_objects = vec![SelectedObject::Image(0)];
        assert!(copy_selection(&mut app, Some(&ctx), false));
        assert_eq!(copied_slot.lock().unwrap().as_str(), complex_svg);

        // Paste via OS clipboard hook (external SVG wins and preserves vector markup),
        // then clear OS clipboard and paste via internal clipboard.
        assert!(trigger_paste_on_page(&mut app, &[]));
        assert_eq!(app.session.doc.images.len(), 2);

        copied_slot.lock().unwrap().clear();
        assert!(trigger_paste_on_page(&mut app, &[]));
        assert_eq!(app.session.doc.images.len(), 3);
        for img in &app.session.doc.images {
            assert_eq!(img.svg_bytes.as_slice(), complex_svg.as_bytes());
            assert!(img.png_bytes.is_empty());
        }

        for (step, zoom) in [1.0f32, 16.0f32].into_iter().enumerate() {
            app.view.zoom = zoom;
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(0.05 + step as f64 * 0.05),
                predicted_dt: 0.016,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            out.drop_without_applying_deltas();
        }
        assert!(app.image_textures.contains_key(&0));
    }

    #[test]
    fn external_clipboard_image_wins_over_older_inapp_selection() {
        let png =
            papercraft_raster::png_encode(5, 3, &[20u8, 120, 220, 255].repeat(5 * 3)).unwrap();
        let external_png = png.clone();

        let mut app = PaperCraftApp::new(
            Session::default(),
            PlatformHooks {
                clipboard_image: Some(Box::new(move || {
                    Some(ClipboardImagePayload::EncodedBytes(external_png.clone()))
                })),
                ..PlatformHooks::default()
            },
        );
        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        open_notebook_in_editor(&mut app, 0);
        app.session
            .execute(
                "shape.insert",
                &json!({ "kind": "Rectangle", "x1": 100.0, "y1": 100.0, "x2": 220.0, "y2": 180.0 }),
            )
            .unwrap();
        app.view.selected_object = Some(SelectedObject::Shape(0));
        app.view.selected_objects = vec![SelectedObject::Shape(0)];
        assert!(copy_selection(&mut app, None, false));
        assert!(app.session.clipboard.is_some());

        // A newer OS clipboard image must beat the older in-app selection clipboard.
        assert!(trigger_paste_on_page(&mut app, &[]));
        assert_eq!(app.session.doc.images.len(), 1);
        assert_eq!(app.session.doc.shapes.len(), 1);

        // Once the external hook is gone, the still-valid in-app selection pastes normally.
        app.hooks.clipboard_image = None;
        assert!(trigger_paste_on_page(&mut app, &[]));
        assert_eq!(app.session.doc.images.len(), 1);
        assert_eq!(app.session.doc.shapes.len(), 2);
    }

    #[test]
    fn inserting_image_centers_at_active_camera_viewport_not_page_center() {
        let png = papercraft_raster::png_encode(120, 80, &[220u8; 120 * 80 * 4]).unwrap();
        let hook_png = png.clone();
        let clip_png = png.clone();

        let hooks = PlatformHooks {
            pick_image_file: Some(Box::new(move || {
                Some(PickedOpenFile::Bytes {
                    name: "picked.png".to_string(),
                    bytes: hook_png.clone(),
                })
            })),
            clipboard_image: Some(Box::new(move || {
                Some(ClipboardImagePayload::EncodedBytes(clip_png.clone()))
            })),
            ..PlatformHooks::default()
        };

        let mut app = PaperCraftApp::new(Session::default(), hooks);
        open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);

        let ctx = egui::Context::default();
        let viewport = egui::vec2(1280.0, 800.0);
        for frame in 0..3 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(f64::from(frame) * 0.08 + 0.08),
                predicted_dt: 0.08,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            out.drop_without_applying_deltas();
        }

        // Zoom in and pan so the camera center rests over the upper-left quadrant,
        // far away from the geometric page center (page_w * 0.5, page_h * 0.5).
        app.view.fit_requested = false;
        app.view.motion.camera_glide = None;
        app.view.zoom = 1.8;
        let canvas_rect = app.view.last_canvas_rect.expect("canvas rect recorded");
        let target_page = papercraft_geom::Point::new(220.0, 260.0);
        app.view.pan = [
            f64::from(canvas_rect.center().x) - target_page.x * 1.8,
            f64::from(canvas_rect.center().y) - target_page.y * 1.8,
        ];
        let expected_center = app.camera_center_page_point();
        assert!((expected_center.x - target_page.x).abs() < 1.0);
        assert!((expected_center.y - target_page.y).abs() < 1.0);

        let page_cx = f64::from(app.session.doc.width) * 0.5;
        let page_cy = f64::from(app.session.doc.height) * 0.5;

        // 1. File picker insertion centers at focused viewport.
        assert!(trigger_open_image_dialog(&mut app));
        let picked = &app.session.doc.images[0];
        let picked_center = picked.center();
        assert!(
            (picked_center.x - expected_center.x).abs() < 1.0
                && (picked_center.y - expected_center.y).abs() < 1.0,
            "expected picked image centered near camera {expected_center:?}, got {picked_center:?}"
        );
        assert!(
            (picked_center.x - page_cx).abs() > 100.0 && (picked_center.y - page_cy).abs() > 100.0,
            "picked image should not be placed at geometric page center ({page_cx}, {page_cy})"
        );

        // 2. Pan to lower-right quadrant and verify clipboard paste + dropped file follow focus.
        let target_page_2 = papercraft_geom::Point::new(980.0, 1340.0);
        app.view.zoom = 2.2;
        app.view.pan = [
            f64::from(canvas_rect.center().x) - target_page_2.x * 2.2,
            f64::from(canvas_rect.center().y) - target_page_2.y * 2.2,
        ];
        let expected_center_2 = app.camera_center_page_point();
        assert!(trigger_paste_image(&mut app, &[]));
        let pasted_center = app.session.doc.images[1].center();
        assert!(
            (pasted_center.x - expected_center_2.x).abs() < 1.0
                && (pasted_center.y - expected_center_2.y).abs() < 1.0,
            "expected pasted image centered near camera {expected_center_2:?}, got {pasted_center:?}"
        );

        // 3. Dropped image file follows active focus as well (on native synchronous drop path).
        #[cfg(not(target_arch = "wasm32"))]
        {
            #[derive(Debug)]
            struct TestDroppedFile {
                path: std::path::PathBuf,
                bytes: Vec<u8>,
            }
            impl egui::DroppedFile for TestDroppedFile {
                fn path(&self) -> &std::path::Path {
                    &self.path
                }
                fn bytes(&self) -> Result<Vec<u8>, String> {
                    Ok(self.bytes.clone())
                }
            }
            let dropped_file: egui::DroppedFileHandle = std::sync::Arc::new(TestDroppedFile {
                path: std::path::PathBuf::from("photo.png"),
                bytes: png,
            });
            let dropped_raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(0.4),
                predicted_dt: 0.08,
                dropped_files: vec![dropped_file],
                ..Default::default()
            };
            let out = ctx.run_ui(dropped_raw, |ui| app.show_ui(ui));
            out.drop_without_applying_deltas();
            assert_eq!(app.session.doc.images.len(), 3);
            let dropped_center = app.session.doc.images[2].center();
            assert!(
                (dropped_center.x - expected_center_2.x).abs() < 1.0
                    && (dropped_center.y - expected_center_2.y).abs() < 1.0,
                "expected dropped image centered near camera {expected_center_2:?}, got {dropped_center:?}"
            );
        }
        #[cfg(target_arch = "wasm32")]
        let _ = png;
    }

    #[test]
    fn pasting_external_text_and_formulas_centers_at_active_camera_viewport() {
        let mut app = PaperCraftApp::default();
        open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);

        let ctx = egui::Context::default();
        let viewport = egui::vec2(1280.0, 800.0);
        for frame in 0..3 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(f64::from(frame) * 0.08 + 0.08),
                predicted_dt: 0.08,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            out.drop_without_applying_deltas();
        }

        // Record a stale canvas click far from the active camera center to confirm it is ignored.
        app.view.last_canvas_page_pos = Some([680.0, 960.0]);
        app.view.fit_requested = false;
        app.view.motion.camera_glide = None;
        app.view.zoom = 1.8;
        let canvas_rect = app.view.last_canvas_rect.expect("canvas rect recorded");
        let target_page = papercraft_geom::Point::new(220.0, 260.0);
        app.view.pan = [
            f64::from(canvas_rect.center().x) - target_page.x * 1.8,
            f64::from(canvas_rect.center().y) - target_page.y * 1.8,
        ];
        let expected_center = app.camera_center_page_point();
        assert!((expected_center.x - target_page.x).abs() < 1.0);
        assert!((expected_center.y - target_page.y).abs() < 1.0);

        let page_cx = f64::from(app.session.doc.width) * 0.5;
        let page_cy = f64::from(app.session.doc.height) * 0.5;

        for payload in [
            r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}",
            r"\ce{2H2 + O2 -> 2H2O}",
            "Centered external note",
        ] {
            assert!(trigger_paste_on_page(
                &mut app,
                &[egui::Event::Paste(payload.to_string())],
            ));
            let item = app.session.doc.texts.last().expect("pasted text item");
            let (w, h) = papercraft_engine::measure_text_item_size(app.session.doc.width, item);
            let box_w = item.max_width.map_or(w, |mw| f64::from(mw).max(w));
            let cx = item.x + box_w * 0.5;
            let cy = item.y + h * 0.5;
            assert!(
                (cx - expected_center.x).abs() <= 4.0 && (cy - expected_center.y).abs() <= 4.0,
                "expected pasted item centered near camera {expected_center:?}, got ({cx}, {cy}) for {payload:?}"
            );
            assert!(
                (cx - 680.0).abs() > 100.0 && (cy - 960.0).abs() > 100.0,
                "external paste must not jump to stale last_canvas_page_pos"
            );
            assert!(
                (cx - page_cx).abs() > 100.0 && (cy - page_cy).abs() > 100.0,
                "external paste must not sit at geometric page center ({page_cx}, {page_cy})"
            );
        }

        // Pan to the lower-right quadrant at zoom 2.0 and paste a long external paragraph.
        let target_page_2 = papercraft_geom::Point::new(980.0, 1340.0);
        app.view.zoom = 2.0;
        app.view.pan = [
            f64::from(canvas_rect.center().x) - target_page_2.x * 2.0,
            f64::from(canvas_rect.center().y) - target_page_2.y * 2.0,
        ];
        let expected_center_2 = app.camera_center_page_point();
        let long_para = "This external pasted paragraph is intentionally long enough to wrap neatly inside the focused camera viewport across multiple lines cleanly.";
        assert!(trigger_paste_on_page(
            &mut app,
            &[egui::Event::Paste(long_para.to_string())],
        ));
        let wrapped = app
            .session
            .doc
            .texts
            .last()
            .expect("wrapped pasted paragraph");
        assert!(
            wrapped.max_width.is_some(),
            "long external paste should wrap within viewport width"
        );
        let (w, h) = papercraft_engine::measure_text_item_size(app.session.doc.width, wrapped);
        let box_w = wrapped.max_width.map_or(w, |mw| f64::from(mw).max(w));
        let cx2 = wrapped.x + box_w * 0.5;
        let cy2 = wrapped.y + h * 0.5;
        assert!(
            (cx2 - expected_center_2.x).abs() <= 4.0 && (cy2 - expected_center_2.y).abs() <= 4.0,
            "expected wrapped paste centered near {expected_center_2:?}, got ({cx2}, {cy2})"
        );
    }

    #[test]
    fn page_text_copy_paste_link_recognition_and_dock_link_flow() {
        let copied_slot = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let opened_slot = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let set_slot = std::sync::Arc::clone(&copied_slot);
        let get_slot = std::sync::Arc::clone(&copied_slot);
        let url_slot = std::sync::Arc::clone(&opened_slot);

        let hooks = PlatformHooks {
            clipboard_text: Some(Box::new(move || {
                let s = get_slot.lock().ok()?.clone();
                (!s.is_empty()).then_some(s)
            })),
            set_clipboard_text: Some(Box::new(move |text| {
                if let Ok(mut guard) = set_slot.lock() {
                    *guard = text.to_string();
                }
            })),
            open_url: Some(Box::new(move |url| {
                if let Ok(mut guard) = url_slot.lock() {
                    guard.push(url.to_string());
                }
            })),
            ..PlatformHooks::default()
        };

        let mut app = PaperCraftApp::new(Session::default(), hooks);
        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);

        // 1. Direct Event::Paste onto the page creates a TextItem and recognizes inline URLs.
        assert!(trigger_paste_on_page(
            &mut app,
            &[egui::Event::Paste(
                "Visit www.rust-lang.org today".to_string()
            )],
        ));
        assert_eq!(app.session.doc.texts.len(), 1);
        assert_eq!(app.view.selected_object, Some(SelectedObject::Text(0)));
        assert_eq!(
            app.session.doc.texts[0].primary_link_url().as_deref(),
            Some("https://www.rust-lang.org")
        );

        // 2. Attach an explicit link URL via text.update (as the floating text dock Link button does).
        app.session
            .execute(
                "text.update",
                &json!({ "index": 0, "text": "Rust Documentation", "link_url": "docs.rs/egui" }),
            )
            .unwrap();
        assert_eq!(
            app.session.doc.texts[0].link_url.as_deref(),
            Some("https://docs.rs/egui")
        );

        // 3. Copy selected text item (Ctrl+C) and paste via OS clipboard hook (Ctrl+V).
        let ctx = egui::Context::default();
        assert!(copy_selection(&mut app, Some(&ctx), false));
        assert_eq!(copied_slot.lock().unwrap().as_str(), "Rust Documentation");
        assert!(trigger_paste_on_page(&mut app, &[]));
        assert_eq!(app.session.doc.texts.len(), 2);
        assert_eq!(app.view.selected_object, Some(SelectedObject::Text(1)));
        assert_eq!(
            app.session.doc.texts[1].link_url.as_deref(),
            Some("https://docs.rs/egui")
        );
        assert!((app.session.doc.texts[1].x - app.session.doc.texts[0].x - 28.0).abs() < 1e-6);

        // 4. Open link dispatches sanitized URL to platform hook and renders full UI with link dock open.
        app.view.text_link_editor_open = true;
        app.view.text_link_input = "https://docs.rs/egui".to_string();
        assert!(open_external_url(&mut app, &ctx, "docs.rs/egui"));
        assert_eq!(
            opened_slot.lock().unwrap().as_slice(),
            &["https://docs.rs/egui".to_string()]
        );

        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            time: Some(0.05),
            predicted_dt: 0.016,
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
        out.drop_without_applying_deltas();
    }

    fn minimal_two_page_ui_pdf() -> Vec<u8> {
        let objects = [
            b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".as_slice(),
            b"2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n".as_slice(),
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Resources << >> >>\nendobj\n".as_slice(),
            b"4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200] /Resources << >> >>\nendobj\n".as_slice(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = vec![0usize];
        for obj in objects {
            offsets.push(pdf.len());
            pdf.extend_from_slice(obj);
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for off in &offsets[1..] {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdf_import_ui_workflow_renders_home_editor_sidebar_settings_and_errors() {
        let valid_pdf = minimal_two_page_ui_pdf();
        let valid_clone = valid_pdf.clone();
        let return_invalid = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let invalid_flag = std::sync::Arc::clone(&return_invalid);

        let hooks = PlatformHooks {
            pick_open_file: Some(Box::new(move |kind| {
                assert_eq!(kind, FileDialogKind::Pdf);
                if invalid_flag.load(std::sync::atomic::Ordering::Relaxed) {
                    Some(PickedOpenFile::Bytes {
                        name: "broken.pdf".to_string(),
                        bytes: b"not a valid pdf".to_vec(),
                    })
                } else {
                    Some(PickedOpenFile::Bytes {
                        name: "Syllabus.pdf".to_string(),
                        bytes: valid_clone.clone(),
                    })
                }
            })),
            ..PlatformHooks::default()
        };

        let mut app = PaperCraftApp::new(Session::default(), hooks);
        assert!(app.trigger_import_pdf_dialog(PdfImportTarget::NewNotebook));
        assert_eq!(app.view.screen, AppScreen::Editor);
        assert_eq!(app.session.doc.title, "Syllabus");
        assert_eq!(app.session.doc.page_count(), 2);
        assert!(app.session.doc.pdf_backdrop.is_some());
        assert_eq!(app.view.pdf_import_error, None);

        // Dark theme + auto-contrast must keep ink context un-inverted on white PDF sheets.
        app.session.prefs.theme = papercraft_doc::UiTheme::Dark;
        app.session.prefs.auto_contrast_with_theme = true;
        assert_eq!(
            effective_doc_ink_context(&app),
            (false, papercraft_doc::PaperColor::PureWhite)
        );

        let ctx = egui::Context::default();
        let run_frame = |ctx: &egui::Context, app: &mut PaperCraftApp, t: f64| {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(t),
                predicted_dt: 0.016,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            out.drop_without_applying_deltas();
        };

        // Render Editor + Sidebar + Settings -> System tab + NotebookSettings modal without panicking.
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::System;
        run_frame(&ctx, &mut app, 0.05);
        modal::open(&mut app, modal::ActiveModal::NotebookSettings);
        run_frame(&ctx, &mut app, 0.10);
        modal::close(&mut app);

        // Return Home and render library cards with PDF backdrop showcase cleanly.
        return_to_home(&mut app);
        assert_eq!(app.view.screen, AppScreen::Home);
        run_frame(&ctx, &mut app, 0.25);

        // Insert PDF pages into an existing notebook via InsertIntoActive target.
        open_notebook_in_editor(&mut app, 0);
        assert!(app.trigger_import_pdf_dialog(PdfImportTarget::InsertIntoActive));
        assert_eq!(app.session.doc.page_count(), 3);

        // Invalid PDF populates dismissible UI error without crashing.
        return_invalid.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(!app.trigger_import_pdf_dialog(PdfImportTarget::InsertIntoActive));
        assert!(app.view.pdf_import_error.is_some());
        run_frame(&ctx, &mut app, 0.45);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn async_pdf_import_and_background_render_keep_ui_responsive() {
        let valid_pdf = minimal_two_page_ui_pdf();
        let temp_path =
            std::env::temp_dir().join(format!("papercraft_async_ui_{}.pdf", std::process::id()));
        struct RemoveOnDrop(PathBuf);
        impl Drop for RemoveOnDrop {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        std::fs::write(&temp_path, &valid_pdf).unwrap();
        let _cleanup = RemoveOnDrop(temp_path.clone());

        let path_for_hook = temp_path.clone();
        let hooks = PlatformHooks {
            pick_open_file: Some(Box::new(move |kind| {
                assert_eq!(kind, FileDialogKind::Pdf);
                Some(PickedOpenFile::Path(path_for_hook.clone()))
            })),
            ..PlatformHooks::default()
        };

        let mut app = PaperCraftApp::new(Session::default(), hooks);
        let ctx = egui::Context::default();
        let run_frame = |ctx: &egui::Context, app: &mut PaperCraftApp, t: f64| {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(t),
                predicted_dt: 0.016,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            out.drop_without_applying_deltas();
        };

        // Frame 0 initializes `last_ctx` so subsequent Path import runs off the UI thread.
        run_frame(&ctx, &mut app, 0.01);
        assert!(app.trigger_import_pdf_dialog(PdfImportTarget::NewNotebook));

        let start = std::time::Instant::now();
        let mut t = 0.05;
        while app.view.pdf_import_in_flight.is_some()
            && start.elapsed() < std::time::Duration::from_secs(5)
        {
            std::thread::sleep(std::time::Duration::from_millis(10));
            run_frame(&ctx, &mut app, t);
            t += 0.02;
        }
        assert_eq!(app.view.pdf_import_in_flight, None);
        assert_eq!(app.view.pdf_import_error, None);
        assert_eq!(app.view.screen, AppScreen::Editor);
        assert_eq!(app.session.doc.page_count(), 2);

        // Pump a few frames so background PDF renderer finishes page 0 and thumbnails cleanly.
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(15));
            run_frame(&ctx, &mut app, t);
            t += 0.02;
        }
    }

    #[test]
    fn app_scale_syncs_bidirectionally_with_ctrl_zoom_shortcuts_and_editor_settings() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute("theme.set", &json!({ "ui_scale": 1.25 }))
            .unwrap();
        let ctx = egui::Context::default();

        let run_step = |ctx: &egui::Context,
                        app: &mut PaperCraftApp,
                        t: f64,
                        events: Vec<egui::Event>|
         -> String {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 1300.0),
                )),
                time: Some(t),
                predicted_dt: 0.02,
                events,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            let mut texts = String::new();
            fn collect(shape: &egui::Shape, out: &mut String) {
                match shape {
                    egui::Shape::Text(text) => {
                        out.push_str(text.galley.text());
                        out.push('\n');
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            collect(item, out);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &out.shapes {
                collect(&clipped.shape, &mut texts);
            }
            out.drop_without_applying_deltas();
            texts
        };

        // Frame 1 applies persisted ui_scale (1.25) to egui context zoom factor.
        run_step(&ctx, &mut app, 0.02, Vec::new());
        run_step(&ctx, &mut app, 0.04, Vec::new());
        assert!((ctx.zoom_factor() - 1.25).abs() < 1e-4);

        // Pressing S on Home does not open Settings (Settings is Editor-only).
        run_step(
            &ctx,
            &mut app,
            0.06,
            vec![egui::Event::Key {
                key: egui::Key::S,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!app.view.inspector_open);

        // Opening a notebook in Editor lets S open Settings, where Appearance shows live scale (125%).
        open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        run_step(&ctx, &mut app, 0.08, Vec::new());
        run_step(
            &ctx,
            &mut app,
            0.10,
            vec![egui::Event::Key {
                key: egui::Key::S,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(app.view.inspector_open);
        app.view.settings_tab = SettingsTab::Appearance;
        let editor_texts = run_step(&ctx, &mut app, 0.25, Vec::new());
        assert!(editor_texts.contains("App Scale"));
        assert!(editor_texts.contains("125%"));

        // Ctrl + = increases zoom via egui's built-in shortcut and syncs back into prefs & sidebar UI.
        run_step(
            &ctx,
            &mut app,
            0.30,
            vec![egui::Event::Key {
                key: egui::Key::Equals,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }],
        );
        let zoomed_in_texts = run_step(&ctx, &mut app, 0.34, Vec::new());
        assert!((ctx.zoom_factor() - 1.4).abs() < 1e-4);
        assert!((app.session.prefs.ui_scale - 1.4).abs() < 1e-4);
        assert!(zoomed_in_texts.contains("140%"));

        // Ctrl + - decreases zoom and syncs back into prefs & sidebar UI.
        run_step(
            &ctx,
            &mut app,
            0.38,
            vec![egui::Event::Key {
                key: egui::Key::Minus,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }],
        );
        let zoomed_out_texts = run_step(&ctx, &mut app, 0.42, Vec::new());
        assert!((ctx.zoom_factor() - 1.3).abs() < 1e-4);
        assert!((app.session.prefs.ui_scale - 1.3).abs() < 1e-4);
        assert!(zoomed_out_texts.contains("130%"));

        // Ctrl + 0 resets zoom to 100%.
        run_step(
            &ctx,
            &mut app,
            0.46,
            vec![egui::Event::Key {
                key: egui::Key::Num0,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }],
        );
        let reset_texts = run_step(&ctx, &mut app, 0.50, Vec::new());
        assert!((ctx.zoom_factor() - 1.0).abs() < 1e-4);
        assert!((app.session.prefs.ui_scale - 1.0).abs() < 1e-4);
        assert!(reset_texts.contains("100%"));

        // Changing ui_scale via theme.set updates egui context zoom factor in Editor too.
        open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.session
            .execute("theme.set", &json!({ "ui_scale": 1.5 }))
            .unwrap();
        run_step(&ctx, &mut app, 0.54, Vec::new());
        run_step(&ctx, &mut app, 0.56, Vec::new());
        assert!((ctx.zoom_factor() - 1.5).abs() < 1e-4);
    }

    #[test]
    fn ctrl_c_shortcut_on_selected_text_does_not_deadlock() {
        let copied_slot = Arc::new(std::sync::Mutex::new(String::new()));
        let set_slot = Arc::clone(&copied_slot);

        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let hooks = PlatformHooks {
                set_clipboard_text: Some(Box::new(move |text| {
                    if let Ok(mut guard) = set_slot.lock() {
                        *guard = text.to_string();
                    }
                })),
                ..PlatformHooks::default()
            };

            let mut app = PaperCraftApp::new(Session::default(), hooks);
            app.session
                .execute(
                    "text.insert",
                    &json!({ "text": "Selected note", "x": 120.0, "y": 140.0 }),
                )
                .unwrap();
            app.view.screen = AppScreen::Editor;
            app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
            app.view.selected_object = Some(SelectedObject::Text(0));

            let ctx = egui::Context::default();
            let raw_init = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(0.02),
                predicted_dt: 0.016,
                ..Default::default()
            };
            let out_init = ctx.run_ui(raw_init, |ui| app.show_ui(ui));
            out_init.drop_without_applying_deltas();

            let raw_copy = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(0.05),
                predicted_dt: 0.016,
                events: vec![
                    egui::Event::ModifiersChanged(egui::Modifiers::COMMAND),
                    egui::Event::Key {
                        key: egui::Key::C,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::COMMAND,
                    },
                ],
                ..Default::default()
            };
            let out = ctx.run_ui(raw_copy, |ui| app.show_ui(ui));
            let has_copy_cmd =
                out.platform_output.commands.iter().any(
                    |cmd| matches!(cmd, egui::OutputCommand::CopyText(s) if s == "Selected note"),
                );
            out.drop_without_applying_deltas();
            let _ = tx.send(has_copy_cmd);
        });

        let has_copy_cmd = rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("Ctrl+C shortcut deadlocked inside ContextImpl RwLock");
        assert!(has_copy_cmd);
        assert_eq!(copied_slot.lock().unwrap().as_str(), "Selected note");
    }

    #[test]
    fn ctrl_x_shortcut_on_selected_text_cuts_without_deadlocking() {
        let copied_slot = Arc::new(std::sync::Mutex::new(String::new()));
        let set_slot = Arc::clone(&copied_slot);

        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let hooks = PlatformHooks {
                set_clipboard_text: Some(Box::new(move |text| {
                    if let Ok(mut guard) = set_slot.lock() {
                        *guard = text.to_string();
                    }
                })),
                ..PlatformHooks::default()
            };

            let mut app = PaperCraftApp::new(Session::default(), hooks);
            app.session
                .execute(
                    "text.insert",
                    &json!({ "text": "Cut note", "x": 120.0, "y": 140.0 }),
                )
                .unwrap();
            app.view.screen = AppScreen::Editor;
            app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
            app.view.selected_object = Some(SelectedObject::Text(0));

            let ctx = egui::Context::default();
            let out_init = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(0.02),
                    predicted_dt: 0.016,
                    ..Default::default()
                },
                |ui| app.show_ui(ui),
            );
            out_init.drop_without_applying_deltas();

            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(0.05),
                    predicted_dt: 0.016,
                    events: vec![
                        egui::Event::ModifiersChanged(egui::Modifiers::COMMAND),
                        egui::Event::Key {
                            key: egui::Key::X,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::COMMAND,
                        },
                    ],
                    ..Default::default()
                },
                |ui| app.show_ui(ui),
            );
            let has_copy_cmd = out
                .platform_output
                .commands
                .iter()
                .any(|cmd| matches!(cmd, egui::OutputCommand::CopyText(s) if s == "Cut note"));
            out.drop_without_applying_deltas();
            let _ = tx.send((has_copy_cmd, app.session.doc.texts.len()));
        });

        let (has_copy_cmd, remaining_texts) = rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("Ctrl+X shortcut deadlocked inside ContextImpl RwLock");
        assert!(has_copy_cmd);
        assert_eq!(remaining_texts, 0);
        assert_eq!(copied_slot.lock().unwrap().as_str(), "Cut note");
    }

    #[test]
    fn web_storage_delta_hooks_and_alert_banners_render_and_retry_cleanly() {
        fn run_banner_frame(
            ctx: &egui::Context,
            app: &mut PaperCraftApp,
            time: f64,
            events: Vec<egui::Event>,
        ) -> (String, Option<egui::Pos2>) {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(time),
                    predicted_dt: 0.016,
                    events,
                    ..Default::default()
                },
                |ui| app.show_ui(ui),
            );
            let mut txt = String::new();
            let mut retry_pos = None;
            fn visit_shape(
                s: &egui::Shape,
                out_str: &mut String,
                retry_pos: &mut Option<egui::Pos2>,
            ) {
                match s {
                    egui::Shape::Text(t) => {
                        let label = t.galley.text();
                        out_str.push_str(label);
                        out_str.push('\n');
                        if label == "Retry" {
                            *retry_pos =
                                Some(egui::Rect::from_min_size(t.pos, t.galley.size()).center());
                        }
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit_shape(item, out_str, retry_pos);
                        }
                    }
                    _ => {}
                }
            }
            for cs in &out.shapes {
                visit_shape(&cs.shape, &mut txt, &mut retry_pos);
            }
            out.drop_without_applying_deltas();
            (txt, retry_pos)
        }

        let flushed = Arc::new(std::sync::Mutex::new(Vec::new()));
        let flushed_cb = Arc::clone(&flushed);
        let retried = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let retried_cb = Arc::clone(&retried);
        let pending_events = Arc::new(std::sync::Mutex::new(vec![WebStorageEvent::Status(
            WebStorageStatus {
                backend: WebStorageBackend::IndexedDb,
                persisted: Some(false),
                usage_bytes: Some(85 * 1024 * 1024),
                quota_bytes: Some(100 * 1024 * 1024),
                in_flight: false,
                has_unsaved_error: false,
                quota_exceeded: false,
                last_error: None,
                other_tab_active: false,
                cross_tab_syncing: false,
                cross_tab_error: None,
                ..WebStorageStatus::default()
            },
        )]));
        let poll_events = Arc::clone(&pending_events);

        let hooks = PlatformHooks {
            flush_web_storage_delta: Some(Box::new(move |delta| {
                if let Ok(mut guard) = flushed_cb.lock() {
                    guard.push(delta);
                }
            })),
            poll_web_storage_events: Some(Box::new(move || {
                if let Ok(mut guard) = poll_events.lock() {
                    std::mem::take(&mut *guard)
                } else {
                    Vec::new()
                }
            })),
            retry_web_storage_write: Some(Box::new(move || {
                retried_cb.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            })),
            ..PlatformHooks::default()
        };

        let mut session = Session::open_web_storage(None);
        session
            .complete_first_access_nickname("BannerUser")
            .unwrap();
        let mut app = PaperCraftApp::new(session, hooks);
        let ctx = egui::Context::default();
        let mut time = 0.02;
        let _ = run_banner_frame(&ctx, &mut app, time, Vec::new());
        time += 0.04;
        let (low_texts, _) = run_banner_frame(&ctx, &mut app, time, Vec::new());
        assert!(low_texts.contains("Browser storage is running low"));
        assert!(!flushed.lock().unwrap().is_empty());

        if let Ok(mut guard) = pending_events.lock() {
            guard.push(WebStorageEvent::Status(WebStorageStatus {
                backend: WebStorageBackend::IndexedDb,
                persisted: Some(false),
                usage_bytes: Some(100 * 1024 * 1024),
                quota_bytes: Some(100 * 1024 * 1024),
                in_flight: false,
                has_unsaved_error: true,
                quota_exceeded: true,
                last_error: Some("QuotaExceededError".to_string()),
                other_tab_active: false,
                cross_tab_syncing: false,
                cross_tab_error: None,
                ..WebStorageStatus::default()
            }));
        }
        time += 0.04;
        let _ = run_banner_frame(&ctx, &mut app, time, Vec::new());
        time += 0.04;
        let (err_text, retry_pos) = run_banner_frame(&ctx, &mut app, time, Vec::new());
        assert!(err_text.contains("browser storage is full"));
        let retry_center = retry_pos.expect("Retry button should render on save error");
        for pressed in [true, false] {
            time += 0.02;
            let _ = run_banner_frame(
                &ctx,
                &mut app,
                time,
                vec![
                    egui::Event::PointerMoved(retry_center),
                    egui::Event::PointerButton {
                        pos: retry_center,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(retried.load(std::sync::atomic::Ordering::Relaxed), 1);

        // Normal multi-tab activity syncs silently without any reload warning banner.
        if let Ok(mut guard) = pending_events.lock() {
            guard.push(WebStorageEvent::Status(WebStorageStatus {
                backend: WebStorageBackend::IndexedDb,
                persisted: Some(true),
                usage_bytes: Some(1024 * 1024),
                quota_bytes: Some(1024 * 1024 * 1024),
                in_flight: false,
                has_unsaved_error: false,
                quota_exceeded: false,
                last_error: None,
                other_tab_active: true,
                cross_tab_syncing: true,
                cross_tab_error: None,
                ..WebStorageStatus::default()
            }));
        }
        time += 0.04;
        let _ = run_banner_frame(&ctx, &mut app, time, Vec::new());
        time += 0.04;
        let (silent_texts, _) = run_banner_frame(&ctx, &mut app, time, Vec::new());
        assert!(!silent_texts.contains("Another PaperCraft tab saved newer changes"));
        assert!(!silent_texts.contains("Close extra tabs"));

        // Cross-tab error banner renders when live cross-tab sync reports an error.
        if let Ok(mut guard) = pending_events.lock() {
            guard.push(WebStorageEvent::Status(WebStorageStatus {
                backend: WebStorageBackend::IndexedDb,
                persisted: Some(true),
                usage_bytes: Some(1024 * 1024),
                quota_bytes: Some(1024 * 1024 * 1024),
                in_flight: false,
                has_unsaved_error: false,
                quota_exceeded: false,
                last_error: None,
                other_tab_active: true,
                cross_tab_syncing: false,
                cross_tab_error: Some("IndexedDB lock timeout".to_string()),
                ..WebStorageStatus::default()
            }));
        }
        time += 0.04;
        let _ = run_banner_frame(&ctx, &mut app, time, Vec::new());
        time += 0.04;
        let (multi_texts, _) = run_banner_frame(&ctx, &mut app, time, Vec::new());
        assert!(multi_texts.contains("Live cross-tab sync hit a storage error"));

        // Partial decode warning renders when `decode_error_count > 0`, and dismisses cleanly.
        if let Ok(mut guard) = pending_events.lock() {
            guard.push(WebStorageEvent::Status(WebStorageStatus {
                backend: WebStorageBackend::IndexedDb,
                persisted: Some(true),
                usage_bytes: Some(1024 * 1024),
                quota_bytes: Some(1024 * 1024 * 1024),
                decode_error_count: 2,
                decode_error_summary: Some("notebook `nb-bad`: corrupt body".to_string()),
                ..WebStorageStatus::default()
            }));
        }
        time += 0.04;
        let _ = run_banner_frame(&ctx, &mut app, time, Vec::new());
        time += 0.04;
        let (decode_texts, _) = run_banner_frame(&ctx, &mut app, time, Vec::new());
        assert!(decode_texts.contains("Some stored browser records (2) could not be decoded"));

        // Read-only recovery mode renders an explicit error banner without a Retry button.
        if let Ok(mut guard) = pending_events.lock() {
            guard.push(WebStorageEvent::Status(WebStorageStatus {
                backend: WebStorageBackend::IndexedDb,
                storage_locked: true,
                has_unsaved_error: true,
                last_error: Some("Stored global state could not be parsed".to_string()),
                ..WebStorageStatus::default()
            }));
        }
        time += 0.04;
        let _ = run_banner_frame(&ctx, &mut app, time, Vec::new());
        time += 0.04;
        let (locked_texts, locked_retry) = run_banner_frame(&ctx, &mut app, time, Vec::new());
        assert!(locked_texts.contains("read-only recovery mode"));
        assert!(locked_texts.contains("Stored global state could not be parsed"));
        assert!(locked_retry.is_none());
    }

    fn ack_web_delta_cleanly(
        session: &mut Session,
        delta: &papercraft_engine::web_storage::WebStorageDelta,
        rev: u64,
    ) {
        let mut revisions = papercraft_engine::web_storage::StorageRevisionRegistry::default();
        let mut committed_notebooks = HashMap::new();
        for ((ws_key, nb_id), doc) in &delta.put_notebooks {
            revisions
                .workspaces
                .entry(ws_key.clone())
                .or_default()
                .notebooks
                .insert(nb_id.clone(), rev);
            let key = (ws_key.clone(), nb_id.clone());
            committed_notebooks.insert(
                key.clone(),
                papercraft_engine::web_storage::CommittedNotebookAck {
                    edit_gen: delta.notebook_edit_gens.get(&key).copied().unwrap_or(0),
                    base: papercraft_engine::web_storage::document_merge_base_from_doc(doc),
                    pre_commit_base_rev: delta.notebook_base_revs.get(&key).copied().unwrap_or(0),
                    echoed_in_patch: false,
                },
            );
        }
        session.acknowledge_web_storage_commit(
            papercraft_engine::web_storage::WebStorageCommitAck {
                revisions,
                committed_notebooks,
                deleted_notebooks: delta.delete_notebooks.clone(),
                echoed_global: false,
                echoed_workspaces: std::collections::HashSet::new(),
            },
        );
    }

    #[test]
    fn remote_patch_defers_during_live_stroke_and_preserves_ui_state() {
        let mut session = Session::open_web_storage(None);
        session.complete_first_access_nickname("DrawUser").unwrap();
        let init_delta = session.take_web_storage_delta(false);
        ack_web_delta_cleanly(&mut session, &init_delta, 1);
        let ws_key = session.active_web_workspace_key().unwrap();
        let nb_id = session.doc.id.clone();

        let mut remote_doc = (*session.doc).clone();
        remote_doc.title = "Updated From Tab A".to_string();
        remote_doc.meta_updated_at_ms = session.doc.meta_updated_at_ms.saturating_add(10);
        let r_sid = remote_doc.alloc_stroke_id();
        let r_pts = vec![
            papercraft_doc::StrokeSample::from_xy_pressure(220.0, 240.0, 0.6),
            papercraft_doc::StrokeSample::from_xy_pressure(290.0, 310.0, 0.8),
        ];
        remote_doc
            .strokes
            .push(Arc::new(papercraft_doc::InkStroke::new(
                r_sid,
                papercraft_doc::PenSettings::fountain_pen(),
                r_pts.clone(),
                r_pts,
            )));
        remote_doc.sync_active_to_pages();

        let mut patch = papercraft_engine::web_storage::WebStorageRemotePatch::default();
        patch
            .put_notebooks
            .insert((ws_key, nb_id.clone()), remote_doc);

        let pending_events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let poll_events = Arc::clone(&pending_events);
        let hooks = PlatformHooks {
            poll_web_storage_events: Some(Box::new(move || {
                if let Ok(mut guard) = poll_events.lock() {
                    std::mem::take(&mut *guard)
                } else {
                    Vec::new()
                }
            })),
            ..PlatformHooks::default()
        };

        let mut app = PaperCraftApp::new(session, hooks);
        let ctx = egui::Context::default();
        app.view.screen = AppScreen::Editor;
        app.view.zoom = 1.65;
        app.view.pan = [42.0, -18.0];
        let expected_tabs = vec![tab_strip::OpenTab {
            id: nb_id,
            index: 0,
        }];
        app.view.open_tabs = expected_tabs.clone();
        app.session
            .set_active_tool(papercraft_engine::ToolKind::Pen(
                papercraft_doc::PenKind::Highlighter,
            ));
        let _ = app.session.take_web_storage_delta(false);

        app.session
            .begin_live_stroke(papercraft_doc::StrokeSample::from_xy_pressure(
                10.0, 10.0, 0.5,
            ));
        app.session
            .update_live_stroke(papercraft_doc::StrokeSample::from_xy_pressure(
                80.0, 80.0, 0.7,
            ));
        if let Ok(mut guard) = pending_events.lock() {
            guard.push(WebStorageEvent::RemotePatch(Box::new(patch)));
        }

        // While drawing is active, incoming patches must queue without interrupting the stroke.
        app.poll_web_storage_events(&ctx);
        assert!(!can_apply_live_document_updates(&app));
        assert!(!app.pending_web_storage_updates.is_empty());
        assert!(app.session.live_stroke.is_some());
        assert_ne!(app.session.doc.title, "Updated From Tab A");

        // As soon as the stroke finishes, the deferred patch merges cleanly while preserving UI state.
        let _ = app.session.finish_live_stroke();
        assert!(can_apply_live_document_updates(&app));
        app.poll_web_storage_events(&ctx);
        assert!(app.pending_web_storage_updates.is_empty());
        assert_eq!(app.session.doc.title, "Updated From Tab A");
        assert_eq!(app.session.doc.strokes.len(), 2);
        assert_eq!(app.view.zoom, 1.65);
        assert_eq!(app.view.pan, [42.0, -18.0]);
        assert_eq!(app.view.open_tabs, expected_tabs);
        assert_eq!(
            app.session.active_tool,
            papercraft_engine::ToolKind::Pen(papercraft_doc::PenKind::Highlighter)
        );
    }

    fn step_full_ui_frames(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: &mut f64,
        count: usize,
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut shapes = Vec::new();
        for _ in 0..count {
            *time += 0.08;
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(*time),
                    predicted_dt: 0.08,
                    ..Default::default()
                },
                |ui| app.show_ui(ui),
            );
            shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }
        shapes
    }

    fn press_editor_key(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: &mut f64,
        key: egui::Key,
    ) {
        *time += 0.04;
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(*time),
                predicted_dt: 0.04,
                events: vec![egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| app.show_ui(ui),
        );
        out.drop_without_applying_deltas();
    }

    fn find_shortcuts_trigger_rect(
        shapes: &[egui::epaint::ClippedShape],
        canvas: egui::Rect,
        color_dock_rect: egui::Rect,
    ) -> Option<egui::Rect> {
        fn visit(
            shape: &egui::Shape,
            canvas: egui::Rect,
            color_dock_rect: egui::Rect,
        ) -> Option<egui::Rect> {
            match shape {
                egui::Shape::Rect(rs)
                    if (rs.rect.width() - 28.0).abs() <= 1.0
                        && (rs.rect.height() - 28.0).abs() <= 1.0
                        && rs.corner_radius == egui::CornerRadius::same(14)
                        && canvas.contains(rs.rect.center())
                        && (!color_dock_rect.is_positive()
                            || !color_dock_rect.contains(rs.rect.center())) =>
                {
                    Some(rs.rect)
                }
                egui::Shape::Vec(items) => {
                    items.iter().find_map(|s| visit(s, canvas, color_dock_rect))
                }
                _ => None,
            }
        }
        shapes
            .iter()
            .find_map(|c| visit(&c.shape, canvas, color_dock_rect))
    }

    #[test]
    fn unified_side_drawer_follows_left_and_right_toolbars_and_bottom_keeps_dual_edges() {
        let mut app = PaperCraftApp::default();
        open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;

        let ctx = egui::Context::default();
        let mut time = 0.0_f64;

        // 1. Left toolbar: Pages (`P`) and Settings (`S`) share single Left drawer slot & morph width.
        apply_toolbar_position(&mut app, papercraft_doc::ToolbarPosition::Left);
        press_editor_key(&ctx, &mut app, &mut time, egui::Key::P);
        assert!(app.view.pages_sidebar_open && !app.view.inspector_open);
        let _ = step_full_ui_frames(&ctx, &mut app, &mut time, 12);
        let left_pages_canvas = app.view.last_canvas_rect.expect("left-pages canvas");
        assert!(
            left_pages_canvas.left() > 46.0 + 88.0 + 200.0 && left_pages_canvas.right() >= 1279.0,
            "Pages drawer on Left toolbar must occupy left edge only: {left_pages_canvas:?}"
        );

        press_editor_key(&ctx, &mut app, &mut time, egui::Key::S);
        assert!(app.view.inspector_open && !app.view.pages_sidebar_open);
        let _ = step_full_ui_frames(&ctx, &mut app, &mut time, 14);
        let left_settings_canvas = app.view.last_canvas_rect.expect("left-settings canvas");
        assert!(
            left_settings_canvas.left() > left_pages_canvas.left() + 60.0
                && left_settings_canvas.right() >= 1279.0,
            "Settings drawer on Left toolbar must morph wider on Left edge only: {left_settings_canvas:?}"
        );

        // 2. Right toolbar: Pages and Settings share single Right drawer slot, `?` button shifts bottom-left.
        apply_toolbar_position(&mut app, papercraft_doc::ToolbarPosition::Right);
        app.view.inspector_open = false;
        press_editor_key(&ctx, &mut app, &mut time, egui::Key::P);
        assert!(app.view.pages_sidebar_open && !app.view.inspector_open);
        let _ = step_full_ui_frames(&ctx, &mut app, &mut time, 12);
        let right_pages_canvas = app.view.last_canvas_rect.expect("right-pages canvas");
        assert!(
            right_pages_canvas.left() <= 1.0
                && right_pages_canvas.right() < 1280.0 - 46.0 - 88.0 - 200.0,
            "Pages drawer on Right toolbar must occupy right edge only: {right_pages_canvas:?}"
        );

        press_editor_key(&ctx, &mut app, &mut time, egui::Key::S);
        assert!(app.view.inspector_open && !app.view.pages_sidebar_open);
        let right_shapes = step_full_ui_frames(&ctx, &mut app, &mut time, 14);
        let right_settings_canvas = app.view.last_canvas_rect.expect("right-settings canvas");
        assert!(
            right_settings_canvas.left() <= 1.0
                && right_settings_canvas.right() < right_pages_canvas.right() - 60.0,
            "Settings drawer on Right toolbar must morph wider on Right edge only: {right_settings_canvas:?}"
        );
        let help_rect = find_shortcuts_trigger_rect(
            &right_shapes,
            right_settings_canvas,
            app.view.color_dock.last_rect,
        )
        .expect("shortcuts `?` trigger rect in Right mode");
        assert!(
            help_rect.center().x < right_settings_canvas.center().x
                && help_rect.center().y > right_settings_canvas.center().y,
            "`?` button must move to bottom-left in Right toolbar mode: {help_rect:?} vs {right_settings_canvas:?}"
        );
        for pressed in [true, false] {
            time += 0.04;
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(time),
                    predicted_dt: 0.04,
                    events: vec![
                        egui::Event::PointerMoved(help_rect.center()),
                        egui::Event::PointerButton {
                            pos: help_rect.center(),
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| app.show_ui(ui),
            );
            out.drop_without_applying_deltas();
        }
        assert_eq!(
            app.view.active_modal,
            Some(modal::ActiveModal::KeyboardShortcuts)
        );
        modal::close(&mut app);

        // 3. Bottom toolbar: dual opposite-edge sidebars stay open together above bottom toolbar + tabs.
        apply_toolbar_position(&mut app, papercraft_doc::ToolbarPosition::Bottom);
        press_editor_key(&ctx, &mut app, &mut time, egui::Key::P);
        assert!(app.view.pages_sidebar_open && app.view.inspector_open);
        let _ = step_full_ui_frames(&ctx, &mut app, &mut time, 12);
        let bottom_canvas = app.view.last_canvas_rect.expect("bottom dual canvas");
        assert!(
            bottom_canvas.left() >= 270.0 && bottom_canvas.right() <= 1280.0 - 360.0,
            "Bottom toolbar must preserve dual Left Pages + Right Settings sidebars: {bottom_canvas:?}"
        );
        assert!(
            bottom_canvas.bottom() <= 800.0 - tab_strip::TAB_STRIP_HEIGHT - 44.0,
            "Bottom canvas must sit above both bottom toolbar and outermost bottom tab strip: {bottom_canvas:?}"
        );
    }

    #[test]
    fn writing_cooldown_defers_remote_patch_and_cloud_outcome_until_settled() {
        let mut session = Session::open_web_storage(None);
        session.complete_first_access_nickname("Writer").unwrap();
        let ws_key = session.active_web_workspace_key().unwrap();
        let nb_id = session.doc.id.clone();

        let mut remote_doc = (*session.doc).clone();
        remote_doc.title = "Peer Edit".to_string();
        let r_sid = remote_doc.alloc_stroke_id();
        let r_pts = vec![
            papercraft_doc::StrokeSample::from_xy_pressure(240.0, 240.0, 0.5),
            papercraft_doc::StrokeSample::from_xy_pressure(310.0, 310.0, 0.7),
        ];
        remote_doc
            .strokes
            .push(Arc::new(papercraft_doc::InkStroke::new(
                r_sid,
                papercraft_doc::PenSettings::fountain_pen(),
                r_pts.clone(),
                r_pts,
            )));
        remote_doc.sync_active_to_pages();

        let mut patch = papercraft_engine::web_storage::WebStorageRemotePatch::default();
        patch
            .put_notebooks
            .insert((ws_key, nb_id), remote_doc.clone());

        let pending_events = Arc::new(std::sync::Mutex::new(vec![WebStorageEvent::RemotePatch(
            Box::new(patch),
        )]));
        let poll_events = Arc::clone(&pending_events);
        let hooks = PlatformHooks {
            poll_web_storage_events: Some(Box::new(move || {
                if let Ok(mut guard) = poll_events.lock() {
                    std::mem::take(&mut *guard)
                } else {
                    Vec::new()
                }
            })),
            ..PlatformHooks::default()
        };

        let mut app = PaperCraftApp::new(session, hooks);
        let ctx = egui::Context::default();
        app.view.screen = AppScreen::Editor;
        let init_delta = app.session.take_web_storage_delta(false);
        ack_web_delta_cleanly(&mut app.session, &init_delta, 1);

        // User just finished a stroke (`sync_writing_activity` recorded recent wall-clock activity).
        app.session
            .begin_live_stroke(papercraft_doc::StrokeSample::from_xy_pressure(
                20.0, 20.0, 0.5,
            ));
        app.sync_writing_activity(&ctx);
        let _ = app.session.finish_live_stroke();
        app.sync_writing_activity(&ctx);

        // Also queue a cloud outcome with an identical remote user.
        let mut cloud_outcome = papercraft_sync::SyncCycleOutcome {
            new_cursor: 1,
            refreshed_session: None,
            server_user: papercraft_sync_protocol::UserProfile {
                user_id: "u1".to_string(),
                username: "u1".to_string(),
                email: None,
                display_name: "U1".to_string(),
                created_at_ms: 1,
                must_change_password: false,
            },
            accepted_uploads: Vec::new(),
            accepted_page_hashes: HashMap::new(),
            accepted_page_elements: HashMap::new(),
            rebased_docs: HashMap::new(),
            rebased_ancestors: HashMap::new(),
            accepted_folders: Vec::new(),
            cleared_tombstones: Vec::new(),
            downloaded_updates: Vec::new(),
            conflict_updates: Vec::new(),
            downloaded_folders: Vec::new(),
            updated_prefs: None,
            ack_prefs: None,
            pushed_count: 0,
            pulled_count: 0,
            synced_at_ms: 1000,
        };
        cloud_outcome
            .downloaded_updates
            .push(papercraft_sync::RemoteNotebookUpdate {
                notebook_id: remote_doc.id.clone(),
                version: 2,
                cursor: 2,
                deleted: false,
                updated_at_ms: 2000,
                deleted_at_ms: None,
                content_hash: papercraft_sync_protocol::canonical_document_hash(&remote_doc),
                body_hash: papercraft_sync_protocol::canonical_document_body_hash(&remote_doc),
                meta_hash: papercraft_sync_protocol::canonical_document_meta_hash(&remote_doc),
                meta_updated_at_ms: 2000,
                document: Some(remote_doc),
                page_hashes: Vec::new(),
            });
        app.sync_worker.pending_outcome = Some(cloud_outcome);

        // During the writing cooldown window, neither RemotePatch nor pending_outcome applies.
        assert!(!can_apply_live_document_updates_now(&app));
        app.poll_web_storage_events(&ctx);
        sync_worker::poll_and_tick(&mut app, &ctx, 1000.0);
        assert_eq!(app.pending_web_storage_updates.len(), 1);
        assert!(app.sync_worker.pending_outcome.is_some());
        assert_eq!(app.session.doc.strokes.len(), 1);

        // Once cooldown has elapsed, queued updates apply and keep the user's stroke.
        app.last_writing_activity_ms = (papercraft_sync_protocol::now_unix_ms() as f64)
            - (LIVE_WRITING_SYNC_COOLDOWN_MS + 100.0);
        assert!(can_apply_live_document_updates_now(&app));
        app.poll_web_storage_events(&ctx);
        assert!(app.pending_web_storage_updates.is_empty());
        assert_eq!(app.session.doc.strokes.len(), 2);
    }

    #[test]
    fn fifo_commit_ack_and_remote_patch_keep_post_drain_strokes() {
        let mut session = Session::open_web_storage(None);
        session.complete_first_access_nickname("FifoUser").unwrap();
        let ws_key = session.active_web_workspace_key().unwrap();
        let nb_id = session.doc.id.clone();
        let init_delta = session.take_web_storage_delta(false);
        let init_key = (ws_key.clone(), nb_id.clone());
        let mut init_revs = papercraft_engine::web_storage::StorageRevisionRegistry::default();
        init_revs
            .workspaces
            .entry(ws_key.clone())
            .or_default()
            .notebooks
            .insert(nb_id.clone(), 1);
        let mut init_committed = HashMap::new();
        init_committed.insert(
            init_key.clone(),
            papercraft_engine::web_storage::CommittedNotebookAck {
                edit_gen: init_delta
                    .notebook_edit_gens
                    .get(&init_key)
                    .copied()
                    .unwrap_or(0),
                base: papercraft_engine::web_storage::document_merge_base_from_doc(
                    init_delta.put_notebooks.get(&init_key).unwrap(),
                ),
                pre_commit_base_rev: 0,
                echoed_in_patch: false,
            },
        );
        session.acknowledge_web_storage_commit(
            papercraft_engine::web_storage::WebStorageCommitAck {
                revisions: init_revs,
                committed_notebooks: init_committed,
                deleted_notebooks: std::collections::HashSet::new(),
                echoed_global: false,
                echoed_workspaces: std::collections::HashSet::new(),
            },
        );

        let mut peer_doc = (*session.doc).clone();
        let p_sid = peer_doc.alloc_stroke_id();
        let p_pts = vec![
            papercraft_doc::StrokeSample::from_xy_pressure(340.0, 340.0, 0.5),
            papercraft_doc::StrokeSample::from_xy_pressure(390.0, 390.0, 0.7),
        ];
        peer_doc
            .strokes
            .push(Arc::new(papercraft_doc::InkStroke::new(
                p_sid,
                papercraft_doc::PenSettings::fountain_pen(),
                p_pts.clone(),
                p_pts,
            )));
        peer_doc.sync_active_to_pages();

        // User draws S1, drains delta1 into storage controller, then draws S2 before ACK/echo arrive.
        session
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 15.0, "y": 15.0, "pressure": 0.5 },
                        { "x": 45.0, "y": 45.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        let delta1 = session.take_web_storage_delta(false);
        let s1_doc = delta1.put_notebooks.get(&init_key).unwrap();
        let pre_reconcile_base =
            papercraft_engine::web_storage::document_merge_base_from_doc(s1_doc);
        let resolved = papercraft_engine::web_storage::reconcile_concurrent_notebook_commit(
            s1_doc,
            &peer_doc,
            delta1.notebook_bases.get(&init_key),
            2_000,
        );

        session
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 100.0, "y": 100.0, "pressure": 0.6 },
                        { "x": 140.0, "y": 140.0, "pressure": 0.8 }
                    ]
                }),
            )
            .unwrap();

        let mut revs3 = papercraft_engine::web_storage::StorageRevisionRegistry::default();
        revs3
            .workspaces
            .entry(ws_key)
            .or_default()
            .notebooks
            .insert(nb_id, 3);
        let mut committed1 = HashMap::new();
        committed1.insert(
            init_key.clone(),
            papercraft_engine::web_storage::CommittedNotebookAck {
                edit_gen: delta1
                    .notebook_edit_gens
                    .get(&init_key)
                    .copied()
                    .unwrap_or(0),
                base: pre_reconcile_base,
                pre_commit_base_rev: delta1
                    .notebook_base_revs
                    .get(&init_key)
                    .copied()
                    .unwrap_or(0),
                echoed_in_patch: true,
            },
        );
        let ack = papercraft_engine::web_storage::WebStorageCommitAck {
            revisions: revs3.clone(),
            committed_notebooks: committed1,
            deleted_notebooks: std::collections::HashSet::new(),
            echoed_global: false,
            echoed_workspaces: std::collections::HashSet::new(),
        };
        let mut echo_patch = papercraft_engine::web_storage::WebStorageRemotePatch {
            revisions: revs3,
            ..Default::default()
        };
        echo_patch
            .put_notebooks
            .insert(init_key, resolved.merged_doc);

        let pending_events = Arc::new(std::sync::Mutex::new(vec![
            WebStorageEvent::CommitAck(Box::new(ack)),
            WebStorageEvent::RemotePatch(Box::new(echo_patch)),
        ]));
        let poll_events = Arc::clone(&pending_events);
        let hooks = PlatformHooks {
            poll_web_storage_events: Some(Box::new(move || {
                if let Ok(mut guard) = poll_events.lock() {
                    std::mem::take(&mut *guard)
                } else {
                    Vec::new()
                }
            })),
            ..PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(session, hooks);
        let ctx = egui::Context::default();
        app.poll_web_storage_events(&ctx);
        assert!(app.pending_web_storage_updates.is_empty());
        assert_eq!(app.session.doc.strokes.len(), 3);
    }

    #[test]
    fn commit_ack_applies_during_writing_cooldown_while_remote_patch_waits() {
        let mut session = Session::open_web_storage(None);
        session
            .complete_first_access_nickname("CooldownAck")
            .unwrap();
        let ws_key = session.active_web_workspace_key().unwrap();
        let nb_id = session.doc.id.clone();
        let init_delta = session.take_web_storage_delta(false);
        ack_web_delta_cleanly(&mut session, &init_delta, 1);

        let key = (ws_key.clone(), nb_id.clone());
        let mut remote_doc = (*session.doc).clone();
        let r_sid = remote_doc.alloc_stroke_id();
        let r_pts = vec![
            papercraft_doc::StrokeSample::from_xy_pressure(240.0, 240.0, 0.5),
            papercraft_doc::StrokeSample::from_xy_pressure(280.0, 280.0, 0.7),
        ];
        remote_doc
            .strokes
            .push(Arc::new(papercraft_doc::InkStroke::new(
                r_sid,
                papercraft_doc::PenSettings::fountain_pen(),
                r_pts.clone(),
                r_pts,
            )));
        remote_doc.sync_active_to_pages();

        let pending_events = Arc::new(std::sync::Mutex::new(Vec::<WebStorageEvent>::new()));
        let poll_events = Arc::clone(&pending_events);
        let hooks = PlatformHooks {
            poll_web_storage_events: Some(Box::new(move || {
                if let Ok(mut guard) = poll_events.lock() {
                    std::mem::take(&mut *guard)
                } else {
                    Vec::new()
                }
            })),
            ..PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(session, hooks);
        let ctx = egui::Context::default();
        app.view.screen = AppScreen::Editor;

        // Draw a stroke via command, drain delta1 (base_rev=1), then finish a live stroke so
        // `can_apply_live_document_updates_now` is false during the 350ms cooldown window.
        app.session
            .begin_live_stroke(papercraft_doc::StrokeSample::from_xy_pressure(
                20.0, 20.0, 0.5,
            ));
        app.sync_writing_activity(&ctx);
        let _ = app.session.finish_live_stroke();
        app.sync_writing_activity(&ctx);
        assert!(!can_apply_live_document_updates_now(&app));

        let delta1 = app.session.take_web_storage_delta(false);
        assert_eq!(delta1.notebook_base_revs.get(&key).copied(), Some(1));

        let mut revs2 = papercraft_engine::web_storage::StorageRevisionRegistry::default();
        revs2
            .workspaces
            .entry(ws_key.clone())
            .or_default()
            .notebooks
            .insert(nb_id.clone(), 2);
        let mut committed = HashMap::new();
        committed.insert(
            key.clone(),
            papercraft_engine::web_storage::CommittedNotebookAck {
                edit_gen: delta1.notebook_edit_gens.get(&key).copied().unwrap_or(0),
                base: papercraft_engine::web_storage::document_merge_base_from_doc(
                    delta1.put_notebooks.get(&key).unwrap(),
                ),
                pre_commit_base_rev: 1,
                echoed_in_patch: false,
            },
        );
        let ack = papercraft_engine::web_storage::WebStorageCommitAck {
            revisions: revs2,
            committed_notebooks: committed,
            deleted_notebooks: std::collections::HashSet::new(),
            echoed_global: false,
            echoed_workspaces: std::collections::HashSet::new(),
        };

        let mut revs3 = papercraft_engine::web_storage::StorageRevisionRegistry::default();
        revs3
            .workspaces
            .entry(ws_key)
            .or_default()
            .notebooks
            .insert(nb_id, 3);
        let mut remote_patch = papercraft_engine::web_storage::WebStorageRemotePatch {
            revisions: revs3,
            ..Default::default()
        };
        remote_patch.put_notebooks.insert(key.clone(), remote_doc);

        {
            let mut guard = pending_events.lock().unwrap();
            guard.push(WebStorageEvent::CommitAck(Box::new(ack)));
            guard.push(WebStorageEvent::RemotePatch(Box::new(remote_patch)));
        }

        // During cooldown, leading CommitAck must apply immediately while RemotePatch waits.
        app.poll_web_storage_events(&ctx);
        assert_eq!(app.pending_web_storage_updates.len(), 1);
        assert!(matches!(
            app.pending_web_storage_updates.front(),
            Some(PendingWebStorageApply::RemotePatch(_))
        ));

        // A follow-up undo during cooldown already observes base_rev=2 from the applied CommitAck.
        app.session.execute("edit.undo", &json!({})).unwrap();
        let delta2 = app.session.take_web_storage_delta(false);
        assert_eq!(delta2.notebook_base_revs.get(&key).copied(), Some(2));
        assert_eq!(app.session.doc.strokes.len(), 0);

        // Once cooldown elapses, the queued RemotePatch applies cleanly.
        app.last_writing_activity_ms = (papercraft_sync_protocol::now_unix_ms() as f64)
            - (LIVE_WRITING_SYNC_COOLDOWN_MS + 100.0);
        app.poll_web_storage_events(&ctx);
        assert!(app.pending_web_storage_updates.is_empty());
        assert_eq!(app.session.doc.strokes.len(), 1);
    }

    #[test]
    fn web_canvas_paste_suppression_blocks_stale_inapp_clipboard_paste_once() {
        let mut app = PaperCraftApp::new(Session::default(), PlatformHooks::default());
        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        open_notebook_in_editor(&mut app, 0);

        assert!(app.can_accept_canvas_clipboard_paste());

        app.view.screen = AppScreen::Home;
        assert!(!app.can_accept_canvas_clipboard_paste());
        app.view.screen = AppScreen::Editor;

        app.view.text_editing = true;
        assert!(!app.can_accept_canvas_clipboard_paste());
        app.view.text_editing = false;

        app.view.active_modal = Some(modal::ActiveModal::Export);
        assert!(!app.can_accept_canvas_clipboard_paste());
        app.view.active_modal = None;

        app.session
            .execute("editor.setReadOnly", &json!({ "readOnly": true }))
            .unwrap();
        assert!(!app.can_accept_canvas_clipboard_paste());
        app.session
            .execute("editor.setReadOnly", &json!({ "readOnly": false }))
            .unwrap();
        assert!(app.can_accept_canvas_clipboard_paste());

        app.session
            .execute(
                "shape.insert",
                &json!({ "kind": "Rectangle", "x1": 80.0, "y1": 80.0, "x2": 180.0, "y2": 150.0 }),
            )
            .unwrap();
        app.view.selected_object = Some(SelectedObject::Shape(0));
        app.view.selected_objects = vec![SelectedObject::Shape(0)];
        assert!(copy_selection(&mut app, None, false));
        assert!(app.session.clipboard.is_some());

        let ctx = egui::Context::default();
        app.suppress_next_canvas_paste();
        app.view.paste_requested = true;
        app.handle_page_clipboard_events(&ctx, &[]);
        assert_eq!(app.session.doc.shapes.len(), 1);

        // Suppression is one-shot; a subsequent Ctrl+V without suppression pastes normally.
        app.view.paste_requested = true;
        app.handle_page_clipboard_events(&ctx, &[]);
        assert_eq!(app.session.doc.shapes.len(), 2);
    }

    #[test]
    fn safe_area_insets_sanitize_and_apply_preserve_usable_rect() {
        let dirty = SafeAreaInsets {
            top: f32::NAN,
            bottom: -12.0,
            left: f32::INFINITY,
            right: 24.0,
            ime_bottom: 280.0,
        };
        let sanitized = dirty.sanitized();
        assert_eq!(sanitized.top, 0.0);
        assert_eq!(sanitized.left, 0.0);
        assert_eq!(sanitized.right, 24.0);
        assert_eq!(sanitized.ime_bottom, 280.0);
        assert_eq!(sanitized.bottom, 280.0);

        let full = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 1280.0));
        let shrunk = sanitized.apply_to(full);
        assert!((shrunk.right() - 776.0).abs() <= 0.5);
        assert!((shrunk.bottom() - 1000.0).abs() <= 0.5);

        // Extreme insets never collapse the viewport below a usable minimum rectangle.
        let extreme = SafeAreaInsets {
            top: 400.0,
            bottom: 900.0,
            left: 500.0,
            right: 500.0,
            ime_bottom: 900.0,
        };
        let clamped = extreme.apply_to(full);
        assert!(clamped.is_positive());
        assert!(clamped.width() >= 119.0);
        assert!(clamped.height() >= 119.0);
        assert_eq!(SafeAreaInsets::ZERO.apply_to(full), full);
    }

    #[test]
    fn tablet_touch_layout_defaults_collapse_sidebar_until_opened() {
        let mut session = Session::default();
        session.dismiss_welcome_banner();
        let hooks = PlatformHooks {
            prefer_touch_layout: true,
            ..PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(session, hooks);
        assert!(app.view.touch_ergonomics_active);
        assert!(!app.view.pages_sidebar_open);

        app.view.pages_sidebar_open = true;
        open_notebook_in_editor(&mut app, 0);
        assert_eq!(app.view.screen, AppScreen::Editor);
        assert!(!app.view.pages_sidebar_open);
    }

    #[test]
    fn tablet_rotation_reconciles_dual_drawers_preserving_recent() {
        let mut app = PaperCraftApp::default();
        open_notebook_in_editor(&mut app, 0);
        app.view.pages_sidebar_open = true;
        app.view.inspector_open = true;
        app.view.last_side_drawer = SideDrawerKind::Settings;

        // Wide landscape allows both sidebars simultaneously.
        app.reconcile_responsive_drawers(1280.0);
        assert!(app.view.pages_sidebar_open);
        assert!(app.view.inspector_open);

        // Rotating to portrait narrows viewport below DUAL_SIDEBAR_MIN_VIEWPORT -> keeps Settings.
        app.reconcile_responsive_drawers(800.0);
        assert!(!app.view.pages_sidebar_open);
        assert!(app.view.inspector_open);

        // Re-opening both in landscape with Pages active last, then shrinking keeps Pages.
        app.reconcile_responsive_drawers(1280.0);
        app.view.pages_sidebar_open = true;
        app.view.inspector_open = true;
        app.view.last_side_drawer = SideDrawerKind::Pages;
        app.reconcile_responsive_drawers(768.0);
        assert!(app.view.pages_sidebar_open);
        assert!(!app.view.inspector_open);
    }

    #[test]
    fn system_back_priority_dismisses_layers_in_expected_order() {
        let mut app = PaperCraftApp::default();
        let ctx = egui::Context::default();
        app.view.touch_ergonomics_active = true;
        open_notebook_in_editor(&mut app, 0);
        app.view.active_modal = Some(modal::ActiveModal::Export);
        app.view.elements_popover_open = true;
        app.view.text_insert_mode = true;
        app.view
            .selected_objects
            .push(SelectedObject::Stroke(papercraft_doc::StrokeId(0)));
        app.view.inspector_open = true;
        app.view.pages_sidebar_open = true;
        app.view.library_search = "biology".to_string();

        assert!(app.handle_system_back(&ctx));
        assert_eq!(app.view.active_modal, None);

        assert!(app.handle_system_back(&ctx));
        assert!(!app.view.elements_popover_open);

        assert!(app.handle_system_back(&ctx));
        assert!(!app.view.text_insert_mode);

        assert!(app.handle_system_back(&ctx));
        assert!(app.view.selected_objects.is_empty());

        assert!(app.handle_system_back(&ctx));
        assert!(!app.view.inspector_open);

        assert!(app.handle_system_back(&ctx));
        assert!(!app.view.pages_sidebar_open);

        assert!(app.handle_system_back(&ctx));
        assert_eq!(app.view.screen, AppScreen::Home);

        assert!(app.handle_system_back(&ctx));
        assert!(app.view.library_search.is_empty());

        // Root of Home lets the OS handle back (e.g., minimize/exit).
        assert!(!app.handle_system_back(&ctx));
    }

    #[test]
    fn flush_for_suspend_commits_text_and_live_gestures() {
        let mut app = PaperCraftApp::default();
        open_notebook_in_editor(&mut app, 0);
        app.view.text_editing = true;
        app.view.text_insert_position = [40.0, 50.0];
        app.view.text_draft = "Saved before suspend".to_string();
        app.session
            .begin_live_stroke(papercraft_doc::StrokeSample::from_xy_pressure(
                10.0, 10.0, 0.5,
            ));
        app.session
            .update_live_stroke(papercraft_doc::StrokeSample::from_xy_pressure(
                30.0, 40.0, 0.5,
            ));
        assert!(app.session.live_stroke.is_some());

        app.flush_for_suspend();
        assert!(!app.view.text_editing);
        assert!(app.session.live_stroke.is_none());
        assert_eq!(app.session.doc.texts.len(), 1);
        assert_eq!(app.session.doc.texts[0].text, "Saved before suspend");
        assert_eq!(app.session.doc.strokes.len(), 1);
        assert_eq!(app.session.doc.strokes[0].raw_points.len(), 2);
        assert_eq!(app.session.doc.strokes[0].raw_points[1].x, 30.0);
        assert_eq!(app.session.doc.strokes[0].raw_points[1].y, 40.0);
    }

    #[test]
    fn periodic_save_preserves_active_stroke_without_committing_it_early() {
        let mut app = PaperCraftApp::default();
        open_notebook_in_editor(&mut app, 0);
        app.session
            .begin_live_stroke(papercraft_doc::StrokeSample::from_xy_pressure(
                10.0, 10.0, 0.5,
            ));
        app.session
            .update_live_stroke(papercraft_doc::StrokeSample::from_xy_pressure(
                30.0, 40.0, 0.5,
            ));

        app.flush_for_periodic_save();

        assert!(app.session.doc.strokes.is_empty());
        assert_eq!(
            app.session
                .live_stroke
                .as_ref()
                .map(|live| live.raw_points.len()),
            Some(2)
        );
        canvas::finish_active_stroke(&mut app);
        assert_eq!(app.session.doc.strokes.len(), 1);
        assert_eq!(app.session.doc.strokes[0].raw_points.len(), 2);
    }

    #[test]
    fn tablet_portrait_landscape_split_and_ime_keep_workspace_and_modals_in_safe_bounds() {
        let run_tablet_frame =
            |size: egui::Vec2, insets: SafeAreaInsets, modal: Option<modal::ActiveModal>| {
                let mut session = Session::default();
                session.dismiss_welcome_banner();
                let hooks = PlatformHooks {
                    prefer_touch_layout: true,
                    safe_insets: Some(Box::new(move || insets)),
                    ..PlatformHooks::default()
                };
                let mut app = PaperCraftApp::new(session, hooks);
                open_notebook_in_editor(&mut app, 0);
                app.view.active_modal = modal;
                app.view.elements_popover_open = modal.is_none();
                let ctx = egui::Context::default();
                for step in 0..2 {
                    let raw = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        time: Some(f64::from(step) * 0.1),
                        ..Default::default()
                    };
                    let out = ctx.run_ui(raw, |ui| {
                        app.show_ui(ui);
                    });
                    out.drop_without_applying_deltas();
                }
                let safe = safe_viewport_rect(&app, &ctx);
                let canvas = app.view.last_canvas_rect.unwrap_or(egui::Rect::NOTHING);
                (app, safe, canvas)
            };

        let tablet_insets = SafeAreaInsets {
            top: 32.0,
            bottom: 24.0,
            left: 16.0,
            right: 16.0,
            ime_bottom: 0.0,
        };
        let ime_insets = SafeAreaInsets {
            ime_bottom: 320.0,
            ..tablet_insets
        };

        for (size, insets) in [
            (egui::vec2(800.0, 1280.0), tablet_insets),
            (egui::vec2(768.0, 1024.0), tablet_insets),
            (egui::vec2(1280.0, 800.0), tablet_insets),
            (egui::vec2(1024.0, 768.0), tablet_insets),
            (egui::vec2(480.0, 800.0), ime_insets),
        ] {
            let (app, safe, canvas) = run_tablet_frame(size, insets, None);
            assert!(app.view.touch_ergonomics_active);
            assert!(
                canvas.is_positive(),
                "canvas should remain positive for {size:?}"
            );
            assert!(canvas.top() >= safe.top() - 1.0);
            assert!(canvas.bottom() <= safe.bottom() + 1.0);
            assert!(canvas.left() >= safe.left() - 1.0);
            assert!(canvas.right() <= safe.right() + 1.0);

            // Standard and illustrated modals remain inside safe rect even with IME open.
            let (_, safe_m, _) =
                run_tablet_frame(size, insets, Some(modal::ActiveModal::NewNotebook));
            assert!(safe_m.is_positive());
            let (_, safe_w, _) =
                run_tablet_frame(size, insets, Some(modal::ActiveModal::WelcomeBanner));
            assert!(safe_w.is_positive());
        }
    }

    #[test]
    fn android_ime_first_access_nickname_typing_and_submit() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let queue: Rc<RefCell<Vec<PlatformTextEditEvent>>> = Rc::new(RefCell::new(Vec::new()));
        let syncs: Rc<RefCell<Vec<PlatformImeSession>>> = Rc::new(RefCell::new(Vec::new()));

        let mut session = Session::open_web_cache(None);
        session.dismiss_welcome_banner();
        let hooks = PlatformHooks {
            prefer_touch_layout: true,
            poll_text_edit_events: Some(Box::new({
                let q = Rc::clone(&queue);
                move || std::mem::take(&mut *q.borrow_mut())
            })),
            sync_ime_session: Some(Box::new({
                let s = Rc::clone(&syncs);
                move |sess| s.borrow_mut().push(sess.clone())
            })),
            ..PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(session, hooks);
        assert_eq!(
            app.view.active_modal,
            Some(modal::ActiveModal::FirstAccessNickname)
        );

        let ctx = egui::Context::default();
        let mut time_s = 0.0;
        let mut step_frame = |app: &mut PaperCraftApp| {
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480.0, 800.0),
                )),
                time: Some(time_s),
                predicted_dt: 0.08,
                ..Default::default()
            };
            time_s += 0.08;
            app.raw_input_hook(&ctx, &mut raw);
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            out.drop_without_applying_deltas();
        };

        // Settle modal fade-in animation so the first-access input is visible and focused.
        for _ in 0..8 {
            step_frame(&mut app);
        }
        assert_eq!(syncs.borrow().len(), 1);
        assert_eq!(syncs.borrow()[0].text, "");
        assert!(!syncs.borrow()[0].is_password);
        assert!(!syncs.borrow()[0].is_multiline);

        // Simulated Android soft-keyboard typing, backspace, retype, and Done submission.
        queue
            .borrow_mut()
            .push(PlatformTextEditEvent::InsertText("Karox".into()));
        step_frame(&mut app);
        assert_eq!(app.view.account.select_local_new_name, "Karox");
        // Crucial invariant: typing via IME must NOT trigger redundant restartInput resyncs.
        assert_eq!(syncs.borrow().len(), 1);

        queue.borrow_mut().push(PlatformTextEditEvent::Backspace(1));
        queue
            .borrow_mut()
            .push(PlatformTextEditEvent::InsertText("l".into()));
        step_frame(&mut app);
        assert_eq!(app.view.account.select_local_new_name, "Karol");
        assert_eq!(syncs.borrow().len(), 1);

        queue.borrow_mut().push(PlatformTextEditEvent::Enter);
        step_frame(&mut app);
        // After Enter on singleline FirstAccessNickname, modal submits and closes cleanly.
        assert_eq!(app.view.active_modal, None);
        assert!(!app.session.needs_initial_nickname());
        assert_eq!(
            app.session
                .active_local_profile()
                .map(|p| p.nickname.as_str()),
            Some("Karol")
        );
    }

    #[test]
    fn android_ime_keyboard_dismissal_applies_final_text_and_reopens_on_tap() {
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        let queue: Rc<RefCell<Vec<PlatformTextEditEvent>>> = Rc::new(RefCell::new(Vec::new()));
        let syncs: Rc<RefCell<Vec<PlatformImeSession>>> = Rc::new(RefCell::new(Vec::new()));
        let show_kbd_calls: Rc<Cell<usize>> = Rc::new(Cell::new(0));
        let ime_bottom: Rc<Cell<f32>> = Rc::new(Cell::new(320.0));

        let mut session = Session::open_web_cache(None);
        session.dismiss_welcome_banner();
        let hooks = PlatformHooks {
            prefer_touch_layout: true,
            safe_insets: Some(Box::new({
                let b = Rc::clone(&ime_bottom);
                move || SafeAreaInsets {
                    ime_bottom: b.get(),
                    ..SafeAreaInsets::ZERO
                }
            })),
            poll_text_edit_events: Some(Box::new({
                let q = Rc::clone(&queue);
                move || std::mem::take(&mut *q.borrow_mut())
            })),
            sync_ime_session: Some(Box::new({
                let s = Rc::clone(&syncs);
                move |sess| s.borrow_mut().push(sess.clone())
            })),
            show_soft_keyboard: Some(Box::new({
                let c = Rc::clone(&show_kbd_calls);
                move || c.set(c.get() + 1)
            })),
            ..PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(session, hooks);
        app.view.active_modal = Some(modal::ActiveModal::FirstAccessNickname);

        let ctx = egui::Context::default();
        let mut time_s = 0.0;
        let mut run_raw =
            |app: &mut PaperCraftApp, events: Vec<egui::Event>| -> Option<egui::Rect> {
                let mut raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(480.0, 800.0),
                    )),
                    events,
                    time: Some(time_s),
                    predicted_dt: 0.08,
                    ..Default::default()
                };
                time_s += 0.08;
                app.raw_input_hook(&ctx, &mut raw);
                let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
                let ime_rect = out.platform_output.ime.map(|ime| ime.rect);
                out.drop_without_applying_deltas();
                ime_rect
            };

        for _ in 0..8 {
            let _ = run_raw(&mut app, Vec::new());
        }

        // Send final word + KeyboardDismissed in the same frame: final text must apply before focus blurs.
        ime_bottom.set(0.0);
        queue
            .borrow_mut()
            .push(PlatformTextEditEvent::InsertText("FinalName".into()));
        queue
            .borrow_mut()
            .push(PlatformTextEditEvent::KeyboardDismissed);
        let _ = run_raw(&mut app, Vec::new());
        assert_eq!(app.view.account.select_local_new_name, "FinalName");
        assert!(ctx.memory(|m| m.focused().is_none()));

        // Open canvas multiline editor in the center of the page (below any floating tray and with
        // release notice dismissed) to verify tap-while-focused reopens keyboard when ime_bottom == 0.
        let _ = app
            .session
            .execute("profile.dismissInfiniteThemeNotice", &json!({}));
        open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.view.active_modal = None;
        app.view.text_editing = true;
        app.view.text_insert_position = [200.0, 360.0];
        app.view.text_draft = "Notes".into();
        let mut last_ime_rect = None;
        for _ in 0..8 {
            last_ime_rect = run_raw(&mut app, Vec::new());
        }
        assert!(app.ime_focused_widget.is_some());
        let focused_canvas_id = app.ime_focused_widget.unwrap();
        let click_pos = last_ime_rect
            .expect("focused multiline text edit must report IME rect")
            .center();
        let _ = run_raw(
            &mut app,
            vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_raw(
            &mut app,
            vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        // Verify canvas editor stayed focused, synced "Notes", and tapping while ime_bottom == 0 requested keyboard.
        assert_eq!(ctx.memory(|m| m.focused()), Some(focused_canvas_id));
        assert!(show_kbd_calls.get() >= 1);
        let last_sync = syncs.borrow().last().cloned().unwrap();
        assert_eq!(last_sync.text, "Notes");
        assert!(last_sync.is_multiline);
    }

    #[test]
    fn android_ime_multiline_canvas_text_editing() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let queue: Rc<RefCell<Vec<PlatformTextEditEvent>>> = Rc::new(RefCell::new(Vec::new()));
        let syncs: Rc<RefCell<Vec<PlatformImeSession>>> = Rc::new(RefCell::new(Vec::new()));

        let mut session = Session::open_web_cache(None);
        session.dismiss_welcome_banner();
        let hooks = PlatformHooks {
            prefer_touch_layout: true,
            poll_text_edit_events: Some(Box::new({
                let q = Rc::clone(&queue);
                move || std::mem::take(&mut *q.borrow_mut())
            })),
            sync_ime_session: Some(Box::new({
                let s = Rc::clone(&syncs);
                move |sess| s.borrow_mut().push(sess.clone())
            })),
            ..PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(session, hooks);
        let _ = app
            .session
            .execute("profile.dismissInfiniteThemeNotice", &json!({}));
        open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.view.active_modal = None;
        app.view.text_editing = true;
        app.view.text_insert_position = [40.0, 50.0];
        app.view.text_draft.clear();

        let ctx = egui::Context::default();
        let mut time_s = 0.0;
        let mut step_frame = |app: &mut PaperCraftApp| {
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640.0, 800.0),
                )),
                time: Some(time_s),
                predicted_dt: 0.08,
                ..Default::default()
            };
            time_s += 0.08;
            app.raw_input_hook(&ctx, &mut raw);
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            out.drop_without_applying_deltas();
        };

        for _ in 0..4 {
            step_frame(&mut app);
        }
        assert!(
            syncs
                .borrow()
                .iter()
                .any(|s| s.is_multiline && !s.is_password)
        );

        queue
            .borrow_mut()
            .push(PlatformTextEditEvent::InsertText("Hello".into()));
        queue.borrow_mut().push(PlatformTextEditEvent::Enter);
        queue
            .borrow_mut()
            .push(PlatformTextEditEvent::InsertText("World".into()));
        step_frame(&mut app);

        assert_eq!(app.view.text_draft, "Hello\nWorld");
    }

    #[test]
    fn android_ime_canvas_text_editing_never_interrupts_composition_in_steady_state() {
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        #[derive(Default)]
        struct EguiWinitImeSim {
            allow_ime: bool,
            show_soft_input_calls: usize,
            hide_soft_input_calls: usize,
        }

        impl EguiWinitImeSim {
            fn apply_platform_output(&mut self, ime: Option<&egui::output::IMEOutput>) {
                let allow_ime = ime.is_some();
                let is_toggling_ime = self.allow_ime != allow_ime;
                if is_toggling_ime {
                    self.allow_ime = allow_ime;
                    if allow_ime {
                        self.show_soft_input_calls += 1;
                    } else {
                        self.hide_soft_input_calls += 1;
                    }
                }
                if let Some(ime) = ime
                    && !is_toggling_ime
                    && ime.should_interrupt_composition
                {
                    self.hide_soft_input_calls += 1;
                    self.show_soft_input_calls += 1;
                }
            }
        }

        let queue: Rc<RefCell<Vec<PlatformTextEditEvent>>> = Rc::new(RefCell::new(Vec::new()));
        let ime_bottom: Rc<Cell<f32>> = Rc::new(Cell::new(0.0));

        let mut session = Session::open_web_cache(None);
        session.dismiss_welcome_banner();
        let hooks = PlatformHooks {
            prefer_touch_layout: true,
            safe_insets: Some(Box::new({
                let b = Rc::clone(&ime_bottom);
                move || SafeAreaInsets {
                    ime_bottom: b.get(),
                    ..SafeAreaInsets::ZERO
                }
            })),
            poll_text_edit_events: Some(Box::new({
                let q = Rc::clone(&queue);
                move || std::mem::take(&mut *q.borrow_mut())
            })),
            sync_ime_session: Some(Box::new(|_| {})),
            ..PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(session, hooks);
        let _ = app
            .session
            .execute("profile.dismissInfiniteThemeNotice", &json!({}));
        open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.view.active_modal = None;
        app.view.text_editing = true;
        app.view.text_editor_needs_focus = true;
        app.view.text_insert_position = [80.0, 100.0];
        app.view.text_draft.clear();

        let ctx = egui::Context::default();
        let mut time_s = 0.0;
        let mut sim = EguiWinitImeSim::default();
        let mut step_with_events = |app: &mut PaperCraftApp,
                                    events: Vec<egui::Event>|
         -> Option<egui::output::IMEOutput> {
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480.0, 800.0),
                )),
                events,
                time: Some(time_s),
                predicted_dt: 0.08,
                ..Default::default()
            };
            time_s += 0.08;
            app.raw_input_hook(&ctx, &mut raw);
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            let ime = out.platform_output.ime;
            out.drop_without_applying_deltas();
            ime
        };

        // Frame 1 acquires focus once and turns IME on.
        let ime0 = step_with_events(&mut app, Vec::new());
        sim.apply_platform_output(ime0.as_ref());
        assert!(ime0.is_some());
        assert_eq!(sim.show_soft_input_calls, 1);
        assert_eq!(sim.hide_soft_input_calls, 0);

        // Ramp ime_bottom (0 -> 80 -> 200 -> 320) and type text + newline without re-toggling IME.
        for (idx, &bottom) in [80.0_f32, 200.0, 320.0, 320.0, 320.0, 320.0]
            .iter()
            .enumerate()
        {
            ime_bottom.set(bottom);
            if idx == 1 {
                queue
                    .borrow_mut()
                    .push(PlatformTextEditEvent::InsertText("Notes".into()));
            } else if idx == 3 {
                queue.borrow_mut().push(PlatformTextEditEvent::Enter);
            } else if idx == 4 {
                queue
                    .borrow_mut()
                    .push(PlatformTextEditEvent::InsertText("Line2".into()));
            }
            let ime = step_with_events(&mut app, Vec::new());
            sim.apply_platform_output(ime.as_ref());
            let ime_out = ime.expect("IME must remain active across every editing frame");
            assert!(
                !ime_out.should_interrupt_composition,
                "steady-state frame {idx} must not interrupt IME composition"
            );
            assert_eq!(sim.show_soft_input_calls, 1);
            assert_eq!(sim.hide_soft_input_calls, 0);
        }
        assert_eq!(app.view.text_draft, "Notes\nLine2");

        // Commit inline text and verify IME disables cleanly with one hide call.
        canvas::commit_pending_text(&mut app);
        let ime_after_commit = step_with_events(&mut app, Vec::new());
        sim.apply_platform_output(ime_after_commit.as_ref());
        assert!(ime_after_commit.is_none());
        assert_eq!(sim.hide_soft_input_calls, 1);

        // Also test starting inline text editing via canvas tap (press + release), then 8 steady frames + typing.
        ime_bottom.set(0.0);
        app.view.text_insert_mode = true;
        let _ = step_with_events(&mut app, Vec::new());
        let tap_pos = app
            .view
            .last_canvas_rect
            .expect("canvas rect must be recorded")
            .center();
        let ime_press = step_with_events(
            &mut app,
            vec![
                egui::Event::PointerMoved(tap_pos),
                egui::Event::PointerButton {
                    pos: tap_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        sim.apply_platform_output(ime_press.as_ref());
        assert!(app.view.text_editing);
        assert!(ime_press.is_some());

        let ime_release = step_with_events(
            &mut app,
            vec![
                egui::Event::PointerMoved(tap_pos),
                egui::Event::PointerButton {
                    pos: tap_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        sim.apply_platform_output(ime_release.as_ref());
        let shows_after_tap = sim.show_soft_input_calls;
        let hides_after_tap = sim.hide_soft_input_calls;

        for frame_idx in 0..8 {
            if frame_idx == 2 {
                ime_bottom.set(320.0);
                queue
                    .borrow_mut()
                    .push(PlatformTextEditEvent::InsertText("Tapped".into()));
            }
            let ime = step_with_events(&mut app, Vec::new());
            sim.apply_platform_output(ime.as_ref());
            let ime_out = ime.expect("post-tap editing frame must keep IME active");
            assert!(
                !ime_out.should_interrupt_composition,
                "post-tap frame {frame_idx} must not interrupt IME composition"
            );
            assert_eq!(sim.show_soft_input_calls, shows_after_tap);
            assert_eq!(sim.hide_soft_input_calls, hides_after_tap);
        }
        assert_eq!(app.view.text_draft, "Tapped");
    }

    #[test]
    fn android_ime_bottom_canvas_text_keeps_ime_active_while_panning_above_keyboard() {
        use std::cell::Cell;
        use std::rc::Rc;

        let ime_bottom: Rc<Cell<f32>> = Rc::new(Cell::new(0.0));
        let mut session = Session::open_web_cache(None);
        session.dismiss_welcome_banner();
        let hooks = PlatformHooks {
            prefer_touch_layout: true,
            safe_insets: Some(Box::new({
                let b = Rc::clone(&ime_bottom);
                move || SafeAreaInsets {
                    ime_bottom: b.get(),
                    ..SafeAreaInsets::ZERO
                }
            })),
            sync_ime_session: Some(Box::new(|_| {})),
            ..PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(session, hooks);
        let _ = app
            .session
            .execute("profile.dismissInfiniteThemeNotice", &json!({}));
        open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.view.active_modal = None;

        let ctx = egui::Context::default();
        let mut time_s = 0.0;
        let mut step_frame = |app: &mut PaperCraftApp| -> Option<egui::output::IMEOutput> {
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480.0, 800.0),
                )),
                time: Some(time_s),
                predicted_dt: 0.08,
                ..Default::default()
            };
            time_s += 0.08;
            app.raw_input_hook(&ctx, &mut raw);
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            let ime = out.platform_output.ime;
            out.drop_without_applying_deltas();
            ime
        };

        // Settle editor viewport first with keyboard closed, then place inline text near bottom.
        for _ in 0..2 {
            let _ = step_frame(&mut app);
        }
        let avail = app.view.last_canvas_rect.expect("canvas rect");
        let zoom = f64::from(app.view.zoom.max(0.05));
        let target_screen = egui::pos2(avail.center().x, avail.bottom() - 80.0);
        assert!(target_screen.y > 480.0);
        app.view.text_editing = true;
        app.view.text_editor_needs_focus = true;
        app.view.text_draft = "Bottom note".into();
        app.view.text_prev_draft = app.view.text_draft.clone();
        app.view.text_insert_position = [
            (f64::from(target_screen.x) - app.view.pan[0]) / zoom,
            (f64::from(target_screen.y) - app.view.pan[1]) / zoom,
        ];

        // Frame 1 (ime_bottom = 0.0): editor renders visibly and claims IME.
        let ime1 = step_frame(&mut app);
        assert!(ime1.is_some());
        let initial_pan_y = app.view.pan[1];

        // Frame 2 (ime_bottom = 320.0): keyboard covers the text box before pan adjusts.
        ime_bottom.set(320.0);
        let ime2 = step_frame(&mut app).expect("IME must remain active while clipped by keyboard");
        assert!(!ime2.should_interrupt_composition);
        assert!(
            app.view.pan[1] < initial_pan_y,
            "expected upward pan when keyboard covers bottom text (initial={initial_pan_y}, now={})",
            app.view.pan[1]
        );

        // Frames 3..6: IME remains continuously active without interrupting composition and pan stabilizes.
        let mut prev_pan_y = app.view.pan[1];
        for frame in 3..=6 {
            let ime = step_frame(&mut app)
                .expect("IME must stay active as canvas settles above keyboard");
            assert!(
                !ime.should_interrupt_composition,
                "frame {frame} must not interrupt IME composition"
            );
            let cur_pan_y = app.view.pan[1];
            if frame == 6 {
                assert!(
                    (cur_pan_y - prev_pan_y).abs() < 0.5,
                    "expected pan[1] to stabilize, prev={prev_pan_y}, cur={cur_pan_y}"
                );
            }
            prev_pan_y = cur_pan_y;
        }
    }

    #[test]
    fn android_ime_oversized_text_cursor_does_not_oscillate_pan() {
        let mut session = Session::open_web_cache(None);
        session.dismiss_welcome_banner();
        let hooks = PlatformHooks {
            prefer_touch_layout: true,
            safe_insets: Some(Box::new(|| SafeAreaInsets {
                ime_bottom: 420.0,
                ..SafeAreaInsets::ZERO
            })),
            sync_ime_session: Some(Box::new(|_| {})),
            ..PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(session, hooks);
        let _ = app
            .session
            .execute("profile.dismissInfiniteThemeNotice", &json!({}));
        open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.view.active_modal = None;

        let ctx = egui::Context::default();
        let mut time_s = 0.0;
        let mut step_frame = |app: &mut PaperCraftApp| {
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480.0, 640.0),
                )),
                time: Some(time_s),
                predicted_dt: 0.08,
                ..Default::default()
            };
            time_s += 0.08;
            app.raw_input_hook(&ctx, &mut raw);
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            out.drop_without_applying_deltas();
        };

        step_frame(&mut app);
        app.view.zoom = 2.0;
        app.view.text_size_draft = 120.0;
        app.view.text_editing = true;
        app.view.text_editor_needs_focus = true;
        app.view.text_insert_position = [60.0, 80.0];
        app.view.text_draft = "Big".into();
        app.view.text_prev_draft = app.view.text_draft.clone();

        let mut pans = Vec::new();
        for _ in 0..6 {
            step_frame(&mut app);
            pans.push(app.view.pan[1]);
        }
        let tail_delta = (pans[5] - pans[4]).abs();
        assert!(
            tail_delta < 0.5,
            "oversized cursor pan must settle without oscillation, history={pans:?}"
        );
    }

    fn collect_test_shape_text_rects(
        shapes: &[egui::epaint::ClippedShape],
    ) -> Vec<(String, egui::Rect)> {
        fn visit(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::Shape::Text(t) => {
                    out.push((
                        t.galley.text().to_owned(),
                        egui::Rect::from_min_size(t.pos, t.galley.size()),
                    ));
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        visit(item, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for cs in shapes {
            visit(&cs.shape, &mut out);
        }
        out
    }

    fn find_lowest_text_rect_matching(
        shapes: &[egui::epaint::ClippedShape],
        needle: &str,
    ) -> egui::Rect {
        collect_test_shape_text_rects(shapes)
            .into_iter()
            .filter(|(txt, _)| txt.contains(needle))
            .max_by(|a, b| a.1.min.y.total_cmp(&b.1.min.y))
            .map(|(_, rect)| rect)
            .unwrap_or_else(|| panic!("missing painted text matching {needle:?}"))
    }

    #[derive(Default)]
    struct TestEguiWinitImeSim {
        allow_ime: bool,
        show_soft_input_calls: usize,
        hide_soft_input_calls: usize,
    }

    impl TestEguiWinitImeSim {
        fn apply(&mut self, ime: Option<egui::output::IMEOutput>) {
            let allow_ime = ime.is_some();
            let toggling = self.allow_ime != allow_ime;
            if toggling {
                self.allow_ime = allow_ime;
                if allow_ime {
                    self.show_soft_input_calls += 1;
                } else {
                    self.hide_soft_input_calls += 1;
                }
            }
            if let Some(ime) = ime
                && !toggling
                && ime.should_interrupt_composition
            {
                self.hide_soft_input_calls += 1;
                self.show_soft_input_calls += 1;
            }
        }
    }

    fn step_ui_screen(
        app: &mut PaperCraftApp,
        ctx: &egui::Context,
        screen_size: egui::Vec2,
        time_s: &mut f64,
        events: Vec<egui::Event>,
    ) -> (
        Option<egui::output::IMEOutput>,
        Vec<egui::epaint::ClippedShape>,
    ) {
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen_size)),
            events,
            time: Some(*time_s),
            predicted_dt: 0.08,
            ..Default::default()
        };
        *time_s += 0.08;
        app.raw_input_hook(ctx, &mut raw);
        let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
        let ime = out.platform_output.ime;
        let shapes = out.shapes.clone();
        out.drop_without_applying_deltas();
        (ime, shapes)
    }

    fn tap_ui_screen(
        app: &mut PaperCraftApp,
        ctx: &egui::Context,
        screen_size: egui::Vec2,
        time_s: &mut f64,
        pos: egui::Pos2,
    ) -> (
        Option<egui::output::IMEOutput>,
        Vec<egui::epaint::ClippedShape>,
    ) {
        let mut last = (None, Vec::new());
        for pressed in [true, false] {
            last = step_ui_screen(
                app,
                ctx,
                screen_size,
                time_s,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        last
    }

    #[test]
    #[allow(clippy::cognitive_complexity)]
    fn android_ime_portrait_login_modal_keeps_focus_and_ime_when_keyboard_opens() {
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        let queue: Rc<RefCell<Vec<PlatformTextEditEvent>>> = Rc::new(RefCell::new(Vec::new()));
        let syncs: Rc<RefCell<Vec<PlatformImeSession>>> = Rc::new(RefCell::new(Vec::new()));
        let show_kbd_calls: Rc<Cell<usize>> = Rc::new(Cell::new(0));
        let hide_kbd_calls: Rc<Cell<usize>> = Rc::new(Cell::new(0));
        let ime_bottom: Rc<Cell<f32>> = Rc::new(Cell::new(0.0));

        let mut session = Session::open_web_cache(None);
        session.dismiss_welcome_banner();
        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "Alex" }),
            )
            .unwrap();
        session
            .set_server_url_preference("https://sync.example.com")
            .unwrap();
        let _ = session.execute("profile.dismissInfiniteThemeNotice", &json!({}));

        let hooks = PlatformHooks {
            prefer_touch_layout: true,
            prefer_compact_phone_layout: true,
            safe_insets: Some(Box::new({
                let b = Rc::clone(&ime_bottom);
                move || SafeAreaInsets {
                    ime_bottom: b.get(),
                    ..SafeAreaInsets::ZERO
                }
            })),
            poll_text_edit_events: Some(Box::new({
                let q = Rc::clone(&queue);
                move || std::mem::take(&mut *q.borrow_mut())
            })),
            sync_ime_session: Some(Box::new({
                let s = Rc::clone(&syncs);
                move |sess| s.borrow_mut().push(sess.clone())
            })),
            show_soft_keyboard: Some(Box::new({
                let c = Rc::clone(&show_kbd_calls);
                move || c.set(c.get() + 1)
            })),
            hide_soft_keyboard: Some(Box::new({
                let c = Rc::clone(&hide_kbd_calls);
                move || c.set(c.get() + 1)
            })),
            ..PlatformHooks::default()
        };

        let mut app = PaperCraftApp::new(session, hooks);
        modal::open(&mut app, modal::ActiveModal::AddAccount);

        let ctx = egui::Context::default();
        let screen_size = egui::vec2(412.0, 880.0);
        let mut time_s = 0.0;
        let mut sim = TestEguiWinitImeSim::default();

        let mut shapes = Vec::new();
        for _ in 0..8 {
            let (_, s) = step_ui_screen(&mut app, &ctx, screen_size, &mut time_s, Vec::new());
            shapes = s;
        }
        assert_eq!(sim.show_soft_input_calls, 0);
        assert_eq!(hide_kbd_calls.get(), 0);

        // Tap Email input in portrait (ime_bottom == 0).
        let email_pos = find_lowest_text_rect_matching(&shapes, "Enter email address...").center();
        let (ime_down, _) = step_ui_screen(
            &mut app,
            &ctx,
            screen_size,
            &mut time_s,
            vec![
                egui::Event::PointerMoved(email_pos),
                egui::Event::PointerButton {
                    pos: email_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        sim.apply(ime_down);
        assert!(ime_down.is_some());
        let email_id = ctx
            .memory(|m| m.focused())
            .expect("email input should be focused on press");

        let (ime_up, _) = step_ui_screen(
            &mut app,
            &ctx,
            screen_size,
            &mut time_s,
            vec![
                egui::Event::PointerMoved(email_pos),
                egui::Event::PointerButton {
                    pos: email_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        sim.apply(ime_up);
        assert!(ime_up.is_some());
        assert_eq!(ctx.memory(|m| m.focused()), Some(email_id));
        assert!(show_kbd_calls.get() >= 1);

        // Soft keyboard opens in portrait (ime_bottom: 0 -> 140 -> 340), activating modal ScrollArea.
        let hides_before_ramp = sim.hide_soft_input_calls;
        for &bottom in &[140.0_f32, 340.0, 340.0, 340.0] {
            ime_bottom.set(bottom);
            let (ime, _) = step_ui_screen(&mut app, &ctx, screen_size, &mut time_s, Vec::new());
            sim.apply(ime);
            let ime_out =
                ime.expect("IME must stay active while portrait modal adapts to keyboard");
            assert!(!ime_out.should_interrupt_composition);
            assert_eq!(ctx.memory(|m| m.focused()), Some(email_id));
            assert_eq!(sim.hide_soft_input_calls, hides_before_ramp);
            assert_eq!(hide_kbd_calls.get(), 0);
        }

        queue
            .borrow_mut()
            .push(PlatformTextEditEvent::InsertText("alex@example.com".into()));
        let (ime_typed, s) = step_ui_screen(&mut app, &ctx, screen_size, &mut time_s, Vec::new());
        shapes = s;
        sim.apply(ime_typed);
        assert_eq!(app.view.account.email_or_username, "alex@example.com");
        assert!(ime_typed.is_some());
        assert_eq!(hide_kbd_calls.get(), 0);

        // Tap Password input while keyboard is open.
        let pw_pos = find_lowest_text_rect_matching(&shapes, "Minimum 8 characters").center();
        let (ime_pw_tap, s) = tap_ui_screen(&mut app, &ctx, screen_size, &mut time_s, pw_pos);
        shapes = s;
        sim.apply(ime_pw_tap);
        assert!(ime_pw_tap.is_some());
        assert!(syncs.borrow().last().is_some_and(|s| s.is_password));
        queue
            .borrow_mut()
            .push(PlatformTextEditEvent::InsertText("secret123".into()));
        let (ime_pw, _) = step_ui_screen(&mut app, &ctx, screen_size, &mut time_s, Vec::new());
        sim.apply(ime_pw);
        assert_eq!(app.view.account.password, "secret123");
        assert_eq!(hide_kbd_calls.get(), 0);

        // Switch to Local Account subflow (auto-focus + slide animation must settle without dropping focus).
        let local_tab_pos = find_lowest_text_rect_matching(&shapes, "Local Account").center();
        let _ = tap_ui_screen(&mut app, &ctx, screen_size, &mut time_s, local_tab_pos);
        let mut ime_after_tab = None;
        for _ in 0..12 {
            let (ime, _) = step_ui_screen(&mut app, &ctx, screen_size, &mut time_s, Vec::new());
            ime_after_tab = ime;
        }
        assert!(
            ime_after_tab.is_some(),
            "auto-focused local nickname must keep IME after slide transition"
        );
        assert!(ctx.memory(|m| m.focused()).is_some());
        queue
            .borrow_mut()
            .push(PlatformTextEditEvent::InsertText("Estudos".into()));
        let (ime_local, _) = step_ui_screen(&mut app, &ctx, screen_size, &mut time_s, Vec::new());
        assert!(ime_local.is_some());
        assert_eq!(app.view.account.new_profile_name, "Estudos");

        // Closing modal cleanly hides soft keyboard once.
        modal::close(&mut app);
        for _ in 0..6 {
            let _ = step_ui_screen(&mut app, &ctx, screen_size, &mut time_s, Vec::new());
        }
        assert_eq!(hide_kbd_calls.get(), 1);
    }

    #[test]
    fn android_ime_portrait_popovers_keep_focus_when_keyboard_opens() {
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        let queue: Rc<RefCell<Vec<PlatformTextEditEvent>>> = Rc::new(RefCell::new(Vec::new()));
        let ime_bottom: Rc<Cell<f32>> = Rc::new(Cell::new(0.0));

        let mut session = Session::open_web_cache(None);
        session.dismiss_welcome_banner();
        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "Alex" }),
            )
            .unwrap();
        let hooks = PlatformHooks {
            prefer_touch_layout: true,
            prefer_compact_phone_layout: true,
            safe_insets: Some(Box::new({
                let b = Rc::clone(&ime_bottom);
                move || SafeAreaInsets {
                    ime_bottom: b.get(),
                    ..SafeAreaInsets::ZERO
                }
            })),
            poll_text_edit_events: Some(Box::new({
                let q = Rc::clone(&queue);
                move || std::mem::take(&mut *q.borrow_mut())
            })),
            sync_ime_session: Some(Box::new(|_| {})),
            ..PlatformHooks::default()
        };

        let mut app = PaperCraftApp::new(session, hooks);
        let _ = app
            .session
            .execute("profile.dismissInfiniteThemeNotice", &json!({}));
        open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.view.active_modal = None;

        let ctx = egui::Context::default();
        let screen_size = egui::vec2(412.0, 880.0);
        let mut time_s = 0.0;
        let mut step_with = |app: &mut PaperCraftApp, events: Vec<egui::Event>| {
            step_ui_screen(app, &ctx, screen_size, &mut time_s, events)
        };

        // Part A: Color Picker popover crossing viewport.height() < 460.0 when keyboard opens.
        app.view.color_picker.open_wildcard(
            PenKind::FountainPen,
            papercraft_color::Color::BLACK,
            egui::Rect::from_min_size(egui::pos2(120.0, 60.0), egui::vec2(32.0, 32.0)),
        );
        let mut cp_shapes = Vec::new();
        for _ in 0..4 {
            let (_, s) = step_with(&mut app, Vec::new());
            cp_shapes = s;
        }
        let hex_rect = find_lowest_text_rect_matching(&cp_shapes, "#000000");
        let hex_pos = egui::pos2(hex_rect.right() + 6.0, hex_rect.center().y);
        for pressed in [true, false] {
            let _ = step_with(
                &mut app,
                vec![
                    egui::Event::PointerMoved(hex_pos),
                    egui::Event::PointerButton {
                        pos: hex_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        let hex_id = ctx
            .memory(|m| m.focused())
            .expect("color picker hex input should be focused");

        ime_bottom.set(460.0);
        for _ in 0..3 {
            let (ime, _) = step_with(&mut app, Vec::new());
            assert!(ime.is_some());
            assert_eq!(ctx.memory(|m| m.focused()), Some(hex_id));
        }
        queue.borrow_mut().push(PlatformTextEditEvent::Backspace(7));
        queue
            .borrow_mut()
            .push(PlatformTextEditEvent::InsertText("#112233".into()));
        let (ime_cp, _) = step_with(&mut app, Vec::new());
        assert!(ime_cp.is_some());
        assert_eq!(app.view.color_picker.hex_draft, "#112233");
        app.view.color_picker.close();

        // Part B: Stickers popover crossing viewport.height() < 300.0 when keyboard opens.
        ime_bottom.set(0.0);
        app.view.elements_popover_open = true;
        let mut st_shapes = Vec::new();
        for _ in 0..4 {
            let (_, s) = step_with(&mut app, Vec::new());
            st_shapes = s;
        }
        let search_pos = find_lowest_text_rect_matching(&st_shapes, "Search...").center();
        for pressed in [true, false] {
            let _ = step_with(
                &mut app,
                vec![
                    egui::Event::PointerMoved(search_pos),
                    egui::Event::PointerButton {
                        pos: search_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        let search_id = ctx
            .memory(|m| m.focused())
            .expect("sticker search input should be focused");

        ime_bottom.set(600.0);
        for _ in 0..3 {
            let (ime, _) = step_with(&mut app, Vec::new());
            assert!(ime.is_some());
            assert_eq!(ctx.memory(|m| m.focused()), Some(search_id));
        }
        queue
            .borrow_mut()
            .push(PlatformTextEditEvent::InsertText("arrow".into()));
        let (ime_st, _) = step_with(&mut app, Vec::new());
        assert!(ime_st.is_some());
        assert_eq!(app.view.sticker_search, "arrow");
    }

    #[test]
    fn android_ime_caret_reposition_stale_dismiss_and_duplicate_winit_keys() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let queue: Rc<RefCell<Vec<PlatformTextEditEvent>>> = Rc::new(RefCell::new(Vec::new()));
        let syncs: Rc<RefCell<Vec<PlatformImeSession>>> = Rc::new(RefCell::new(Vec::new()));

        let mut session = Session::open_web_cache(None);
        session.dismiss_welcome_banner();
        let hooks = PlatformHooks {
            prefer_touch_layout: true,
            poll_text_edit_events: Some(Box::new({
                let q = Rc::clone(&queue);
                move || std::mem::take(&mut *q.borrow_mut())
            })),
            sync_ime_session: Some(Box::new({
                let s = Rc::clone(&syncs);
                move |sess| s.borrow_mut().push(sess.clone())
            })),
            ..PlatformHooks::default()
        };

        let mut app = PaperCraftApp::new(session, hooks);
        assert_eq!(
            app.view.active_modal,
            Some(modal::ActiveModal::FirstAccessNickname)
        );
        app.view.account.select_local_new_name = "Alice".into();

        let ctx = egui::Context::default();
        let screen_size = egui::vec2(480.0, 800.0);
        let mut time_s = 0.0;
        let mut step_with = |app: &mut PaperCraftApp, events: Vec<egui::Event>| {
            step_ui_screen(app, &ctx, screen_size, &mut time_s, events)
        };

        let mut shapes = Vec::new();
        for _ in 0..8 {
            let (_, s) = step_with(&mut app, Vec::new());
            shapes = s;
        }
        assert_eq!(syncs.borrow().len(), 1);
        assert_eq!(syncs.borrow()[0].text, "Alice");
        assert_eq!(
            (
                syncs.borrow()[0].selection_start_char,
                syncs.borrow()[0].selection_end_char
            ),
            (5, 5)
        );

        // 1. Tapping left edge of already-focused text must NOT sync on Pointer DOWN,
        // and MUST sync the updated caret on Pointer UP.
        let text_rect = find_lowest_text_rect_matching(&shapes, "Alice");
        let left_tap = egui::pos2(text_rect.left() + 1.0, text_rect.center().y);
        let syncs_before_down = syncs.borrow().len();
        let _ = step_with(
            &mut app,
            vec![
                egui::Event::PointerMoved(left_tap),
                egui::Event::PointerButton {
                    pos: left_tap,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(
            syncs.borrow().len(),
            syncs_before_down,
            "caret change must defer until pointer release"
        );

        // 2. Stale KeyboardDismissed arriving on the same frame as Pointer UP tap must NOT blur focus.
        queue
            .borrow_mut()
            .push(PlatformTextEditEvent::KeyboardDismissed);
        let (ime_after_up, _) = step_with(
            &mut app,
            vec![
                egui::Event::PointerMoved(left_tap),
                egui::Event::PointerButton {
                    pos: left_tap,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(ime_after_up.is_some());
        assert!(ctx.memory(|m| m.focused()).is_some());
        assert_eq!(syncs.borrow().len(), syncs_before_down + 1);
        let updated_sync = syncs.borrow().last().unwrap().clone();
        assert!(
            updated_sync.selection_start_char < 5,
            "expected caret moved left after tapping start, got {:?}",
            updated_sync
        );

        // 3. Overlapping raw winit Text/Backspace/Enter in same frame as PlatformTextEditEvent must not double-apply.
        let end_tap = egui::pos2(text_rect.right() + 12.0, text_rect.center().y);
        for pressed in [true, false] {
            let _ = step_with(
                &mut app,
                vec![
                    egui::Event::PointerMoved(end_tap),
                    egui::Event::PointerButton {
                        pos: end_tap,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        queue.borrow_mut().push(PlatformTextEditEvent::Backspace(1));
        queue
            .borrow_mut()
            .push(PlatformTextEditEvent::InsertText("a".into()));
        let _ = step_with(
            &mut app,
            vec![
                egui::Event::Key {
                    key: egui::Key::Backspace,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Key {
                    key: egui::Key::Backspace,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Text("X".into()),
            ],
        );
        assert_eq!(app.view.account.select_local_new_name, "Alica");
    }

    #[test]
    fn compact_phone_defaults_toolbar_to_left_without_overriding_tablets_desktop_or_user_choice() {
        use papercraft_doc::ToolbarPosition;

        let step_ui = |app: &mut PaperCraftApp, ctx: &egui::Context, size: egui::Vec2, t: f64| {
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                time: Some(t),
                predicted_dt: 0.016,
                ..Default::default()
            };
            app.raw_input_hook(ctx, &mut raw);
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            out.drop_without_applying_deltas();
        };

        // Desktop keeps ToolbarPosition::Top by default.
        let mut desktop_session = Session::default();
        desktop_session.dismiss_welcome_banner();
        let desktop_app = PaperCraftApp::new(desktop_session, PlatformHooks::default());
        assert_eq!(
            desktop_app.session.prefs.toolbar_position,
            ToolbarPosition::Top
        );
        assert!(!desktop_app.session.prefs.has_explicit_toolbar_position());

        // Tablet (smallestScreenWidthDp >= 600) also keeps ToolbarPosition::Top by default.
        let mut tablet_session = Session::default();
        tablet_session.dismiss_welcome_banner();
        let tablet_app = PaperCraftApp::new(
            tablet_session,
            PlatformHooks {
                prefer_touch_layout: true,
                smallest_screen_width_dp: Some(Box::new(|| 600)),
                ..PlatformHooks::default()
            },
        );
        assert_eq!(
            tablet_app.session.prefs.toolbar_position,
            ToolbarPosition::Top
        );
        assert!(!tablet_app.session.prefs.has_explicit_toolbar_position());

        // Compact phone flag fallback (when dp query isn't provided) defaults to Left transiently.
        let mut flag_session = Session::default();
        flag_session.dismiss_welcome_banner();
        let flag_app = PaperCraftApp::new(
            flag_session,
            PlatformHooks {
                prefer_touch_layout: true,
                prefer_compact_phone_layout: true,
                ..PlatformHooks::default()
            },
        );
        assert_eq!(
            flag_app.session.prefs.toolbar_position,
            ToolbarPosition::Left
        );
        assert!(!flag_app.session.prefs.toolbar_position_customized);

        // Smartphone (smallestScreenWidthDp < 600) starts with Left transiently without locking it.
        let phone_hooks = || PlatformHooks {
            prefer_touch_layout: true,
            prefer_compact_phone_layout: true,
            smallest_screen_width_dp: Some(Box::new(|| 360)),
            ..PlatformHooks::default()
        };
        let mut phone_session = Session::default();
        phone_session.dismiss_welcome_banner();
        let mut phone_app = PaperCraftApp::new(phone_session, phone_hooks());
        let _ = phone_app
            .session
            .execute("profile.dismissInfiniteThemeNotice", &json!({}));
        assert_eq!(
            phone_app.session.prefs.toolbar_position,
            ToolbarPosition::Left
        );
        assert!(!phone_app.session.prefs.toolbar_position_customized);

        // User remains free to switch toolbar position, which marks it customized and persists across frames & reopen.
        let ctx = egui::Context::default();
        let mut time_s = 0.02;
        for (pos_str, expected_pos) in [
            ("Top", ToolbarPosition::Top),
            ("Bottom", ToolbarPosition::Bottom),
            ("Right", ToolbarPosition::Right),
        ] {
            phone_app
                .session
                .execute("theme.set", &json!({ "toolbar_position": pos_str }))
                .expect("theme.set should accept user toolbar position");
            assert_eq!(phone_app.session.prefs.toolbar_position, expected_pos);
            assert!(phone_app.session.prefs.toolbar_position_customized);
            assert!(phone_app.session.prefs.has_explicit_toolbar_position());

            for size in [egui::vec2(390.0, 844.0), egui::vec2(844.0, 390.0)] {
                step_ui(&mut phone_app, &ctx, size, time_s);
                time_s += 0.03;
                assert_eq!(
                    phone_app.session.prefs.toolbar_position, expected_pos,
                    "user toolbar position must not revert to Left across phone rotations"
                );
            }
        }

        // Reopening a new PaperCraftApp on a smartphone preserves the saved custom position,
        // including an explicit user choice of Top.
        let saved_prefs = phone_app.session.prefs.clone();
        let mut reopened_session = Session::default();
        reopened_session.dismiss_welcome_banner();
        reopened_session.prefs = saved_prefs;
        let mut reopened_app = PaperCraftApp::new(reopened_session, phone_hooks());
        step_ui(
            &mut reopened_app,
            &ctx,
            egui::vec2(360.0, 800.0),
            time_s + 0.05,
        );
        assert_eq!(
            reopened_app.session.prefs.toolbar_position,
            ToolbarPosition::Right
        );
        assert!(reopened_app.session.prefs.toolbar_position_customized);
        assert!(reopened_app.session.prefs.has_explicit_toolbar_position());

        let _ = reopened_app
            .session
            .execute("theme.set", &json!({ "toolbar_position": "Top" }));
        let top_prefs = reopened_app.session.prefs.clone();
        let mut reopened_top_session = Session::default();
        reopened_top_session.dismiss_welcome_banner();
        reopened_top_session.prefs = top_prefs;
        let reopened_top_app = PaperCraftApp::new(reopened_top_session, phone_hooks());
        assert_eq!(
            reopened_top_app.session.prefs.toolbar_position,
            ToolbarPosition::Top
        );
        assert!(reopened_top_app.session.prefs.toolbar_position_customized);
        assert!(
            reopened_top_app
                .session
                .prefs
                .has_explicit_toolbar_position()
        );
    }

    const PHONE_PORTRAIT_INSETS: SafeAreaInsets = SafeAreaInsets {
        top: 24.0,
        bottom: 18.0,
        left: 0.0,
        right: 0.0,
        ime_bottom: 0.0,
    };

    const PHONE_LANDSCAPE_INSETS: SafeAreaInsets = SafeAreaInsets {
        top: 0.0,
        bottom: 16.0,
        left: 28.0,
        right: 28.0,
        ime_bottom: 0.0,
    };

    const PHONE_PORTRAIT_IME_INSETS: SafeAreaInsets = SafeAreaInsets {
        top: 24.0,
        bottom: 280.0,
        left: 0.0,
        right: 0.0,
        ime_bottom: 280.0,
    };

    const PHONE_LANDSCAPE_IME_INSETS: SafeAreaInsets = SafeAreaInsets {
        top: 0.0,
        bottom: 180.0,
        left: 28.0,
        right: 28.0,
        ime_bottom: 180.0,
    };

    fn visit_phone_shape_texts(
        shape: &egui::Shape,
        clip: egui::Rect,
        texts: &mut Vec<(String, egui::Rect)>,
        unaligned: &mut Vec<String>,
    ) {
        match shape {
            egui::Shape::Text(t) => {
                let txt = t.galley.text();
                let bounds = egui::Rect::from_min_size(t.pos, t.galley.size());
                if txt.contains("Unaligned") && clip.intersects(bounds) {
                    unaligned.push(txt.to_string());
                }
                texts.push((txt.to_string(), bounds));
            }
            egui::Shape::Vec(items) => {
                for item in items {
                    visit_phone_shape_texts(item, clip, texts, unaligned);
                }
            }
            _ => {}
        }
    }

    fn collect_phone_shape_texts_and_unaligned(
        shapes: &[egui::epaint::ClippedShape],
    ) -> (Vec<(String, egui::Rect)>, Vec<String>) {
        let mut texts = Vec::new();
        let mut unaligned = Vec::new();
        for c in shapes {
            visit_phone_shape_texts(&c.shape, c.clip_rect, &mut texts, &mut unaligned);
        }
        (texts, unaligned)
    }

    fn make_compact_phone_app(insets: SafeAreaInsets) -> PaperCraftApp {
        let mut session = Session::default();
        session.dismiss_welcome_banner();
        let hooks = PlatformHooks {
            prefer_touch_layout: true,
            prefer_compact_phone_layout: true,
            smallest_screen_width_dp: Some(Box::new(|| 360)),
            safe_insets: Some(Box::new(move || insets)),
            ..PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(session, hooks);
        let _ = app
            .session
            .execute("profile.dismissInfiniteThemeNotice", &json!({}));
        app
    }

    fn run_phone_step(
        app: &mut PaperCraftApp,
        ctx: &egui::Context,
        size: egui::Vec2,
        time_s: f64,
        label: &str,
    ) -> (egui::Rect, Vec<(String, egui::Rect)>) {
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            time: Some(time_s),
            predicted_dt: 0.016,
            ..Default::default()
        };
        app.raw_input_hook(ctx, &mut raw);
        let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
        let (texts, unaligned) = collect_phone_shape_texts_and_unaligned(&out.shapes);
        out.drop_without_applying_deltas();
        assert!(
            unaligned.is_empty(),
            "found Unaligned warnings on {label} at {size:?}: {unaligned:?}"
        );
        (safe_viewport_rect(app, ctx), texts)
    }

    #[test]
    fn smartphone_editor_portrait_landscape_and_ime_render_cleanly() {
        for (size, insets, label) in [
            (
                egui::vec2(360.0, 800.0),
                PHONE_PORTRAIT_INSETS,
                "portrait-360",
            ),
            (
                egui::vec2(390.0, 844.0),
                PHONE_PORTRAIT_INSETS,
                "portrait-390",
            ),
            (
                egui::vec2(412.0, 915.0),
                PHONE_PORTRAIT_INSETS,
                "portrait-412",
            ),
            (
                egui::vec2(800.0, 360.0),
                PHONE_LANDSCAPE_INSETS,
                "landscape-800",
            ),
            (
                egui::vec2(844.0, 390.0),
                PHONE_LANDSCAPE_INSETS,
                "landscape-844",
            ),
            (
                egui::vec2(360.0, 800.0),
                PHONE_PORTRAIT_IME_INSETS,
                "portrait-ime",
            ),
            (
                egui::vec2(800.0, 360.0),
                PHONE_LANDSCAPE_IME_INSETS,
                "landscape-ime",
            ),
        ] {
            let ctx = egui::Context::default();
            let mut app = make_compact_phone_app(insets);
            open_notebook_in_editor(&mut app, 0);
            app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
            let mut t = 0.02;

            // Default Left toolbar + Top & Bottom split toolbars.
            for toolbar_pos in ["Left", "Top", "Bottom"] {
                let _ = app
                    .session
                    .execute("theme.set", &json!({ "toolbar_position": toolbar_pos }));
                app.view.pages_sidebar_open = false;
                app.view.inspector_open = false;
                let (safe, _) = run_phone_step(
                    &mut app,
                    &ctx,
                    size,
                    t,
                    &format!("editor-{label}-{toolbar_pos}"),
                );
                t += 0.03;
                let canvas = app.view.last_canvas_rect.unwrap_or(egui::Rect::NOTHING);
                assert!(
                    canvas.is_positive(),
                    "canvas should stay positive in {label} ({toolbar_pos}): {canvas:?}"
                );
                assert!(canvas.left() >= safe.left() - 1.0);
                assert!(canvas.right() <= safe.right() + 1.0);
                assert!(canvas.top() >= safe.top() - 1.0);
                assert!(canvas.bottom() <= safe.bottom() + 1.0);
            }

            // Pages drawer open on Left toolbar.
            let _ = app
                .session
                .execute("theme.set", &json!({ "toolbar_position": "Left" }));
            app.view.pages_sidebar_open = true;
            app.view.inspector_open = false;
            let _ = run_phone_step(&mut app, &ctx, size, t, &format!("editor-pages-{label}"));
            t += 0.03;

            // Settings drawer tabs (Pen, Appearance, System).
            app.view.pages_sidebar_open = false;
            app.view.inspector_open = true;
            for tab in [
                SettingsTab::Pen,
                SettingsTab::Appearance,
                SettingsTab::System,
            ] {
                app.view.settings_tab = tab;
                let _ = run_phone_step(
                    &mut app,
                    &ctx,
                    size,
                    t,
                    &format!("editor-settings-{tab:?}-{label}"),
                );
                t += 0.03;
            }
            app.view.inspector_open = false;

            // Active editor popovers (Color Picker, Smoothing, Snap, Elements).
            let anchor = egui::Rect::from_min_size(egui::pos2(60.0, 96.0), egui::vec2(28.0, 28.0));
            app.view.color_picker.open_palettes(
                papercraft_doc::PenKind::FountainPen,
                papercraft_color::Color::BLACK,
                anchor,
            );
            let _ = run_phone_step(&mut app, &ctx, size, t, &format!("popover-color-{label}"));
            t += 0.03;
            app.view.color_picker.close();

            app.view.smoothing_popover_open = true;
            let _ = run_phone_step(
                &mut app,
                &ctx,
                size,
                t,
                &format!("popover-smoothing-{label}"),
            );
            t += 0.03;
            app.view.smoothing_popover_open = false;

            app.view.snap_popover_open = true;
            let _ = run_phone_step(&mut app, &ctx, size, t, &format!("popover-snap-{label}"));
            t += 0.03;
            app.view.snap_popover_open = false;

            app.view.elements_popover_open = true;
            let _ = run_phone_step(
                &mut app,
                &ctx,
                size,
                t,
                &format!("popover-elements-{label}"),
            );
            t += 0.03;
            app.view.elements_popover_open = false;

            // Text editing with IME open stays cleanly rendered and within safe rect.
            if insets.ime_bottom > 0.5 {
                app.view.text_editing = true;
                app.view.text_insert_position = [60.0, 110.0];
                app.view.text_draft = "Smartphone IME note".to_string();
                let (safe, _) =
                    run_phone_step(&mut app, &ctx, size, t, &format!("editor-text-ime-{label}"));
                let canvas = app.view.last_canvas_rect.unwrap_or(egui::Rect::NOTHING);
                assert!(canvas.bottom() <= safe.bottom() + 1.0);
                app.view.text_editing = false;
            }
        }
    }

    #[test]
    fn smartphone_home_library_portrait_landscape_and_ime_render_cleanly() {
        for (size, insets, label) in [
            (
                egui::vec2(360.0, 800.0),
                PHONE_PORTRAIT_INSETS,
                "home-portrait-360",
            ),
            (
                egui::vec2(390.0, 844.0),
                PHONE_PORTRAIT_INSETS,
                "home-portrait-390",
            ),
            (
                egui::vec2(800.0, 360.0),
                PHONE_LANDSCAPE_INSETS,
                "home-landscape-800",
            ),
            (
                egui::vec2(360.0, 800.0),
                PHONE_PORTRAIT_IME_INSETS,
                "home-portrait-ime",
            ),
        ] {
            let ctx = egui::Context::default();
            let mut app = make_compact_phone_app(insets);
            app.view.screen = AppScreen::Home;
            app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Home);
            let mut t = 0.02;

            for mode in [
                papercraft_doc::LibraryViewMode::Grid,
                papercraft_doc::LibraryViewMode::List,
            ] {
                app.session.prefs.library_view_mode = mode;
                app.view.inspector_open = false;
                app.view.library_search = if insets.ime_bottom > 0.5 {
                    "Welcome".to_string()
                } else {
                    String::new()
                };
                let (safe, _) =
                    run_phone_step(&mut app, &ctx, size, t, &format!("{label}-{mode:?}"));
                t += 0.03;
                let home = app.view.last_home_rect.unwrap_or(egui::Rect::NOTHING);
                assert!(
                    home.is_positive(),
                    "home rect should be positive for {label} ({mode:?})"
                );
                assert!(home.left() >= safe.left() - 1.0);
                assert!(home.right() <= safe.right() + 1.0);
                assert!(home.top() >= safe.top() - 1.0);
                assert!(home.bottom() <= safe.bottom() + 1.0);
            }

            // Profile drawer across all 4 sections.
            app.view.inspector_open = true;
            for section in [
                account_modal::ProfileSection::Accounts,
                account_modal::ProfileSection::Sync,
                account_modal::ProfileSection::Appearance,
                account_modal::ProfileSection::System,
            ] {
                app.view.account.profile_section = section;
                let _ = run_phone_step(
                    &mut app,
                    &ctx,
                    size,
                    t,
                    &format!("{label}-profile-{section:?}"),
                );
                t += 0.03;
            }
        }
    }

    #[test]
    fn smartphone_modals_portrait_landscape_and_ime_fit_safe_bounds() {
        let modals: &[(modal::ActiveModal, usize)] = &[
            (modal::ActiveModal::NewNotebook, 0),
            (modal::ActiveModal::NewNotebook, 1),
            (modal::ActiveModal::NotebookSettings, 0),
            (modal::ActiveModal::NotebookSettings, 1),
            (modal::ActiveModal::Export, 0),
            (modal::ActiveModal::NewFolder, 0),
            (modal::ActiveModal::AccountSync, 0),
            (modal::ActiveModal::KeyboardShortcuts, 0),
            (modal::ActiveModal::WelcomeBanner, 0),
            (modal::ActiveModal::InfiniteTheme, 0),
            (modal::ActiveModal::InfinitePresetEditor, 0),
            (modal::ActiveModal::SaveSticker, 0),
            (modal::ActiveModal::AboutLicenses, 0),
            (modal::ActiveModal::NotebookImport, 0),
        ];
        for (size, insets, label) in [
            (
                egui::vec2(360.0, 800.0),
                PHONE_PORTRAIT_INSETS,
                "modal-portrait",
            ),
            (
                egui::vec2(800.0, 360.0),
                PHONE_LANDSCAPE_INSETS,
                "modal-landscape",
            ),
            (
                egui::vec2(360.0, 800.0),
                PHONE_PORTRAIT_IME_INSETS,
                "modal-portrait-ime",
            ),
        ] {
            for &(active_modal, step) in modals {
                let ctx = egui::Context::default();
                let mut app = make_compact_phone_app(insets);
                open_notebook_in_editor(&mut app, 0);
                app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
                modal::open(&mut app, active_modal);
                match active_modal {
                    modal::ActiveModal::NewNotebook => app.view.new_notebook_step = step,
                    modal::ActiveModal::NotebookSettings => app.view.notebook_settings_step = step,
                    _ => {}
                }
                let mut safe = egui::Rect::NOTHING;
                let mut last_texts = Vec::new();
                for frame in 0..4 {
                    let (s, texts) = run_phone_step(
                        &mut app,
                        &ctx,
                        size,
                        0.02 + f64::from(frame) * 0.04,
                        &format!("{label}-{active_modal:?}-step{step}-f{frame}"),
                    );
                    safe = s;
                    last_texts = texts;
                }
                assert!(!last_texts.is_empty());
                if let Some(m_rect) = ctx.data(|d| {
                    d.get_temp::<egui::Rect>(egui::Id::unique((
                        "papercraft_test_modal_rect",
                        active_modal.id_tag(),
                    )))
                }) {
                    assert!(
                        m_rect.left() >= safe.left() - 2.0
                            && m_rect.right() <= safe.right() + 2.0
                            && m_rect.top() >= safe.top() - 2.0
                            && m_rect.bottom() <= safe.bottom() + 2.0,
                        "{active_modal:?} (step {step}) at {label} overflowed safe rect {safe:?}: modal={m_rect:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn notebook_archive_with_an_embedded_pdf_uses_the_notebook_picker() {
        assert!(
            FileDialogKind::Pcraft
                .open_extensions()
                .contains(&"goodnotes")
        );
        assert_eq!(FileDialogKind::Pcraft.extension(), "pcraft");
        assert!(!is_picked_pdf(&PickedOpenFile::Bytes {
            name: "Physics.goodnotes".into(),
            bytes: b"PK\x03\x04attachments/paper%PDF-1.7".to_vec(),
        }));
    }

    #[test]
    fn external_open_events_import_packages_open_notebooks_and_pdfs_and_surface_errors() {
        let mut src_session = Session::default();
        src_session
            .execute("notebook.create", &json!({ "title": "External Pkg Book" }))
            .unwrap();
        let pkg_bytes = src_session.export_package_bytes().unwrap();

        let mut single_session = Session::default();
        single_session
            .execute("notebook.create", &json!({ "title": "External Single" }))
            .unwrap();
        let pcraft_bytes = single_session.save_notebook_bytes().unwrap();
        let pdf_bytes = minimal_two_page_ui_pdf();

        let queue: std::rc::Rc<std::cell::RefCell<Vec<AsyncFileEvent>>> =
            std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let poll_q = std::rc::Rc::clone(&queue);
        let hooks = PlatformHooks {
            poll_file_events: Some(Box::new(move || std::mem::take(&mut *poll_q.borrow_mut()))),
            ..PlatformHooks::default()
        };

        let mut app = PaperCraftApp::new(Session::default(), hooks);
        // Simulate stale UI import state that must NOT hijack an external OS open intent.
        app.view.pending_template_import = Some(PendingTemplateImport::Image {
            apply_to_page: true,
            apply_to_new_notebook: false,
        });
        app.view.pdf_import_target = PdfImportTarget::InsertIntoActive;

        let ctx = egui::Context::default();
        let step = |ctx: &egui::Context, app: &mut PaperCraftApp, t: f64| {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(t),
                    predicted_dt: 0.02,
                    ..Default::default()
                },
                |ui| app.show_ui(ui),
            );
            out.drop_without_applying_deltas();
        };

        // 1. External .pcraftpkg import adds the packaged notebook even with opaque filename.
        queue
            .borrow_mut()
            .push(AsyncFileEvent::OpenedExternal(PickedOpenFile::Bytes {
                name: "document".to_string(),
                bytes: pkg_bytes,
            }));
        step(&ctx, &mut app, 0.05);
        assert!(app.view.pending_template_import.is_none());
        assert_eq!(app.view.pdf_import_error, None);
        assert!(
            app.session
                .notebooks
                .iter()
                .any(|d| d.title == "External Pkg Book"),
            "external package open must import packaged notebooks"
        );

        // 2. External .pcraft notebook opens straight into the Editor.
        queue
            .borrow_mut()
            .push(AsyncFileEvent::OpenedExternal(PickedOpenFile::Bytes {
                name: "SharedNote.pcraft".to_string(),
                bytes: pcraft_bytes,
            }));
        step(&ctx, &mut app, 0.10);
        assert_eq!(app.view.screen, AppScreen::Editor);
        assert_eq!(app.session.doc.title, "External Single");
        assert_eq!(app.view.pdf_import_error, None);

        // 3. External PDF creates a new notebook even if pdf_import_target was InsertIntoActive.
        let count_before_pdf = app.session.notebooks.len();
        app.view.pdf_import_target = PdfImportTarget::InsertIntoActive;
        queue
            .borrow_mut()
            .push(AsyncFileEvent::OpenedExternal(PickedOpenFile::Bytes {
                name: "Syllabus.pdf".to_string(),
                bytes: pdf_bytes,
            }));
        step(&ctx, &mut app, 0.15);
        assert_eq!(app.session.notebooks.len(), count_before_pdf + 1);
        assert_eq!(app.session.doc.title, "Syllabus");

        // 4. Unsupported/corrupt external payload surfaces a visible dismissible error.
        queue
            .borrow_mut()
            .push(AsyncFileEvent::OpenedExternal(PickedOpenFile::Bytes {
                name: "corrupt.pcraft".to_string(),
                bytes: b"not-a-papercraft-file".to_vec(),
            }));
        step(&ctx, &mut app, 0.20);
        assert!(app.view.pdf_import_error.is_some());

        queue.borrow_mut().push(AsyncFileEvent::Error(
            "Error: Unsupported file \"archive.zip\".".to_string(),
        ));
        step(&ctx, &mut app, 0.25);
        assert_eq!(
            app.view.pdf_import_error.as_deref(),
            Some("Error: Unsupported file \"archive.zip\".")
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn background_autosave_enqueue_returns_unsent_jobs_when_worker_channel_closes() {
        let (tx, rx) = mpsc::channel::<Vec<AutosaveJob>>();
        let (_failed_tx, failed_rx) = mpsc::channel::<(usize, PathBuf, String)>();
        drop(rx);

        let mut worker = BackgroundAutosave {
            tx: Some(tx),
            failed_rx,
            completed_ok_count: Arc::new(AtomicU64::new(0)),
            last_seen_ok: 0,
            handle: None,
        };
        let path = PathBuf::from("unsent-note.pcraft");
        let doc = Arc::new(Document::default());
        let jobs = vec![AutosaveJob {
            slot_idx: 0_usize,
            path: path.clone(),
            epoch: 1,
            doc: Arc::clone(&doc),
        }];

        let returned = worker
            .enqueue(jobs)
            .expect_err("closed autosave receiver must return unsent jobs");
        assert!(worker.tx.is_none());
        assert_eq!(returned.len(), 1);
        assert_eq!(returned[0].slot_idx, 0);
        assert_eq!(returned[0].path, path);

        // Subsequent enqueue with `tx == None` also returns jobs rather than dropping them.
        let again = worker
            .enqueue(returned)
            .expect_err("disconnected autosave worker must continue returning jobs");
        assert_eq!(again.len(), 1);
    }

    #[test]
    fn version_status_tooltip_matches_release_stage() {
        assert!(version_status_tooltip("0.9.6").contains("alpha"));
        assert!(version_status_tooltip("0.10.0").contains("alpha"));
        assert!(version_status_tooltip("0.11.0").contains("beta"));
        assert!(version_status_tooltip("1.0.0").contains("Stable"));
        assert!(version_status_tooltip("0.10.0-rc.2").contains("not a public release"));
        assert_eq!(
            display_version_tooltip(),
            version_status_tooltip(env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn os_clipboard_paste_hydrates_text_fields_over_empty_or_stale_fallback_events() {
        use std::sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        };

        let clipboard_slot = Arc::new(Mutex::new(Some("Sunset Theme\r\n".to_string())));
        let paste_flag = Arc::new(AtomicBool::new(false));
        let set_slot = Arc::clone(&clipboard_slot);
        let get_slot = Arc::clone(&clipboard_slot);
        let poll_flag = Arc::clone(&paste_flag);

        let hooks = PlatformHooks {
            clipboard_text: Some(Box::new(move || get_slot.lock().ok()?.clone())),
            set_clipboard_text: Some(Box::new(move |text| {
                if let Ok(mut guard) = set_slot.lock() {
                    *guard = Some(text.to_string());
                }
            })),
            paste_poll: Some(Box::new(move || poll_flag.swap(false, Ordering::Relaxed))),
            ..PlatformHooks::default()
        };

        let mut app = PaperCraftApp::new(Session::default(), hooks);
        let ctx = egui::Context::default();
        let field_id = egui::Id::unique("test_theme_name_field");
        let mut draft = String::new();
        let run_text_step =
            |c: &egui::Context, raw: egui::RawInput, buf: &mut String, focus: bool| {
                let mut out = c.run_ui(raw, |ui| {
                    let resp = ui.add(egui::TextEdit::singleline(buf).id(field_id));
                    if focus {
                        resp.request_focus();
                    }
                });
                out.textures_delta.clear();
            };

        // Frame 1: render and focus the single-line text field.
        run_text_step(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640.0, 480.0),
                )),
                ..Default::default()
            },
            &mut draft,
            true,
        );
        assert!(ctx.memory(|m| m.has_focus(field_id)));

        // Case 1 (Windows): `WH_GETMESSAGE` sets `paste_poll`, while `egui-winit` without the
        // `clipboard` feature pushes empty `Event::Paste("")`. OS text must still paste!
        paste_flag.store(true, Ordering::Relaxed);
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 480.0),
            )),
            events: vec![egui::Event::Paste(String::new())],
            ..Default::default()
        };
        <PaperCraftApp as eframe::App>::raw_input_hook(&mut app, &ctx, &mut raw);
        run_text_step(&ctx, raw, &mut draft, false);
        assert_eq!(draft, "Sunset Theme ");

        // Case 2 (Unix/macOS/Android `paste_poll` inactive or stale internal copy):
        // Simulate an earlier in-app copy followed by copying `#3A86FF` in the OS. Even if
        // `egui-winit` emits the stale in-app string, the live OS clipboard value must win.
        app.last_egui_copy_text = Some("Old In-App Copy".to_string());
        *clipboard_slot.lock().unwrap() = Some("#3A86FF".to_string());
        draft.clear();
        let mut raw_stale = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 480.0),
            )),
            events: vec![egui::Event::Paste("Old In-App Copy".to_string())],
            ..Default::default()
        };
        <PaperCraftApp as eframe::App>::raw_input_hook(&mut app, &ctx, &mut raw_stale);
        run_text_step(&ctx, raw_stale, &mut draft, false);
        assert_eq!(draft, "#3A86FF");

        // Case 3: Raw `Cmd/Ctrl+V` key press (without `paste_poll` and without pre-existing
        // `Event::Paste`) also hydrates from OS clipboard (`hooks.clipboard_text`).
        *clipboard_slot.lock().unwrap() = Some("user@papercraft.ink".to_string());
        draft.clear();
        let mut raw_key = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 480.0),
            )),
            events: vec![egui::Event::Key {
                key: egui::Key::V,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }],
            ..Default::default()
        };
        <PaperCraftApp as eframe::App>::raw_input_hook(&mut app, &ctx, &mut raw_key);
        run_text_step(&ctx, raw_key, &mut draft, false);
        assert_eq!(draft, "user@papercraft.ink");

        // Case 4 (Image paste present): existing `Event::PasteImage` must not be overridden.
        let mut raw_img = egui::RawInput {
            events: vec![egui::Event::PasteImage(Arc::new(
                egui::ColorImage::example(),
            ))],
            ..Default::default()
        };
        <PaperCraftApp as eframe::App>::raw_input_hook(&mut app, &ctx, &mut raw_img);
        assert!(
            raw_img
                .events
                .iter()
                .all(|e| matches!(e, egui::Event::PasteImage(_)))
        );

        // Case 5 (Web / default hooks without `clipboard_text`): browser `Event::Paste` passes
        // through untouched into `TextEdit`.
        let mut web_app = PaperCraftApp::default();
        let mut web_draft = String::new();
        let web_ctx = egui::Context::default();
        run_text_step(
            &web_ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640.0, 480.0),
                )),
                ..Default::default()
            },
            &mut web_draft,
            true,
        );
        let mut web_raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 480.0),
            )),
            events: vec![egui::Event::Paste("Web Clipboard".to_string())],
            ..Default::default()
        };
        <PaperCraftApp as eframe::App>::raw_input_hook(&mut web_app, &web_ctx, &mut web_raw);
        run_text_step(&web_ctx, web_raw, &mut web_draft, false);
        assert_eq!(web_draft, "Web Clipboard");
    }

    #[test]
    fn resolve_storage_banner_covers_local_recovery_write_error_and_dismissible_warnings() {
        let dir = std::env::temp_dir().join(format!(
            "papercraft_banner_tests_{}_{}",
            std::process::id(),
            papercraft_sync_protocol::now_unix_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _guard = Guard(dir.clone());

        // 1. Healthy session shows no banner, and write errors show a Retry banner.
        let primary = Session::open_desktop_library(dir.clone());
        let profile_id = primary
            .active_local_profile()
            .unwrap()
            .local_profile_id
            .clone();
        let mut app = PaperCraftApp::new(primary, PlatformHooks::default());
        assert!(resolve_storage_banner(&app).is_none());

        app.session
            .record_local_write_error("disk full".to_string());
        assert!(matches!(
            resolve_storage_banner(&app),
            Some(StorageBannerKind::Error {
                retry: StorageRetryTarget::Local,
                ..
            })
        ));
        app.session.clear_local_write_error();
        assert!(resolve_storage_banner(&app).is_none());

        // 2. Concurrent instance holding lock forces read-only error banner.
        let secondary = Session::open_desktop_library(dir.clone());
        let locked_app = PaperCraftApp::new(secondary, PlatformHooks::default());
        assert!(matches!(
            resolve_storage_banner(&locked_app),
            Some(StorageBannerKind::Error {
                retry: StorageRetryTarget::None,
                ..
            })
        ));
        drop(locked_app);
        drop(app);

        // 3. Corrupt studio_prefs.json and corrupt notebook emit dismissible warnings.
        let prof_dir = papercraft_sync::profile_library_dir(&dir, &profile_id);
        std::fs::write(prof_dir.join("studio_prefs.json"), b"{bad").unwrap();
        std::fs::write(prof_dir.join("broken.ncraft"), b"bad").unwrap();
        let warned_session = Session::open_desktop_library(dir);
        let mut warned_app = PaperCraftApp::new(warned_session, PlatformHooks::default());
        assert!(matches!(
            resolve_storage_banner(&warned_app),
            Some(StorageBannerKind::Warning {
                dismiss: StorageDismissTarget::LocalPrefs,
                ..
            })
        ));
        warned_app.local_storage_prefs_warning_dismissed = true;
        assert!(matches!(
            resolve_storage_banner(&warned_app),
            Some(StorageBannerKind::Warning {
                dismiss: StorageDismissTarget::LocalDecode,
                ..
            })
        ));
        warned_app.local_storage_decode_warning_dismissed = true;
        assert!(resolve_storage_banner(&warned_app).is_none());
    }
}
