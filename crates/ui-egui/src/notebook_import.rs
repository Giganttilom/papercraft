//! Background import of zipped ink notebooks and exported notebook folders.
//!
//! Desktop and Android convert notebooks on a worker thread; the Web app converts one
//! notebook per frame. Either way the library only changes once every notebook has been
//! converted, so cancelling never leaves a half-imported folder behind.

use std::f32::consts::{PI, TAU};
use std::path::Path;

use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use papercraft_engine::{ArchiveImport, ArchiveImportReport, PreparedArchiveImport};

use crate::icons::{Icon, paint_icon};
use crate::modal::{self, ActiveModal, primary_action_button, secondary_action_button};
use crate::motion::{clamp01, ease_out_cubic, lerp_color};
use crate::theme::Tokens;
use crate::{AppScreen, PaperCraftApp, PickedOpenFile};

#[cfg(not(target_arch = "wasm32"))]
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

/// Progress and outcome shown by the import dialog.
#[derive(Clone, Debug, Default)]
pub struct NotebookImportView {
    pub source_name: String,
    pub done: usize,
    pub total: usize,
    pub current: String,
    pub running: bool,
    pub cancelling: bool,
    /// The platform is still copying the file into app storage.
    pub preparing: bool,
    /// Bytes read from disk before conversion starts.
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub report: Option<ArchiveImportReport>,
    pub error: Option<String>,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) enum WorkerMessage {
    Reading {
        done: u64,
        total: u64,
    },
    Progress {
        done: usize,
        total: usize,
        current: String,
    },
    Finished(Result<PreparedArchiveImport, String>),
}

/// A running import.
pub(crate) enum NotebookImportJob {
    #[cfg(not(target_arch = "wasm32"))]
    Thread {
        rx: mpsc::Receiver<WorkerMessage>,
        cancel: Arc<AtomicBool>,
    },
    Inline(Box<ArchiveImport>),
}

/// Whether a picked or dropped file is a zipped notebook or an exported folder.
pub(crate) fn is_notebook_archive(picked: &PickedOpenFile) -> bool {
    match picked {
        PickedOpenFile::Path(path) => path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("goodnotes") || e.eq_ignore_ascii_case("zip")),
        PickedOpenFile::Bytes { bytes, .. } => bytes.starts_with(b"PK\x03\x04"),
    }
}

/// Cache folder where Android copies large archives before they are opened by path.
/// `MainActivity.kt` uses the same name. Staged copies are deleted once read.
pub(crate) const STAGED_IMPORT_DIR: &str = "papercraft-staged-imports";

fn is_staged(path: &Path) -> bool {
    path.parent()
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .is_some_and(|name| name == STAGED_IMPORT_DIR)
}

/// Deletes a staged copy (and its private folder) when dropped.
#[cfg(not(target_arch = "wasm32"))]
struct StagedCopy<'a>(&'a Path);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for StagedCopy<'_> {
    fn drop(&mut self) {
        remove_staged(self.0);
    }
}

fn remove_staged(path: &Path) {
    #[cfg(not(target_arch = "wasm32"))]
    if is_staged(path)
        && let Some(dir) = path.parent()
    {
        let _ = std::fs::remove_dir_all(dir);
    }
    #[cfg(target_arch = "wasm32")]
    let _ = is_staged(path);
}

/// Reads a picked file, deleting it afterwards when it is a staged copy.
#[cfg(not(target_arch = "wasm32"))]
fn read_staged(path: &Path) -> std::io::Result<Vec<u8>> {
    let _staged = StagedCopy(path);
    std::fs::read(path)
}

/// Shows the import dialog while the platform copies a large archive into app storage.
pub(crate) fn preparing(app: &mut PaperCraftApp, name: String) {
    if app.notebook_import_job.is_some() {
        return;
    }
    app.notebook_import_discard = false;
    app.view.notebook_import = Some(NotebookImportView {
        source_name: name,
        running: true,
        preparing: true,
        ..NotebookImportView::default()
    });
    open_dialog(app);
}

/// Whether a platform file error belongs to the archive being prepared (or cancelled).
pub(crate) fn owns_pending_error(app: &PaperCraftApp) -> bool {
    app.notebook_import_discard
        || (app.notebook_import_job.is_none()
            && app
                .view
                .notebook_import
                .as_ref()
                .is_some_and(|v| v.running && v.preparing))
}

