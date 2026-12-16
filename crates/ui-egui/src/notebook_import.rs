//! Background import of zipped ink notebooks and exported notebook folders.
//!
//! Desktop and Android convert notebooks on a worker thread; the Web app converts one
//! notebook per frame. Either way the library only changes once every notebook has been
//! converted, so cancelling never leaves a half-imported folder behind.

use egui::{RichText, Sense, Vec2};
use papercraft_engine::{ArchiveImport, ArchiveImportReport, PreparedArchiveImport};

use crate::icons::{Icon, paint_icon};
use crate::modal::{self, ActiveModal, primary_action_button, secondary_action_button};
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
    pub report: Option<ArchiveImportReport>,
    pub error: Option<String>,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) enum WorkerMessage {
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
                let result = run_worker(picked, &name, &worker_cancel, |done, total, current| {
                    let _ = tx.send(WorkerMessage::Progress {
                        done,
                        total,
                        current,
                    });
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
        PickedOpenFile::Path(path) => match std::fs::read(&path) {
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
    mut progress: impl FnMut(usize, usize, String),
) -> Result<PreparedArchiveImport, String> {
    let bytes = match picked {
        PickedOpenFile::Bytes { bytes, .. } => bytes,
        PickedOpenFile::Path(path) => {
            let size = std::fs::metadata(&path)
                .map_err(|err| format!("Could not read the file: {err}"))?
                .len();
            if size > papercraft_engine::MAX_FOLDER_ARCHIVE_BYTES as u64 {
                return Err("This file is larger than the 1 GB import limit.".to_string());
            }
            std::fs::read(&path).map_err(|err| format!("Could not read the file: {err}"))?
        }
    };
    let mut job = ArchiveImport::open(bytes, Some(name))?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.to_string());
        }
        progress(
            job.completed(),
            job.total(),
            job.current_title().unwrap_or_default().to_string(),
        );
        if job.step() {
            break;
        }
    }
    progress(job.completed(), job.total(), String::new());
    Ok(job.finish())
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
    ui.label(
        RichText::new(&view.source_name)
            .size(13.0)
            .strong()
            .color(t.text),
    );
    ui.add_space(8.0);
    if view.running {
        let fraction = if view.total == 0 {
            0.0
        } else {
            view.done as f32 / view.total as f32
        };
        ui.add(
            egui::ProgressBar::new(fraction)
                .fill(t.accent)
                .desired_height(8.0),
        );
        ui.add_space(6.0);
        let status = if view.cancelling {
            "Cancelling after the current notebook...".to_string()
        } else if view.total == 0 {
            "Reading the file...".to_string()
        } else if view.current.is_empty() {
            "Adding notebooks to your library...".to_string()
        } else {
            format!(
                "Converting notebook {} of {}: {}",
                (view.done + 1).min(view.total),
                view.total,
                view.current
            )
        };
        ui.label(RichText::new(status).size(12.0).color(t.text_muted));
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Everything is converted on this device. You can close this window; the import continues.",
            )
            .size(11.0)
            .color(t.text_muted),
        );
        return false;
    }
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
