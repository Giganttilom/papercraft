//! L5 headless engine session and command registry.

#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod commands;
mod ink_archive;
pub mod library;
pub mod sync_state;
pub mod web_storage;

pub use commands::{
    PackageImportSummary, PdfExportJob, PdfImportMode, PreparedPdfImport,
    prepare_pdf_import_from_bytes, prepare_pdf_import_from_path,
};
pub use ink_archive::{
    ArchiveImport, ArchiveImportReport, ImportedNotebook, MAX_FOLDER_ARCHIVE_BYTES,
    NotebookArchiveKind, PreparedArchiveImport, archive_kind,
};
pub use library::{
    AutosaveJob, LocalStorageStatus, PathIoCoordinator, TrashedNotebook, default_library_dir,
};
pub use papercraft_compose::{
    DetectedLatexFormula, MAX_MIXED_MATH_SEGMENTS, MathRenderError, MixedLayoutLine, MixedLineItem,
    MixedMathBox, MixedMathSegment, MixedMathSegmentKind, MixedTextLayout, MixedTextRun,
    PdfDocumentSummary, PdfError, PdfExportStep, PdfPageRenderer, ROBOTO_BOLD_ITALIC_TTF,
    ROBOTO_BOLD_TTF, ROBOTO_ITALIC_TTF, ROBOTO_REGULAR_TTF, RenderedMathSvg, RenderedPdfPage,
    SvgDocumentInfo, detect_pasted_latex_formula, is_mhchem_formula, is_valid_math_segment,
    layout_mixed_text_item, looks_like_svg_bytes, matching_text_size_for_math_scale,
    measure_text_item_size, normalize_and_validate_svg, normalize_math_delimiters,
    preprocess_latex_formula, render_math_equation, render_math_equation_cached,
    render_pdf_page_png, render_svg_to_rgba_premultiplied, scan_mixed_math_segments,
    strip_math_delimiters, text_has_mixed_math_delimiters, with_pdf_renderer,
};
pub use papercraft_format::{looks_like_package_bytes, looks_like_sticker_pack_bytes};

use std::collections::HashSet;
use std::sync::Arc;

use papercraft_color::Color;
use papercraft_doc::{
    Document, EraserMode, GeometricShape, HighlighterMode, InkStroke, MAX_PAGE_SHAPES,
    PageSelectionClipboard, PenKind, PenSettings, StrokeId, StrokeSample, UserStudioConfig,
};
use papercraft_geom::Point;
use papercraft_ops::History;
use papercraft_paint::eraser::erase_strokes_and_highlighter_shapes;
use papercraft_paint::spline::{
    densify_linear, predict_live_tip, resample_centripetal_catmull_rom,
};
use papercraft_paint::stabilizer::StrokeStabilizer;
use papercraft_paint::{
    ScribbleErasePlan, build_open_polygon_shape, evaluate_scribble_erase, evaluate_spine,
    finalize_smoothed_samples, recognize_drawn_shape, simplify_committed_spine,
    smooth_stroke_samples, straighten_drawn_polyline_with_closure,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("unknown command `{0}`")]
    UnknownCommand(String),
    #[error("invalid parameters for `{command}`: {reason}")]
    InvalidParams { command: String, reason: String },
}

/// Active selection, drawing, or erasing tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ToolKind {
    Select,
    Pen(PenKind),
    Eraser,
    LaserPointer,
}

impl Default for ToolKind {
    fn default() -> Self {
        Self::Pen(PenKind::FountainPen)
    }
}