/// Reports a failure while the archive was being copied into app storage.
pub(crate) fn fail_preparing(app: &mut PaperCraftApp, message: String) {
    if std::mem::take(&mut app.notebook_import_discard) {
        return;
    }
    let message = message
        .strip_prefix("Error: ")
        .unwrap_or(&message)
        .to_string();
    let _ = finish(app, Err(message));
}

fn display_name(picked: &PickedOpenFile) -> String {
    match picked {
        PickedOpenFile::Path(path) => path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Imported notebook")
            .to_string(),
        PickedOpenFile::Bytes { name, .. } => name.clone(),
    }
}

/// Starts importing `picked`. Returns `false` when the import could not start.
pub(crate) fn start(app: &mut PaperCraftApp, picked: PickedOpenFile) -> bool {
    if app.notebook_import_job.is_some() {
        app.session.last_export_status =
            Some("Another notebook import is still running.".to_string());
        return false;
    }
    if std::mem::take(&mut app.notebook_import_discard) {
        // The user cancelled while the file was still being copied.
        if let PickedOpenFile::Path(path) = &picked {
            remove_staged(path);
        }
        return true;
    }
    let source_name = display_name(&picked);
    app.view.notebook_import = Some(NotebookImportView {
        source_name: source_name.clone(),
        running: true,
        ..NotebookImportView::default()
    });
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(ctx) = app.last_ctx.clone() {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let name = source_name.clone();
        let spawned = std::thread::Builder::new()
            .name("papercraft-notebook-import".to_string())
            .spawn(move || {
                let result = run_worker(picked, &name, &worker_cancel, &mut |message| {
                    let _ = tx.send(message);
                    ctx.request_repaint();
                });
                let _ = tx.send(WorkerMessage::Finished(result));
                ctx.request_repaint();
            });
        if spawned.is_ok() {
            app.notebook_import_job = Some(NotebookImportJob::Thread { rx, cancel });
            open_dialog(app);
            return true;
        }
        let _ = finish(app, Err("Could not start the notebook import.".to_string()));
        return false;
    }
    let bytes = match picked {
        PickedOpenFile::Bytes { bytes, .. } => bytes,
        #[cfg(not(target_arch = "wasm32"))]
        PickedOpenFile::Path(path) => match read_staged(&path) {
            Ok(bytes) => bytes,
            Err(err) => {
                let _ = finish(app, Err(format!("Could not read the file: {err}")));
                return false;
            }
        },
        #[cfg(target_arch = "wasm32")]
        PickedOpenFile::Path(_) => {
            let _ = finish(app, Err("This file cannot be opened here.".to_string()));
            return false;
        }
    };
    let mut job = match ArchiveImport::open(bytes, Some(&source_name)) {
        Ok(job) => job,
        Err(err) => {
            let _ = finish(app, Err(err));
            return false;
        }
    };
    if cfg!(target_arch = "wasm32") {
        app.notebook_import_job = Some(NotebookImportJob::Inline(Box::new(job)));
        open_dialog(app);
        return true;
    }
    // Headless sessions (no frame yet) import synchronously.
    while !job.step() {}
    finish(app, Ok(job.finish()))
}

#[cfg(not(target_arch = "wasm32"))]
fn run_worker(
    picked: PickedOpenFile,
    name: &str,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(WorkerMessage),
) -> Result<PreparedArchiveImport, String> {
    let bytes = match picked {
        PickedOpenFile::Bytes { bytes, .. } => bytes,
        PickedOpenFile::Path(path) => {
            let _staged = StagedCopy(&path);
            read_with_progress(&path, cancel, progress)?
        }
    };
    let mut job = ArchiveImport::open(bytes, Some(name))?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.to_string());
        }
        progress(WorkerMessage::Progress {
            done: job.completed(),
            total: job.total(),
            current: job.current_title().unwrap_or_default().to_string(),
        });
        if job.step() {
            break;
        }
    }
    progress(WorkerMessage::Progress {
        done: job.completed(),
        total: job.total(),
        current: String::new(),
    });
    Ok(job.finish())
}

/// Reads a file in chunks so large archives show progress and can be cancelled.
#[cfg(not(target_arch = "wasm32"))]
fn read_with_progress(
    path: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(WorkerMessage),
) -> Result<Vec<u8>, String> {
    use std::io::Read;

    const CHUNK: usize = 4 << 20;
    const TOO_LARGE: &str = "This file is larger than the 1 GB import limit.";
    let limit = papercraft_engine::MAX_FOLDER_ARCHIVE_BYTES as u64;
    let unreadable = |err: std::io::Error| format!("Could not read the file: {err}");
    let mut file = std::fs::File::open(path).map_err(unreadable)?;
    let total = file.metadata().map_err(unreadable)?.len();
    if total > limit {
        return Err(TOO_LARGE.to_string());
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(usize::try_from(total).unwrap_or(0))
        .map_err(|_| "There is not enough memory to read this file.".to_string())?;
    let mut chunk = vec![0_u8; CHUNK];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.to_string());
        }
        let n = file.read(&mut chunk).map_err(unreadable)?;
        if n == 0 {
            break;
        }
        if (bytes.len() + n) as u64 > limit {
            return Err(TOO_LARGE.to_string());
        }
        bytes.extend_from_slice(&chunk[..n]);
        progress(WorkerMessage::Reading {
            done: bytes.len() as u64,
            total: total.max(bytes.len() as u64),
        });
    }
    Ok(bytes)
}

const CANCELLED: &str = "Import cancelled. Nothing was added to your library.";

fn open_dialog(app: &mut PaperCraftApp) {
    if app.view.active_modal.is_none() {
        modal::open(app, ActiveModal::NotebookImport);
    }
}

/// Requests cancellation of the running import.
pub(crate) fn cancel(app: &mut PaperCraftApp) {
    match app.notebook_import_job.as_ref() {
        #[cfg(not(target_arch = "wasm32"))]
        Some(NotebookImportJob::Thread { cancel, .. }) => {
            cancel.store(true, Ordering::Relaxed);
            if let Some(view) = app.view.notebook_import.as_mut() {
                view.cancelling = true;
            }
        }
        Some(NotebookImportJob::Inline(_)) => {
            app.notebook_import_job = None;
            let _ = finish(app, Err(CANCELLED.to_string()));
        }
        None if owns_pending_error(app) => {
            // The platform is still copying the file; drop it when it arrives.
            app.notebook_import_discard = true;
            let _ = finish(app, Err(CANCELLED.to_string()));
        }
        None => {}
    }
}

/// Advances the running import; call once per frame.
pub(crate) fn poll(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let Some(job) = app.notebook_import_job.take() else {
        return;
    };
    match job {
        #[cfg(not(target_arch = "wasm32"))]
        NotebookImportJob::Thread { rx, cancel } => {
            let mut finished = None;
            let mut disconnected = false;
            loop {
                match rx.try_recv() {
                    Ok(WorkerMessage::Reading { done, total }) => {
                        if let Some(view) = app.view.notebook_import.as_mut() {
                            view.bytes_done = done;
                            view.bytes_total = total;
                        }
                    }
                    Ok(WorkerMessage::Progress {
                        done,
                        total,
                        current,
                    }) => {
                        if let Some(view) = app.view.notebook_import.as_mut() {
                            view.done = done;
                            view.total = total;
                            view.current = current;
                        }
                    }
                    Ok(WorkerMessage::Finished(result)) => {
                        finished = Some(result);
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            match finished {
                Some(result) => {
                    let _ = finish(app, result);
                }
                None if disconnected => {
                    let _ = finish(
                        app,
                        Err("The notebook import stopped unexpectedly.".to_string()),
                    );
                }
                None => {
                    app.notebook_import_job = Some(NotebookImportJob::Thread { rx, cancel });
                    ctx.request_repaint_after(std::time::Duration::from_millis(80));
                }
            }
        }
        NotebookImportJob::Inline(mut job) => {
            // One notebook per frame keeps the browser responsive and the progress visible.
            if let Some(view) = app.view.notebook_import.as_mut() {
                view.done = job.completed();
                view.total = job.total();
                view.current = job.current_title().unwrap_or_default().to_string();
            }
            if job.step() {
                let _ = finish(app, Ok(job.finish()));
            } else {
                app.notebook_import_job = Some(NotebookImportJob::Inline(job));
            }
            ctx.request_repaint();
        }
    }
}

fn finish(app: &mut PaperCraftApp, result: Result<PreparedArchiveImport, String>) -> bool {
    app.notebook_import_job = None;
    let outcome = result.and_then(|prepared| {
        app.session
            .apply_archive_import(prepared, false)
            .map_err(|err| match err {
                papercraft_engine::EngineError::InvalidParams { reason, .. } => reason,
                other => other.to_string(),
            })
    });
    let view = app
        .view
        .notebook_import
        .get_or_insert_with(NotebookImportView::default);
    view.running = false;
    view.cancelling = false;
    view.preparing = false;
    let succeeded = outcome.is_ok();
    let show_dialog = match outcome {
        Ok(report) => {
            // Write the new notebooks with the background autosave on the next frame.
            app.view.last_autosave_s = -10.0;
            let show = report.folder_export || !report.unsupported.is_empty();
            if report.folder_export {
                app.view.screen = AppScreen::Home;
                let scope = report.top_folder.clone().map_or(
                    crate::library_folders::LibraryScope::All,
                    crate::library_folders::LibraryScope::Folder,
                );
                crate::library_folders::set_scope(app, scope);
            } else {
                crate::sync_view_to_active_notebook(app);
                app.view.inspector_open = false;
                app.view.screen = AppScreen::Editor;
                crate::tab_strip::sync_open_tabs(app);
            }
            if let Some(view) = app.view.notebook_import.as_mut() {
                view.report = Some(report);
            }
            show
        }
        Err(err) => {
            app.session.last_export_status = Some(err.clone());
            view.error = Some(err);
            true
        }
    };
    if !show_dialog {
        app.view.notebook_import = None;
        if app.view.active_modal == Some(ActiveModal::NotebookImport) {
            modal::close(app);
        }
    } else if app.view.active_modal.is_none() {
        modal::open(app, ActiveModal::NotebookImport);
    }
    succeeded
}

fn row(ui: &mut egui::Ui, icon: Icon, text: &str, t: &Tokens) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
        paint_icon(ui.painter(), rect, icon, t.text_muted);
        ui.add(egui::Label::new(RichText::new(text).size(12.0).color(t.text)).wrap());
    });
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Read,
    Convert,
    Add,
}