/// Result committed when finishing an interactive canvas draw stroke.
#[derive(Clone, Debug, PartialEq)]
pub enum FinishedLiveDraw {
    Stroke(StrokeId),
    Shape {
        index: usize,
        shape: GeometricShape,
    },
    Erased {
        stroke_ids: Vec<StrokeId>,
        shape_indices: Vec<usize>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct StraightLineDynamics {
    pressure: f32,
    tilt_x: f32,
    tilt_y: f32,
    constant_mouse_pressure: bool,
    speed_px_per_ms: f64,
}

/// In-progress ink stroke before commit.
#[derive(Clone, Debug)]
pub struct LiveStroke {
    pub pen: PenSettings,
    pub zoom: f32,
    pub straight_line: bool,
    pub straight_line_locked: bool,
    pub recognized_shape: Option<GeometricShape>,
    pub scribble_erase_plan: Option<ScribbleErasePlan>,
    pub stabilizer: StrokeStabilizer,
    pub raw_points: Vec<StrokeSample>,
    pub stabilized_points: Vec<StrokeSample>,
    pub smoothed_preview: Vec<StrokeSample>,
    pub preview_dirty: bool,
    pub preview_generation: u64,
    scribble_eval_raw_len: usize,
    frozen_stabilized_count: usize,
    frozen_preview: Vec<StrokeSample>,
    locked_line_dynamics: Option<StraightLineDynamics>,
    straightened_points: Option<Vec<StrokeSample>>,
}

impl LiveStroke {
    pub fn preview_samples(&self) -> Vec<StrokeSample> {
        let mut out = self.smoothed_preview.clone();
        if !self.straight_line
            && !self.pen.smoothing.is_smoothing_disabled()
            && let Some(tip) = predict_live_tip(&out, self.pen.smoothing.prediction_ms)
        {
            out.push(tip);
        }
        out
    }

    #[must_use]
    pub fn frozen_preview_len(&self) -> usize {
        self.frozen_preview.len()
    }

    #[must_use]
    pub fn predicted_tip(&self) -> Option<StrokeSample> {
        if self.straight_line || self.pen.smoothing.is_smoothing_disabled() {
            return None;
        }
        predict_live_tip(&self.smoothed_preview, self.pen.smoothing.prediction_ms)
    }

    pub fn string_tether(&self) -> Option<(Point, Point)> {
        self.stabilizer.string_tether()
    }

    /// True when the live preview represents a single adjustable straight line (not a polygon or shape).
    #[must_use]
    pub fn is_single_straight_line(&self) -> bool {
        self.recognized_shape.is_none()
            && self.straightened_points.is_none()
            && (self.straight_line || self.straight_line_locked)
    }

    /// True when Draw & Hold has locked a single two-point straight line.
    #[must_use]
    pub fn is_locked_single_straight_line(&self) -> bool {
        self.recognized_shape.is_none()
            && self.straightened_points.is_none()
            && self.straight_line_locked
    }
}

/// In-progress eraser drag.
#[derive(Clone, Debug)]
pub struct LiveEraser {
    pub mode: EraserMode,
    pub highlighter_only: bool,
    pub radius: f64,
    pub path: Vec<(Point, f64)>,
    pub snapshot_before: Arc<Document>,
    pub modified: bool,
}

/// Maximum number of open notebooks kept in one workspace session.
pub const MAX_NOTEBOOKS: usize = 256;

/// Complete headless PaperCraft editing session.
#[derive(Clone, Debug)]
pub struct Session {
    pub doc: Arc<Document>,
    pub notebooks: Vec<Arc<Document>>,
    pub trashed_notebooks: Vec<TrashedNotebook>,
    pub active_notebook: usize,
    pub last_export_status: Option<String>,
    pub revision: u64,
    pub history: History,
    pub active_tool: ToolKind,
    pub last_pen_kind: PenKind,
    pub pens: [PenSettings; 5],
    pub active_custom_presets: [Option<String>; 5],
    pub eraser_mode: EraserMode,
    pub eraser_size: f32,
    pub eraser_highlighter_only: bool,
    pub highlighter_mode: HighlighterMode,
    pub straight_line_hold: bool,
    pub straight_line_angle_snap: bool,
    pub zoom: f32,
    pub live_stroke: Option<LiveStroke>,
    pub live_eraser: Option<LiveEraser>,
    pub clipboard: Option<PageSelectionClipboard>,
    pub prefs: UserStudioConfig,
    pub read_only_notebooks: HashSet<String>,
    pub(crate) library: library::LibraryState,
    pub(crate) sync: sync_state::SessionSyncState,
}

impl Default for Session {
    fn default() -> Self {
        Self::new(Document::default())
    }
}

impl Session {
    pub fn new(mut doc: Document) -> Self {
        doc.sync_active_to_pages();
        let doc = Arc::new(doc);
        let mut session = Self {
            doc: Arc::clone(&doc),
            notebooks: vec![doc],
            trashed_notebooks: Vec::new(),
            active_notebook: 0,
            last_export_status: None,
            revision: 1,
            history: History::default(),
            active_tool: ToolKind::Pen(PenKind::FountainPen),
            last_pen_kind: PenKind::FountainPen,
            pens: [
                PenSettings::fountain_pen(),
                PenSettings::ball_pen(),
                PenSettings::brush_pen(),
                PenSettings::highlighter(),
                PenSettings::pencil(),
            ],
            active_custom_presets: [None, None, None, None, None],
            eraser_mode: EraserMode::StrokeEraser,
            eraser_size: 22.0,
            eraser_highlighter_only: false,
            highlighter_mode: HighlighterMode::Freehand,
            straight_line_hold: false,
            straight_line_angle_snap: false,
            zoom: 1.0,
            live_stroke: None,
            live_eraser: None,
            clipboard: None,
            prefs: UserStudioConfig::default(),
            read_only_notebooks: HashSet::new(),
            library: library::LibraryState {
                slot_files: vec![None],
                slot_dirty: vec![false],
                slot_view_dirty: vec![false],
                ..Default::default()
            },
            sync: sync_state::SessionSyncState::default(),
        };
        session.apply_pen_size_preferences();
        session
    }

    pub fn execute(&mut self, id: &str, params: &Value) -> Result<Value, EngineError> {
        commands::execute(self, id, params)
    }

    /// Builds a normalized read-only [`papercraft_doc::SavedElement`] preview from selection targets.
    #[must_use]
    pub fn preview_element_from_targets(
        &self,
        targets: &[Value],
    ) -> Option<papercraft_doc::SavedElement> {
        commands::preview_element_from_targets(&self.doc, targets)
    }

    /// Sets the active tool and updates [`Self::last_pen_kind`] whenever a pen tool is chosen.
    pub fn set_active_tool(&mut self, tool: ToolKind) {
        self.active_tool = tool;
        if let ToolKind::Pen(kind) = tool {
            self.last_pen_kind = kind;
        }
    }

    pub fn active_pen_kind(&self) -> PenKind {
        match self.active_tool {
            ToolKind::Pen(k) => k,
            ToolKind::Select | ToolKind::Eraser | ToolKind::LaserPointer => self.last_pen_kind,
        }
    }

    pub fn pen(&self, kind: PenKind) -> &PenSettings {
        &self.pens[kind.index()]
    }

    pub fn pen_mut(&mut self, kind: PenKind) -> &mut PenSettings {
        &mut self.pens[kind.index()]
    }

    /// Returns the currently selected custom preset ID for `kind` if it still exists in `prefs`.
    #[must_use]
    pub fn active_custom_preset(&self, kind: PenKind) -> Option<&str> {
        let id = self.active_custom_presets[kind.index()].as_deref()?;
        self.prefs
            .custom_presets
            .iter()
            .any(|preset| preset.id == id && preset.settings.kind == kind)
            .then_some(id)
    }

    /// Sets the selected custom preset ID for `kind`.
    pub fn set_active_custom_preset(&mut self, kind: PenKind, id: Option<String>) {
        self.active_custom_presets[kind.index()] = id;
    }

    pub(crate) fn clear_active_custom_preset_by_id(&mut self, id: &str) {
        for slot in &mut self.active_custom_presets {
            if slot.as_deref() == Some(id) {
                *slot = None;
            }
        }
    }

    fn read_only_key(doc: &Document, index: usize) -> String {
        if doc.id.is_empty() {
            format!("__slot_{index}")
        } else {
            doc.id.clone()
        }
    }

    /// Returns `true` when the active notebook is locked against edits.
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.read_only_notebooks
            .contains(&Self::read_only_key(&self.doc, self.active_notebook))
    }

    /// Returns `true` when the notebook at `index` is locked against edits.
    #[must_use]
    pub fn is_notebook_read_only(&self, index: usize) -> bool {
        if index == self.active_notebook {
            return self.is_read_only();
        }
        self.notebooks.get(index).is_some_and(|doc| {
            self.read_only_notebooks
                .contains(&Self::read_only_key(doc, index))
        })
    }

    /// Locks or unlocks editing for the active notebook and returns the updated state.
    pub fn set_read_only(&mut self, read_only: bool) -> bool {
        let key = Self::read_only_key(&self.doc, self.active_notebook);
        if read_only {
            self.cancel_live_stroke();
            self.cancel_live_eraser();
            self.read_only_notebooks.insert(key);
            true
        } else {
            self.read_only_notebooks.remove(&key);
            false
        }
    }

    pub(crate) fn apply_pen_size_preferences(&mut self) {
        let sizes = self.prefs.pen_sizes;
        let smoothings = self.prefs.pen_smoothings.clone();
        for kind in PenKind::ALL {
            if let Some(pen) = self.pens.get_mut(kind.index()) {
                if let Some(size) = sizes.get(kind.index()) {
                    pen.size = *size;
                }
                if let Some(smoothing) = smoothings.get(kind.index()) {
                    pen.smoothing = smoothing.sanitized();
                }
            }
        }
    }

    pub fn active_pen(&self) -> &PenSettings {
        self.pen(self.active_pen_kind())
    }

    pub fn active_pen_mut(&mut self) -> &mut PenSettings {
        let kind = self.active_pen_kind();
        self.pen_mut(kind)
    }

    pub fn bump_revision(&mut self) {
        self.revision = self.revision.saturating_add(1);
    }

    pub fn is_straight_line_active(&self, kind: PenKind) -> bool {
        self.straight_line_hold
            || (kind == PenKind::Highlighter && self.highlighter_mode == HighlighterMode::Straight)
    }

    /// Enables or disables 45-degree angle snapping on straight-line live previews.
    pub fn set_straight_line_angle_snap(&mut self, snap: bool) {
        if self.straight_line_angle_snap == snap {
            return;
        }
        self.straight_line_angle_snap = snap;
        if let Some(live) = self.live_stroke.as_mut()
            && live.straightened_points.is_none()
            && live.recognized_shape.is_none()
            && (live.straight_line || live.straight_line_locked)
        {
            live.preview_dirty = true;
        }
    }

    pub fn begin_live_stroke(&mut self, sample: StrokeSample) {
        self.cancel_live_stroke();
        self.cancel_live_eraser();
        if self.is_read_only() {
            return;
        }
        let pen = self.active_pen().sanitized();
        let straight_line = self.is_straight_line_active(pen.kind);
        let s = sample.sanitized();
        let mut stab = StrokeStabilizer::new(&pen.smoothing, self.zoom);
        let mut stabilized = Vec::with_capacity(64);
        stab.push(s, &mut stabilized);
        if stabilized.is_empty() {
            stabilized.push(s);
        }
        let preview = stabilized.clone();
        self.live_stroke = Some(LiveStroke {
            pen,
            zoom: self.zoom,
            straight_line,
            straight_line_locked: false,
            recognized_shape: None,
            scribble_erase_plan: None,
            stabilizer: stab,
            raw_points: vec![s],
            stabilized_points: stabilized,
            smoothed_preview: preview,
            preview_dirty: false,
            preview_generation: 0,
            scribble_eval_raw_len: 0,
            frozen_stabilized_count: 0,
            frozen_preview: Vec::new(),
            locked_line_dynamics: None,
            straightened_points: None,
        });
    }

    pub fn update_live_stroke(&mut self, sample: StrokeSample) {
        self.update_live_stroke_inner(sample, true);
    }

    /// Pushes a raw pointer sample into the live stroke without immediately re-evaluating
    /// the full preview spline, allowing multiple input samples per frame to coalesce.
    pub fn update_live_stroke_deferred(&mut self, sample: StrokeSample) {
        self.update_live_stroke_inner(sample, false);
    }

    pub(crate) fn refresh_live_scribble_plan(&mut self) {
        let Some(live) = self.live_stroke.as_ref() else {
            return;
        };
        let straight = live.straight_line_locked
            || live.straight_line
            || self.is_straight_line_active(live.pen.kind);
        let eligible = self.prefs.scribble_to_erase_enabled
            && !straight
            && live.recognized_shape.is_none()
            && live.pen.kind != PenKind::Highlighter
            && live.raw_points.len() >= 4
            && (!self.doc.strokes.is_empty() || !self.doc.shapes.is_empty());
        if !eligible {
            if let Some(live_mut) = self.live_stroke.as_mut() {
                live_mut.scribble_erase_plan = None;
                live_mut.scribble_eval_raw_len = live_mut.raw_points.len();
            }
            return;
        }
        if live.scribble_eval_raw_len == live.raw_points.len() {
            return;
        }
        let plan = evaluate_scribble_erase(
            &live.raw_points,
            live.pen.kind,
            live.pen.size,
            live.zoom,
            &self.doc.strokes,
            &self.doc.shapes,
        );
        if let Some(live_mut) = self.live_stroke.as_mut() {
            live_mut.scribble_erase_plan = plan;
            live_mut.scribble_eval_raw_len = live_mut.raw_points.len();
        }
    }

    /// Rebuilds the live stroke preview spline if deferred samples arrived since the last refresh.
    pub fn refresh_live_stroke_preview(&mut self) {
        let Some(live) = self.live_stroke.as_mut() else {
            return;
        };
        if !live.preview_dirty {
            return;
        }
        if live.straight_line
            && let Some(endpoints) = build_straight_line_endpoints(
                &live.raw_points,
                live.locked_line_dynamics,
                self.straight_line_angle_snap,
            )
        {
            live.frozen_stabilized_count = 0;
            live.frozen_preview.clear();
            live.smoothed_preview = densify_linear(&endpoints, 3.0);
            live.preview_generation = live.preview_generation.wrapping_add(1);
        } else {
            refresh_live_preview(live);
        }
        live.preview_dirty = false;
        self.refresh_live_scribble_plan();
    }

    fn update_live_stroke_inner(&mut self, sample: StrokeSample, refresh_now: bool) {
        let straight = self.live_stroke.as_ref().is_some_and(|live| {
            live.straight_line_locked || self.is_straight_line_active(live.pen.kind)
        });
        let snap_angle = self.straight_line_angle_snap;
        let Some(live) = self.live_stroke.as_mut() else {
            return;
        };
        if live.recognized_shape.is_some() || live.straightened_points.is_some() {
            // Once Draw & Hold latches a shape or straightened polyline, allow small tremor without
            // dropping the converted preview, or release to commit cleanly.
            return;
        }
        live.straight_line = straight;
        let s = sample.sanitized();
        live.raw_points.push(s);
        if straight {
            live.scribble_erase_plan = None;
            if refresh_now
                && let Some(endpoints) = build_straight_line_endpoints(
                    &live.raw_points,
                    live.locked_line_dynamics,
                    snap_angle,
                )
            {
                live.frozen_stabilized_count = 0;
                live.frozen_preview.clear();
                live.smoothed_preview = densify_linear(&endpoints, 3.0);
                live.preview_generation = live.preview_generation.wrapping_add(1);
                live.preview_dirty = false;
            } else if !refresh_now {
                live.preview_dirty = true;
            }
            return;
        }
        live.stabilizer.push(s, &mut live.stabilized_points);
        if refresh_now {
            refresh_live_preview(live);
            live.preview_dirty = false;
            self.refresh_live_scribble_plan();
        } else {
            live.preview_dirty = true;
        }
    }

    /// Evaluates the current live stroke for freehand geometric shape recognition ("Draw & Hold").
    /// Evaluates `raw_points` directly so buffered smoothing does not blur polygon corners or shrink loops,
    /// while using stabilized samples to estimate pen width.
    /// Returns `true` if a clean closed shape or arrow was recognized and latched.
    pub fn lock_live_stroke_recognized_shape(&mut self) -> bool {
        self.refresh_live_scribble_plan();
        let Some(live) = self.live_stroke.as_mut() else {
            return false;
        };
        if live.straight_line || live.straight_line_locked || live.recognized_shape.is_some() {
            return false;
        }
        let (shape_color, shape_width) = recognized_shape_style(live);
        let geom_samples = if live.raw_points.len() >= 6 {
            &live.raw_points
        } else {
            &live.stabilized_points
        };
        let geom_samples = if geom_samples.len() >= 6 {
            geom_samples
        } else {
            &live.raw_points
        };
        if let Some(mut shape) =
            recognize_drawn_shape(geom_samples, shape_color, shape_width, false)
        {
            shape.is_highlighter = live.pen.kind == PenKind::Highlighter;
            live.recognized_shape = Some(shape);
            live.scribble_erase_plan = None;
            true
        } else {
            false
        }
    }

    /// Converts the current live stroke to a straight line, an open multi-corner [`GeometricShape`],
    /// or a closed irregular straight-segment polyline until release.
    pub fn lock_live_stroke_straight(&mut self) -> bool {
        self.refresh_live_scribble_plan();
        let snap_angle = self.straight_line_angle_snap;
        let is_straight_mode = self
            .live_stroke
            .as_ref()
            .is_some_and(|live| self.is_straight_line_active(live.pen.kind));
        let Some(live) = self.live_stroke.as_mut() else {
            return false;
        };
        if is_straight_mode
            || live.straight_line
            || live.straight_line_locked
            || live.straightened_points.is_some()
            || live.recognized_shape.is_some()
            || live.scribble_erase_plan.is_some()
            || live.raw_points.len() < 2
        {
            return false;
        }
        let Some((mut vertices, is_closed)) =
            straighten_drawn_polyline_with_closure(&live.raw_points)
        else {
            return false;
        };
        if !is_closed && vertices.len() >= 3 {
            let corners: Vec<Point> = vertices.iter().map(|s| s.point()).collect();
            let (shape_color, shape_width) = recognized_shape_style(live);
            if let Some(mut open_shape) =
                build_open_polygon_shape(&corners, shape_color, shape_width)
            {
                open_shape.is_highlighter = live.pen.kind == PenKind::Highlighter;
                live.recognized_shape = Some(open_shape);
                live.scribble_erase_plan = None;
                live.straight_line = false;
                live.straight_line_locked = false;
                live.straightened_points = None;
                live.frozen_stabilized_count = 0;
                live.frozen_preview.clear();
                live.preview_generation = live.preview_generation.wrapping_add(1);
                live.preview_dirty = false;
                return true;
            }
        }
        let dynamics = extract_straight_line_dynamics(&live.raw_points);
        let preview = if vertices.len() == 2 {
            let Some(endpoints) =
                build_straight_line_endpoints(&live.raw_points, Some(dynamics), snap_angle)
            else {
                return false;
            };
            live.straightened_points = None;
            densify_linear(&endpoints, 3.0)
        } else {
            for sample in &mut vertices {
                sample.pressure = dynamics.pressure;
                sample.tilt_x = dynamics.tilt_x;
                sample.tilt_y = dynamics.tilt_y;
            }
            if dynamics.constant_mouse_pressure {
                let speed = dynamics.speed_px_per_ms.clamp(0.05, 3.0);
                for index in 1..vertices.len() {
                    let distance = vertices[index - 1]
                        .point()
                        .distance(vertices[index].point());
                    vertices[index].time_ms =
                        vertices[index - 1].time_ms + (distance / speed).max(1.0);
                }
            }
            live.straightened_points = Some(vertices.clone());
            densify_linear(&vertices, 3.0)
        };
        live.straight_line = true;
        live.straight_line_locked = true;
        live.locked_line_dynamics = Some(dynamics);
        live.frozen_stabilized_count = 0;
        live.frozen_preview.clear();
        live.smoothed_preview = preview;
        live.preview_generation = live.preview_generation.wrapping_add(1);
        live.preview_dirty = false;
        true
    }

    pub fn tick_live_catch_up(&mut self, now_ms: f64) -> bool {
        if self.live_stroke.as_ref().is_some_and(|live| {
            live.recognized_shape.is_some()
                || live.straight_line_locked
                || self.is_straight_line_active(live.pen.kind)
        }) {
            return false;
        }
        let Some(live) = self.live_stroke.as_mut() else {
            return false;
        };
        if !live.stabilizer.is_lagging() {
            return false;
        }
        let Some(mut last) = live.raw_points.last().copied() else {
            return false;
        };
        if now_ms.is_finite() && now_ms > last.time_ms {
            last.time_ms = now_ms;
        }
        let before = live.stabilized_points.len();
        live.stabilizer.push(last, &mut live.stabilized_points);
        if live.stabilized_points.len() != before {
            refresh_live_preview(live);
            live.preview_dirty = false;
            true
        } else {
            false
        }
    }

    pub fn finish_live_stroke(&mut self) -> Option<StrokeId> {
        match self.finish_live_stroke_with_shape()? {
            FinishedLiveDraw::Stroke(id) => Some(id),
            FinishedLiveDraw::Shape { .. } | FinishedLiveDraw::Erased { .. } => None,
        }
    }

    pub(crate) fn apply_scribble_erase_plan(
        &mut self,
        plan: ScribbleErasePlan,
    ) -> Option<ScribbleErasePlan> {
        if self.is_read_only() || !plan.has_targets() {
            return None;
        }
        let stroke_set: HashSet<StrokeId> = plan.stroke_ids.iter().copied().collect();
        let mut shape_indices: Vec<usize> = plan
            .shape_indices
            .iter()
            .copied()
            .filter(|&idx| idx < self.doc.shapes.len())
            .collect();
        shape_indices.sort_unstable();
        shape_indices.dedup();

        let before = Arc::clone(&self.doc);
        let mut next = (*self.doc).clone();
        let mut removed_strokes = Vec::new();
        if !stroke_set.is_empty() {
            next.strokes.retain(|s| {
                if stroke_set.contains(&s.id) {
                    removed_strokes.push(s.id);
                    false
                } else {
                    true
                }
            });
        }
        let mut removed_shapes = shape_indices.clone();
        for &idx in shape_indices.iter().rev() {
            next.shapes.remove(idx);
        }
        if removed_strokes.is_empty() && removed_shapes.is_empty() {
            return None;
        }
        removed_shapes.sort_unstable();
        let now = papercraft_sync_protocol::now_unix_ms();
        if next.created_at_ms == 0 {
            next.created_at_ms = now;
        }
        next.updated_at_ms = now.max(next.updated_at_ms);
        next.sync_active_to_pages();
        self.history.record("Scribble to Erase", before);
        self.doc = Arc::new(next);
        self.sync_active_notebook_slot();
        self.mark_active_dirty();
        self.bump_revision();
        Some(ScribbleErasePlan {
            stroke_ids: removed_strokes,
            shape_indices: removed_shapes,
        })
    }

    /// Completes the live draw stroke, committing a snapped [`GeometricShape`],
    /// applying a scribble-to-erase gesture, or committing an [`InkStroke`].
    pub fn finish_live_stroke_with_shape(&mut self) -> Option<FinishedLiveDraw> {
        let mut live = self.live_stroke.take()?;
        if self.is_read_only() {
            return None;
        }
        let had_recognized_shape = live.recognized_shape.is_some();
        if let Some(shape) = live.recognized_shape {
            let mut clean = shape.sanitized();
            if self.doc.shapes.len() < MAX_PAGE_SHAPES {
                let before = Arc::clone(&self.doc);
                let mut next = (*self.doc).clone();
                clean.z_order = next.alloc_z_order();
                let index = next.shapes.len();
                next.shapes.push(Arc::new(clean.clone()));
                let now = papercraft_sync_protocol::now_unix_ms();
                if next.created_at_ms == 0 {
                    next.created_at_ms = now;
                }
                next.updated_at_ms = now.max(next.updated_at_ms);
                next.sync_active_to_pages();
                self.history.record("Draw Shape", before);
                self.doc = Arc::new(next);
                self.sync_active_notebook_slot();
                self.mark_active_dirty();
                self.bump_revision();
                return Some(FinishedLiveDraw::Shape {
                    index,
                    shape: clean,
                });
            }
        }
        if live.raw_points.is_empty() {
            return None;
        }
        let straight = live.straight_line_locked
            || live.straight_line
            || self.is_straight_line_active(live.pen.kind);
        if !had_recognized_shape
            && !straight
            && self.prefs.scribble_to_erase_enabled
            && live.pen.kind != PenKind::Highlighter
            && let Some(plan) = evaluate_scribble_erase(
                &live.raw_points,
                live.pen.kind,
                live.pen.size,
                live.zoom,
                &self.doc.strokes,
                &self.doc.shapes,
            )
            && let Some(erased) = self.apply_scribble_erase_plan(plan)
        {
            return Some(FinishedLiveDraw::Erased {
                stroke_ids: erased.stroke_ids,
                shape_indices: erased.shape_indices,
            });
        }
        let densified = if let Some(vertices) = live.straightened_points.as_ref() {
            densify_linear(vertices, 4.0)
        } else if straight
            && let Some(endpoints) = build_straight_line_endpoints(
                &live.raw_points,
                live.locked_line_dynamics,
                self.straight_line_angle_snap,
            )
        {
            resample_centripetal_catmull_rom(&endpoints, 0.0, 4.0)
        } else {
            live.stabilizer.finish(&mut live.stabilized_points);
            if live.stabilized_points.is_empty() {
                live.stabilized_points.push(live.raw_points[0]);
            }
            finalize_smoothed_samples(&live.stabilized_points, &live.pen.smoothing)
        };
        let smoothed = simplify_committed_spine(&densified, &live.pen);
        self.straight_line_angle_snap = false;

        self.commit_stroke(live.pen, live.raw_points, smoothed)
            .map(FinishedLiveDraw::Stroke)
    }

    pub fn cancel_live_stroke(&mut self) {
        self.live_stroke = None;
        self.straight_line_angle_snap = false;
    }

    pub fn commit_stroke(
        &mut self,
        pen: PenSettings,
        raw_points: Vec<StrokeSample>,
        smoothed_points: Vec<StrokeSample>,
    ) -> Option<StrokeId> {
        if raw_points.is_empty() || smoothed_points.is_empty() {
            return None;
        }
        let before = Arc::clone(&self.doc);
        let mut next = (*self.doc).clone();
        let id = next.alloc_stroke_id();
        let z_order = next.alloc_z_order();
        next.strokes.push(Arc::new(
            InkStroke::new(id, pen, raw_points, smoothed_points).with_z_order(z_order),
        ));
        let now = papercraft_sync_protocol::now_unix_ms();
        if next.created_at_ms == 0 {
            next.created_at_ms = now;
        }
        next.updated_at_ms = now.max(next.updated_at_ms);
        next.sync_active_to_pages();
        self.history.record("Draw Stroke", before);
        self.doc = Arc::new(next);
        self.sync_active_notebook_slot();
        self.library
            .mark_dirty(self.active_notebook, self.notebooks.len());
        self.sync_mark_slot_dirty(self.active_notebook);
        self.bump_revision();
        Some(id)
    }

    pub fn commit_raw_stroke(
        &mut self,
        pen: PenSettings,
        raw_points: Vec<StrokeSample>,
    ) -> Option<StrokeId> {
        let densified = if self.is_straight_line_active(pen.kind)
            && let Some(endpoints) =
                build_straight_line_endpoints(&raw_points, None, self.straight_line_angle_snap)
        {
            resample_centripetal_catmull_rom(&endpoints, 0.0, 4.0)
        } else {
            smooth_stroke_samples(&raw_points, &pen.smoothing, self.zoom)
        };
        let smoothed = simplify_committed_spine(&densified, &pen);
        self.commit_stroke(pen, raw_points, smoothed)
    }

    pub fn begin_live_eraser(&mut self, pt: Point) {
        self.cancel_live_stroke();
        self.cancel_live_eraser();
        if self.is_read_only() || !pt.is_finite() {
            return;
        }
        let radius = f64::from((self.eraser_size * 0.5).clamp(1.0, 80.0));
        let mut live = LiveEraser {
            mode: self.eraser_mode,
            highlighter_only: self.eraser_highlighter_only,
            radius,
            path: vec![(pt, radius)],
            snapshot_before: Arc::clone(&self.doc),
            modified: false,
        };
        apply_live_eraser_step(self, &mut live, &[(pt, radius)]);
        self.live_eraser = Some(live);
    }

    pub fn update_live_eraser(&mut self, pt: Point) {
        if !pt.is_finite() {
            return;
        }
        let Some(mut live) = self.live_eraser.take() else {
            return;
        };
        let radius = live.radius;
        let prev = live.path.last().copied().unwrap_or((pt, radius));
        live.path.push((pt, radius));
        apply_live_eraser_step(self, &mut live, &[prev, (pt, radius)]);
        self.live_eraser = Some(live);
    }

    pub fn finish_live_eraser(&mut self) -> bool {
        let Some(live) = self.live_eraser.take() else {
            return false;
        };
        if self.is_read_only() {
            return false;
        }
        if live.modified {
            self.history.record("Erase", live.snapshot_before);
            let now = papercraft_sync_protocol::now_unix_ms();
            let mut touched = (*self.doc).clone();
            if touched.created_at_ms == 0 {
                touched.created_at_ms = now;
            }
            touched.updated_at_ms = now.max(touched.updated_at_ms);
            self.doc = Arc::new(touched);
            self.sync_active_notebook_slot();
            self.library
                .mark_dirty(self.active_notebook, self.notebooks.len());
            self.sync_mark_slot_dirty(self.active_notebook);
            self.bump_revision();
            true
        } else {
            false
        }
    }

    pub fn cancel_live_eraser(&mut self) {
        if let Some(live) = self.live_eraser.take()
            && live.modified
        {
            self.doc = live.snapshot_before;
            self.sync_active_notebook_slot();
            self.bump_revision();
        }
    }

    /// Mirrors `self.doc` into the active slot when the library has an open notebook.
    pub fn sync_active_notebook_slot(&mut self) {
        if self.notebooks.is_empty() {
            self.active_notebook = 0;
            self.library.sync_len(0);
            self.sync_reconcile_slots();
            return;
        }
        if self.active_notebook >= self.notebooks.len() {
            self.active_notebook = self.notebooks.len().saturating_sub(1);
        }
        self.notebooks[self.active_notebook] = Arc::clone(&self.doc);
        self.library.sync_len(self.notebooks.len());
        self.sync_reconcile_slots();
    }

    /// Marks the active notebook slot as having unsaved changes for library persistence.
    pub fn mark_active_dirty(&mut self) {
        self.library
            .mark_dirty(self.active_notebook, self.notebooks.len());
        self.sync_mark_slot_dirty(self.active_notebook);
    }

    /// Marks the active notebook slot as having view-only state (such as active page index)
    /// that should be persisted on explicit/urgent workspace flushes without triggering
    /// heavy immediate autosave or cloud sync on every page flip.
    pub(crate) fn mark_active_view_dirty(&mut self) {
        self.sync_active_notebook_slot();
        self.library
            .mark_view_dirty(self.active_notebook, self.notebooks.len());
    }

    /// Updates `updated_at_ms` (and backfills `created_at_ms` if zero) on the active document.
    pub(crate) fn bump_active_doc_modified_timestamp(&mut self) {
        let now = papercraft_sync_protocol::now_unix_ms();
        let next = Arc::make_mut(&mut self.doc);
        if next.created_at_ms == 0 {
            next.created_at_ms = now;
        }
        next.updated_at_ms = now.max(next.updated_at_ms);
    }

    /// Switches the active notebook index inside `self.notebooks`.
    pub fn switch_notebook(&mut self, index: usize) -> bool {
        self.sync_active_notebook_slot();
        if index >= self.notebooks.len() {
            return false;
        }
        let prev_active_id = self.sync.manifest.active_notebook_id.clone();
        if index == self.active_notebook {
            self.sync_active_notebook_id();
            if self.sync.manifest.active_notebook_id != prev_active_id {
                self.sync_persist_manifest();
            }
            return true;
        }
        self.cancel_live_stroke();
        self.cancel_live_eraser();
        self.active_notebook = index;
        self.doc = Arc::clone(&self.notebooks[index]);
        self.history.clear();
        self.sync_active_notebook_id();
        if self.sync.manifest.active_notebook_id != prev_active_id {
            self.sync_persist_manifest();
        }
        self.bump_revision();
        true
    }
}

fn apply_live_eraser_step(session: &mut Session, live: &mut LiveEraser, seg: &[(Point, f64)]) {
    let mut seg_bounds = papercraft_geom::Rect::from_point_iter(seg.iter().map(|(p, _)| *p));
    let max_r = seg
        .iter()
        .map(|(_, r)| if r.is_finite() { r.max(0.0) } else { 0.0 })
        .fold(0.0_f64, f64::max);
    seg_bounds = seg_bounds.inflated(max_r + 2.0);
    let has_stroke_candidate = session.doc.strokes.iter().any(|s| {
        (!live.highlighter_only || s.pen.kind == PenKind::Highlighter)
            && s.bounds.intersects(seg_bounds)
    });
    let has_hl_shape_candidate = session.doc.shapes.iter().any(|sh| sh.is_highlighter);
    if !has_stroke_candidate && !has_hl_shape_candidate {
        return;
    }
    let mut next_id = session.doc.next_stroke_id;
    let (updated_strokes, updated_shapes, changed) = erase_strokes_and_highlighter_shapes(
        &session.doc.strokes,
        &session.doc.shapes,
        seg,
        live.mode,
        live.highlighter_only,
        &mut next_id,
    );
    if changed {
        let mut next = (*session.doc).clone();
        next.next_stroke_id = next_id;
        next.strokes = updated_strokes;
        next.shapes = updated_shapes;
        next.sync_active_to_pages();
        session.doc = Arc::new(next);
        session.bump_revision();
        live.modified = true;
    }
}

const LIVE_PREVIEW_TAIL_KEEP: usize = 64;
const LIVE_PREVIEW_FREEZE_STEP: usize = 32;
const LIVE_PREVIEW_OVERLAP: usize = 16;

fn nearest_sample_in_window(
    samples: &[StrokeSample],
    start: usize,
    end: usize,
    target: Point,
) -> usize {
    let hi = end.min(samples.len());
    let lo = start.min(hi.saturating_sub(1));
    let mut best_idx = lo;
    let mut best_dist = f64::INFINITY;
    for (idx, sample) in samples.iter().enumerate().take(hi).skip(lo) {
        let dx = sample.x - target.x;
        let dy = sample.y - target.y;
        let dist = dx * dx + dy * dy;
        if dist < best_dist {
            best_dist = dist;
            best_idx = idx;
        }
    }
    best_idx
}

fn splice_live_preview_tail(frozen: &[StrokeSample], tail: Vec<StrokeSample>) -> Vec<StrokeSample> {
    let Some(&anchor) = frozen.last() else {
        return tail;
    };
    if tail.is_empty() {
        return frozen.to_vec();
    }
    let window_end = (tail.len() / 2 + LIVE_PREVIEW_OVERLAP * 4).clamp(1, tail.len());
    let join_idx = nearest_sample_in_window(&tail, 0, window_end, anchor.point());
    let after = (join_idx + 1).min(tail.len());
    let mut merged = Vec::with_capacity(frozen.len() + tail.len() - after);
    merged.extend_from_slice(frozen);
    merged.extend_from_slice(&tail[after..]);
    merged
}

fn refresh_live_preview(live: &mut LiveStroke) {
    let total = live.stabilized_points.len();
    if live.frozen_stabilized_count == 0
        && total <= LIVE_PREVIEW_TAIL_KEEP + LIVE_PREVIEW_FREEZE_STEP
    {
        live.smoothed_preview =
            finalize_smoothed_samples(&live.stabilized_points, &live.pen.smoothing);
        live.preview_generation = live.preview_generation.wrapping_add(1);
        return;
    }

    let ctx_start = live
        .frozen_stabilized_count
        .saturating_sub(LIVE_PREVIEW_OVERLAP);
    let tail = finalize_smoothed_samples(&live.stabilized_points[ctx_start..], &live.pen.smoothing);
    live.smoothed_preview = splice_live_preview_tail(&live.frozen_preview, tail);

    if total >= live.frozen_stabilized_count + LIVE_PREVIEW_TAIL_KEEP + LIVE_PREVIEW_FREEZE_STEP {
        let next_frozen_count = total.saturating_sub(LIVE_PREVIEW_TAIL_KEEP);
        let span_stab = (total - ctx_start).max(1);
        let rel_stab = next_frozen_count.saturating_sub(ctx_start);
        let base_len = live.frozen_preview.len();
        let rem_preview = live.smoothed_preview.len().saturating_sub(base_len);
        let approx_idx = base_len + (rem_preview * rel_stab) / span_stab;
        let search_lo = approx_idx.saturating_sub(32).max(base_len);
        let search_hi = (approx_idx + 33).min(live.smoothed_preview.len());
        let target_pt = live.stabilized_points[next_frozen_count].point();
        let split_idx =
            nearest_sample_in_window(&live.smoothed_preview, search_lo, search_hi, target_pt);
        if split_idx > base_len && split_idx + 1 < live.smoothed_preview.len() {
            live.frozen_preview = live.smoothed_preview[..=split_idx].to_vec();
            live.frozen_stabilized_count = next_frozen_count;
        }
    }

    live.preview_generation = live.preview_generation.wrapping_add(1);
}

fn extract_straight_line_dynamics(raw_points: &[StrokeSample]) -> StraightLineDynamics {
    if raw_points.is_empty() {
        return StraightLineDynamics {
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            constant_mouse_pressure: true,
            speed_px_per_ms: 0.6,
        };
    }

    let clean: Vec<StrokeSample> = raw_points.iter().map(|s| s.sanitized()).collect();
    let constant_mouse_pressure = clean.iter().all(|s| (s.pressure - 1.0).abs() < 1e-3);

    let mut arcs = Vec::with_capacity(clean.len());
    arcs.push(0.0_f64);
    for pair in clean.windows(2) {
        let prev = arcs.last().copied().unwrap_or(0.0);
        arcs.push(prev + pair[0].point().distance(pair[1].point()));
    }
    let total_arc = arcs.last().copied().unwrap_or(0.0);

    if constant_mouse_pressure {
        let mut speed_weighted_sum = 0.0_f64;
        let mut speed_weight = 0.0_f64;
        for pair in clean.windows(2) {
            let seg_len = pair[0].point().distance(pair[1].point());
            let dt = pair[1].time_ms - pair[0].time_ms;
            if seg_len > 0.25 && dt.is_finite() && dt > 0.2 && dt < 200.0 {
                let seg_speed = (seg_len / dt).clamp(0.02, 8.0);
                speed_weighted_sum += seg_speed * seg_len;
                speed_weight += seg_len;
            }
        }
        let speed_px_per_ms = if speed_weight > 1e-6 {
            (speed_weighted_sum / speed_weight).clamp(0.05, 3.0)
        } else {
            0.6
        };
        return StraightLineDynamics {
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            constant_mouse_pressure: true,
            speed_px_per_ms,
        };
    }

    let weighted_window_avg = |lo: f64, hi: f64| -> Option<(f32, f32, f32)> {
        let mut sum_p = 0.0_f64;
        let mut sum_tx = 0.0_f64;
        let mut sum_ty = 0.0_f64;
        let mut total_w = 0.0_f64;
        for (arc_win, seg) in arcs.windows(2).zip(clean.windows(2)) {
            let overlap = arc_win[1].min(hi) - arc_win[0].max(lo);
            if overlap > 0.0 {
                let mid_p = f64::from(seg[0].pressure + seg[1].pressure) * 0.5;
                let mid_tx = f64::from(seg[0].tilt_x + seg[1].tilt_x) * 0.5;
                let mid_ty = f64::from(seg[0].tilt_y + seg[1].tilt_y) * 0.5;
                sum_p += mid_p * overlap;
                sum_tx += mid_tx * overlap;
                sum_ty += mid_ty * overlap;
                total_w += overlap;
            }
        }
        (total_w > 1e-4).then(|| {
            (
                (sum_p / total_w) as f32,
                (sum_tx / total_w) as f32,
                (sum_ty / total_w) as f32,
            )
        })
    };

    let (raw_p, raw_tx, raw_ty) = if total_arc > 20.0 {
        weighted_window_avg(total_arc * 0.10, total_arc * 0.90)
    } else {
        None
    }
    .unwrap_or_else(|| {
        if let [a, b] = clean.as_slice() {
            if a.pressure < b.pressure * 0.5 || b.pressure < a.pressure * 0.5 {
                let best = if b.pressure > a.pressure { *b } else { *a };
                (best.pressure, best.tilt_x, best.tilt_y)
            } else {
                (
                    (a.pressure + b.pressure) * 0.5,
                    (a.tilt_x + b.tilt_x) * 0.5,
                    (a.tilt_y + b.tilt_y) * 0.5,
                )
            }
        } else {
            weighted_window_avg(0.0, total_arc).unwrap_or_else(|| {
                let best = clean
                    .iter()
                    .copied()
                    .max_by(|a, b| a.pressure.total_cmp(&b.pressure))
                    .unwrap_or_default();
                (best.pressure, best.tilt_x, best.tilt_y)
            })
        }
    });

    let clean_tilt = |v: f32| {
        if v.is_finite() {
            v.clamp(-90.0, 90.0)
        } else {
            0.0
        }
    };
    let clean_pressure = if raw_p.is_finite() {
        raw_p.clamp(0.02, 0.998)
    } else {
        0.55
    };

    StraightLineDynamics {
        pressure: clean_pressure,
        tilt_x: clean_tilt(raw_tx),
        tilt_y: clean_tilt(raw_ty),
        constant_mouse_pressure: false,
        speed_px_per_ms: 0.6,
    }
}

/// Snaps `end` around `start` to exact 45-degree increments (horizontal, diagonal, vertical).
fn snap_straight_line_endpoint(start: Point, end: Point) -> Point {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let len = dx.hypot(dy);
    if !len.is_finite() || len <= f64::EPSILON {
        return end;
    }
    let step = std::f64::consts::FRAC_PI_4;
    let diag = len * std::f64::consts::FRAC_1_SQRT_2;
    let snapped_idx = (dy.atan2(dx) / step).round() as i32;
    let (nx, ny) = match snapped_idx.rem_euclid(8) {
        0 => (len, 0.0),
        1 => (diag, diag),
        2 => (0.0, len),
        3 => (-diag, diag),
        4 => (-len, 0.0),
        5 => (-diag, -diag),
        6 => (0.0, -len),
        _ => (diag, -diag),
    };
    Point::new(start.x + nx, start.y + ny)
}

fn build_straight_line_endpoints(
    raw_points: &[StrokeSample],
    locked: Option<StraightLineDynamics>,
    snap_angle: bool,
) -> Option<[StrokeSample; 2]> {
    if raw_points.len() < 2 {
        return None;
    }
    let first = raw_points.first()?.sanitized();
    let last = raw_points.last()?.sanitized();
    let dyn_vals = locked.unwrap_or_else(|| extract_straight_line_dynamics(raw_points));
    let mut start = first;
    let mut end = last;
    if snap_angle {
        let snapped = snap_straight_line_endpoint(start.point(), end.point());
        end.x = snapped.x;
        end.y = snapped.y;
    }
    start.pressure = dyn_vals.pressure;
    end.pressure = dyn_vals.pressure;
    start.tilt_x = dyn_vals.tilt_x;
    end.tilt_x = dyn_vals.tilt_x;
    start.tilt_y = dyn_vals.tilt_y;
    end.tilt_y = dyn_vals.tilt_y;
    start.time_ms = first.time_ms;
    if dyn_vals.constant_mouse_pressure {
        let dist = first.point().distance(last.point());
        let speed = dyn_vals.speed_px_per_ms.clamp(0.05, 3.0);
        end.time_ms = first.time_ms + (dist / speed).max(1.0);
    } else {
        end.time_ms = last.time_ms.max(first.time_ms);
    }
    Some([start.sanitized(), end.sanitized()])
}

pub(crate) fn recognized_shape_style(live: &LiveStroke) -> (Color, f32) {
    let mut pts = live.stabilized_points.clone();
    let mut stab = live.stabilizer.clone();
    stab.finish(&mut pts);
    let caught_up = if pts.len() >= 6 {
        finalize_smoothed_samples(&pts, &live.pen.smoothing)
    } else {
        live.raw_points.clone()
    };
    let width_samples = if caught_up.len() >= 6 {
        &caught_up
    } else {
        &live.raw_points
    };
    (
        effective_recognized_shape_color(&live.pen),
        effective_recognized_shape_width(&live.pen, width_samples),
    )
}

pub(crate) fn effective_recognized_shape_width(pen: &PenSettings, samples: &[StrokeSample]) -> f32 {
    let clean = pen.sanitized();
    if samples.is_empty() {
        return clean.size.clamp(0.5, 64.0);
    }
    let nodes = evaluate_spine(&clean, samples);
    if nodes.is_empty() {
        return clean.size.clamp(0.5, 64.0);
    }
    let total_arc = nodes.last().map_or(0.0, |n| n.arc_length);
    let weighted_diam = |lo: f64, hi: f64| -> Option<f32> {
        let mut sum_d = 0.0_f64;
        let mut sum_w = 0.0_f64;
        for w in nodes.windows(2) {
            let overlap = w[1].arc_length.min(hi) - w[0].arc_length.max(lo);
            if overlap > 0.0 {
                let mid_diam = f64::from(w[0].radius + w[1].radius);
                sum_d += mid_diam * overlap;
                sum_w += overlap;
            }
        }
        (sum_w > 1e-4).then(|| (sum_d / sum_w) as f32)
    };
    let body_diam = if nodes.len() >= 2 && total_arc > 20.0 {
        weighted_diam(total_arc * 0.10, total_arc * 0.90)
    } else {
        None
    };
    let drawn_diam = body_diam
        .or_else(|| weighted_diam(0.0, total_arc))
        .unwrap_or_else(|| {
            let sum_r: f64 = nodes.iter().map(|n| f64::from(n.radius)).sum();
            ((sum_r / nodes.len() as f64) * 2.0) as f32
        });
    let safe_diam = if drawn_diam.is_finite() {
        drawn_diam
    } else {
        clean.size
    };
    clean.size.max(safe_diam).clamp(0.5, 64.0)
}

pub(crate) fn effective_recognized_shape_color(pen: &PenSettings) -> Color {
    let clean = pen.sanitized();
    let alpha = (clean.color.a * clean.opacity).clamp(0.05, 1.0);
    clean.color.with_alpha(alpha)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod pdf_command_tests {
    use super::*;
    use serde_json::{Value, json};

    fn sample_two_page_pdf() -> Vec<u8> {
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
    fn pdf_import_creates_annotated_notebook_and_preserves_backdrop_on_clear() {
        let mut s = Session::default();
        let raw_pdf = sample_two_page_pdf();
        let res = s
            .import_pdf_bytes(
                &raw_pdf,
                Some("Lecture Notes.pdf"),
                PdfImportMode::NewNotebook,
                false,
            )
            .expect("import pdf");
        assert_eq!(res["mode"], "new_notebook");
        assert_eq!(res["pageCount"], 2);
        assert!(s.doc.created_at_ms > 0);
        assert!(s.doc.updated_at_ms > 0);
        assert!(s.doc.meta_updated_at_ms > 0);
        assert_eq!(s.doc.title, "Lecture Notes");
        assert_eq!(s.doc.width, 600);
        assert_eq!(s.doc.height, 800);
        assert_eq!(s.doc.pdf_documents.len(), 1);
        assert!(s.doc.pdf_backdrop.is_some());

        // Switch to page 2 (landscape PDF page)
        s.execute("page.select", &json!({ "index": 1 })).unwrap();
        assert_eq!(s.doc.width, 800);
        assert_eq!(s.doc.height, 400);

        // Draw ink and clear page: PDF backdrop must remain intact!
        s.commit_raw_stroke(
            PenSettings::ball_pen(),
            vec![
                StrokeSample::from_xy_pressure(20.0, 20.0, 0.7),
                StrokeSample::from_xy_pressure(80.0, 40.0, 0.7),
            ],
        );
        assert_eq!(s.doc.strokes.len(), 1);
        s.execute("page.clear", &Value::Null).unwrap();
        assert!(s.doc.strokes.is_empty());
        assert!(s.doc.pdf_backdrop.is_some());
    }

    #[test]
    fn pdf_import_insert_pages_deduplicates_supports_undo_and_prunes_on_remove() {
        let mut s = Session::default();
        let raw_pdf = sample_two_page_pdf();

        // First insert adds pdf_documents[0] and 2 pages after page 0
        let first = s
            .import_pdf_bytes(
                &raw_pdf,
                Some("Slides.pdf"),
                PdfImportMode::InsertPages,
                false,
            )
            .expect("insert pdf pages");
        assert_eq!(first["insertedPages"], 2);
        assert_eq!(first["startPageIndex"], 1);
        assert_eq!(s.doc.page_count(), 3);
        assert_eq!(s.doc.pdf_documents.len(), 1);

        // Undo removes the inserted pages and restores non-PDF document cleanly
        let undone = s.execute("edit.undo", &Value::Null).unwrap();
        assert_eq!(undone["undone"], true);
        assert_eq!(s.doc.page_count(), 1);
        assert!(s.doc.pdf_documents.is_empty());

        // Redo restores them
        let redone = s.execute("edit.redo", &Value::Null).unwrap();
        assert_eq!(redone["redone"], true);
        assert_eq!(s.doc.page_count(), 3);
        assert_eq!(s.doc.pdf_documents.len(), 1);

        // Inserting the exact same PDF again reuses pdf_index 0 without duplicating bytes
        let second = s
            .import_pdf_bytes(
                &raw_pdf,
                Some("Slides.pdf"),
                PdfImportMode::InsertPages,
                false,
            )
            .expect("reinsert same pdf");
        assert_eq!(second["pdfIndex"], 0);
        assert_eq!(s.doc.pdf_documents.len(), 1);
        assert_eq!(s.doc.page_count(), 5);

        // Remove all PDF pages -> unused PDF source is pruned automatically
        for idx in (1..=4).rev() {
            s.execute("page.remove", &json!({ "index": idx })).unwrap();
        }
        assert_eq!(s.doc.page_count(), 1);
        assert!(s.doc.pdf_documents.is_empty());
        assert_eq!(s.doc.pdf_backdrop, None);
    }

    #[test]
    fn pdf_import_command_rejects_corrupt_and_missing_inputs_without_panicking() {
        let mut s = Session::default();
        assert!(s.execute("pdf.import", &Value::Null).is_err());
        assert!(
            s.execute(
                "pdf.import",
                &json!({ "base64_bytes": papercraft_doc::base64_encode_bytes(b"not a pdf") })
            )
            .is_err()
        );
    }

    fn sample_large_pdf(extra_stream_bytes: usize) -> Vec<u8> {
        let obj1 = b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n";
        let obj2 = b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n";
        let obj3 = b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Resources << >> >>\nendobj\n";
        let obj4_head = format!("4 0 obj\n<< /Length {extra_stream_bytes} >>\nstream\n");
        let obj4_tail = b"\nendstream\nendobj\n";

        let mut pdf = Vec::with_capacity(256 + extra_stream_bytes);
        pdf.extend_from_slice(b"%PDF-1.4\n");
        let mut offsets = vec![0usize];
        for obj in [obj1.as_slice(), obj2.as_slice(), obj3.as_slice()] {
            offsets.push(pdf.len());
            pdf.extend_from_slice(obj);
        }
        offsets.push(pdf.len());
        pdf.extend_from_slice(obj4_head.as_bytes());
        pdf.resize(pdf.len() + extra_stream_bytes, b' ');
        pdf.extend_from_slice(obj4_tail);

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

    fn sample_n_page_pdf(page_count: usize) -> Vec<u8> {
        use std::fmt::Write as _;
        let mut kids = String::new();
        for idx in 0..page_count {
            if idx > 0 {
                kids.push(' ');
            }
            let _ = write!(kids, "{} 0 R", idx + 3);
        }
        let obj1 = b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_vec();
        let obj2 =
            format!("2 0 obj\n<< /Type /Pages /Kids [{kids}] /Count {page_count} >>\nendobj\n")
                .into_bytes();

        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = vec![0usize];
        offsets.push(pdf.len());
        pdf.extend_from_slice(&obj1);
        offsets.push(pdf.len());
        pdf.extend_from_slice(&obj2);
        for idx in 0..page_count {
            offsets.push(pdf.len());
            let obj = format!(
                "{} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Resources << >> >>\nendobj\n",
                idx + 3
            );
            pdf.extend_from_slice(obj.as_bytes());
        }
        let xref = pdf.len();
        let size = page_count + 3;
        pdf.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
        for off in &offsets[1..] {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n")
                .as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdf_import_allows_pdfs_above_32mib_64mib_and_500_pages() {
        let mut s = Session::default();
        let pdf_34_a = sample_large_pdf(34 * 1024 * 1024);
        assert!(pdf_34_a.len() > 32 * 1024 * 1024);

        // Importing via `pdf.import` command by file path (the UI flow) must succeed > 32 MiB.
        let temp_path =
            std::env::temp_dir().join(format!("papercraft_big_pdf_{}.pdf", std::process::id()));
        struct RemoveOnDrop(std::path::PathBuf);
        impl Drop for RemoveOnDrop {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        std::fs::write(&temp_path, &pdf_34_a).unwrap();
        let _cleanup = RemoveOnDrop(temp_path.clone());
        let cmd_res = s
            .execute(
                "pdf.import",
                &json!({ "path": temp_path.to_string_lossy(), "mode": "new_notebook", "replace_active": true }),
            )
            .expect("pdf.import command > 32 MiB should succeed");
        assert_eq!(cmd_res["pageCount"], 1);
        assert_eq!(s.doc.pdf_documents.len(), 1);
        assert_eq!(s.doc.pdf_documents[0].bytes.len(), pdf_34_a.len());

        // Inserting a second distinct 34 MiB PDF exceeds 64 MiB combined and must succeed.
        let pdf_34_b = sample_large_pdf(34 * 1024 * 1024 + 17);
        let res_b = s
            .import_pdf_bytes(
                &pdf_34_b,
                Some("Part2.pdf"),
                PdfImportMode::InsertPages,
                false,
            )
            .expect("combined embedded PDFs > 64 MiB should import cleanly");
        assert_eq!(res_b["insertedPages"], 1);
        assert_eq!(s.doc.pdf_documents.len(), 2);
        assert_eq!(s.doc.page_count(), 2);

        // Importing a 550-page PDF must succeed and allow adding/duplicating more pages.
        let pdf_550 = sample_n_page_pdf(550);
        let res_550 = s
            .import_pdf_bytes(
                &pdf_550,
                Some("LongManual.pdf"),
                PdfImportMode::NewNotebook,
                false,
            )
            .expect("550-page PDF should import without 500-page limit");
        assert_eq!(res_550["pageCount"], 550);
        assert_eq!(s.doc.page_count(), 550);
        s.execute("page.add", &Value::Null).unwrap();
        assert_eq!(s.doc.page_count(), 551);
        s.execute("page.duplicate", &Value::Null).unwrap();
        assert_eq!(s.doc.page_count(), 552);

        // Binary .ncraft round-trip preserves all 552 pages.
        let saved = papercraft_format::save_document_bytes(&s.doc).unwrap();
        let reloaded = papercraft_format::load_document_bytes(&saved).unwrap();
        assert_eq!(reloaded.page_count(), 552);
        assert_eq!(reloaded.pdf_documents.len(), 1);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn live_stroke_and_undo_redo_lifecycle() {
        let mut s = Session::default();
        s.begin_live_stroke(StrokeSample::from_xy_pressure(20.0, 20.0, 0.3));
        s.update_live_stroke(StrokeSample::from_xy_pressure(60.0, 40.0, 0.7));
        s.update_live_stroke(StrokeSample::from_xy_pressure(100.0, 35.0, 0.9));
        let id = s.finish_live_stroke().unwrap();
        assert_eq!(s.doc.strokes.len(), 1);
        assert_eq!(s.doc.strokes[0].id, id);
        assert!(s.history.can_undo());

        let u = s.execute("edit.undo", &Value::Null).unwrap();
        assert_eq!(u["undone"], true);
        assert!(s.doc.strokes.is_empty());

        let r = s.execute("edit.redo", &Value::Null).unwrap();
        assert_eq!(r["redone"], true);
        assert_eq!(s.doc.strokes.len(), 1);
    }

    #[test]
    fn live_eraser_records_single_undo_only_when_modified() {
        let mut s = Session::default();
        s.commit_raw_stroke(
            PenSettings::ball_pen(),
            vec![
                StrokeSample::from_xy_pressure(100.0, 100.0, 0.8),
                StrokeSample::from_xy_pressure(200.0, 100.0, 0.8),
            ],
        );
        // Miss the stroke
        s.begin_live_eraser(Point::new(500.0, 500.0));
        assert!(!s.finish_live_eraser());
        assert_eq!(s.doc.strokes.len(), 1);

        // Hit the stroke
        s.begin_live_eraser(Point::new(150.0, 100.0));
        assert!(s.finish_live_eraser());
        assert!(s.doc.strokes.is_empty());

        // Undo restores the erased stroke in one step
        s.execute("edit.undo", &Value::Null).unwrap();
        assert_eq!(s.doc.strokes.len(), 1);
    }

    #[test]
    fn apply_pen_and_stabilization_presets_update_session() {
        let mut s = Session::default();
        let custom_color = papercraft_color::Color::from_rgba8(0xAA, 0x11, 0x22, 0xFF);
        s.execute(
            "pen.setSettings",
            &serde_json::json!({ "kind": "BrushPen", "color": custom_color }),
        )
        .unwrap();

        let res = s
            .execute(
                "pen.applyPreset",
                &serde_json::json!({ "preset": "BrushSoftWash", "preserve_color": true }),
            )
            .unwrap();
        assert_eq!(res["kind"], "BrushPen");
        assert_eq!(s.active_tool, ToolKind::Pen(PenKind::BrushPen));
        assert_eq!(s.pen(PenKind::BrushPen).color, custom_color);
        assert!(
            (s.pen(PenKind::BrushPen).size - 22.0).abs() < 1e-4,
            "expected BrushSoftWash size 22.0, got {}",
            s.pen(PenKind::BrushPen).size
        );

        s.execute(
            "pen.setSmoothing",
            &serde_json::json!({
                "kind": "BrushPen",
                "stabilizer_mode": "CircularBuffer",
                "buffer_averaging": "ArithmeticMean",
                "buffer_preprocessor": "Deadzone",
                "buffer_size": 10,
                "buffer_deadzone_radius": 1.3,
                "buffer_cusp_detection": true,
                "buffer_finalize_stroke": true
            }),
        )
        .unwrap();
        assert_eq!(
            s.pen(PenKind::BrushPen).smoothing.stabilizer_mode,
            papercraft_doc::StabilizerMode::CircularBuffer
        );
        assert_eq!(
            s.pen(PenKind::BrushPen).smoothing.buffer_averaging,
            papercraft_doc::BufferAveraging::ArithmeticMean
        );
        assert_eq!(
            s.pen(PenKind::BrushPen).smoothing.buffer_preprocessor,
            papercraft_doc::BufferPreprocessor::Deadzone
        );
        assert_eq!(s.pen(PenKind::BrushPen).smoothing.buffer_size, 10);

        for &preset in papercraft_doc::StabilizationPreset::ALL {
            let p_res = s
                .execute(
                    "pen.setSmoothing",
                    &serde_json::json!({
                        "kind": "FountainPen",
                        "preset": preset,
                    }),
                )
                .unwrap();
            assert_eq!(s.pen(PenKind::FountainPen).smoothing.preset(), preset);
            assert_eq!(p_res["preset"], serde_json::to_value(preset).unwrap());
        }
    }

    #[test]
    fn notebook_library_pages_and_multi_format_export() {
        let mut s = Session::default();
        s.commit_raw_stroke(
            PenSettings::fountain_pen(),
            vec![
                StrokeSample::from_xy_pressure(50.0, 50.0, 0.5),
                StrokeSample::from_xy_pressure(120.0, 80.0, 0.8),
            ],
        );

        let added = s.execute("page.add", &Value::Null).unwrap();
        assert_eq!(added["pageCount"], 2);
        assert_eq!(added["pageIndex"], 1);
        assert!(s.doc.strokes.is_empty());

        s.execute("page.select", &serde_json::json!({ "index": 0 }))
            .unwrap();
        assert_eq!(s.doc.strokes.len(), 1);

        let created = s
            .execute(
                "notebook.create",
                &serde_json::json!({ "preset": "EngineeringGrid", "title": "Physics Lab" }),
            )
            .unwrap();
        assert_eq!(created["notebookCount"], 2);
        assert_eq!(s.doc.title, "Physics Lab");

        let png = s
            .execute("export.png", &serde_json::json!({ "in_memory": true }))
            .unwrap();
        assert!(png["bytes"].as_u64().unwrap() > 100);

        let svg = s
            .execute("export.svg", &serde_json::json!({ "in_memory": true }))
            .unwrap();
        assert!(svg["svg"].as_str().unwrap().contains("<svg"));

        let pdf = s
            .execute("export.pdf", &serde_json::json!({ "in_memory": true }))
            .unwrap();
        assert!(pdf["bytes"].as_u64().unwrap() > 100);

        let saved = s
            .execute("notebook.save", &serde_json::json!({ "in_memory": true }))
            .unwrap();
        let raw_json = saved["json"].as_str().unwrap().to_string();

        s.execute("notebook.select", &serde_json::json!({ "index": 0 }))
            .unwrap();
        assert_eq!(s.doc.page_count(), 2);

        let opened = s
            .execute("notebook.load", &serde_json::json!({ "json": raw_json }))
            .unwrap();
        assert_eq!(opened["title"], "Physics Lab");
        assert_eq!(s.notebooks.len(), 3);

        let legacy_json = r#"{
            "width": 800,
            "height": 1000,
            "paper_template": "Blank",
            "paper_color": "PureWhite",
            "strokes": [],
            "next_stroke_id": 1
        }"#;
        let legacy: Document = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(legacy.title, "Quick Notes");
        assert_eq!(legacy.page_count(), 1);
    }

    #[test]
    fn highlighter_mode_toggles_between_freehand_and_straight_lines() {
        let mut s = Session::default();
        assert_eq!(s.highlighter_mode, HighlighterMode::Freehand);
        s.execute("tool.select", &serde_json::json!({ "tool": "Highlighter" }))
            .unwrap();

        // Freehand mode preserves curved excursion between endpoints.
        s.begin_live_stroke(StrokeSample::from_xy_pressure(100.0, 200.0, 0.5));
        for step in 1..=10 {
            let t = step as f64 / 10.0;
            let x = 100.0 + t * 100.0;
            let y = 200.0 - 80.0 * (std::f64::consts::PI * t).sin();
            s.update_live_stroke(StrokeSample::from_xy_pressure(x, y, 0.5));
        }
        let free_id = s.finish_live_stroke().unwrap();
        let free_stroke = s.doc.strokes.iter().find(|st| st.id == free_id).unwrap();
        let max_y_dev_free = free_stroke
            .smoothed_points
            .iter()
            .map(|p| (p.y - 200.0).abs())
            .fold(0.0_f64, f64::max);
        assert!(
            max_y_dev_free > 10.0,
            "expected freehand highlight to preserve vertical bend, got max deviation {max_y_dev_free}"
        );

        // Straight mode snaps both live preview and committed stroke to start -> end line.
        let res = s
            .execute(
                "highlighter.setSettings",
                &serde_json::json!({ "mode": "Straight" }),
            )
            .unwrap();
        assert_eq!(res["mode"], "Straight");
        assert_eq!(s.highlighter_mode, HighlighterMode::Straight);

        s.begin_live_stroke(StrokeSample::from_xy_pressure(100.0, 300.0, 0.5));
        s.update_live_stroke(StrokeSample::from_xy_pressure(150.0, 240.0, 0.5));
        s.update_live_stroke(StrokeSample::from_xy_pressure(220.0, 300.0, 0.5));
        let preview = s.live_stroke.as_ref().unwrap().preview_samples();
        assert!(preview.iter().all(|p| (p.y - 300.0).abs() < 1e-6));

        let straight_id = s.finish_live_stroke().unwrap();
        let straight_stroke = s
            .doc
            .strokes
            .iter()
            .find(|st| st.id == straight_id)
            .unwrap();
        assert!(
            straight_stroke
                .smoothed_points
                .iter()
                .all(|p| (p.y - 300.0).abs() < 1e-6),
            "expected straight highlight points to stay collinear at y=300"
        );
        assert_eq!(straight_stroke.smoothed_points[0].x, 100.0);
        assert_eq!(straight_stroke.smoothed_points.last().unwrap().x, 220.0);

        // Command-driven stroke.draw honors Straight mode for Highlighter only.
        s.execute(
            "stroke.draw",
            &serde_json::json!({
                "kind": "Highlighter",
                "points": [
                    { "x": 50.0, "y": 400.0, "pressure": 0.5, "time_ms": 0.0 },
                    { "x": 120.0, "y": 350.0, "pressure": 0.5, "time_ms": 16.0 },
                    { "x": 210.0, "y": 400.0, "pressure": 0.5, "time_ms": 32.0 }
                ]
            }),
        )
        .unwrap();
        let cmd_stroke = s.doc.strokes.last().unwrap();
        assert!(
            cmd_stroke
                .smoothed_points
                .iter()
                .all(|p| (p.y - 400.0).abs() < 1e-6)
        );
    }

    #[test]
    fn image_commands_insert_transform_bmp_alpha_fix_delete_and_undo() {
        let mut s = Session::default();
        let png = papercraft_raster::png_encode(4, 2, &[200u8; 4 * 2 * 4]).unwrap();
        let res = s
            .execute("image.insert", &serde_json::json!({ "bytes": png }))
            .unwrap();
        assert_eq!(res["imageIndex"], 0);
        assert_eq!(res["imageCount"], 1);
        assert_eq!(s.doc.images.len(), 1);
        assert_eq!(s.doc.images[0].pixel_width, 4);
        assert_eq!(s.doc.images[0].pixel_height, 2);

        // Update position & rotation
        s.execute(
            "image.update",
            &serde_json::json!({ "index": 0, "x": 50.0, "y": 60.0, "angle_degrees": 45.0 }),
        )
        .unwrap();
        assert_eq!(s.doc.images[0].x, 50.0);
        assert_eq!(s.doc.images[0].angle_degrees, 45.0);

        // Selection transform
        let pivot = s.doc.images[0].center();
        s.execute(
            "selection.transform",
            &serde_json::json!({
                "targets": [{ "kind": "image", "index": 0 }],
                "pivot": { "x": pivot.x, "y": pivot.y },
                "translation": { "x": 10.0, "y": -5.0 },
                "scale": 2.0,
                "rotation_degrees": 15.0
            }),
        )
        .unwrap();
        assert!((s.doc.images[0].angle_degrees - 60.0).abs() < 1e-6);

        // Base64 insert + 32-bit zero-alpha BMP normalization
        let mut bmp = Vec::new();
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&58u32.to_le_bytes()); // file size
        bmp.extend_from_slice(&0u32.to_le_bytes()); // reserved
        bmp.extend_from_slice(&54u32.to_le_bytes()); // pixel offset
        bmp.extend_from_slice(&40u32.to_le_bytes()); // DIB size
        bmp.extend_from_slice(&1i32.to_le_bytes()); // width
        bmp.extend_from_slice(&1i32.to_le_bytes()); // height
        bmp.extend_from_slice(&1u16.to_le_bytes()); // planes
        bmp.extend_from_slice(&32u16.to_le_bytes()); // bpp
        bmp.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
        bmp.extend_from_slice(&4u32.to_le_bytes()); // size image
        bmp.extend_from_slice(&[0i32.to_le_bytes(); 4].concat()); // ppm + colors
        bmp.extend_from_slice(&[10u8, 20u8, 200u8, 0u8]); // BGRA with zero alpha

        let b64 = papercraft_doc::base64_encode_bytes(&bmp);
        let bmp_res = s
            .execute("image.insert", &serde_json::json!({ "base64_bytes": b64 }))
            .unwrap();
        assert_eq!(bmp_res["imageIndex"], 1);
        let decoded_bmp = image::load_from_memory(&s.doc.images[1].png_bytes)
            .unwrap()
            .to_rgba8();
        assert_eq!(decoded_bmp.get_pixel(0, 0).0, [200, 20, 10, 255]);

        // Selection delete + undo
        s.execute(
            "selection.delete",
            &serde_json::json!({ "targets": [{ "kind": "image", "index": 0 }] }),
        )
        .unwrap();
        assert_eq!(s.doc.images.len(), 1);
        s.execute("edit.undo", &serde_json::json!({})).unwrap();
        assert_eq!(s.doc.images.len(), 2);

        // Clear page clears images too
        let clr = s.execute("page.clear", &serde_json::json!({})).unwrap();
        assert_eq!(clr["clearedImages"], 2);
        assert!(s.doc.images.is_empty());

        // Center placement coordinates center the image on (center_x, center_y), allowing placement
        // to cross outside page bounds while still preserving explicit top-left x/y precedence.
        let large_png = papercraft_raster::png_encode(120, 60, &[180u8; 120 * 60 * 4]).unwrap();
        s.execute(
            "image.insert",
            &serde_json::json!({ "bytes": large_png, "center_x": 220.0, "center_y": 260.0 }),
        )
        .unwrap();
        let centered = &s.doc.images[0];
        assert!((centered.center().x - 220.0).abs() < 1e-6);
        assert!((centered.center().y - 260.0).abs() < 1e-6);

        s.execute(
            "image.insert",
            &serde_json::json!({ "bytes": large_png, "center_x": 10.0, "center_y": 15.0 }),
        )
        .unwrap();
        let overhang = &s.doc.images[1];
        assert!((overhang.center().x - 10.0).abs() < 1e-6);
        assert!((overhang.center().y - 15.0).abs() < 1e-6);
        assert!(overhang.x < 0.0 && overhang.y < 0.0);

        s.execute(
            "image.insert",
            &serde_json::json!({
                "bytes": large_png,
                "x": 95.0,
                "y": 105.0,
                "center_x": 500.0,
                "center_y": 500.0,
            }),
        )
        .unwrap();
        let explicit = &s.doc.images[2];
        assert!((explicit.x - 95.0).abs() < 1e-6);
        assert!((explicit.y - 105.0).abs() < 1e-6);

        // Extreme finite coordinates sanitize cleanly to finite bounded values without producing NaN.
        let extreme_res = s
            .execute(
                "image.insert",
                &serde_json::json!({ "bytes": large_png, "center_x": 1e308, "center_y": -1e308 }),
            )
            .unwrap();
        let extreme_idx = extreme_res["imageIndex"].as_u64().unwrap() as usize;
        let extreme = &s.doc.images[extreme_idx];
        assert!(extreme.x.is_finite() && extreme.y.is_finite());
        assert!(extreme.x.abs() <= 1e6 && extreme.y.abs() <= 1e6);
    }

    fn assert_page_image_is_svg(image: &papercraft_doc::PageImage, expected_svg: &[u8]) {
        assert_eq!(image.svg_bytes.as_slice(), expected_svg);
        assert!(image.png_bytes.is_empty());
    }

    #[test]
    fn image_insert_svg_and_prolog_preserve_structure_and_export() {
        let mut s = Session::default();
        let raw_svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><defs><linearGradient id="svgG"><stop offset="0%" stop-color="#e63946"/><stop offset="100%" stop-color="#1d3557"/></linearGradient></defs><g id="grp"><path id="arc" fill="url(#svgG)" d="M0 0 H100 V50 Z"/></g></svg>"##;

        let res = s
            .execute(
                "image.insert",
                &serde_json::json!({ "bytes": raw_svg.as_slice() }),
            )
            .expect("raw SVG image.insert succeeds");
        assert_eq!(res["imageIndex"], 0);
        assert_eq!(s.doc.images.len(), 1);
        assert_page_image_is_svg(&s.doc.images[0], raw_svg);
        assert!((s.doc.images[0].width / s.doc.images[0].height - 2.0).abs() < 1e-3);

        // XML prolog + BOM SVG validates without PNG rasterization and strips only the BOM.
        let mut prolog_svg = b"\xEF\xBB\xBF<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n".to_vec();
        prolog_svg.extend_from_slice(raw_svg);
        s.execute("image.insert", &serde_json::json!({ "bytes": prolog_svg }))
            .expect("XML prolog SVG image.insert succeeds");
        assert_eq!(s.doc.images.len(), 2);
        assert_page_image_is_svg(&s.doc.images[1], &prolog_svg[3..]);

        // Exported SVG preserves defs/gradient/path structure without base64 PNG fallback.
        let exported = s
            .execute("export.svg", &serde_json::json!({ "in_memory": true }))
            .unwrap();
        let exported_svg = exported["svg"].as_str().unwrap();
        assert!(!exported_svg.contains("data:image/png;base64,"));
        assert!(exported_svg.contains("<linearGradient"));
        assert!(exported_svg.contains("<path"));
        assert!(exported_svg.contains("pc-svg-0-svgG"));
        assert!(exported_svg.contains("pc-svg-1-svgG"));
    }

    #[test]
    fn svg_image_survives_clipboard_saved_elements_and_undo() {
        let mut s = Session::default();
        let raw_svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><defs><linearGradient id="svgG"><stop offset="0%" stop-color="#e63946"/><stop offset="100%" stop-color="#1d3557"/></linearGradient></defs><g id="grp"><path id="arc" fill="url(#svgG)" d="M0 0 H100 V50 Z"/></g></svg>"##;
        s.execute(
            "image.insert",
            &serde_json::json!({ "bytes": raw_svg.as_slice() }),
        )
        .unwrap();

        let targets = [serde_json::json!({ "kind": "image", "index": 0 })];
        s.execute("selection.copy", &serde_json::json!({ "targets": targets }))
            .unwrap();
        s.execute("selection.paste", &serde_json::json!({}))
            .unwrap();
        s.execute(
            "selection.duplicate",
            &serde_json::json!({ "targets": targets }),
        )
        .unwrap();
        assert_eq!(s.doc.images.len(), 3);
        for img in &s.doc.images {
            assert_page_image_is_svg(img, raw_svg);
        }

        // Saving and placing as a custom sticker/element preserves svg_bytes on another page.
        let saved_el = s
            .execute(
                "element.save",
                &serde_json::json!({ "name": "VectorBadge", "targets": targets }),
            )
            .unwrap();
        let el_id = saved_el["element"]["id"].as_str().unwrap().to_string();
        assert_page_image_is_svg(&s.prefs.saved_elements[0].images[0], raw_svg);

        s.execute("page.add", &serde_json::json!({})).unwrap();
        s.execute(
            "element.place",
            &serde_json::json!({ "id": el_id, "x": 200.0, "y": 240.0 }),
        )
        .unwrap();
        assert_eq!(s.doc.images.len(), 1);
        assert_page_image_is_svg(&s.doc.images[0], raw_svg);

        s.execute("edit.undo", &serde_json::json!({})).unwrap();
        assert!(s.doc.images.is_empty());
        s.execute("edit.redo", &serde_json::json!({})).unwrap();
        assert_eq!(s.doc.images.len(), 1);
        assert_page_image_is_svg(&s.doc.images[0], raw_svg);
    }

    #[test]
    fn text_box_max_width_persists_through_updates_scaling_and_undo() {
        let mut s = Session::default();
        s.execute(
            "text.insert",
            &serde_json::json!({
                "text": "Resizable paragraph text",
                "x": 100.0,
                "y": 150.0,
                "size": 24.0,
            }),
        )
        .unwrap();
        assert_eq!(s.doc.texts[0].max_width, None);

        // First width-drag step records history; second with record_history: false coalesces.
        s.execute(
            "text.update",
            &serde_json::json!({
                "index": 0,
                "x": 90.0,
                "max_width": 220.0,
                "record_history": true,
            }),
        )
        .unwrap();
        s.execute(
            "text.update",
            &serde_json::json!({
                "index": 0,
                "x": 80.0,
                "max_width": 230.0,
                "record_history": false,
            }),
        )
        .unwrap();
        assert_eq!(s.doc.texts[0].x, 80.0);
        assert_eq!(s.doc.texts[0].max_width, Some(230.0));

        // Style/content edits without max_width preserve the established box width.
        s.execute(
            "text.update",
            &serde_json::json!({
                "index": 0,
                "text": "Edited longer paragraph text",
                "size": 20.0,
            }),
        )
        .unwrap();
        assert_eq!(s.doc.texts[0].max_width, Some(230.0));
        assert_eq!(s.doc.texts[0].size, 20.0);

        // Corner scaling via selection.transform scales size and max_width proportionally.
        s.execute(
            "selection.transform",
            &serde_json::json!({
                "targets": [{ "kind": "text", "index": 0 }],
                "pivot": { "x": 80.0, "y": 150.0 },
                "translation": { "x": 0.0, "y": 0.0 },
                "scale": 1.5,
                "rotation_degrees": 0.0,
            }),
        )
        .unwrap();
        assert_eq!(s.doc.texts[0].size, 30.0);
        assert_eq!(s.doc.texts[0].max_width, Some(345.0));

        // Undo reverts transform, then style edit, then entire width drag in one step.
        s.execute("edit.undo", &serde_json::json!({})).unwrap();
        assert_eq!(s.doc.texts[0].max_width, Some(230.0));
        s.execute("edit.undo", &serde_json::json!({})).unwrap();
        assert_eq!(s.doc.texts[0].text, "Resizable paragraph text");
        s.execute("edit.undo", &serde_json::json!({})).unwrap();
        assert_eq!(s.doc.texts[0].x, 100.0);
        assert_eq!(s.doc.texts[0].max_width, None);
    }

    #[test]
    fn text_link_url_commands_validate_update_clear_and_undo() {
        let mut s = Session::default();
        assert!(
            s.execute(
                "text.insert",
                &serde_json::json!({
                    "text": "Bad link",
                    "x": 50.0,
                    "y": 60.0,
                    "link_url": "javascript:alert(1)"
                }),
            )
            .is_err()
        );

        let inserted = s
            .execute(
                "text.insert",
                &serde_json::json!({
                    "text": "Docs",
                    "x": 50.0,
                    "y": 60.0,
                    "link_url": "docs.rs/egui"
                }),
            )
            .unwrap();
        assert_eq!(inserted["textIndex"], 0);
        assert_eq!(
            s.doc.texts[0].link_url.as_deref(),
            Some("https://docs.rs/egui")
        );

        s.execute(
            "text.update",
            &serde_json::json!({
                "index": 0,
                "clear_link_url": true,
            }),
        )
        .unwrap();
        assert_eq!(s.doc.texts[0].link_url, None);

        s.execute("edit.undo", &serde_json::json!({})).unwrap();
        assert_eq!(
            s.doc.texts[0].link_url.as_deref(),
            Some("https://docs.rs/egui")
        );
    }

    #[test]
    fn selection_transform_supports_independent_scale_x_and_scale_y_with_undo() {
        let mut s = Session::default();
        let png = papercraft_raster::png_encode(4, 2, &[180u8; 4 * 2 * 4]).unwrap();
        s.execute(
            "image.insert",
            &serde_json::json!({ "bytes": png, "x": 100.0, "y": 100.0, "width": 80.0 }),
        )
        .unwrap();
        s.execute(
            "shape.insert",
            &serde_json::json!({
                "kind": "Rectangle",
                "x1": 100.0,
                "y1": 100.0,
                "x2": 200.0,
                "y2": 160.0,
            }),
        )
        .unwrap();

        let img_before = s.doc.images[0].as_ref().clone();
        s.execute(
            "selection.transform",
            &serde_json::json!({
                "targets": [
                    { "kind": "image", "index": 0 },
                    { "kind": "shape", "index": 0 },
                ],
                "pivot": { "x": 100.0, "y": 100.0 },
                "translation": { "x": 0.0, "y": 0.0 },
                "scale_x": 2.0,
                "scale_y": 0.5,
                "rotation_degrees": 0.0,
            }),
        )
        .unwrap();

        assert!((s.doc.images[0].width - img_before.width * 2.0).abs() < 1e-4);
        assert!((s.doc.images[0].height - img_before.height * 0.5).abs() < 1e-4);
        assert!((s.doc.shapes[0].x1 - 100.0).abs() < 1e-6);
        assert!((s.doc.shapes[0].x2 - 300.0).abs() < 1e-6);
        assert!((s.doc.shapes[0].y1 - 100.0).abs() < 1e-6);
        assert!((s.doc.shapes[0].y2 - 130.0).abs() < 1e-6);

        s.execute("edit.undo", &serde_json::json!({})).unwrap();
        assert!((s.doc.images[0].width - img_before.width).abs() < 1e-6);
        assert!((s.doc.images[0].height - img_before.height).abs() < 1e-6);
        assert!((s.doc.shapes[0].x2 - 200.0).abs() < 1e-6);
        assert!((s.doc.shapes[0].y2 - 160.0).abs() < 1e-6);
    }

    #[test]
    fn image_insert_supports_webp_gif_tiff_tga_and_exif_orientation() {
        let mut s = Session::default();
        let mut rgba = image::RgbaImage::new(3, 2);
        rgba.put_pixel(0, 0, image::Rgba([240, 20, 20, 255]));
        rgba.put_pixel(2, 1, image::Rgba([20, 40, 240, 255]));
        let dyn_img = image::DynamicImage::ImageRgba8(rgba);

        for format in [
            image::ImageFormat::WebP,
            image::ImageFormat::Gif,
            image::ImageFormat::Tiff,
            image::ImageFormat::Tga,
        ] {
            let mut buf = Vec::new();
            dyn_img
                .write_to(&mut std::io::Cursor::new(&mut buf), format)
                .unwrap();
            let res = s
                .execute("image.insert", &serde_json::json!({ "bytes": buf }))
                .unwrap();
            let idx = res["imageIndex"].as_u64().unwrap() as usize;
            assert_eq!(s.doc.images[idx].pixel_width, 3);
            assert_eq!(s.doc.images[idx].pixel_height, 2);
        }

        // JPEG with EXIF Orientation=6 (Rotate 90 CW) should transpose 4x2 -> 2x4.
        let rect = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            4,
            2,
            image::Rgba([10, 180, 90, 255]),
        ));
        let mut jpeg = Vec::new();
        rect.write_to(
            &mut std::io::Cursor::new(&mut jpeg),
            image::ImageFormat::Jpeg,
        )
        .unwrap();
        let mut jpeg_with_exif = Vec::with_capacity(jpeg.len() + 36);
        jpeg_with_exif.extend_from_slice(&jpeg[..2]); // SOI FF D8
        jpeg_with_exif.extend_from_slice(&[0xFF, 0xE1, 0x00, 0x22]); // APP1 len=34
        jpeg_with_exif.extend_from_slice(b"Exif\0\0");
        jpeg_with_exif.extend_from_slice(b"II"); // little-endian TIFF
        jpeg_with_exif.extend_from_slice(&42u16.to_le_bytes());
        jpeg_with_exif.extend_from_slice(&8u32.to_le_bytes()); // IFD0 offset
        jpeg_with_exif.extend_from_slice(&1u16.to_le_bytes()); // 1 IFD entry
        jpeg_with_exif.extend_from_slice(&0x0112u16.to_le_bytes()); // Orientation tag
        jpeg_with_exif.extend_from_slice(&3u16.to_le_bytes()); // SHORT
        jpeg_with_exif.extend_from_slice(&1u32.to_le_bytes()); // count
        jpeg_with_exif.extend_from_slice(&6u32.to_le_bytes()); // Rotate90
        jpeg_with_exif.extend_from_slice(&0u32.to_le_bytes()); // next IFD
        jpeg_with_exif.extend_from_slice(&jpeg[2..]);

        let exif_res = s
            .execute(
                "image.insert",
                &serde_json::json!({ "bytes": jpeg_with_exif }),
            )
            .unwrap();
        let exif_idx = exif_res["imageIndex"].as_u64().unwrap() as usize;
        assert_eq!(s.doc.images[exif_idx].pixel_width, 2);
        assert_eq!(s.doc.images[exif_idx].pixel_height, 4);
    }

    #[test]
    fn page_management_commands_support_move_bookmark_rotate_batch_transfer_and_merge() {
        use papercraft_doc::PaperTemplate;

        let mut s = Session::default();
        s.execute("page.add", &serde_json::json!({ "template": "Grid" }))
            .unwrap();
        s.execute("page.add", &serde_json::json!({ "template": "Checklist" }))
            .unwrap();
        assert_eq!(s.doc.page_count(), 3);

        // Bookmark page 0 and page 2
        s.execute(
            "page.setBookmark",
            &serde_json::json!({ "index": 0, "bookmarked": true }),
        )
        .unwrap();
        s.execute("page.setBookmark", &serde_json::json!({ "index": 2 }))
            .unwrap();
        assert!(s.doc.pages[0].bookmarked);
        assert!(s.doc.pages[2].bookmarked);

        // Move active page 2 to index 0
        s.execute("page.move", &serde_json::json!({ "from": 2, "to": 0 }))
            .unwrap();
        assert_eq!(s.doc.active_page_index(), 0);
        assert_eq!(s.doc.paper_template, PaperTemplate::Checklist);

        // Rotate batch [0, 1] by 90 CW
        let old_w = s.doc.width;
        let old_h = s.doc.height;
        s.execute(
            "page.rotate",
            &serde_json::json!({ "pages": [0, 1], "quarter_turns": 1 }),
        )
        .unwrap();
        assert_eq!((s.doc.width, s.doc.height), (old_h, old_w));
        assert_eq!(
            (s.doc.pages[1].width, s.doc.pages[1].height),
            (old_h, old_w)
        );

        // Apply template across all pages
        s.execute(
            "page.applyTemplateAll",
            &serde_json::json!({ "template": "Isometric", "color": "PureWhite" }),
        )
        .unwrap();
        assert!(
            s.doc
                .pages
                .iter()
                .all(|p| p.paper_template == PaperTemplate::Isometric)
        );

        // Batch duplicate [0, 2] -> 5 pages; batch remove [1, 3] -> 3 pages
        s.execute(
            "page.batchDuplicate",
            &serde_json::json!({ "indices": [0, 2] }),
        )
        .unwrap();
        assert_eq!(s.doc.page_count(), 5);
        s.execute(
            "page.batchRemove",
            &serde_json::json!({ "indices": [1, 3] }),
        )
        .unwrap();
        assert_eq!(s.doc.page_count(), 3);

        // Partial PDF export of pages [0, 2]
        let exp = s
            .execute(
                "export.pdf",
                &serde_json::json!({ "pages": [0, 2], "in_memory": true }),
            )
            .unwrap();
        assert_eq!(exp["pageCount"], 2);

        // Move page 1 into a new extracted notebook
        let xfer = s
            .execute(
                "page.transfer",
                &serde_json::json!({
                    "pages": [1],
                    "new_notebook_title": "Extracted",
                    "move_pages": true,
                }),
            )
            .unwrap();
        assert_eq!(xfer["transferredCount"], 1);
        assert_eq!(s.doc.page_count(), 2);
        assert_eq!(s.notebooks.len(), 2);
        let target_idx = xfer["targetNotebookIndex"].as_u64().unwrap() as usize;
        assert_eq!(s.notebooks[target_idx].title, "Extracted");

        // Save PDF page as reusable template and apply via notebook.merge test too
        let pdf_bytes = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Resources << >> >>\nendobj\n4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200] /Resources << >> >>\nendobj\nxref\n0 5\n0000000000 65535 f \n0000000009 00000 n \n0000000058 00000 n \n0000000123 00000 n \n0000000210 00000 n \ntrailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n297\n%%EOF\n".to_vec();
        let pdf_tpl = s
            .execute(
                "template.saveFromPdf",
                &serde_json::json!({
                    "name": "Lecture Backdrop",
                    "bytes": pdf_bytes,
                    "page_index": 1,
                }),
            )
            .unwrap();
        let pdf_tpl_id = pdf_tpl["id"].as_str().unwrap().to_string();
        let nb2 = s
            .execute(
                "notebook.create",
                &serde_json::json!({
                    "title": "Merged Source",
                    "custom_template_id": pdf_tpl_id,
                }),
            )
            .unwrap();
        let nb2_idx = nb2["notebookIndex"].as_u64().unwrap() as usize;
        assert!(s.notebooks[nb2_idx].pdf_backdrop.is_some());

        // Merge notebook 2 into notebook 0 and trash source
        let merge = s
            .execute(
                "notebook.merge",
                &serde_json::json!({
                    "source_index": nb2_idx,
                    "target_index": 0,
                    "delete_source": true,
                }),
            )
            .unwrap();
        assert_eq!(merge["mergedPages"], 1);
        assert_eq!(merge["deletedSource"], true);
        assert_eq!(s.notebooks[0].page_count(), 3);
        assert_eq!(s.notebooks[0].pdf_documents.len(), 1);
    }

    #[test]
    fn notebook_create_supports_resolution_presets_and_custom_dimensions() {
        let mut s = Session::default();
        let res = s
            .execute(
                "notebook.create",
                &serde_json::json!({
                    "title": "Slides",
                    "resolution": papercraft_doc::PageResolutionPreset::Widescreen,
                }),
            )
            .unwrap();
        assert_eq!(res["width"], 1920);
        assert_eq!(res["height"], 1080);
        assert_eq!(s.doc.width, 1920);
        assert_eq!(s.doc.height, 1080);
        assert_eq!(s.doc.page_dimensions(0), Some((1920, 1080)));

        // Adding a page inherits the selected notebook resolution.
        s.execute("page.add", &serde_json::json!({})).unwrap();
        assert_eq!(s.doc.page_dimensions(1), Some((1920, 1080)));

        // Custom dimensions override defaults and reject hostile bounds.
        let custom = s
            .execute(
                "notebook.create",
                &serde_json::json!({
                    "title": "Custom Board",
                    "resolution": papercraft_doc::PageResolutionPreset::Custom,
                    "width": 2400,
                    "height": 1350,
                }),
            )
            .unwrap();
        assert_eq!(custom["width"], 2400);
        assert_eq!(custom["height"], 1350);
        assert_eq!(s.doc.page_dimensions(0), Some((2400, 1350)));

        assert!(
            s.execute(
                "notebook.create",
                &serde_json::json!({ "width": 32, "height": 1200 })
            )
            .is_err()
        );
        assert!(
            s.execute(
                "notebook.create",
                &serde_json::json!({ "width": 1200, "height": 99999 })
            )
            .is_err()
        );

        // Notebook creation also supports explicit orientation overrides (e.g. A4 Landscape).
        let landscape_a4 = s
            .execute(
                "notebook.create",
                &serde_json::json!({
                    "title": "A4 Landscape Pad",
                    "resolution": papercraft_doc::PageResolutionPreset::A4,
                    "orientation": papercraft_doc::PageOrientation::Landscape,
                }),
            )
            .unwrap();
        assert_eq!(landscape_a4["width"], 1684);
        assert_eq!(landscape_a4["height"], 1190);
    }

    #[test]
    fn page_set_size_and_page_add_support_presets_orientation_and_undo() {
        let mut s = Session::default();
        assert_eq!(s.doc.page_dimensions(0), Some((1200, 1600)));

        // Add page 2 using A4 Landscape + Grid template.
        let added = s
            .execute(
                "page.add",
                &serde_json::json!({
                    "template": papercraft_doc::PaperTemplate::Grid,
                    "resolution": papercraft_doc::PageResolutionPreset::A4,
                    "orientation": papercraft_doc::PageOrientation::Landscape,
                }),
            )
            .unwrap();
        assert_eq!(added["pageIndex"], 1);
        assert_eq!(added["width"], 1684);
        assert_eq!(added["height"], 1190);
        assert_eq!(s.doc.page_dimensions(0), Some((1200, 1600)));
        assert_eq!(s.doc.page_dimensions(1), Some((1684, 1190)));

        // Resize only the active page (page 1) to US Letter Portrait.
        let resized = s
            .execute(
                "page.setSize",
                &serde_json::json!({
                    "resolution": papercraft_doc::PageResolutionPreset::UsLetter,
                    "orientation": papercraft_doc::PageOrientation::Portrait,
                }),
            )
            .unwrap();
        assert_eq!(resized["updatedCount"], 1);
        assert_eq!(resized["width"], 1224);
        assert_eq!(resized["height"], 1584);
        assert_eq!(s.doc.page_dimensions(0), Some((1200, 1600)));
        assert_eq!(s.doc.page_dimensions(1), Some((1224, 1584)));

        // Apply orientation-only change across all pages preserves distinct page sizes.
        let flipped = s
            .execute(
                "page.setSize",
                &serde_json::json!({
                    "apply_all": true,
                    "orientation": papercraft_doc::PageOrientation::Landscape,
                }),
            )
            .unwrap();
        assert_eq!(flipped["updatedCount"], 2);
        assert_eq!(s.doc.page_dimensions(0), Some((1600, 1200)));
        assert_eq!(s.doc.page_dimensions(1), Some((1584, 1224)));

        // Undo restores the per-page Portrait dimensions before `apply_all`.
        s.execute("edit.undo", &serde_json::json!({})).unwrap();
        assert_eq!(s.doc.page_dimensions(0), Some((1200, 1600)));
        assert_eq!(s.doc.page_dimensions(1), Some((1224, 1584)));

        // Redo reapplies `apply_all`.
        s.execute("edit.redo", &serde_json::json!({})).unwrap();
        assert_eq!(s.doc.page_dimensions(0), Some((1600, 1200)));
        assert_eq!(s.doc.page_dimensions(1), Some((1584, 1224)));

        // Rejects missing size params or out-of-range dimensions cleanly.
        assert!(s.execute("page.setSize", &serde_json::json!({})).is_err());
        assert!(
            s.execute(
                "page.setSize",
                &serde_json::json!({ "width": 16, "height": 800 })
            )
            .is_err()
        );
        assert!(
            s.execute(
                "page.add",
                &serde_json::json!({ "width": 800, "height": 10000 })
            )
            .is_err()
        );
    }

    #[test]
    fn roadmap_section_4_tools_shapes_and_highlighter_eraser_work() {
        let mut s = Session::default();

        // 1. Pencil & LaserPointer tool selection + Draw & Hold live shape recognition
        s.execute("tool.select", &serde_json::json!({ "tool": "Pencil" }))
            .unwrap();
        assert_eq!(s.active_tool, ToolKind::Pen(PenKind::Pencil));
        s.execute(
            "tool.select",
            &serde_json::json!({ "tool": "LaserPointer" }),
        )
        .unwrap();
        assert_eq!(s.active_tool, ToolKind::LaserPointer);
        s.execute("tool.select", &serde_json::json!({ "tool": "Pencil" }))
            .unwrap();

        let circle_pts: Vec<StrokeSample> = (0..=40)
            .map(|i| {
                let a = std::f64::consts::TAU * (i as f64 / 40.0);
                StrokeSample::from_xy_pressure(240.0 + 60.0 * a.cos(), 240.0 + 60.0 * a.sin(), 0.6)
            })
            .collect();
        s.begin_live_stroke(circle_pts[0]);
        for &pt in circle_pts.iter().skip(1) {
            s.update_live_stroke(pt);
        }
        assert!(s.lock_live_stroke_recognized_shape());
        let finished = s.finish_live_stroke_with_shape();
        assert!(matches!(finished, Some(FinishedLiveDraw::Shape { .. })));
        assert_eq!(s.doc.shapes.len(), 1);
        assert_eq!(s.doc.shapes[0].kind, papercraft_doc::ShapeKind::Ellipse);

        // 2. Shape fill, dashed border & update command
        s.execute(
            "shape.update",
            &serde_json::json!({
                "index": 0,
                "fill_color": { "r": 0.2, "g": 0.4, "b": 0.9, "a": 0.35 },
                "line_style": "Dashed",
            }),
        )
        .unwrap();
        assert!(s.doc.shapes[0].fill_color.is_some());
        assert_eq!(
            s.doc.shapes[0].line_style,
            papercraft_doc::ShapeLineStyle::Dashed
        );

        // 3. Highlighter-only eraser filter leaves ink & pencil strokes intact
        s.execute(
            "stroke.draw",
            &serde_json::json!({
                "kind": "Pencil",
                "points": [
                    StrokeSample::from_xy_pressure(100.0, 400.0, 0.7),
                    StrokeSample::from_xy_pressure(300.0, 400.0, 0.7),
                ]
            }),
        )
        .unwrap();
        s.execute(
            "stroke.draw",
            &serde_json::json!({
                "kind": "Highlighter",
                "points": [
                    StrokeSample::from_xy_pressure(100.0, 400.0, 0.7),
                    StrokeSample::from_xy_pressure(300.0, 400.0, 0.7),
                ]
            }),
        )
        .unwrap();
        assert_eq!(s.doc.strokes.len(), 2);

        s.execute(
            "eraser.setSettings",
            &serde_json::json!({ "highlighter_only": true }),
        )
        .unwrap();
        s.execute(
            "stroke.erase",
            &serde_json::json!({
                "mode": "StrokeEraser",
                "path": [{ "x": 200.0, "y": 400.0, "radius": 24.0 }]
            }),
        )
        .unwrap();
        assert_eq!(s.doc.strokes.len(), 1);
        assert_eq!(s.doc.strokes[0].pen.kind, PenKind::Pencil);
    }

    #[test]
    fn roadmap_section_4_selection_rich_text_elements_and_favorites_work() {
        let mut s = Session::default();
        let inserted_shape = s
            .execute(
                "shape.insert",
                &serde_json::json!({ "kind": "Ellipse", "x1": 180.0, "y1": 180.0, "x2": 300.0, "y2": 300.0 }),
            )
            .unwrap();
        assert_eq!(inserted_shape["shapeIndex"], 0);
        assert_eq!(inserted_shape["shapeCount"], 1);
        s.execute(
            "stroke.draw",
            &serde_json::json!({
                "kind": "Pencil",
                "points": [
                    StrokeSample::from_xy_pressure(100.0, 400.0, 0.7),
                    StrokeSample::from_xy_pressure(300.0, 400.0, 0.7),
                ]
            }),
        )
        .unwrap();

        // Rich text insert + toggleCheckbox + duplicate/copy/paste across notebooks
        s.execute(
            "text.insert",
            &serde_json::json!({
                "text": "[ ] Task A\nDetails",
                "x": 120.0,
                "y": 500.0,
                "alignment": "Center",
                "spans": [{ "start": 4, "end": 10, "bold": true, "italic": false, "underline": true }]
            }),
        )
        .unwrap();
        s.execute(
            "text.toggleCheckbox",
            &serde_json::json!({ "index": 0, "paragraph_index": 0 }),
        )
        .unwrap();
        assert!(s.doc.texts[0].text.starts_with("[x] Task A"));

        let targets = serde_json::json!([
            { "kind": "stroke", "id": s.doc.strokes[0].id.0 },
            { "kind": "shape", "index": 0 },
            { "kind": "text", "index": 0 },
        ]);
        s.execute(
            "selection.duplicate",
            &serde_json::json!({ "targets": targets.clone() }),
        )
        .unwrap();
        assert_eq!(s.doc.strokes.len(), 2);
        assert_eq!(s.doc.shapes.len(), 2);
        assert_eq!(s.doc.texts.len(), 2);

        s.execute("selection.copy", &serde_json::json!({ "targets": targets }))
            .unwrap();
        s.execute(
            "notebook.create",
            &serde_json::json!({ "title": "Target Pad" }),
        )
        .unwrap();
        assert_eq!(s.doc.strokes.len(), 0);
        s.execute("selection.paste", &serde_json::json!({}))
            .unwrap();
        assert_eq!(s.doc.strokes.len(), 1);
        assert_eq!(s.doc.shapes.len(), 1);
        assert_eq!(s.doc.texts.len(), 1);

        // 5. Stickers / Elements (built-in AI image stickers + user-saved) + Style favorites
        let builtin_res = s
            .execute(
                "element.place",
                &serde_json::json!({ "id": "builtin_study_cat", "x": 300.0, "y": 300.0 }),
            )
            .unwrap();
        assert_eq!(builtin_res["image_indices"], serde_json::json!([0]));
        assert_eq!(s.doc.images.len(), 1);
        let decoded = image::load_from_memory(&s.doc.images[0].png_bytes)
            .unwrap()
            .to_rgba8();
        assert_eq!(decoded.dimensions(), (320, 320));
        assert_eq!(decoded.get_pixel(0, 0).0[3], 0);
        assert!(decoded.pixels().any(|p| p.0[3] == 255));

        let elem_save = s
            .execute(
                "element.save",
                &serde_json::json!({
                    "name": "My Diagram",
                    "targets": [{ "kind": "shape", "index": 0 }, { "kind": "text", "index": 0 }, { "kind": "image", "index": 0 }]
                }),
            )
            .unwrap();
        let el_id = elem_save["element"]["id"].as_str().unwrap().to_string();
        s.execute("page.add", &serde_json::json!({})).unwrap();
        s.execute(
            "element.place",
            &serde_json::json!({ "id": el_id, "x": 400.0, "y": 400.0 }),
        )
        .unwrap();
        assert_eq!(s.doc.shapes.len(), 1);
        assert_eq!(s.doc.texts.len(), 1);
        assert_eq!(s.doc.images.len(), 1);
        s.execute("element.delete", &serde_json::json!({ "id": el_id }))
            .unwrap();
        assert!(s.prefs.saved_elements.is_empty());

        let fav_res = s
            .execute(
                "styleFavorite.save",
                &serde_json::json!({
                    "kind": "Pencil",
                    "size": 5.5,
                    "color": { "r": 0.1, "g": 0.2, "b": 0.7, "a": 1.0 }
                }),
            )
            .unwrap();
        let fav_id = fav_res["favorite"]["id"].as_str().unwrap().to_string();
        s.execute("styleFavorite.apply", &serde_json::json!({ "id": fav_id }))
            .unwrap();
        assert_eq!(s.active_tool, ToolKind::Pen(PenKind::Pencil));
        assert!((s.pen(PenKind::Pencil).size - 5.5).abs() < 1e-4);
        s.execute("styleFavorite.delete", &serde_json::json!({ "id": fav_id }))
            .unwrap();
        assert!(s.prefs.style_favorites.is_empty());
    }

    #[test]
    fn selection_group_ungroup_duplicate_and_undo_preserve_independent_membership() {
        let mut s = Session::default();
        for (x1, x2) in [(40.0, 120.0), (180.0, 260.0), (320.0, 400.0)] {
            s.execute(
                "shape.insert",
                &json!({ "kind": "Rectangle", "x1": x1, "y1": 80.0, "x2": x2, "y2": 160.0 }),
            )
            .unwrap();
        }
        let targets = json!([
            { "kind": "shape", "index": 0 },
            { "kind": "shape", "index": 1 },
        ]);
        let grouped = s
            .execute("selection.group", &json!({ "targets": targets.clone() }))
            .unwrap();
        let original_group = grouped["group_id"].as_u64().unwrap();
        assert!(original_group > 0);
        assert_eq!(s.doc.shapes[0].group_id, original_group);
        assert_eq!(s.doc.shapes[1].group_id, original_group);
        assert_eq!(s.doc.shapes[2].group_id, 0);

        s.execute(
            "selection.duplicate",
            &json!({ "targets": targets.clone(), "offset_x": 20.0, "offset_y": 30.0 }),
        )
        .unwrap();
        let duplicate_group = s.doc.shapes[3].group_id;
        assert!(duplicate_group > 0);
        assert_ne!(duplicate_group, original_group);
        assert_eq!(s.doc.shapes[4].group_id, duplicate_group);
        assert_eq!(s.doc.shapes[2].group_id, 0);

        s.execute("selection.ungroup", &json!({ "targets": targets.clone() }))
            .unwrap();
        assert_eq!(s.doc.shapes[0].group_id, 0);
        assert_eq!(s.doc.shapes[1].group_id, 0);
        assert_eq!(s.doc.shapes[2].group_id, 0);
        assert_eq!(s.doc.shapes[3].group_id, duplicate_group);
        assert_eq!(s.doc.shapes[4].group_id, duplicate_group);

        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(s.doc.shapes[0].group_id, original_group);
        assert_eq!(s.doc.shapes[1].group_id, original_group);
        s.execute("edit.redo", &json!({})).unwrap();
        assert_eq!(s.doc.shapes[0].group_id, 0);
        assert_eq!(s.doc.shapes[1].group_id, 0);
        assert!(
            s.execute(
                "selection.group",
                &json!({ "targets": [{ "kind": "shape", "index": 0 }] }),
            )
            .is_err()
        );
    }

    #[test]
    fn sticker_folders_and_pack_roundtrip_merge_without_id_collisions() {
        let mut s = Session::default();
        s.execute("element.folderCreate", &json!({ "path": "Work" }))
            .unwrap();
        s.execute(
            "shape.insert",
            &json!({
                "kind": "Rectangle",
                "x1": 40.0,
                "y1": 40.0,
                "x2": 140.0,
                "y2": 120.0
            }),
        )
        .unwrap();
        let saved = s
            .execute(
                "element.save",
                &json!({
                    "targets": [{ "kind": "shape", "index": 0 }],
                    "folder_path": "Work"
                }),
            )
            .unwrap();
        let original_id = saved["element"]["id"].as_str().unwrap().to_string();
        assert!(s.prefs.saved_elements[0].name.is_empty());
        assert_eq!(
            s.prefs.saved_elements[0].folder_path.as_deref(),
            Some("Work")
        );

        s.execute("element.folderCreate", &json!({ "path": "Personal" }))
            .unwrap();
        s.execute(
            "element.setFolder",
            &json!({ "id": original_id, "folder_path": "Personal" }),
        )
        .unwrap();
        assert_eq!(
            s.prefs.saved_elements[0].folder_path.as_deref(),
            Some("Personal")
        );
        assert!(s.prefs.saved_elements[0].updated_at_ms > 0);

        let exported = s
            .execute("element.exportPack", &json!({ "in_memory": true }))
            .unwrap();
        let pack_bytes: Vec<u8> = serde_json::from_value(exported["data"].clone()).unwrap();
        s.execute(
            "element.importPack",
            &json!({ "bytes": pack_bytes.clone() }),
        )
        .unwrap();
        assert_eq!(s.prefs.saved_elements.len(), 2);
        assert_ne!(s.prefs.saved_elements[0].id, s.prefs.saved_elements[1].id);
        assert_eq!(
            s.prefs.saved_elements[1].folder_path.as_deref(),
            Some("Personal")
        );

        s.execute("element.folderDelete", &json!({ "path": "Personal" }))
            .unwrap();
        assert!(
            s.prefs
                .saved_elements
                .iter()
                .all(|el| el.folder_path.is_none())
        );
        assert!(
            !s.prefs
                .sticker_folders
                .iter()
                .any(|folder| folder == "Personal")
        );
        assert!(
            s.execute(
                "element.importPack",
                &json!({ "bytes": b"not a pack".as_slice() })
            )
            .is_err()
        );
    }

    #[test]
    fn sticker_and_collection_rename_commands_update_state_and_reject_invalid() {
        let mut s = Session::default();
        s.execute(
            "shape.insert",
            &json!({ "kind": "Rectangle", "x1": 20.0, "y1": 20.0, "x2": 100.0, "y2": 80.0 }),
        )
        .unwrap();
        let s1 = s
            .execute(
                "element.save",
                &json!({ "targets": [{ "kind": "shape", "index": 0 }], "folder_path": "Alpha" }),
            )
            .unwrap();
        let id1 = s1["element"]["id"].as_str().unwrap().to_string();
        s.execute("element.folderCreate", &json!({ "path": "Beta" }))
            .unwrap();

        let renamed = s
            .execute(
                "element.rename",
                &json!({ "id": id1, "name": "  Blue Box  " }),
            )
            .unwrap();
        assert_eq!(renamed["name"], "Blue Box");
        assert_eq!(s.prefs.saved_elements[0].name, "Blue Box");
        assert!(
            s.execute(
                "element.rename",
                &json!({ "id": "builtin_reminder", "name": "Other" })
            )
            .is_err()
        );

        assert!(
            s.execute(
                "element.folderRename",
                &json!({ "old_path": "Alpha", "new_path": "beta" })
            )
            .is_err()
        );
        let folder_renamed = s
            .execute(
                "element.folderRename",
                &json!({ "old_path": "Alpha", "new_path": "Alpha Renamed" }),
            )
            .unwrap();
        assert_eq!(folder_renamed["newPath"], "Alpha Renamed");
        assert_eq!(folder_renamed["updatedStickers"], 1);
        assert_eq!(
            s.prefs.saved_elements[0].folder_path.as_deref(),
            Some("Alpha Renamed")
        );
        assert!(
            s.prefs
                .sticker_folders
                .contains(&"Alpha Renamed".to_string())
        );
        assert!(!s.prefs.sticker_folders.contains(&"Alpha".to_string()));

        s.execute(
            "element.folderRename",
            &json!({ "old_path": "Beta", "new_path": "Gamma" }),
        )
        .unwrap();
        assert!(s.prefs.sticker_folders.contains(&"Gamma".to_string()));
    }

    #[test]
    fn filtered_and_full_sticker_export_preserve_collection_structure() {
        let mut s = Session::default();
        s.execute(
            "shape.insert",
            &json!({ "kind": "Rectangle", "x1": 20.0, "y1": 20.0, "x2": 100.0, "y2": 80.0 }),
        )
        .unwrap();
        s.execute(
            "shape.insert",
            &json!({ "kind": "Ellipse", "x1": 120.0, "y1": 20.0, "x2": 180.0, "y2": 80.0 }),
        )
        .unwrap();
        let s1 = s
            .execute(
                "element.save",
                &json!({ "targets": [{ "kind": "shape", "index": 0 }], "folder_path": "Work" }),
            )
            .unwrap();
        let id1 = s1["element"]["id"].as_str().unwrap().to_string();
        s.execute("element.rename", &json!({ "id": id1, "name": "Blue Box" }))
            .unwrap();
        let s2 = s
            .execute(
                "element.save",
                &json!({ "targets": [{ "kind": "shape", "index": 1 }] }),
            )
            .unwrap();
        let id2 = s2["element"]["id"].as_str().unwrap().to_string();
        s.execute("element.folderCreate", &json!({ "path": "Empty" }))
            .unwrap();

        let col_export = s
            .execute(
                "element.exportPack",
                &json!({ "in_memory": true, "folder_path": "Work" }),
            )
            .unwrap();
        assert_eq!(col_export["count"], 1);
        let col_bytes: Vec<u8> = serde_json::from_value(col_export["data"].clone()).unwrap();
        let col_pack = papercraft_format::load_sticker_pack_bytes(&col_bytes).unwrap();
        assert_eq!(col_pack.elements.len(), 1);
        assert_eq!(col_pack.elements[0].name, "Blue Box");
        assert_eq!(col_pack.elements[0].folder_path.as_deref(), Some("Work"));
        assert_eq!(col_pack.folders, vec!["Work".to_string()]);

        let unfiled_export = s
            .execute(
                "element.exportPack",
                &json!({ "in_memory": true, "unfiled_only": true }),
            )
            .unwrap();
        assert_eq!(unfiled_export["count"], 1);
        let unfiled_bytes: Vec<u8> =
            serde_json::from_value(unfiled_export["data"].clone()).unwrap();
        let unfiled_pack = papercraft_format::load_sticker_pack_bytes(&unfiled_bytes).unwrap();
        assert_eq!(unfiled_pack.elements.len(), 1);
        assert_eq!(unfiled_pack.elements[0].folder_path, None);
        assert!(unfiled_pack.folders.is_empty());

        let all_export = s
            .execute("element.exportPack", &json!({ "in_memory": true }))
            .unwrap();
        assert_eq!(all_export["count"], 2);
        let all_bytes: Vec<u8> = serde_json::from_value(all_export["data"].clone()).unwrap();
        let mut target = Session::default();
        target
            .execute("element.importPack", &json!({ "bytes": all_bytes }))
            .unwrap();
        assert_eq!(target.prefs.saved_elements.len(), 2);
        assert_eq!(target.prefs.saved_elements[0].name, "Blue Box");
        assert_eq!(
            target.prefs.saved_elements[0].folder_path.as_deref(),
            Some("Work")
        );
        assert_eq!(target.prefs.saved_elements[1].folder_path, None);
        assert!(target.prefs.sticker_folders.contains(&"Work".to_string()));
        assert!(target.prefs.sticker_folders.contains(&"Empty".to_string()));
        assert_eq!(s.prefs.saved_elements[1].id, id2);
    }

    #[test]
    fn session_remembers_last_pen_kind_across_non_pen_tools() {
        let mut s = Session::default();
        assert_eq!(s.active_tool, ToolKind::Pen(PenKind::FountainPen));
        assert_eq!(s.last_pen_kind, PenKind::FountainPen);

        s.execute("tool.select", &serde_json::json!({ "tool": "BrushPen" }))
            .unwrap();
        assert_eq!(s.last_pen_kind, PenKind::BrushPen);
        assert_eq!(s.active_pen_kind(), PenKind::BrushPen);

        for tool in ["Select", "Eraser", "LaserPointer"] {
            s.execute("tool.select", &serde_json::json!({ "tool": tool }))
                .unwrap();
            assert_eq!(s.last_pen_kind, PenKind::BrushPen);
            assert_eq!(s.active_pen_kind(), PenKind::BrushPen);
        }

        s.execute("tool.select", &serde_json::json!({ "tool": "Pencil" }))
            .unwrap();
        assert_eq!(s.last_pen_kind, PenKind::Pencil);
        s.execute("tool.select", &serde_json::json!({ "tool": "Select" }))
            .unwrap();
        assert_eq!(s.active_pen_kind(), PenKind::Pencil);
    }

    #[test]
    fn stylus_set_buttons_validates_updates_resets_and_preserves_doc_timestamp() {
        let mut s = Session::default();
        let initial_modified = s.doc.updated_at_ms;

        // Empty payload without reset must be rejected.
        assert!(
            s.execute("stylus.setButtons", &serde_json::json!({}))
                .is_err()
        );

        // Non-hold action on eraser_end must be rejected.
        assert!(
            s.execute(
                "stylus.setButtons",
                &serde_json::json!({ "eraser_end": "Undo" })
            )
            .is_err()
        );

        // Partial update changes only requested fields and preserves doc modified timestamp.
        let res = s
            .execute(
                "stylus.setButtons",
                &serde_json::json!({ "barrel_button": "Undo" }),
            )
            .unwrap();
        assert_eq!(res["barrel_button"], "Undo");
        assert_eq!(
            s.prefs.stylus_buttons.barrel_button,
            papercraft_doc::StylusButtonAction::Undo
        );
        assert_eq!(
            s.prefs.stylus_buttons.secondary_barrel_button,
            papercraft_doc::StylusButtonAction::PanCanvasHold
        );
        assert_eq!(
            s.prefs.stylus_buttons.eraser_end,
            papercraft_doc::StylusButtonAction::EraserHold
        );
        assert_eq!(s.doc.updated_at_ms, initial_modified);

        // Full update sets all three slots cleanly.
        s.execute(
            "stylus.setButtons",
            &serde_json::json!({
                "barrel_button": "ToggleSelect",
                "secondary_barrel_button": "Redo",
                "eraser_end": "HighlighterHold",
            }),
        )
        .unwrap();
        assert_eq!(
            s.prefs.stylus_buttons,
            papercraft_doc::StylusButtonConfig {
                barrel_button: papercraft_doc::StylusButtonAction::ToggleSelect,
                secondary_barrel_button: papercraft_doc::StylusButtonAction::Redo,
                eraser_end: papercraft_doc::StylusButtonAction::HighlighterHold,
            }
        );

        // Reset restores defaults (optionally overriding one field if provided).
        s.execute("stylus.setButtons", &serde_json::json!({ "reset": true }))
            .unwrap();
        assert_eq!(
            s.prefs.stylus_buttons,
            papercraft_doc::StylusButtonConfig::default()
        );
        assert_eq!(s.doc.updated_at_ms, initial_modified);
    }

    #[test]
    fn stylus_set_input_mode_toggles_preference_and_preserves_doc_timestamp() {
        let mut s = Session::default();
        let initial_modified = s.doc.updated_at_ms;
        assert!(!s.prefs.stylus_only_drawing);

        // Missing or invalid payload must be rejected cleanly.
        assert!(
            s.execute("stylus.setInputMode", &serde_json::json!({}))
                .is_err()
        );
        assert!(
            s.execute(
                "stylus.setInputMode",
                &serde_json::json!({ "stylus_only_drawing": "yes" })
            )
            .is_err()
        );

        let res_on = s
            .execute(
                "stylus.setInputMode",
                &serde_json::json!({ "stylus_only_drawing": true }),
            )
            .unwrap();
        assert_eq!(res_on["stylus_only_drawing"], true);
        assert!(s.prefs.stylus_only_drawing);
        assert_eq!(s.doc.updated_at_ms, initial_modified);

        let res_off = s
            .execute(
                "stylus.setInputMode",
                &serde_json::json!({ "stylus_only_drawing": false }),
            )
            .unwrap();
        assert_eq!(res_off["stylus_only_drawing"], false);
        assert!(!s.prefs.stylus_only_drawing);
        assert_eq!(s.doc.updated_at_ms, initial_modified);
    }

    #[test]
    fn pen_set_draw_and_hold_updates_clamps_resets_and_preserves_doc_timestamp() {
        let mut s = Session::default();
        let initial_modified = s.doc.updated_at_ms;
        assert!(s.prefs.draw_and_hold_enabled);
        assert_eq!(s.prefs.draw_and_hold_delay_ms, 350);

        // Missing or invalid payloads must be rejected cleanly.
        assert!(
            s.execute("pen.setDrawAndHold", &serde_json::json!({}))
                .is_err()
        );
        assert!(
            s.execute(
                "pen.setDrawAndHold",
                &serde_json::json!({ "delay_ms": "fast" })
            )
            .is_err()
        );

        let clamped_low = s
            .execute(
                "pen.setDrawAndHold",
                &serde_json::json!({ "enabled": false, "delay_ms": 50.0, "persist": false }),
            )
            .unwrap();
        assert_eq!(clamped_low["enabled"], false);
        assert_eq!(clamped_low["delay_ms"], 200);
        assert!(!s.prefs.draw_and_hold_enabled);
        assert_eq!(s.prefs.draw_and_hold_delay_ms, 200);
        assert!(!s.sync.prefs_dirty_pending);

        let clamped_high = s
            .execute(
                "pen.setDrawAndHold",
                &serde_json::json!({ "enabled": true, "delay_ms": 5000.0 }),
            )
            .unwrap();
        assert_eq!(clamped_high["enabled"], true);
        assert_eq!(clamped_high["delay_ms"], 2000);
        assert!(s.prefs.draw_and_hold_enabled);
        assert_eq!(s.prefs.draw_and_hold_delay_ms, 2000);

        let reset = s
            .execute("pen.setDrawAndHold", &serde_json::json!({ "reset": true }))
            .unwrap();
        assert_eq!(reset["enabled"], true);
        assert_eq!(reset["delay_ms"], 350);
        assert!(s.prefs.draw_and_hold_enabled);
        assert_eq!(s.prefs.draw_and_hold_delay_ms, 350);
        assert_eq!(s.doc.updated_at_ms, initial_modified);
    }

    #[test]
    fn draw_and_hold_straight_line_preserves_stylus_pressure_tilt_and_mouse_speed() {
        // 1. Stylus stroke with light touchdown (0.04), firm body (0.85, tilt_x=35), light hold tail (0.03).
        let mut s = Session::default();
        s.execute("tool.select", &serde_json::json!({ "tool": "BrushPen" }))
            .unwrap();
        s.execute(
            "pen.setSettings",
            &serde_json::json!({ "kind": "BrushPen", "size": 12.0 }),
        )
        .unwrap();
        let make_sample = |x: f64, y: f64, pressure: f32, tilt_x: f32, time_ms: f64| StrokeSample {
            x,
            y,
            pressure,
            tilt_x,
            tilt_y: 0.0,
            rotation: 0.0,
            time_ms,
        };
        s.begin_live_stroke(make_sample(100.0, 200.0, 0.04, 10.0, 0.0));
        for i in 1..=9 {
            s.update_live_stroke(make_sample(
                100.0 + f64::from(i) * 30.0,
                200.0 + (f64::from(i) * 0.4).sin() * 2.0,
                0.85,
                35.0,
                f64::from(i) * 16.0,
            ));
        }
        s.update_live_stroke(make_sample(400.0, 200.0, 0.03, 10.0, 420.0));

        assert!(s.lock_live_stroke_straight());
        {
            let live = s.live_stroke.as_ref().expect("live straight preview");
            let avg_p: f32 = live
                .smoothed_preview
                .iter()
                .map(|p| p.pressure)
                .sum::<f32>()
                / live.smoothed_preview.len() as f32;
            assert!(
                avg_p >= 0.78,
                "live straight preview pressure should reflect body (expected >= 0.78, got {avg_p})"
            );
            assert!(live.smoothed_preview[0].tilt_x > 25.0);
        }

        // Subsequent slight drag before release (with low tail pressure) must keep locked dynamics.
        s.update_live_stroke(make_sample(415.0, 205.0, 0.02, 5.0, 480.0));
        let finished = s.finish_live_stroke_with_shape();
        assert!(matches!(finished, Some(FinishedLiveDraw::Stroke(_))));
        assert_eq!(s.doc.strokes.len(), 1);
        let committed = &s.doc.strokes[0];
        assert!((committed.pen.size - 12.0).abs() < 1e-4);
        assert!(
            committed
                .smoothed_points
                .iter()
                .all(|pt| pt.pressure >= 0.78),
            "committed straight line pressure collapsed: {:?}",
            committed.smoothed_points
        );
        let nodes = evaluate_spine(&committed.pen, &committed.smoothed_points);
        let avg_radius = nodes.iter().map(|n| n.radius).sum::<f32>() / nodes.len().max(1) as f32;
        assert!(
            avg_radius > 4.5,
            "straightened stylus BrushPen stroke should stay thick, got radius {avg_radius}"
        );

        // 2. Full-pressure (1.0) stylus line with tilt must not be misclassified as mouse input.
        let mut s_full = Session::default();
        s_full
            .execute("tool.select", &serde_json::json!({ "tool": "Pencil" }))
            .unwrap();
        s_full
            .execute(
                "pen.setSettings",
                &serde_json::json!({ "kind": "Pencil", "size": 6.0 }),
            )
            .unwrap();
        s_full.begin_live_stroke(make_sample(100.0, 100.0, 1.0, 48.0, 0.0));
        s_full.update_live_stroke(make_sample(250.0, 100.0, 0.999, 48.0, 40.0));
        s_full.update_live_stroke(make_sample(400.0, 100.0, 0.95, 48.0, 90.0));
        assert!(s_full.lock_live_stroke_straight());
        let _ = s_full.finish_live_stroke_with_shape();
        let p_pts = &s_full.doc.strokes[0].smoothed_points;
        assert!(p_pts.iter().any(|pt| (pt.pressure - 1.0).abs() >= 1e-3));
        assert!(p_pts.iter().all(|pt| pt.tilt_x > 40.0));

        // 3. Moderate-speed mouse stroke with FountainPen holds -> must preserve drawn speed instead of collapsing to 3.0 px/ms.
        let mut s_mouse = Session::default();
        s_mouse
            .execute("tool.select", &serde_json::json!({ "tool": "FountainPen" }))
            .unwrap();
        s_mouse
            .execute(
                "pen.setSettings",
                &serde_json::json!({ "kind": "FountainPen", "size": 10.0 }),
            )
            .unwrap();
        s_mouse.begin_live_stroke(make_sample(100.0, 300.0, 1.0, 0.0, 0.0));
        for i in 1..=10 {
            s_mouse.update_live_stroke(make_sample(
                100.0 + f64::from(i) * 30.0,
                300.0,
                1.0,
                0.0,
                f64::from(i) * 50.0,
            ));
        }
        // Motionless hold for 400 ms before lock.
        s_mouse.update_live_stroke(make_sample(400.3, 300.0, 1.0, 0.0, 900.0));
        assert!(s_mouse.lock_live_stroke_straight());
        let _ = s_mouse.finish_live_stroke_with_shape();
        let m_stroke = &s_mouse.doc.strokes[0];
        let m_nodes = evaluate_spine(&m_stroke.pen, &m_stroke.smoothed_points);
        assert!(
            m_nodes[0].radius > 4.25,
            "mouse 0.6 px/ms straight line should keep thick FountainPen radius (>4.25), got {}",
            m_nodes[0].radius
        );
    }

    #[test]
    fn draw_and_hold_recognized_shape_preserves_pen_thickness_tilt_and_opacity() {
        let circle_samples =
            |cx: f64, cy: f64, r: f64, pressure: f32, tilt_x: f32| -> Vec<StrokeSample> {
                (0..=40)
                    .map(|i| {
                        let a = std::f64::consts::TAU * (i as f64 / 40.0);
                        StrokeSample {
                            x: cx + r * a.cos(),
                            y: cy + r * a.sin(),
                            pressure,
                            tilt_x,
                            tilt_y: 0.0,
                            rotation: 0.0,
                            time_ms: i as f64 * 10.0,
                        }
                    })
                    .collect()
            };

        // 1. Thick FountainPen (14.0 pt) with medium stylus pressure keeps full 14.0 shape width.
        let mut s = Session::default();
        s.execute("tool.select", &serde_json::json!({ "tool": "FountainPen" }))
            .unwrap();
        s.execute(
            "pen.setSettings",
            &serde_json::json!({ "kind": "FountainPen", "size": 14.0 }),
        )
        .unwrap();
        let pts = circle_samples(260.0, 260.0, 70.0, 0.45, 0.0);
        s.begin_live_stroke(pts[0]);
        for &p in &pts[1..] {
            s.update_live_stroke(p);
        }
        assert!(s.lock_live_stroke_recognized_shape());
        assert!(matches!(
            s.finish_live_stroke_with_shape(),
            Some(FinishedLiveDraw::Shape { .. })
        ));
        assert!((s.doc.shapes[0].width - 14.0).abs() < 1e-4);

        // 2. Tilted BrushPen boosts drawn diameter beyond pen.size -> recognized shape preserves boosted width.
        s.execute("tool.select", &serde_json::json!({ "tool": "BrushPen" }))
            .unwrap();
        s.execute(
            "pen.setSettings",
            &serde_json::json!({ "kind": "BrushPen", "size": 12.0 }),
        )
        .unwrap();
        let tilted_pts = circle_samples(420.0, 260.0, 70.0, 0.95, 55.0);
        s.begin_live_stroke(tilted_pts[0]);
        for &p in &tilted_pts[1..] {
            s.update_live_stroke(p);
        }
        assert!(s.lock_live_stroke_recognized_shape());
        assert!(matches!(
            s.finish_live_stroke_with_shape(),
            Some(FinishedLiveDraw::Shape { .. })
        ));
        assert!(
            s.doc.shapes[1].width > 12.0,
            "tilted BrushPen shape should preserve boosted width > 12.0, got {}",
            s.doc.shapes[1].width
        );

        // 3. Highlighter keeps size AND pen opacity in recognized shape color.
        s.execute("tool.select", &serde_json::json!({ "tool": "Highlighter" }))
            .unwrap();
        let hl_pts = circle_samples(260.0, 440.0, 70.0, 1.0, 0.0);
        s.begin_live_stroke(hl_pts[0]);
        for &p in &hl_pts[1..] {
            s.update_live_stroke(p);
        }
        assert!(s.lock_live_stroke_recognized_shape());
        assert!(matches!(
            s.finish_live_stroke_with_shape(),
            Some(FinishedLiveDraw::Shape { .. })
        ));
        let hl_shape = &s.doc.shapes[2];
        assert!((hl_shape.width - s.pen(PenKind::Highlighter).size).abs() < 1e-4);
        assert!(
            (hl_shape.color.a - s.pen(PenKind::Highlighter).opacity).abs() < 0.02,
            "expected highlighter opacity {}, got {}",
            s.pen(PenKind::Highlighter).opacity,
            hl_shape.color.a
        );
    }

    #[test]
    fn draw_and_hold_preserves_shape_geometry_and_full_size_under_max_smoothing() {
        let mut s = Session::default();
        s.execute("tool.select", &serde_json::json!({ "tool": "FountainPen" }))
            .unwrap();
        s.execute(
            "pen.setSmoothing",
            &serde_json::json!({ "kind": "FountainPen", "stabilizer_strength": 1.0 }),
        )
        .unwrap();
        assert_eq!(s.active_pen().smoothing.buffer_size, 20);

        // 1. Quick 33-point rectangle at 100% smoothing (buffer_size = 20) still snaps to Rectangle with soft curve.
        let verts = [
            (100.0, 120.0),
            (260.0, 120.0),
            (260.0, 220.0),
            (100.0, 220.0),
            (100.0, 120.0),
        ];
        let mut rect_pts = Vec::new();
        for w in verts.windows(2) {
            for step in 0..8 {
                let t = f64::from(step) / 8.0;
                rect_pts.push(StrokeSample::from_xy_pressure(
                    w[0].0 + (w[1].0 - w[0].0) * t,
                    w[0].1 + (w[1].1 - w[0].1) * t,
                    0.7,
                ));
            }
        }
        rect_pts.push(StrokeSample::from_xy_pressure(100.0, 120.0, 0.7));
        s.begin_live_stroke(rect_pts[0]);
        for &pt in &rect_pts[1..] {
            s.update_live_stroke(pt);
        }
        assert!(s.lock_live_stroke_recognized_shape());
        assert!(matches!(
            s.finish_live_stroke_with_shape(),
            Some(FinishedLiveDraw::Shape { .. })
        ));
        assert_eq!(s.doc.shapes[0].kind, papercraft_doc::ShapeKind::Rectangle);
        assert!(s.doc.shapes[0].curve > 0.0);

        // 2. Tilted oval at 100% smoothing keeps full drawn size without moving-average shrinkage.
        let theta = (-68.0_f64).to_radians();
        let (st, ct) = theta.sin_cos();
        let oval_pts: Vec<StrokeSample> = (0..=40)
            .map(|i| {
                let a = std::f64::consts::TAU * (i as f64 / 40.0);
                let x = 90.0 * a.cos();
                let y = 45.0 * a.sin();
                StrokeSample::from_xy_pressure(
                    280.0 + x * ct - y * st,
                    340.0 + x * st + y * ct,
                    0.7,
                )
            })
            .collect();
        s.begin_live_stroke(oval_pts[0]);
        for &pt in &oval_pts[1..] {
            s.update_live_stroke(pt);
        }
        assert!(s.lock_live_stroke_recognized_shape());
        assert!(matches!(
            s.finish_live_stroke_with_shape(),
            Some(FinishedLiveDraw::Shape { .. })
        ));
        let oval = &s.doc.shapes[1];
        assert_eq!(oval.kind, papercraft_doc::ShapeKind::Ellipse);
        assert!(
            ((oval.x2 - oval.x1) - 180.0).abs() < 12.0,
            "expected major axis ~180 without buffer shrinkage, got {}",
            oval.x2 - oval.x1
        );
        assert!(
            ((oval.y2 - oval.y1) - 90.0).abs() < 10.0,
            "expected minor axis ~90 without buffer shrinkage, got {}",
            oval.y2 - oval.y1
        );
    }

    #[test]
    fn canvas_set_snap_settings_toggles_independently_and_preserves_doc_timestamp() {
        let mut s = Session::default();
        let initial_modified = s.doc.updated_at_ms;
        assert!(s.prefs.snap_to_grid);
        assert!(s.prefs.snap_to_alignment_guides);

        assert!(
            s.execute("canvas.setSnapSettings", &serde_json::json!({}))
                .is_err()
        );

        let grid_off = s
            .execute(
                "canvas.setSnapSettings",
                &serde_json::json!({ "snap_to_grid": false }),
            )
            .unwrap();
        assert_eq!(grid_off["snap_to_grid"], false);
        assert_eq!(grid_off["snap_to_alignment_guides"], true);
        assert!(!s.prefs.snap_to_grid);
        assert!(s.prefs.snap_to_alignment_guides);

        let both_off = s
            .execute(
                "canvas.setSnapSettings",
                &serde_json::json!({ "snap_to_alignment_guides": false }),
            )
            .unwrap();
        assert_eq!(both_off["snap_to_grid"], false);
        assert_eq!(both_off["snap_to_alignment_guides"], false);
        assert!(!s.prefs.snap_to_grid);
        assert!(!s.prefs.snap_to_alignment_guides);

        let reset = s
            .execute(
                "canvas.setSnapSettings",
                &serde_json::json!({ "reset": true }),
            )
            .unwrap();
        assert_eq!(reset["snap_to_grid"], true);
        assert_eq!(reset["snap_to_alignment_guides"], true);
        assert!(s.prefs.snap_to_grid);
        assert!(s.prefs.snap_to_alignment_guides);
        assert_eq!(s.doc.updated_at_ms, initial_modified);
    }

    #[test]
    fn preset_save_apply_rename_delete_preserves_doc_timestamp_and_merges_in_sync() {
        let mut s = Session::default();
        let initial_modified = s.doc.updated_at_ms;

        // 1. Configure active BrushPen with custom color, thickness, and 75% smoothing.
        s.execute("tool.select", &serde_json::json!({ "tool": "BrushPen" }))
            .unwrap();
        s.execute(
            "pen.setSettings",
            &serde_json::json!({
                "kind": "BrushPen",
                "color_hex": "#DC2626",
                "size": 8.0,
            }),
        )
        .unwrap();
        s.execute(
            "pen.setSmoothing",
            &serde_json::json!({
                "kind": "BrushPen",
                "preset": "ArithmeticBuffer10",
                "stabilizer_strength": 0.75,
            }),
        )
        .unwrap();

        // Save omitting `settings` -> captures active pen settings cleanly without touching doc timestamp.
        let saved = s
            .execute(
                "preset.save",
                &serde_json::json!({
                    "name": "Red Calligraphic Brush",
                    "include_color": true,
                }),
            )
            .unwrap();
        let preset_id = saved["id"].as_str().unwrap().to_string();
        assert_eq!(s.prefs.custom_presets.len(), 1);
        assert_eq!(s.prefs.custom_presets[0].name, "Red Calligraphic Brush");
        assert_eq!(s.prefs.custom_presets[0].settings.kind, PenKind::BrushPen);
        assert!((s.prefs.custom_presets[0].settings.size - 8.0).abs() < 1e-4);
        assert_eq!(s.prefs.custom_presets[0].settings.color.to_hex(), "#DC2626");
        assert!(
            (s.prefs.custom_presets[0]
                .settings
                .smoothing
                .effective_strength()
                - 0.75)
                .abs()
                < 0.02
        );
        assert_eq!(s.doc.updated_at_ms, initial_modified);

        // 2. Switch tool & modify BrushPen -> applying preset restores tool, color, size, and smoothing.
        s.execute("tool.select", &serde_json::json!({ "tool": "FountainPen" }))
            .unwrap();
        s.execute(
            "pen.setSettings",
            &serde_json::json!({
                "kind": "BrushPen",
                "color_hex": "#1D4ED8",
                "size": 2.2,
            }),
        )
        .unwrap();
        s.execute(
            "pen.setSmoothing",
            &serde_json::json!({
                "kind": "BrushPen",
                "preset": "ArithmeticBuffer10",
                "stabilizer_strength": 0.0,
            }),
        )
        .unwrap();
        s.execute(
            "preset.applyCustom",
            &serde_json::json!({ "id": preset_id }),
        )
        .unwrap();
        assert_eq!(s.active_tool, ToolKind::Pen(PenKind::BrushPen));
        assert_eq!(s.active_pen().color.to_hex(), "#DC2626");
        assert!((s.active_pen().size - 8.0).abs() < 1e-4);
        assert!((s.active_pen().smoothing.effective_strength() - 0.75).abs() < 0.02);
        assert!((s.prefs.pen_sizes[PenKind::BrushPen.index()] - 8.0).abs() < 1e-4);
        assert!(
            (s.prefs.pen_smoothings[PenKind::BrushPen.index()].effective_strength() - 0.75).abs()
                < 0.02
        );

        // 3. Rename & toggle include_color omitting `settings` -> preserves saved tool settings.
        s.execute(
            "preset.save",
            &serde_json::json!({
                "id": preset_id,
                "name": "Dynamic Brush",
                "include_color": false,
            }),
        )
        .unwrap();
        assert_eq!(s.prefs.custom_presets.len(), 1);
        assert_eq!(s.prefs.custom_presets[0].name, "Dynamic Brush");
        assert!(!s.prefs.custom_presets[0].include_color);
        assert_eq!(s.prefs.custom_presets[0].settings.kind, PenKind::BrushPen);
        assert!((s.prefs.custom_presets[0].settings.size - 8.0).abs() < 1e-4);

        // 4. Sync merge merges union and updates matching ids when overwrite_appearance is true.
        let mut target = UserStudioConfig::default();
        let mut incoming = s.prefs.clone();
        crate::sync_state::merge_studio_prefs(&mut target, incoming.clone(), false);
        assert_eq!(target.custom_presets.len(), 1);
        assert_eq!(target.custom_presets[0].name, "Dynamic Brush");

        incoming.custom_presets[0].name = "Synced Rename".to_string();
        crate::sync_state::merge_studio_prefs(&mut target, incoming, true);
        assert_eq!(target.custom_presets.len(), 1);
        assert_eq!(target.custom_presets[0].name, "Synced Rename");

        // 5. Delete preset cleanly without bumping doc timestamp.
        s.execute("preset.delete", &serde_json::json!({ "id": preset_id }))
            .unwrap();
        assert!(s.prefs.custom_presets.is_empty());
        assert_eq!(s.doc.updated_at_ms, initial_modified);
    }

    #[test]
    fn active_custom_preset_tracks_per_tool_and_preserves_original_across_manual_edits() {
        let mut s = Session::default();

        // 1. Configure BrushPen with custom color, size, opacity, hardness, and smoothing, then save & apply.
        s.execute("tool.select", &serde_json::json!({ "tool": "BrushPen" }))
            .unwrap();
        s.execute(
            "pen.setSettings",
            &serde_json::json!({
                "kind": "BrushPen",
                "color_hex": "#DC2626",
                "size": 9.5,
                "opacity": 0.65,
                "hardness": 0.42,
            }),
        )
        .unwrap();
        s.execute(
            "pen.setSmoothing",
            &serde_json::json!({
                "kind": "BrushPen",
                "preset": "ArithmeticBuffer10",
                "stabilizer_strength": 0.80,
            }),
        )
        .unwrap();

        let brush_saved = s
            .execute(
                "preset.save",
                &serde_json::json!({
                    "name": "Brush · 9.5 pt",
                    "include_color": true,
                    "apply_now": true,
                }),
            )
            .unwrap();
        let brush_id = brush_saved["id"].as_str().unwrap().to_string();
        assert_eq!(
            s.active_custom_preset(PenKind::BrushPen),
            Some(brush_id.as_str())
        );

        // 2. Manual edits (color, size, smoothing) keep the selected preset active and untouched.
        s.execute(
            "pen.setSettings",
            &serde_json::json!({
                "kind": "BrushPen",
                "color_hex": "#2563EB",
                "size": 3.0,
            }),
        )
        .unwrap();
        s.execute(
            "pen.setSmoothing",
            &serde_json::json!({
                "kind": "BrushPen",
                "preset": "ArithmeticBuffer10",
                "stabilizer_strength": 0.10,
            }),
        )
        .unwrap();
        assert_eq!(
            s.active_custom_preset(PenKind::BrushPen),
            Some(brush_id.as_str()),
            "manual attribute adjustments must not deselect the active preset"
        );
        let stored_brush = s
            .prefs
            .custom_presets
            .iter()
            .find(|p| p.id == brush_id)
            .unwrap();
        assert_eq!(stored_brush.settings.color.to_hex(), "#DC2626");
        assert!((stored_brush.settings.size - 9.5).abs() < 1e-4);
        assert!((stored_brush.settings.opacity - 0.65).abs() < 1e-4);
        assert!((stored_brush.settings.hardness - 0.42).abs() < 1e-4);
        assert!((stored_brush.settings.smoothing.effective_strength() - 0.80).abs() < 0.02);

        // 3. Switching tools tracks each tool's preset independently.
        s.execute("tool.select", &serde_json::json!({ "tool": "FountainPen" }))
            .unwrap();
        assert_eq!(s.active_custom_preset(PenKind::FountainPen), None);
        assert_eq!(
            s.active_custom_preset(PenKind::BrushPen),
            Some(brush_id.as_str())
        );

        s.execute(
            "pen.setSettings",
            &serde_json::json!({
                "kind": "FountainPen",
                "color_hex": "#16A34A",
                "size": 5.0,
            }),
        )
        .unwrap();
        let fp_saved = s
            .execute(
                "preset.save",
                &serde_json::json!({
                    "name": "FP · 5 pt",
                    "include_color": true,
                    "apply_now": true,
                }),
            )
            .unwrap();
        let fp_id = fp_saved["id"].as_str().unwrap().to_string();
        assert_eq!(
            s.active_custom_preset(PenKind::FountainPen),
            Some(fp_id.as_str())
        );
        assert_eq!(
            s.active_custom_preset(PenKind::BrushPen),
            Some(brush_id.as_str())
        );

        // 4. Re-applying the BrushPen preset restores all original saved attributes.
        s.execute("preset.applyCustom", &serde_json::json!({ "id": brush_id }))
            .unwrap();
        assert_eq!(s.active_tool, ToolKind::Pen(PenKind::BrushPen));
        assert_eq!(s.active_pen().color.to_hex(), "#DC2626");
        assert!((s.active_pen().size - 9.5).abs() < 1e-4);
        assert!((s.active_pen().opacity - 0.65).abs() < 1e-4);
        assert!((s.active_pen().hardness - 0.42).abs() < 1e-4);
        assert!((s.active_pen().smoothing.effective_strength() - 0.80).abs() < 0.02);

        // 5. Deleting the active preset clears selection without mutating current pen settings.
        s.execute("preset.delete", &serde_json::json!({ "id": brush_id }))
            .unwrap();
        assert_eq!(s.active_custom_preset(PenKind::BrushPen), None);
        assert_eq!(
            s.active_custom_preset(PenKind::FountainPen),
            Some(fp_id.as_str())
        );
        assert_eq!(s.pen(PenKind::BrushPen).color.to_hex(), "#DC2626");
        assert!((s.pen(PenKind::BrushPen).size - 9.5).abs() < 1e-4);
    }

    #[test]
    fn preset_save_rejects_exact_duplicates_while_allowing_distinct_configs() {
        let mut s = Session::default();
        s.execute("tool.select", &serde_json::json!({ "tool": "BrushPen" }))
            .unwrap();
        s.execute(
            "pen.setSettings",
            &serde_json::json!({
                "kind": "BrushPen",
                "color_hex": "#DC2626",
                "size": 8.0,
            }),
        )
        .unwrap();

        let first = s
            .execute(
                "preset.save",
                &serde_json::json!({ "name": "Red Brush", "include_color": true }),
            )
            .unwrap();
        let first_id = first["id"].as_str().unwrap().to_string();
        assert_eq!(s.prefs.custom_presets.len(), 1);

        // Saving an exact duplicate (even with a different name) must fail cleanly.
        assert!(
            s.execute(
                "preset.save",
                &serde_json::json!({ "name": "Red Brush Copy", "include_color": true }),
            )
            .is_err()
        );
        assert_eq!(s.prefs.custom_presets.len(), 1);

        // Renaming the existing preset in place by id succeeds without colliding with itself.
        s.execute(
            "preset.save",
            &serde_json::json!({
                "id": first_id,
                "name": "Renamed Red Brush",
                "include_color": true,
            }),
        )
        .unwrap();
        assert_eq!(s.prefs.custom_presets.len(), 1);
        assert_eq!(s.prefs.custom_presets[0].name, "Renamed Red Brush");

        // Changing include_color, color, size, smoothing, or tool creates distinct presets.
        s.execute(
            "preset.save",
            &serde_json::json!({ "name": "Red Brush (no color)", "include_color": false }),
        )
        .unwrap();
        assert_eq!(s.prefs.custom_presets.len(), 2);

        s.execute(
            "pen.setSettings",
            &serde_json::json!({ "kind": "BrushPen", "color_hex": "#2563EB" }),
        )
        .unwrap();
        s.execute(
            "preset.save",
            &serde_json::json!({ "name": "Blue Brush", "include_color": true }),
        )
        .unwrap();
        assert_eq!(s.prefs.custom_presets.len(), 3);

        s.execute(
            "pen.setSettings",
            &serde_json::json!({ "kind": "BrushPen", "size": 8.2 }),
        )
        .unwrap();
        s.execute(
            "preset.save",
            &serde_json::json!({ "name": "Blue Brush 8.2", "include_color": true }),
        )
        .unwrap();
        assert_eq!(s.prefs.custom_presets.len(), 4);

        s.execute("tool.select", &serde_json::json!({ "tool": "FountainPen" }))
            .unwrap();
        s.execute(
            "pen.setSettings",
            &serde_json::json!({ "kind": "FountainPen", "color_hex": "#DC2626", "size": 8.0 }),
        )
        .unwrap();
        s.execute(
            "preset.save",
            &serde_json::json!({ "name": "Red FP", "include_color": true }),
        )
        .unwrap();
        assert_eq!(s.prefs.custom_presets.len(), 5);
    }

    #[test]
    fn notebook_set_metadata_on_other_slot_preserves_active_doc_timestamp() {
        let mut s = Session::default();
        s.execute(
            "notebook.create",
            &serde_json::json!({ "title": "Second Notebook" }),
        )
        .unwrap();
        assert_eq!(s.active_notebook, 1);

        Arc::make_mut(&mut s.notebooks[0]).updated_at_ms = 1_000;
        Arc::make_mut(&mut s.notebooks[1]).updated_at_ms = 2_000;
        s.doc = Arc::clone(&s.notebooks[1]);

        s.execute(
            "notebook.setMetadata",
            &serde_json::json!({ "index": 0, "favorite": true }),
        )
        .unwrap();

        assert!(s.notebooks[0].favorite);
        assert!(s.notebooks[0].updated_at_ms > 1_000);
        assert_eq!(s.notebooks[1].updated_at_ms, 2_000);
        assert_eq!(s.doc.updated_at_ms, 2_000);
    }

    #[test]
    fn default_session_starts_with_blue_fountain_pen() {
        let s = Session::default();
        assert_eq!(s.active_tool, ToolKind::Pen(PenKind::FountainPen));
        assert_eq!(s.active_pen().color, papercraft_color::INK_PALETTE[1].color);
        assert_eq!(s.active_pen().color.to_hex(), "#0052FF");

        assert!((s.pen(PenKind::FountainPen).size - 2.2).abs() < 1e-5);
        assert_eq!(
            s.pen(PenKind::FountainPen).color,
            papercraft_color::INK_PALETTE[1].color
        );

        assert!((s.pen(PenKind::BallPen).size - 2.2).abs() < 1e-5);
        assert_eq!(
            s.pen(PenKind::BallPen).color,
            papercraft_color::INK_PALETTE[2].color
        );

        assert!((s.pen(PenKind::BrushPen).size - 2.2).abs() < 1e-5);
        assert_eq!(
            s.pen(PenKind::BrushPen).color,
            papercraft_color::INK_PALETTE[1].color
        );

        assert!((s.pen(PenKind::Highlighter).size - 14.0).abs() < 1e-5);
        assert_eq!(
            s.pen(PenKind::Highlighter).color,
            papercraft_color::HIGHLIGHTER_PALETTE[0].color
        );

        assert!((s.pen(PenKind::Pencil).size - 1.6).abs() < 1e-5);
        assert_eq!(
            s.pen(PenKind::Pencil).color,
            papercraft_color::Color::from_rgba8(0x6A, 0x6A, 0x6A, 0xFF)
        );
        assert_eq!(s.pen(PenKind::Pencil).color.to_hex(), "#6A6A6A");
    }

    #[test]
    fn selection_transform_uniform_scale_preserves_stroke_and_shape_path_widths() {
        let mut s = Session::default();
        let mut ball_pen = papercraft_doc::PenSettings::ball_pen();
        ball_pen.size = 2.2;
        let stroke_res = s
            .execute(
                "stroke.draw",
                &serde_json::json!({
                    "pen": ball_pen,
                    "points": [
                        { "x": 100.0, "y": 100.0, "pressure": 0.5 },
                        { "x": 120.0, "y": 135.0, "pressure": 0.5 },
                        { "x": 140.0, "y": 170.0, "pressure": 0.5 },
                        { "x": 160.0, "y": 180.0, "pressure": 0.5 },
                        { "x": 190.0, "y": 150.0, "pressure": 0.5 },
                        { "x": 220.0, "y": 110.0, "pressure": 0.5 },
                    ],
                }),
            )
            .unwrap();
        let stroke_id = stroke_res["strokeId"].as_u64().unwrap();

        s.execute(
            "shape.insert",
            &serde_json::json!({
                "kind": "Rectangle",
                "x1": 100.0,
                "y1": 100.0,
                "x2": 200.0,
                "y2": 160.0,
                "width": 3.5,
                "curve": 12.0,
            }),
        )
        .unwrap();

        let orig_span = papercraft_geom::Rect::from_point_iter(
            s.doc.strokes[0].smoothed_points.iter().map(|pt| pt.point()),
        );
        s.execute(
            "selection.transform",
            &serde_json::json!({
                "targets": [
                    { "kind": "stroke", "id": stroke_id },
                    { "kind": "shape", "index": 0 },
                ],
                "pivot": { "x": 100.0, "y": 100.0 },
                "translation": { "x": 0.0, "y": 0.0 },
                "scale_x": 3.0,
                "scale_y": 3.0,
                "rotation_degrees": 0.0,
            }),
        )
        .unwrap();

        // Stroke geometry scales 3x while pen thickness stays unchanged.
        let scaled_stroke = &s.doc.strokes[0];
        let scaled_span = papercraft_geom::Rect::from_point_iter(
            scaled_stroke.smoothed_points.iter().map(|pt| pt.point()),
        );
        assert!(
            (scaled_stroke.pen.size - 2.2).abs() < 1e-5,
            "uniform resize must preserve stroke pen.size (expected 2.2, got {})",
            scaled_stroke.pen.size
        );
        assert!(
            (scaled_span.w - orig_span.w * 3.0).abs() < 1e-3,
            "expected stroke width to scale 3x ({} -> {})",
            orig_span.w,
            scaled_span.w
        );
        assert!(
            (scaled_span.h - orig_span.h * 3.0).abs() < 1e-3,
            "expected stroke height to scale 3x ({} -> {})",
            orig_span.h,
            scaled_span.h
        );

        // Shape geometry scales 3x while outline path width and curve stay unchanged.
        let scaled_shape = &s.doc.shapes[0];
        assert!((scaled_shape.x2 - scaled_shape.x1 - 300.0).abs() < 1e-4);
        assert!((scaled_shape.y2 - scaled_shape.y1 - 180.0).abs() < 1e-4);
        assert!(
            (scaled_shape.width - 3.5).abs() < 1e-5,
            "uniform resize must preserve shape width (expected 3.5, got {})",
            scaled_shape.width
        );
        assert!(
            (scaled_shape.curve - 12.0).abs() < 1e-5,
            "uniform resize must preserve shape curve (expected 12.0, got {})",
            scaled_shape.curve
        );

        s.execute("edit.undo", &serde_json::json!({})).unwrap();
        assert!((s.doc.strokes[0].pen.size - 2.2).abs() < 1e-5);
        assert!((s.doc.shapes[0].x2 - s.doc.shapes[0].x1 - 100.0).abs() < 1e-4);
    }

    #[test]
    fn pen_smoothing_persists_in_studio_prefs_and_recovers_from_off() {
        let mut s = Session::open_web_cache(None);
        // Dragging without persist keeps prefs untouched while live pen updates.
        s.execute(
            "pen.setSmoothing",
            &serde_json::json!({
                "kind": "FountainPen",
                "stabilizer_strength": 0.15,
                "persist": false,
            }),
        )
        .unwrap();
        assert_eq!(s.pen(PenKind::FountainPen).smoothing.strength_percent(), 15);
        assert_eq!(s.pen(PenKind::FountainPen).smoothing.buffer_size, 3);
        assert_eq!(
            s.prefs.pen_smoothings[PenKind::FountainPen.index()].strength_percent(),
            50
        );

        // Switching to SimpleDirect (Off) and persisting, then raising strength > 0 recovers to ArithmeticBuffer10.
        s.execute(
            "pen.setSmoothing",
            &serde_json::json!({
                "kind": "FountainPen",
                "preset": "SimpleDirect",
                "persist": true,
            }),
        )
        .unwrap();
        assert!(
            s.pen(PenKind::FountainPen)
                .smoothing
                .is_smoothing_disabled()
        );
        assert!(s.prefs.pen_smoothings[PenKind::FountainPen.index()].is_smoothing_disabled());

        s.execute(
            "pen.setSmoothing",
            &serde_json::json!({
                "kind": "FountainPen",
                "stabilizer_strength": 0.25,
                "persist": true,
            }),
        )
        .unwrap();
        assert_eq!(
            s.pen(PenKind::FountainPen).smoothing.preset(),
            papercraft_doc::StabilizationPreset::ArithmeticBuffer10
        );
        assert_eq!(s.pen(PenKind::FountainPen).smoothing.strength_percent(), 25);
        assert_eq!(s.pen(PenKind::FountainPen).smoothing.buffer_size, 5);

        // Switching style with preserve_strength keeps 25%.
        s.execute(
            "pen.setSmoothing",
            &serde_json::json!({
                "kind": "FountainPen",
                "preset": "CurvedBezier",
                "preserve_strength": true,
                "persist": true,
            }),
        )
        .unwrap();
        assert_eq!(
            s.pen(PenKind::FountainPen).smoothing.preset(),
            papercraft_doc::StabilizationPreset::CurvedBezier
        );
        assert_eq!(s.pen(PenKind::FountainPen).smoothing.strength_percent(), 25);

        // Web workspace cache export/import preserves per-pen smoothings across reload.
        let cached = s.export_web_cache_json().unwrap();
        let restored = Session::open_web_cache(Some(&cached));
        assert_eq!(
            restored.pen(PenKind::FountainPen).smoothing.preset(),
            papercraft_doc::StabilizationPreset::CurvedBezier
        );
        assert_eq!(
            restored
                .pen(PenKind::FountainPen)
                .smoothing
                .strength_percent(),
            25
        );
        assert_eq!(
            restored.pen(PenKind::BallPen).smoothing.preset(),
            papercraft_doc::StabilizationPreset::ArithmeticBuffer10
        );
        assert_eq!(
            restored.pen(PenKind::BallPen).smoothing.strength_percent(),
            50
        );
        assert_eq!(restored.pen(PenKind::BallPen).smoothing.buffer_size, 10);
    }

    #[test]
    fn palette_and_wildcard_commands_preserve_rgba_alpha_and_roundtrip() {
        let mut s = Session::open_web_cache(None);
        let translucent = papercraft_color::Color::from_rgba8(0x28, 0x66, 0xE8, 128);
        let hex8 = "#EF444440";
        let hex8_color = papercraft_color::Color::from_hex(hex8).unwrap();

        s.execute(
            "palette.setWildcard",
            &serde_json::json!({
                "target": "ink",
                "color": translucent,
                "apply_to_pen": true,
            }),
        )
        .unwrap();
        assert_eq!(s.prefs.wildcard_ink, translucent);
        assert_eq!(s.pen(PenKind::FountainPen).color, translucent);

        s.execute(
            "palette.setWildcard",
            &serde_json::json!({
                "target": "highlighter",
                "color_hex": hex8,
                "apply_to_pen": false,
            }),
        )
        .unwrap();
        assert_eq!(s.prefs.wildcard_highlighter, hex8_color);

        let created = s
            .execute(
                "palette.savePreset",
                &serde_json::json!({
                    "name": "Alpha Swatches",
                    "seed_color_hex": "#16A34A80",
                    "select": true,
                }),
            )
            .unwrap();
        let pid = created["id"].as_str().unwrap().to_string();
        assert_eq!(s.prefs.ink_palette[0].to_hex_rgba(), "#16A34A80");

        s.execute(
            "palette.setColor",
            &serde_json::json!({
                "preset_id": pid,
                "target": "ink",
                "index": 0,
                "color": translucent,
                "apply_to_pen": false,
            }),
        )
        .unwrap();
        assert_eq!(s.prefs.ink_palette[0], translucent);

        let cached = s.export_web_cache_json().unwrap();
        let restored = Session::open_web_cache(Some(&cached));
        assert_eq!(restored.prefs.wildcard_ink, translucent);
        assert_eq!(restored.prefs.wildcard_highlighter, hex8_color);
        assert_eq!(
            restored.prefs.palette_by_id(&pid).unwrap().ink_colors[0],
            translucent
        );
    }

    #[test]
    fn read_only_mode_blocks_mutations_and_tracks_active_notebook() {
        let mut s = Session::default();
        assert!(!s.is_read_only());

        // Locking via engine command blocks stroke, page, undo, and live stroke mutations.
        let lock_res = s
            .execute(
                "editor.setReadOnly",
                &serde_json::json!({ "enabled": true }),
            )
            .unwrap();
        assert_eq!(lock_res["read_only"], serde_json::json!(true));
        assert!(s.is_read_only());

        s.begin_live_stroke(StrokeSample::from_xy_pressure(40.0, 40.0, 0.8));
        assert!(s.live_stroke.is_none());
        s.begin_live_eraser(Point::new(40.0, 40.0));
        assert!(s.live_eraser.is_none());

        assert!(s.execute("page.add", &serde_json::json!({})).is_err());
        assert!(
            s.execute(
                "stroke.draw",
                &serde_json::json!({ "points": [{ "x": 10.0, "y": 10.0, "pressure": 0.5 }] })
            )
            .is_err()
        );
        assert!(
            s.execute(
                "text.insert",
                &serde_json::json!({ "text": "Locked", "x": 100.0, "y": 100.0 })
            )
            .is_err()
        );
        assert!(
            s.execute(
                "notebook.rename",
                &serde_json::json!({ "title": "Should Fail" })
            )
            .is_err()
        );
        assert!(s.execute("edit.undo", &serde_json::json!({})).is_err());
        assert_eq!(s.doc.page_count(), 1);
        assert!(s.doc.strokes.is_empty());

        // Creating/switching to a second notebook keeps read-only scoped to the locked notebook.
        s.execute(
            "notebook.create",
            &serde_json::json!({ "title": "Editable Second" }),
        )
        .unwrap();
        assert!(!s.is_read_only());
        assert!(s.execute("page.add", &serde_json::json!({})).is_ok());
        assert_eq!(s.doc.page_count(), 2);

        // Returning to notebook 0 preserves its lock; toggling without params unlocks it.
        s.execute("notebook.select", &serde_json::json!({ "index": 0 }))
            .unwrap();
        assert!(s.is_read_only());
        let unlock_res = s
            .execute("editor.setReadOnly", &serde_json::json!({}))
            .unwrap();
        assert_eq!(unlock_res["read_only"], serde_json::json!(false));
        assert!(!s.is_read_only());
        assert!(s.execute("page.add", &serde_json::json!({})).is_ok());
    }

    #[test]
    fn shapes_and_text_can_start_and_extend_outside_page_bounds() {
        let mut s = Session::default();
        let w = f64::from(s.doc.width);
        let h = f64::from(s.doc.height);

        let left_res = s
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Rectangle",
                    "x1": -90.0,
                    "y1": -45.0,
                    "x2": 140.0,
                    "y2": 180.0,
                }),
            )
            .expect("shape crossing top-left page edge must succeed");
        assert_eq!(left_res["shapeIndex"], 0);
        assert_eq!(s.doc.shapes[0].x1, -90.0);
        assert_eq!(s.doc.shapes[0].y1, -45.0);

        s.execute(
            "shape.insert",
            &serde_json::json!({
                "kind": "Ellipse",
                "x1": w - 30.0,
                "y1": h - 20.0,
                "x2": w + 120.0,
                "y2": h + 85.0,
            }),
        )
        .expect("shape extending past bottom-right edge must succeed");
        assert_eq!(s.doc.shapes[1].x2, w + 120.0);
        assert_eq!(s.doc.shapes[1].y2, h + 85.0);

        s.execute(
            "text.insert",
            &serde_json::json!({
                "text": "Margin note",
                "x": -110.0,
                "y": 40.0,
            }),
        )
        .expect("text outside left page boundary must succeed");
        assert_eq!(s.doc.texts[0].x, -110.0);
    }