impl Stage {
    fn index(self) -> usize {
        match self {
            Self::Read => 0,
            Self::Convert => 1,
            Self::Add => 2,
        }
    }
}

/// What the progress panel shows for the current state of an import.
#[derive(Clone, Debug, PartialEq)]
struct ProgressState {
    stage: Stage,
    /// Overall progress, or `None` while the size of the work is unknown.
    fraction: Option<f32>,
    status: String,
    detail: Option<String>,
}

/// Share of the overall bar used by reading the file; converting fills most of the rest.
const READ_SHARE: f32 = 0.12;
const CONVERT_SHARE: f32 = 0.84;

fn format_size(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let mb = bytes as f64 / MB;
    if mb >= 100.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{mb:.1} MB")
    }
}

fn progress_state(view: &NotebookImportView) -> ProgressState {
    let ratio = |done: f64, total: f64| -> f32 {
        if total > 0.0 {
            clamp01((done / total) as f32)
        } else {
            0.0
        }
    };
    let converting = view.total > 0 && !(view.current.is_empty() && view.done >= view.total);
    let mut state = if view.preparing {
        ProgressState {
            stage: Stage::Read,
            fraction: None,
            status: "Copying the file into PaperCraft...".to_string(),
            detail: None,
        }
    } else if view.total == 0 {
        if view.bytes_total > 0 {
            ProgressState {
                stage: Stage::Read,
                fraction: Some(READ_SHARE * ratio(view.bytes_done as f64, view.bytes_total as f64)),
                status: format!(
                    "Reading {} of {}",
                    format_size(view.bytes_done),
                    format_size(view.bytes_total)
                ),
                detail: None,
            }
        } else {
            ProgressState {
                stage: Stage::Read,
                fraction: None,
                status: "Reading the file...".to_string(),
                detail: None,
            }
        }
    } else if converting {
        ProgressState {
            stage: Stage::Convert,
            fraction: Some(READ_SHARE + CONVERT_SHARE * ratio(view.done as f64, view.total as f64)),
            status: format!(
                "Converting notebook {} of {}",
                (view.done + 1).min(view.total),
                view.total
            ),
            detail: (!view.current.is_empty()).then(|| view.current.clone()),
        }
    } else {
        ProgressState {
            stage: Stage::Add,
            fraction: Some(READ_SHARE + CONVERT_SHARE),
            status: "Adding notebooks to your library...".to_string(),
            detail: None,
        }
    };
    if view.cancelling {
        state.status = "Cancelling after the current notebook...".to_string();
        state.detail = None;
    }
    state
}

/// Draws a circular arc from `a0` to `a1` (radians) with rounded ends.
fn paint_arc(
    painter: &egui::Painter,
    c: Pos2,
    r: f32,
    a0: f32,
    a1: f32,
    width: f32,
    color: Color32,
) {
    let sweep = a1 - a0;
    if !sweep.is_finite() || sweep.abs() < 1e-3 {
        return;
    }
    let steps = ((sweep.abs() / 0.07).ceil() as usize).clamp(2, 128);
    let points: Vec<Pos2> = (0..=steps)
        .map(|i| c + Vec2::angled(a0 + sweep * i as f32 / steps as f32) * r)
        .collect();
    if let (Some(first), Some(last)) = (points.first().copied(), points.last().copied()) {
        painter.add(egui::Shape::line(points, Stroke::new(width, color)));
        painter.circle_filled(first, width * 0.5, color);
        painter.circle_filled(last, width * 0.5, color);
    }
}

/// Animated emblem: a breathing halo, a progress ring with a glowing head, orbiting
/// sparks, and the icon of the current stage gently floating in the middle.
fn paint_emblem(ui: &mut egui::Ui, stage: Stage, fraction: Option<f32>, t: &Tokens, time: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 128.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let c = rect.center();
    let r = 42.0;
    let breath = 0.5 + 0.5 * (time * 2.1).sin();
    painter.circle_filled(
        c,
        r + 10.0 + 6.0 * breath,
        t.accent_soft.gamma_multiply(0.25 + 0.35 * (1.0 - breath)),
    );
    painter.circle_filled(c, r - 6.0, t.accent_soft);
    painter.circle_stroke(c, r + 2.0, Stroke::new(5.0, t.border.gamma_multiply(0.55)));
    let top = -PI / 2.0;
    match fraction {
        Some(f) => {
            let end = top + TAU * clamp01(f);
            paint_arc(&painter, c, r + 2.0, top, end, 5.0, t.accent);
            let head = c + Vec2::angled(end) * (r + 2.0);
            painter.circle_filled(head, 7.0 + 2.0 * breath, t.accent.gamma_multiply(0.18));
            painter.circle_filled(head, 4.0, t.accent);
        }
        None => {
            let start = time * 3.4;
            let len = 1.2 + 0.7 * (time * 1.7).sin();
            paint_arc(&painter, c, r + 2.0, start, start + len, 5.0, t.accent);
        }
    }
    for i in 0..3 {
        let k = i as f32;
        let angle = time * (0.8 + 0.3 * k) + k * TAU / 3.0;
        let orbit = r + 17.0 + 3.0 * (time * 1.3 + k).sin();
        painter.circle_filled(
            c + Vec2::angled(angle) * orbit,
            2.6 - 0.5 * k,
            t.accent.gamma_multiply(0.6 - 0.15 * k),
        );
    }
    let icon = match stage {
        Stage::Read => Icon::Download,
        Stage::Convert => Icon::Notebook,
        Stage::Add => Icon::FolderPlus,
    };
    let float = ((time * 2.4).sin() * 2.0).round();
    let icon_rect = Rect::from_center_size(c + Vec2::new(0.0, float), Vec2::splat(32.0));
    paint_icon(&painter, icon_rect, icon, t.accent);
}

/// Three-step tracker: Read file, Convert, Add to library.
fn paint_steps(ui: &mut egui::Ui, stage: Stage, t: &Tokens, time: f32) {
    const LABELS: [&str; 3] = ["Read file", "Convert", "Add to library"];
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 42.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let margin = 44.0_f32.min(rect.width() * 0.2);
    let span = (rect.width() - 2.0 * margin).max(1.0);
    let y = rect.top() + 11.0;
    let x = |i: usize| rect.left() + margin + span * i as f32 / 2.0;
    let active = stage.index();
    let dot = 9.0;
    for i in 0..2 {
        let color = if i < active { t.accent } else { t.border };
        painter.line_segment(
            [
                Pos2::new(x(i) + dot + 4.0, y),
                Pos2::new(x(i + 1) - dot - 4.0, y),
            ],
            Stroke::new(2.0, color),
        );
    }
    let pulse = 0.5 + 0.5 * (time * 3.0).sin();
    for (i, label) in LABELS.iter().enumerate() {
        let center = Pos2::new(x(i), y);
        let label_color = if i <= active { t.text } else { t.text_muted };
        if i < active {
            painter.circle_filled(center, dot, t.accent);
            paint_icon(
                &painter,
                Rect::from_center_size(center, Vec2::splat(12.0)),
                Icon::Check,
                Color32::WHITE,
            );
        } else if i == active {
            painter.circle_filled(center, dot + 3.0 * pulse, t.accent_soft);
            painter.circle_stroke(center, dot, Stroke::new(2.0, t.accent));
            painter.circle_filled(center, 3.0 + 1.5 * pulse, t.accent);
        } else {
            painter.circle_stroke(center, dot, Stroke::new(1.5, t.border));
        }
        painter.text(
            Pos2::new(center.x, y + dot + 6.0),
            egui::Align2::CENTER_TOP,
            *label,
            egui::FontId::proportional(11.0),
            label_color,
        );
    }
}