    #[test]
    fn automatic_z_order_tracks_creation_and_preserves_eraser_split_and_highlighter_band() {
        let mut s = Session::default();
        let s1 = s
            .execute(
                "stroke.draw",
                &serde_json::json!({
                    "kind": "FountainPen",
                    "points": [
                        { "x": 100.0, "y": 150.0, "pressure": 0.7 },
                        { "x": 220.0, "y": 150.0, "pressure": 0.7 },
                        { "x": 340.0, "y": 150.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap()["strokeId"]
            .as_u64()
            .unwrap();
        s.execute(
            "shape.insert",
            &serde_json::json!({
                "kind": "Rectangle",
                "x1": 120.0,
                "y1": 110.0,
                "x2": 320.0,
                "y2": 210.0,
            }),
        )
        .unwrap();
        s.execute(
            "text.insert",
            &serde_json::json!({
                "text": "Top Text",
                "x": 150.0,
                "y": 160.0,
            }),
        )
        .unwrap();
        let s2 = s
            .execute(
                "stroke.draw",
                &serde_json::json!({
                    "kind": "BallPen",
                    "points": [
                        { "x": 110.0, "y": 130.0, "pressure": 0.7 },
                        { "x": 310.0, "y": 130.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap()["strokeId"]
            .as_u64()
            .unwrap();

        let z_s1 = s
            .doc
            .strokes
            .iter()
            .find(|st| st.id.0 == s1)
            .unwrap()
            .z_order;
        let z_shape = s.doc.shapes[0].z_order;
        let z_text = s.doc.texts[0].z_order;
        let z_s2 = s
            .doc
            .strokes
            .iter()
            .find(|st| st.id.0 == s2)
            .unwrap()
            .z_order;
        assert!(z_s1 > 0 && z_s1 < z_shape && z_shape < z_text && z_text < z_s2);

        // Precision-splitting the older stroke s1 must preserve its z_order (`z_s1`), keeping both
        // split pieces behind the square and text drawn later.
        s.execute(
            "stroke.erase",
            &serde_json::json!({
                "mode": "PrecisionEraser",
                "path": [{ "x": 220.0, "y": 150.0, "radius": 12.0 }]
            }),
        )
        .unwrap();
        let split_pieces: Vec<_> = s.doc.strokes.iter().filter(|st| st.id.0 != s2).collect();
        assert!(
            split_pieces.len() >= 2,
            "s1 should split into >= 2 segments"
        );
        assert!(split_pieces.iter().all(|st| st.z_order == z_s1));

        // Duplicating `[shape, text]` stamps copies strictly above everything on the page in relative order.
        s.execute(
            "selection.duplicate",
            &serde_json::json!({
                "targets": [
                    { "kind": "shape", "index": 0 },
                    { "kind": "text", "index": 0 }
                ]
            }),
        )
        .unwrap();
        assert!(s.doc.shapes[1].z_order > z_s2);
        assert!(s.doc.texts[1].z_order > s.doc.shapes[1].z_order);
    }

    #[test]
    fn annotated_page_indices_and_pdf_export_job_step_cleanly() {
        let mut s = Session::default();
        let _ = s.execute("page.add", &serde_json::json!({})).unwrap();
        let _ = s.execute("page.add", &serde_json::json!({})).unwrap();
        let _ = s.execute("page.add", &serde_json::json!({})).unwrap();

        assert!(s.annotated_page_indices().is_empty());

        s.execute("page.select", &serde_json::json!({ "index": 0 }))
            .unwrap();
        s.execute(
            "stroke.draw",
            &serde_json::json!({
                "kind": "BallPen",
                "points": [
                    { "x": 20.0, "y": 20.0, "pressure": 0.6 },
                    { "x": 80.0, "y": 20.0, "pressure": 0.6 }
                ]
            }),
        )
        .unwrap();
        s.execute("page.select", &serde_json::json!({ "index": 2 }))
            .unwrap();
        s.execute(
            "text.insert",
            &serde_json::json!({ "text": "Marked", "x": 50.0, "y": 50.0 }),
        )
        .unwrap();

        let annotated = s.annotated_page_indices();
        assert_eq!(annotated, vec![0, 2]);

        let mut job = s.start_pdf_export_job(Some(&annotated)).unwrap();
        assert_eq!(job.total_pages(), 2);
        assert_eq!(job.done_pages(), 0);
        assert_eq!(
            job.step_one(),
            PdfExportStep::InProgress { done: 1, total: 2 }
        );
        let PdfExportStep::Finished(pdf_bytes) = job.step_one() else {
            panic!("expected finished PDF on 2nd step");
        };
        assert!(job.is_finished());
        assert!(pdf_bytes.starts_with(b"%PDF-"));
    }

    #[test]
    fn incremental_live_preview_scales_across_long_stroke_and_commits_cleanly() {
        let mut s = Session::default();
        s.begin_live_stroke(StrokeSample::from_xy_pressure(50.0, 200.0, 0.5));
        let mut prev_gen = s.live_stroke.as_ref().unwrap().preview_generation;
        for i in 1u32..=400 {
            let angle = f64::from(i) * 0.08;
            let r = 20.0 + f64::from(i) * 0.4;
            let mut pt = StrokeSample::from_xy_pressure(
                200.0 + r * angle.cos(),
                250.0 + r * angle.sin(),
                0.6,
            );
            pt.time_ms = f64::from(i) * 8.0;
            s.update_live_stroke_deferred(pt);
            if i % 8 == 0 {
                s.refresh_live_stroke_preview();
                let live = s.live_stroke.as_ref().unwrap();
                assert!(live.preview_generation > prev_gen);
                prev_gen = live.preview_generation;
                assert!(live.smoothed_preview.len() >= 2);
                assert!(
                    live.smoothed_preview
                        .iter()
                        .all(|smp| smp.x.is_finite() && smp.y.is_finite())
                );
            }
        }
        s.refresh_live_stroke_preview();
        let preview = s.live_stroke.as_ref().unwrap().preview_samples();
        assert!(preview.len() > 200);
        assert!(s.live_stroke.as_ref().unwrap().frozen_stabilized_count > 0);
        assert!(s.finish_live_stroke().is_some());
        assert_eq!(s.doc.strokes.len(), 1);
    }

    #[test]
    fn pen_set_scribble_to_erase_and_command_erasure_with_undo_redo() {
        let mut s = Session::default();
        let initial_modified = s.doc.updated_at_ms;
        assert!(s.prefs.scribble_to_erase_enabled);

        assert!(
            s.execute("pen.setScribbleToErase", &serde_json::json!({}))
                .is_err()
        );
        let res_off = s
            .execute(
                "pen.setScribbleToErase",
                &serde_json::json!({ "enabled": false, "persist": false }),
            )
            .unwrap();
        assert_eq!(res_off["enabled"], false);
        assert!(!s.prefs.scribble_to_erase_enabled);
        assert!(!s.sync.prefs_dirty_pending);

        let res_reset = s
            .execute(
                "pen.setScribbleToErase",
                &serde_json::json!({ "reset": true }),
            )
            .unwrap();
        assert_eq!(res_reset["enabled"], true);
        assert!(s.prefs.scribble_to_erase_enabled);
        assert_eq!(s.doc.updated_at_ms, initial_modified);

        // Draw two ink strokes and one geometric shape.
        let target_id = s
            .commit_raw_stroke(
                PenSettings::ball_pen(),
                vec![
                    StrokeSample::from_xy_pressure(100.0, 120.0, 0.7),
                    StrokeSample::from_xy_pressure(200.0, 120.0, 0.7),
                ],
            )
            .unwrap();
        let kept_id = s
            .commit_raw_stroke(
                PenSettings::ball_pen(),
                vec![
                    StrokeSample::from_xy_pressure(100.0, 260.0, 0.7),
                    StrokeSample::from_xy_pressure(200.0, 260.0, 0.7),
                ],
            )
            .unwrap();
        s.execute(
            "shape.insert",
            &serde_json::json!({ "kind": "Ellipse", "x1": 120.0, "y1": 110.0, "x2": 180.0, "y2": 150.0 }),
        )
        .unwrap();
        assert_eq!(s.doc.strokes.len(), 2);
        assert_eq!(s.doc.shapes.len(), 1);

        // Execute stroke.scribbleErase across the top stroke + shape.
        let scribble_pts = vec![
            StrokeSample::from_xy_pressure(105.0, 108.0, 0.7),
            StrokeSample::from_xy_pressure(195.0, 114.0, 0.7),
            StrokeSample::from_xy_pressure(108.0, 122.0, 0.7),
            StrokeSample::from_xy_pressure(192.0, 130.0, 0.7),
            StrokeSample::from_xy_pressure(110.0, 145.0, 0.7),
        ];
        let erased = s
            .execute(
                "stroke.scribbleErase",
                &serde_json::json!({ "samples": scribble_pts, "kind": "BallPen" }),
            )
            .unwrap();
        assert_eq!(erased["erased"], true);
        assert_eq!(s.doc.strokes.len(), 1);
        assert_eq!(s.doc.strokes[0].id, kept_id);
        assert!(s.doc.shapes.is_empty());

        // Undo restores both erased targets in one step; redo removes them again.
        let undone = s.execute("edit.undo", &Value::Null).unwrap();
        assert_eq!(undone["undone"], true);
        assert_eq!(undone["label"], "Scribble to Erase");
        assert_eq!(s.doc.strokes.len(), 2);
        assert!(s.doc.strokes.iter().any(|st| st.id == target_id));
        assert_eq!(s.doc.shapes.len(), 1);

        let redone = s.execute("edit.redo", &Value::Null).unwrap();
        assert_eq!(redone["redone"], true);
        assert_eq!(s.doc.strokes.len(), 1);
        assert!(s.doc.shapes.is_empty());
    }

    #[test]
    fn draw_and_hold_open_polyline_commits_adjustable_open_polygon_with_default_curve() {
        let mut s = Session::default();
        let vertices = [
            (100.0, 100.0),
            (100.0, 180.0),
            (150.0, 180.0),
            (150.0, 140.0),
            (210.0, 140.0),
            (250.0, 220.0),
        ];
        let mut samples = Vec::new();
        for edge in vertices.windows(2) {
            for step in 0..8 {
                let t = step as f64 / 8.0;
                samples.push(StrokeSample::from_xy_pressure(
                    edge[0].0 + (edge[1].0 - edge[0].0) * t,
                    edge[0].1 + (edge[1].1 - edge[0].1) * t,
                    0.7,
                ));
            }
        }
        samples.push(StrokeSample::from_xy_pressure(250.0, 220.0, 0.7));
        s.begin_live_stroke(samples[0]);
        for &sample in samples.iter().skip(1) {
            s.update_live_stroke(sample);
        }

        assert!(s.lock_live_stroke_straight());
        assert!(
            s.live_stroke
                .as_ref()
                .and_then(|live| live.recognized_shape.as_ref())
                .is_some_and(|shape| {
                    shape.kind == papercraft_doc::ShapeKind::Polygon
                        && shape.open
                        && !shape.is_closed()
                        && (shape.curve - GeometricShape::DEFAULT_SOFT_CORNER_CURVE).abs() < 1e-6
                        && shape.points.len() == vertices.len()
                })
        );
        assert!(matches!(
            s.finish_live_stroke_with_shape(),
            Some(FinishedLiveDraw::Shape { .. })
        ));
        assert!(s.doc.strokes.is_empty());
        assert_eq!(s.doc.shapes.len(), 1);
        let shape = &s.doc.shapes[0];
        assert!(shape.open);
        assert!(!shape.is_closed());
        assert_eq!(shape.curve, GeometricShape::DEFAULT_SOFT_CORNER_CURVE);
        for (pt, &(x, y)) in shape.points.iter().zip(vertices.iter()) {
            assert!((pt.x - x).abs() < 0.11 && (pt.y - y).abs() < 0.11);
        }

        // Open shape keeps its open endpoints while allowing corner curve and angle adjustment.
        s.execute(
            "shape.update",
            &serde_json::json!({ "index": 0, "curve": 0.0, "angle_degrees": 15.0 }),
        )
        .unwrap();
        assert!(s.doc.shapes[0].open);
        assert!(!s.doc.shapes[0].is_closed());
        assert_eq!(s.doc.shapes[0].curve, 0.0);
        assert_eq!(s.doc.shapes[0].angle_degrees, 15.0);
        assert_eq!(s.doc.shapes[0].path_segments()[0].0.len(), vertices.len());
    }

    #[test]
    fn draw_and_hold_locked_straight_line_ignores_re_lock_during_endpoint_adjustment() {
        let mut s = Session::default();
        s.begin_live_stroke(StrokeSample::from_xy_pressure(100.0, 200.0, 0.7));
        for step in 1..=10 {
            s.update_live_stroke(StrokeSample::from_xy_pressure(
                100.0 + f64::from(step) * 20.0,
                200.0,
                0.7,
            ));
        }

        // First hold locks as a single 2-point straight line (not a frozen multi-corner polyline).
        assert!(s.lock_live_stroke_straight());
        assert!(
            s.live_stroke
                .as_ref()
                .is_some_and(|live| live.straight_line_locked && live.straightened_points.is_none())
        );

        // Dragging back/up-left to adjust the endpoint must keep the line straight and ignore any second lock.
        for step in 1..=8 {
            let t = f64::from(step) / 8.0;
            s.update_live_stroke(StrokeSample::from_xy_pressure(
                300.0 - 40.0 * t,
                200.0 - 60.0 * t,
                0.7,
            ));
        }
        assert!(!s.lock_live_stroke_straight());
        assert!(
            s.live_stroke
                .as_ref()
                .is_some_and(|live| live.straightened_points.is_none())
        );

        assert!(matches!(
            s.finish_live_stroke_with_shape(),
            Some(FinishedLiveDraw::Stroke(_))
        ));
        assert_eq!(s.doc.strokes.len(), 1);
        let committed = &s.doc.strokes[0].smoothed_points;
        let start = Point::new(100.0, 200.0);
        let end = Point::new(260.0, 140.0);
        let chord = start.distance(end);
        for pt in committed.iter() {
            let cross =
                ((pt.x - start.x) * (end.y - start.y) - (pt.y - start.y) * (end.x - start.x)).abs();
            assert!(
                cross / chord < 0.5,
                "adjusted straight line deviated into a bend at ({}, {})",
                pt.x,
                pt.y
            );
        }

        // Active Straight Highlighter mode must also never be re-converted into a bent polyline on hold.
        let mut h = Session::default();
        h.execute("tool.select", &serde_json::json!({ "tool": "Highlighter" }))
            .unwrap();
        h.highlighter_mode = HighlighterMode::Straight;
        h.begin_live_stroke(StrokeSample::from_xy_pressure(100.0, 100.0, 0.8));
        h.update_live_stroke(StrokeSample::from_xy_pressure(280.0, 100.0, 0.8));
        h.update_live_stroke(StrokeSample::from_xy_pressure(280.0, 190.0, 0.8));
        assert!(!h.lock_live_stroke_straight());
        assert!(
            h.live_stroke
                .as_ref()
                .is_some_and(|live| live.straight_line && live.straightened_points.is_none())
        );
    }

    #[test]
    fn closed_self_crossing_stroke_is_preserved_instead_of_scribble_erasing() {
        let mut s = Session::default();
        let target_id = s
            .commit_raw_stroke(
                PenSettings::ball_pen(),
                vec![
                    StrokeSample::from_xy_pressure(160.0, 260.0, 0.7),
                    StrokeSample::from_xy_pressure(360.0, 260.0, 0.7),
                ],
            )
            .unwrap();
        let figure_eight: Vec<StrokeSample> = (0..=72)
            .map(|i| {
                let a = i as f64 / 72.0 * std::f64::consts::TAU;
                StrokeSample::from_xy_pressure(
                    260.0 + 70.0 * (2.0 * a).sin(),
                    260.0 + 55.0 * a.cos(),
                    0.7,
                )
            })
            .collect();

        s.begin_live_stroke(figure_eight[0]);
        for &pt in figure_eight.iter().skip(1) {
            s.update_live_stroke(pt);
        }

        assert!(!s.lock_live_stroke_recognized_shape());
        assert!(s.lock_live_stroke_straight());
        assert!(
            s.live_stroke
                .as_ref()
                .and_then(|live| live.straightened_points.as_ref())
                .is_some_and(|points| points.len() >= 3)
        );
        assert!(matches!(
            s.finish_live_stroke_with_shape(),
            Some(FinishedLiveDraw::Stroke(_))
        ));
        assert_eq!(s.doc.strokes.len(), 2);
        assert!(s.doc.strokes.iter().any(|stroke| stroke.id == target_id));
    }

    #[test]
    fn draw_and_hold_recognition_overrides_tentative_scribble_plan_and_syncs_shape() {
        let mut s = Session::default();
        let target_id = s
            .commit_raw_stroke(
                PenSettings::ball_pen(),
                vec![
                    StrokeSample::from_xy_pressure(160.0, 260.0, 0.7),
                    StrokeSample::from_xy_pressure(360.0, 260.0, 0.7),
                ],
            )
            .unwrap();
        let circle: Vec<StrokeSample> = (0..=48)
            .map(|i| {
                let a = i as f64 / 48.0 * std::f64::consts::TAU;
                StrokeSample::from_xy_pressure(260.0 + 70.0 * a.cos(), 260.0 + 70.0 * a.sin(), 0.7)
            })
            .collect();
        s.begin_live_stroke(circle[0]);
        for &pt in circle.iter().skip(1) {
            s.update_live_stroke(pt);
        }
        if let Some(live) = s.live_stroke.as_mut() {
            live.scribble_erase_plan = Some(ScribbleErasePlan {
                stroke_ids: vec![target_id],
                shape_indices: Vec::new(),
            });
        }

        assert!(s.lock_live_stroke_recognized_shape());
        assert!(
            s.live_stroke
                .as_ref()
                .is_some_and(|live| live.scribble_erase_plan.is_none())
        );
        assert!(matches!(
            s.finish_live_stroke_with_shape(),
            Some(FinishedLiveDraw::Shape { .. })
        ));
        assert!(s.doc.strokes.iter().any(|stroke| stroke.id == target_id));
        assert_eq!(s.doc.shapes.len(), 1);
        assert_eq!(s.notebooks[s.active_notebook].shapes.len(), 1);
    }

    #[test]
    fn live_scribble_to_erase_previews_blocks_draw_and_hold_and_respects_toggle() {
        let mut s = Session::default();
        let target_id = s
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(100.0, 150.0, 0.7),
                    StrokeSample::from_xy_pressure(190.0, 150.0, 0.7),
                ],
            )
            .unwrap();
        assert_eq!(s.doc.strokes.len(), 1);

        // Live scribble populates scribble_erase_plan and prevents Draw & Hold from snapping.
        let pts = [
            (105.0, 140.0),
            (185.0, 144.0),
            (108.0, 151.0),
            (182.0, 157.0),
            (110.0, 163.0),
        ];
        s.begin_live_stroke(StrokeSample::from_xy_pressure(pts[0].0, pts[0].1, 0.7));
        for &(x, y) in &pts[1..] {
            s.update_live_stroke(StrokeSample::from_xy_pressure(x, y, 0.7));
        }
        assert_eq!(
            s.live_stroke
                .as_ref()
                .and_then(|l| l.scribble_erase_plan.as_ref())
                .map(|p| p.stroke_ids.clone()),
            Some(vec![target_id])
        );
        assert!(!s.lock_live_stroke_recognized_shape());
        assert!(!s.lock_live_stroke_straight());

        let finished = s.finish_live_stroke_with_shape();
        assert_eq!(
            finished,
            Some(FinishedLiveDraw::Erased {
                stroke_ids: vec![target_id],
                shape_indices: Vec::new(),
            })
        );
        assert!(s.doc.strokes.is_empty());

        // Restore with undo, turn off scribble_to_erase_enabled, and confirm scribbling draws ink instead.
        s.execute("edit.undo", &Value::Null).unwrap();
        assert_eq!(s.doc.strokes.len(), 1);
        s.execute(
            "pen.setScribbleToErase",
            &serde_json::json!({ "enabled": false }),
        )
        .unwrap();

        s.begin_live_stroke(StrokeSample::from_xy_pressure(pts[0].0, pts[0].1, 0.7));
        for &(x, y) in &pts[1..] {
            s.update_live_stroke(StrokeSample::from_xy_pressure(x, y, 0.7));
        }
        assert!(
            s.live_stroke
                .as_ref()
                .and_then(|l| l.scribble_erase_plan.as_ref())
                .is_none()
        );
        assert!(matches!(
            s.finish_live_stroke_with_shape(),
            Some(FinishedLiveDraw::Stroke(_))
        ));
        assert_eq!(s.doc.strokes.len(), 2);
    }

    #[test]
    fn straight_line_angle_snap_and_lock_proportions_command_behave_cleanly() {
        let mut s = Session::default();
        s.begin_live_stroke(StrokeSample::from_xy_pressure(100.0, 200.0, 0.7));
        s.update_live_stroke(StrokeSample::from_xy_pressure(240.0, 224.0, 0.7));
        assert!(s.lock_live_stroke_straight());

        // Enabling angle snap mid-hold marks preview dirty and snaps ~10 deg line to exact horizontal.
        s.set_straight_line_angle_snap(true);
        s.refresh_live_stroke_preview();
        let h = s
            .live_stroke
            .as_ref()
            .unwrap()
            .smoothed_preview
            .last()
            .unwrap()
            .point();
        assert!((h.y - 200.0).abs() < 1e-6);

        // Moving to ~45 deg and ~90 deg tracks cleanly, and toggling off restores raw angle.
        s.update_live_stroke(StrokeSample::from_xy_pressure(210.0, 300.0, 0.7));
        let d = s
            .live_stroke
            .as_ref()
            .unwrap()
            .smoothed_preview
            .last()
            .unwrap()
            .point();
        assert!(((d.x - 100.0) - (d.y - 200.0)).abs() < 1e-5);

        s.update_live_stroke(StrokeSample::from_xy_pressure(112.0, 340.0, 0.7));
        let v = s
            .live_stroke
            .as_ref()
            .unwrap()
            .smoothed_preview
            .last()
            .unwrap()
            .point();
        assert!((v.x - 100.0).abs() < 1e-6);

        s.set_straight_line_angle_snap(false);
        s.refresh_live_stroke_preview();
        let raw_v = s
            .live_stroke
            .as_ref()
            .unwrap()
            .smoothed_preview
            .last()
            .unwrap()
            .point();
        assert!((raw_v.x - 112.0).abs() < 1e-5);

        // Committing while angle snap is re-enabled writes aligned endpoints.
        s.set_straight_line_angle_snap(true);
        assert!(matches!(
            s.finish_live_stroke_with_shape(),
            Some(FinishedLiveDraw::Stroke(_))
        ));
        let committed = &s.doc.strokes[0].smoothed_points;
        assert!(committed.iter().all(|pt| (pt.x - 100.0).abs() < 1e-3));

        // selection.setLockProportions command validates, updates, and resets cleanly.
        assert!(!s.prefs.lock_proportions_on_resize);
        assert!(
            s.execute("selection.setLockProportions", &serde_json::json!({}))
                .is_err()
        );
        let on = s
            .execute(
                "selection.setLockProportions",
                &serde_json::json!({ "locked": true }),
            )
            .unwrap();
        assert_eq!(on["lock_proportions_on_resize"], true);
        assert!(s.prefs.lock_proportions_on_resize);
        let rst = s
            .execute(
                "selection.setLockProportions",
                &serde_json::json!({ "reset": true }),
            )
            .unwrap();
        assert_eq!(rst["lock_proportions_on_resize"], false);
        assert!(!s.prefs.lock_proportions_on_resize);
    }

    #[test]
    fn highlighter_draw_and_hold_marks_open_polygon_and_ellipse_as_highlighter() {
        let mut s = Session::new(Document::default());
        s.execute("tool.select", &serde_json::json!({ "tool": "Highlighter" }))
            .unwrap();
        let make_sample = |x: f64, y: f64, t: f64| -> StrokeSample {
            let mut sm = StrokeSample::from_xy_pressure(x, y, 0.7);
            sm.time_ms = t;
            sm
        };

        // 1. Open bend polyline -> Snapped: Open Polygon.
        s.begin_live_stroke(make_sample(100.0, 200.0, 0.0));
        let mut pts = Vec::new();
        for i in 1..=12 {
            pts.push((100.0 + (i as f64) * 12.0, 200.0));
        }
        for i in 1..=10 {
            pts.push((244.0 + (i as f64) * 8.0, 200.0 + (i as f64) * 10.0));
        }
        for (idx, (x, y)) in pts.iter().enumerate() {
            s.update_live_stroke(make_sample(*x, *y, (idx as f64 + 1.0) * 10.0));
        }
        assert!(
            s.lock_live_stroke_straight(),
            "expected open bend polyline to lock via straight/open polygon path"
        );
        let live_poly = s
            .live_stroke
            .as_ref()
            .and_then(|l| l.recognized_shape.as_ref())
            .expect("open bend locks as Open Polygon recognized_shape");
        assert!(live_poly.open);
        assert_eq!(live_poly.kind, papercraft_doc::ShapeKind::Polygon);
        assert!(live_poly.is_highlighter);
        match s.finish_live_stroke_with_shape() {
            Some(FinishedLiveDraw::Shape { index, .. }) => {
                assert!(s.doc.shapes[index].is_highlighter);
                assert!(s.doc.shapes[index].open);
            }
            other => panic!("expected FinishedLiveDraw::Shape, got {other:?}"),
        }

        // 2. Closed circle -> Ellipse recognized_shape.
        s.begin_live_stroke(make_sample(460.0, 300.0, 1000.0));
        for i in 1..=40 {
            let a = std::f64::consts::TAU * (i as f64 / 40.0);
            s.update_live_stroke(make_sample(
                400.0 + 60.0 * a.cos(),
                300.0 + 60.0 * a.sin(),
                1000.0 + (i as f64) * 10.0,
            ));
        }
        assert!(s.lock_live_stroke_recognized_shape());
        let live_ellipse = s
            .live_stroke
            .as_ref()
            .and_then(|l| l.recognized_shape.as_ref())
            .expect("ellipse recognized");
        assert!(live_ellipse.is_highlighter);
        match s.finish_live_stroke_with_shape() {
            Some(FinishedLiveDraw::Shape { index, .. }) => {
                assert!(s.doc.shapes[index].is_highlighter);
                assert_eq!(s.doc.shapes[index].kind, papercraft_doc::ShapeKind::Ellipse);
            }
            other => panic!("expected FinishedLiveDraw::Shape, got {other:?}"),
        }
    }

    #[test]
    fn eraser_modes_erase_highlighter_shapes_and_respect_highlighter_only_filter() {
        let mut doc = Document::default();
        let ink_pts = vec![
            StrokeSample::from_xy_pressure(60.0, 120.0, 0.8),
            StrokeSample::from_xy_pressure(260.0, 120.0, 0.8),
        ];
        let ink_id = doc.alloc_stroke_id();
        doc.strokes.push(Arc::new(InkStroke::new(
            ink_id,
            PenSettings::fountain_pen(),
            ink_pts.clone(),
            ink_pts,
        )));
        // Foreground non-highlighter shape right above the highlighter shape.
        doc.shapes.push(Arc::new(GeometricShape {
            kind: papercraft_doc::ShapeKind::Line,
            x1: 60.0,
            y1: 150.0,
            x2: 260.0,
            y2: 150.0,
            width: 3.0,
            is_highlighter: false,
            z_order: 2,
            ..GeometricShape::default()
        }));
        let hl_open = GeometricShape {
            kind: papercraft_doc::ShapeKind::Polygon,
            open: true,
            points: vec![
                papercraft_geom::Point::new(60.0, 200.0),
                papercraft_geom::Point::new(160.0, 200.0),
                papercraft_geom::Point::new(240.0, 240.0),
            ],
            color: papercraft_color::Color::from_rgba8(255, 232, 56, 107),
            width: 16.0,
            is_highlighter: true,
            z_order: 3,
            ..GeometricShape::default()
        }
        .sanitized();
        doc.shapes.push(Arc::new(hl_open.clone()));
        doc.sync_active_to_pages();

        let mut s = Session::new(doc);
        // 1. StrokeEraser with highlighter_only=true crosses ink, fg shape, and highlighter shape:
        //    must ONLY remove the highlighter shape.
        s.execute("tool.select", &serde_json::json!({ "tool": "Eraser" }))
            .unwrap();
        s.execute(
            "eraser.setSettings",
            &serde_json::json!({ "mode": "StrokeEraser", "highlighter_only": true, "size": 12.0 }),
        )
        .unwrap();
        s.begin_live_eraser(papercraft_geom::Point::new(140.0, 100.0));
        s.update_live_eraser(papercraft_geom::Point::new(140.0, 220.0));
        assert!(s.finish_live_eraser());
        assert_eq!(
            s.doc.strokes.len(),
            1,
            "fountain pen ink must survive highlighter-only erase"
        );
        assert_eq!(s.doc.shapes.len(), 1, "highlighter shape must be erased");
        assert!(
            !s.doc.shapes[0].is_highlighter,
            "normal shape must survive highlighter-only erase"
        );

        // 2. PrecisionEraser cuts through the center of a horizontal highlighter OpenPolygon -> splits into 2 Highlighter strokes.
        let mut next = (*s.doc).clone();
        next.shapes.push(Arc::new(
            GeometricShape {
                kind: papercraft_doc::ShapeKind::Polygon,
                open: true,
                points: vec![
                    papercraft_geom::Point::new(60.0, 200.0),
                    papercraft_geom::Point::new(260.0, 200.0),
                    papercraft_geom::Point::new(260.0, 260.0),
                ],
                color: papercraft_color::Color::from_rgba8(255, 232, 56, 107),
                width: 16.0,
                is_highlighter: true,
                z_order: 4,
                ..GeometricShape::default()
            }
            .sanitized(),
        ));
        next.sync_active_to_pages();
        s.doc = Arc::new(next);

        s.execute(
            "eraser.setSettings",
            &serde_json::json!({ "mode": "PrecisionEraser", "highlighter_only": false, "size": 16.0 }),
        )
        .unwrap();
        s.begin_live_eraser(papercraft_geom::Point::new(150.0, 180.0));
        s.update_live_eraser(papercraft_geom::Point::new(150.0, 220.0));
        assert!(s.finish_live_eraser());
        assert!(
            s.doc.shapes.iter().all(|sh| !sh.is_highlighter),
            "precision-split highlighter shape must be replaced by split highlighter strokes"
        );
        let split_hls: Vec<_> = s
            .doc
            .strokes
            .iter()
            .filter(|st| st.pen.kind == PenKind::Highlighter)
            .collect();
        assert_eq!(
            split_hls.len(),
            2,
            "expected 2 split highlighter segments on either side of cut"
        );
    }
}