/// Rounded progress bar with a travelling shine, or a sliding segment when indeterminate.
fn paint_bar(ui: &mut egui::Ui, fraction: Option<f32>, t: &Tokens, time: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 8.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let radius = 4.0;
    painter.rect_filled(rect, radius, t.border.gamma_multiply(0.5));
    match fraction {
        Some(f) => {
            let mut fill = rect;
            fill.set_width(rect.width() * clamp01(f));
            if fill.width() < 1.0 {
                return;
            }
            painter.rect_filled(fill, radius, t.accent);
            let band = 56.0;
            let x = fill.left() - band + (time * 0.7).fract() * (fill.width() + band);
            let shine =
                Rect::from_min_max(Pos2::new(x, fill.top()), Pos2::new(x + band, fill.bottom()))
                    .intersect(fill);
            if shine.width() > 0.0 {
                painter.rect_filled(shine, radius, lerp_color(t.accent, Color32::WHITE, 0.35));
            }
        }
        None => {
            let seg = rect.width() * 0.28;
            let p = ease_out_cubic((time * 0.75).fract());
            let left = rect.left() - seg + (rect.width() + seg) * p;
            let segment = Rect::from_min_max(
                Pos2::new(left, rect.top()),
                Pos2::new(left + seg, rect.bottom()),
            )
            .intersect(rect);
            if segment.width() > 0.0 {
                painter.rect_filled(segment, radius, t.accent);
            }
        }
    }
}

/// Animated progress panel shown while an import runs.
fn render_progress(ui: &mut egui::Ui, view: &NotebookImportView, t: &Tokens) {
    let state = progress_state(view);
    let time = (ui.input(|i| i.time) % 3600.0) as f32;
    let shown = state.fraction.map(|f| {
        ui.ctx().animate_value_with_time(
            egui::Id::unique(("notebook-import-progress", view.source_name.as_str())),
            f,
            0.45,
        )
    });
    paint_emblem(ui, state.stage, shown, t, time);
    ui.vertical_centered(|ui| {
        ui.add(
            egui::Label::new(
                RichText::new(&view.source_name)
                    .size(14.0)
                    .strong()
                    .color(t.text),
            )
            .truncate(),
        );
    });
    ui.add_space(12.0);
    paint_steps(ui, state.stage, t, time);
    ui.add_space(10.0);
    paint_bar(ui, shown, t, time);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(&state.status).size(12.0).color(t.text_muted));
        if let Some(f) = shown {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{:.0}%", f * 100.0))
                        .size(12.0)
                        .strong()
                        .color(t.text),
                );
            });
        }
    });
    if let Some(detail) = &state.detail {
        ui.add(egui::Label::new(RichText::new(detail).size(12.0).color(t.text)).truncate());
    }
    ui.add_space(6.0);
    ui.label(
        RichText::new(
            "Everything is converted on this device. You can close this window; the import continues.",
        )
        .size(11.0)
        .color(t.text_muted),
    );
    ui.ctx().request_repaint();
}

/// Renders progress while importing, then the import summary.
pub(crate) fn render_body(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let Some(view) = app.view.notebook_import.clone() else {
        ui.label(
            RichText::new("No import is running.")
                .size(12.0)
                .color(t.text_muted),
        );
        return false;
    };
    if view.running {
        render_progress(ui, &view, t);
        return false;
    }
    if view.error.is_none() && view.report.is_some() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
            paint_icon(ui.painter(), rect, Icon::CheckCircle, t.accent);
            ui.label(
                RichText::new("Import complete")
                    .size(15.0)
                    .strong()
                    .color(t.text),
            );
        });
        ui.add_space(2.0);
        ui.label(
            RichText::new(&view.source_name)
                .size(12.0)
                .color(t.text_muted),
        );
    } else {
        ui.label(
            RichText::new(&view.source_name)
                .size(13.0)
                .strong()
                .color(t.text),
        );
    }
    ui.add_space(8.0);
    if let Some(err) = &view.error {
        row(ui, Icon::AlertCircle, err, t);
        return false;
    }
    let Some(report) = &view.report else {
        return false;
    };
    if report.folder_export {
        row(
            ui,
            Icon::Folder,
            &format!(
                "{} created",
                plural(report.folders_created, "folder", "folders")
            ),
            t,
        );
    }
    row(
        ui,
        Icon::Notebook,
        &format!(
            "{} imported",
            plural(report.notebooks_imported, "notebook", "notebooks")
        ),
        t,
    );
    row(
        ui,
        Icon::Paper,
        &format!(
            "{} imported",
            plural(report.pages_imported, "page", "pages")
        ),
        t,
    );
    if report.ignored_files > 0 {
        row(
            ui,
            Icon::Info,
            &format!(
                "{} that {} not notebooks {} skipped",
                plural(report.ignored_files, "file", "files"),
                if report.ignored_files == 1 {
                    "is"
                } else {
                    "are"
                },
                if report.ignored_files == 1 {
                    "was"
                } else {
                    "were"
                },
            ),
            t,
        );
    }
    let list = |ui: &mut egui::Ui, heading: &str, items: &[(String, String)]| {
        if items.is_empty() {
            return;
        }
        ui.add_space(10.0);
        ui.label(RichText::new(heading).size(12.0).strong().color(t.text));
        ui.add_space(2.0);
        egui::ScrollArea::vertical()
            .id_salt(heading)
            .max_height(140.0)
            .show(ui, |ui| {
                for (notebook, message) in items {
                    row(ui, Icon::AlertCircle, &format!("{notebook}: {message}"), t);
                }
            });
    };
    list(ui, "Not imported", &report.failed);
    list(ui, "Imported with limitations", &report.unsupported);
    if !report.unsupported.is_empty() || !report.failed.is_empty() {
        ui.add_space(6.0);
        ui.label(
            RichText::new("Keep the original file in case you need the missing content later.")
                .size(11.0)
                .color(t.text_muted),
        );
    }
    false
}

/// Renders Cancel while importing and Done afterwards.
pub(crate) fn render_footer(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let running = app.view.notebook_import.as_ref().is_some_and(|v| v.running);
    let cancelling = app
        .view
        .notebook_import
        .as_ref()
        .is_some_and(|v| v.cancelling);
    let mut close = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if running {
                if secondary_action_button(ui, "Cancel Import", !cancelling, t).clicked() {
                    cancel(app);
                }
            } else if primary_action_button(ui, "Done", true, t).clicked() {
                close = true;
                app.view.notebook_import = None;
            }
        });
    });
    close
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn progress_moves_through_read_convert_and_add_stages() {
        let mut view = NotebookImportView {
            source_name: "Uni.zip".into(),
            running: true,
            preparing: true,
            ..NotebookImportView::default()
        };
        let state = progress_state(&view);
        assert_eq!((state.stage, state.fraction), (Stage::Read, None));

        view.preparing = false;
        view.bytes_done = 50 << 20;
        view.bytes_total = 200 << 20;
        let state = progress_state(&view);
        assert_eq!(state.stage, Stage::Read);
        assert_eq!(state.status, "Reading 50.0 MB of 200 MB");
        let read = state.fraction.unwrap();
        assert!(read > 0.0 && read < READ_SHARE);

        view.total = 4;
        view.done = 1;
        view.current = "Skript".into();
        let state = progress_state(&view);
        assert_eq!(state.stage, Stage::Convert);
        assert_eq!(state.status, "Converting notebook 2 of 4");
        assert_eq!(state.detail.as_deref(), Some("Skript"));
        assert!(state.fraction.unwrap() > read);

        view.done = 4;
        view.current.clear();
        let state = progress_state(&view);
        assert_eq!(state.stage, Stage::Add);

        view.cancelling = true;
        assert!(progress_state(&view).status.starts_with("Cancelling"));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn staged_copies_are_removed_after_reading_and_other_files_are_kept() {
        let base = std::env::temp_dir().join(format!(
            "papercraft-staged-test-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(base.clone());
        let staged_dir = base.join(STAGED_IMPORT_DIR).join("123");
        std::fs::create_dir_all(&staged_dir).unwrap();
        let staged = staged_dir.join("Uni.zip");
        std::fs::write(&staged, folder_export()).unwrap();
        let own = base.join("Mine.zip");
        std::fs::write(&own, folder_export()).unwrap();

        let cancel = AtomicBool::new(false);
        let mut reads = 0;
        let prepared = run_worker(
            PickedOpenFile::Path(staged.clone()),
            "Uni.zip",
            &cancel,
            &mut |message| {
                if matches!(message, WorkerMessage::Reading { .. }) {
                    reads += 1;
                }
            },
        )
        .unwrap();
        assert!(reads > 0);
        assert_eq!(prepared.report().failed.len(), 1);
        assert!(
            !staged_dir.exists(),
            "staged copy must be deleted once read"
        );

        run_worker(
            PickedOpenFile::Path(own.clone()),
            "Mine.zip",
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        assert!(
            own.exists(),
            "files outside the staging folder are never deleted"
        );
    }

    #[test]
    fn cancelling_while_the_file_is_still_copying_discards_it() {
        let mut app = PaperCraftApp::new(
            papercraft_engine::Session::default(),
            crate::PlatformHooks::default(),
        );
        preparing(&mut app, "Uni.zip".into());
        assert!(owns_pending_error(&app));
        cancel(&mut app);
        assert!(app.notebook_import_discard);
        assert!(
            app.view
                .notebook_import
                .as_ref()
                .is_some_and(|v| !v.running)
        );
        let before = app.session.notebooks.len();
        assert!(start(
            &mut app,
            PickedOpenFile::Bytes {
                name: "Uni.zip".into(),
                bytes: folder_export(),
            }
        ));
        assert!(!app.notebook_import_discard);
        assert_eq!(app.session.notebooks.len(), before);

        preparing(&mut app, "Big.zip".into());
        fail_preparing(&mut app, "Error: File exceeds 1 GB limit".into());
        let view = app.view.notebook_import.as_ref().unwrap();
        assert!(!view.running);
        assert_eq!(view.error.as_deref(), Some("File exceeds 1 GB limit"));
    }

    fn folder_export() -> Vec<u8> {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(".goodnotesmeta", options).unwrap();
        zip.write_all(br#"{"items":[{"path":"Kurs","color":"blue"},{"path":"Kurs/Leer"}]}"#)
            .unwrap();
        zip.start_file("Kurs/Kaputt.goodnotes", options).unwrap();
        zip.write_all(b"PK\x03\x04broken").unwrap();
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn folder_import_opens_the_folder_and_summarizes_failures() {
        let mut app = PaperCraftApp::new(
            papercraft_engine::Session::default(),
            crate::PlatformHooks::default(),
        );
        let before = app.session.notebooks.len();
        assert!(start(
            &mut app,
            PickedOpenFile::Bytes {
                name: "Kurs.zip".into(),
                bytes: folder_export(),
            },
        ));
        assert!(app.notebook_import_job.is_none());
        assert_eq!(app.view.active_modal, Some(ActiveModal::NotebookImport));
        let view = app.view.notebook_import.clone().unwrap();
        assert!(!view.running);
        let report = view.report.unwrap();
        assert_eq!(report.folders_created, 2);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(app.session.notebooks.len(), before);
        assert_eq!(app.view.screen, AppScreen::Home);
        assert_eq!(app.view.library_folder_filter.as_deref(), Some("Kurs"));
        assert!(app.session.prefs.folder_color("Kurs").is_some());
    }

    #[test]
    fn unrelated_zip_shows_an_error_and_keeps_the_library() {
        let mut app = PaperCraftApp::new(
            papercraft_engine::Session::default(),
            crate::PlatformHooks::default(),
        );
        let before = app.session.notebooks.len();
        assert!(!start(
            &mut app,
            PickedOpenFile::Bytes {
                name: "x.zip".into(),
                bytes: b"PK\x03\x04".to_vec(),
            },
        ));
        assert_eq!(app.session.notebooks.len(), before);
        assert!(app.view.notebook_import.unwrap().error.is_some());
    }

    #[test]
    fn recognizes_notebook_archives_by_extension_or_signature() {
        assert!(is_notebook_archive(&PickedOpenFile::Path(
            "a/Notes.goodnotes".into()
        )));
        assert!(is_notebook_archive(&PickedOpenFile::Path(
            "Folder.ZIP".into()
        )));
        assert!(!is_notebook_archive(&PickedOpenFile::Path(
            "Notes.pcraft".into()
        )));
        assert!(is_notebook_archive(&PickedOpenFile::Bytes {
            name: "x".into(),
            bytes: b"PK\x03\x04rest".to_vec(),
        }));
        assert!(!is_notebook_archive(&PickedOpenFile::Bytes {
            name: "x.pcraft".into(),
            bytes: b"{}".to_vec(),
        }));
    }
}
