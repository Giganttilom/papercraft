//! Android `GameActivity` host library (`cdylib` + cross-platform unit-tested helpers).

#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use papercraft_tablet::Sample;
use papercraft_tablet::android_ime::AndroidTextEditEvent;
use papercraft_tablet::android_motion::{
    AndroidFileEvent, AndroidInsets, AndroidPointerKind, AndroidStylusPointEvent,
    AndroidTouchClass, AndroidTouchPhase, AndroidTouchTransition,
};
use papercraft_ui_egui::stylus::{
    PenSample, PlatformStylusPointEvent, PlatformTouchClass, PlatformTouchTransition,
    PlatformTouchTransitionKind, PointerDeviceKind,
};
use papercraft_ui_egui::{
    AsyncFileEvent, FileDialogKind, PickedOpenFile, PlatformTextEditEvent, SafeAreaInsets,
};

const MAX_DIAGNOSTIC_LOG_BYTES: u64 = 256 * 1024;

/// Resolves the app-private local library folder under Android `internal_data_path`.
#[must_use]
pub fn android_storage_dir(internal_data_path: Option<&Path>) -> Option<PathBuf> {
    internal_data_path.map(|base| base.join("library"))
}

/// Returns comma-separated MIME filters accepted by Android Storage Access Framework `OpenDocument`.
#[must_use]
pub fn mime_types_for_dialog_kind(kind: FileDialogKind) -> &'static str {
    match kind {
        FileDialogKind::Pdf => "application/pdf",
        FileDialogKind::Png => "image/png",
        FileDialogKind::Svg => "image/svg+xml",
        FileDialogKind::Pcraft | FileDialogKind::Package | FileDialogKind::StickerPack => {
            "application/octet-stream,*/*"
        }
    }
}

/// Returns the canonical MIME type for Android Storage Access Framework `CreateDocument`.
#[must_use]
pub fn mime_type_for_save_kind(kind: FileDialogKind) -> &'static str {
    match kind {
        FileDialogKind::Pdf => "application/pdf",
        FileDialogKind::Png => "image/png",
        FileDialogKind::Svg => "image/svg+xml",
        FileDialogKind::Pcraft | FileDialogKind::Package | FileDialogKind::StickerPack => {
            "application/octet-stream"
        }
    }
}

/// Sanitizes suggested export filenames and ensures the requested extension is present.
#[must_use]
pub fn sanitize_android_filename(name: &str, ext: &str) -> String {
    let base_raw = Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(name)
        .trim();
    let cleaned: String = base_raw
        .chars()
        .map(|ch| {
            if ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c: char| c.is_whitespace() || c == '.');
    let clean_ext = ext.trim().trim_start_matches('.');
    let stem = if trimmed.is_empty() {
        "Quick_Notes"
    } else {
        trimmed
    };
    if clean_ext.is_empty()
        || stem
            .to_ascii_lowercase()
            .ends_with(&format!(".{}", clean_ext.to_ascii_lowercase()))
    {
        stem.to_string()
    } else {
        format!("{stem}.{clean_ext}")
    }
}

/// Sanitizes document titles passed to Android `PrintManager` print jobs.
#[must_use]
pub fn sanitize_android_print_job_name(title: &str) -> String {
    let mut out = String::new();
    let mut last_was_space = false;
    for ch in title.chars() {
        if out.chars().count() >= 128 {
            break;
        }
        if ch.is_control() || ch.is_whitespace() {
            if !out.is_empty() && !last_was_space {
                out.push(' ');
                last_was_space = true;
            }
        } else {
            out.push(ch);
            last_was_space = false;
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        "PaperCraft Notebook".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Validates external URLs before dispatching an Android `ACTION_VIEW` browser Intent.
#[must_use]
pub fn is_safe_external_url(url: &str) -> bool {
    let trimmed = url.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 2048
        && !trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
        && (trimmed.starts_with("https://")
            || trimmed.starts_with("http://")
            || trimmed.starts_with("mailto:"))
}

#[must_use]
pub fn map_android_insets(insets: AndroidInsets) -> SafeAreaInsets {
    SafeAreaInsets {
        top: insets.top,
        bottom: insets.bottom,
        left: insets.left,
        right: insets.right,
        ime_bottom: insets.ime_bottom,
    }
    .sanitized()
}

/// Returns `true` when Android reports a compact smartphone width (`smallestScreenWidthDp < 600`).
#[must_use]
pub fn is_compact_phone_dp(smallest_screen_width_dp: u32) -> bool {
    papercraft_tablet::android_motion::is_compact_phone_width_dp(smallest_screen_width_dp)
}

#[must_use]
pub fn map_pointer_kind(kind: AndroidPointerKind) -> PointerDeviceKind {
    match kind {
        AndroidPointerKind::Unknown => PointerDeviceKind::Unknown,
        AndroidPointerKind::Mouse => PointerDeviceKind::Mouse,
        AndroidPointerKind::Pen => PointerDeviceKind::Pen,
        AndroidPointerKind::Touch => PointerDeviceKind::Touch,
    }
}

#[must_use]
pub fn map_tablet_sample(s: Sample) -> PenSample {
    PenSample {
        pressure: s.pressure,
        tilt_x: s.tilt_x,
        tilt_y: s.tilt_y,
        rotation: s.rotation,
        eraser: s.eraser,
        barrel: s.barrel,
        barrel_secondary: s.barrel_secondary,
        time_ms: s.time_ms,
    }
}

#[must_use]
pub fn map_file_event(ev: AndroidFileEvent) -> AsyncFileEvent {
    match ev {
        AndroidFileEvent::Opened { name, bytes } => {
            AsyncFileEvent::Opened(PickedOpenFile::Bytes { name, bytes })
        }
        AndroidFileEvent::ExternalOpened { name, bytes } => {
            AsyncFileEvent::OpenedExternal(PickedOpenFile::Bytes { name, bytes })
        }
        AndroidFileEvent::Preparing { name } => AsyncFileEvent::Preparing { name },
        AndroidFileEvent::OpenedPath {
            path,
            external: false,
        } => AsyncFileEvent::Opened(PickedOpenFile::Path(path)),
        AndroidFileEvent::OpenedPath {
            path,
            external: true,
        } => AsyncFileEvent::OpenedExternal(PickedOpenFile::Path(path)),
        AndroidFileEvent::Saved { message } => AsyncFileEvent::Saved { message },
        AndroidFileEvent::Cancelled => AsyncFileEvent::Cancelled,
        AndroidFileEvent::Error(err) => AsyncFileEvent::Error(err),
    }
}

#[must_use]
pub fn map_stylus_point_event(ev: AndroidStylusPointEvent) -> PlatformStylusPointEvent {
    match ev {
        AndroidStylusPointEvent::HistoricalMove {
            pointer_id,
            x_px,
            y_px,
            pressure,
        } => PlatformStylusPointEvent::HistoricalMove {
            pointer_id,
            x_px,
            y_px,
            pressure,
        },
        AndroidStylusPointEvent::MoveCommit { pointer_id } => {
            PlatformStylusPointEvent::MoveCommit { pointer_id }
        }
        AndroidStylusPointEvent::HoverMove { x_px, y_px } => {
            PlatformStylusPointEvent::HoverMove { x_px, y_px }
        }
        AndroidStylusPointEvent::HoverExit => PlatformStylusPointEvent::HoverExit,
    }
}

#[must_use]
pub fn map_touch_transition(tr: AndroidTouchTransition) -> PlatformTouchTransition {
    PlatformTouchTransition {
        pointer_id: tr.pointer_id,
        kind: match tr.phase {
            AndroidTouchPhase::Start => PlatformTouchTransitionKind::Start,
            AndroidTouchPhase::End => PlatformTouchTransitionKind::End,
            AndroidTouchPhase::Cancel => PlatformTouchTransitionKind::Cancel,
        },
        class: match tr.class {
            AndroidTouchClass::Pen => PlatformTouchClass::Pen,
            AndroidTouchClass::NonPen => PlatformTouchClass::NonPen,
            AndroidTouchClass::HoverPhantom => PlatformTouchClass::HoverPhantom,
        },
        pos_px: match (tr.x_px, tr.y_px) {
            (Some(x), Some(y)) => Some([x, y]),
            _ => None,
        },
    }
}

#[must_use]
pub fn map_text_edit_event(ev: AndroidTextEditEvent) -> PlatformTextEditEvent {
    match ev {
        AndroidTextEditEvent::InsertText(text) => PlatformTextEditEvent::InsertText(text),
        AndroidTextEditEvent::Backspace(count) => PlatformTextEditEvent::Backspace(count),
        AndroidTextEditEvent::DeleteForward(count) => PlatformTextEditEvent::DeleteForward(count),
        AndroidTextEditEvent::MoveCaret(delta) => PlatformTextEditEvent::MoveCaret(delta),
        AndroidTextEditEvent::SelectRight(count) => PlatformTextEditEvent::SelectRight(count),
        AndroidTextEditEvent::Enter => PlatformTextEditEvent::Enter,
        AndroidTextEditEvent::KeyboardDismissed => PlatformTextEditEvent::KeyboardDismissed,
    }
}

/// Appends a bounded diagnostic line inside `<storage_dir>/logs/android-diagnostics.log`.
pub fn append_diagnostic_log(storage_dir: Option<&Path>, tag: &str, detail: &str) {
    let Some(dir) = storage_dir else {
        return;
    };
    let logs_dir = dir.join("logs");
    if fs::create_dir_all(&logs_dir).is_err() {
        return;
    }
    let path = logs_dir.join("android-diagnostics.log");
    if let Ok(meta) = fs::metadata(&path)
        && meta.len() >= MAX_DIAGNOSTIC_LOG_BYTES
    {
        let _ = fs::remove_file(&path);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "[{tag}] {detail}");
    }
}

#[cfg(target_os = "android")]
mod android_entry {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use papercraft_engine::Session;
    use papercraft_ui_egui::stylus::ConnectedStylusInfo;
    use papercraft_ui_egui::{PaperCraftApp, PlatformHooks, PrintDestinationKind, PrintPdfPayload};
    use winit::platform::android::activity::AndroidApp;

    use super::{
        android_storage_dir, append_diagnostic_log, is_compact_phone_dp, is_safe_external_url,
        map_android_insets, map_file_event, map_pointer_kind, map_stylus_point_event,
        map_tablet_sample, map_text_edit_event, map_touch_transition, mime_type_for_save_kind,
        mime_types_for_dialog_kind, sanitize_android_filename, sanitize_android_print_job_name,
    };

    fn install_panic_logger(storage_dir: Option<PathBuf>) {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let msg = info.to_string();
            eprintln!("PaperCraft panic: {msg}");
            append_diagnostic_log(storage_dir.as_deref(), "panic", &msg);
            prev(info);
        }));
    }

    fn build_platform_hooks(ime_app: AndroidApp) -> PlatformHooks {
        let show_ime_app = ime_app.clone();
        let hide_ime_app = ime_app;
        PlatformHooks {
            tablet_poll: Some(Box::new(|| {
                papercraft_tablet::android::drain_samples()
                    .into_iter()
                    .map(map_tablet_sample)
                    .collect()
            })),
            stylus_point_events: Some(Box::new(|| {
                papercraft_tablet::android::drain_point_events()
                    .into_iter()
                    .map(map_stylus_point_event)
                    .collect()
            })),
            pen_pointer_id: Some(Box::new(papercraft_tablet::android::pen_pointer_id)),
            pen_in_proximity: Some(Box::new(papercraft_tablet::android::pen_in_proximity)),
            pen_in_contact: Some(Box::new(papercraft_tablet::android::pen_in_contact)),
            pointer_device_kind: Some(Box::new(|| {
                map_pointer_kind(papercraft_tablet::android::pointer_device_kind())
            })),
            touch_transitions: Some(Box::new(|| {
                papercraft_tablet::android::drain_touch_transitions()
                    .into_iter()
                    .map(map_touch_transition)
                    .collect()
            })),
            pen_end: Some(Box::new(papercraft_tablet::android::pen_end)),
            barrel_down: Some(Box::new(papercraft_tablet::android::is_barrel_button_down)),
            secondary_barrel_down: Some(Box::new(
                papercraft_tablet::android::is_secondary_barrel_button_down,
            )),
            barrel_press_count: Some(Box::new(
                papercraft_tablet::android::take_barrel_press_count,
            )),
            secondary_barrel_press_count: Some(Box::new(
                papercraft_tablet::android::take_secondary_barrel_press_count,
            )),
            pen_devices_dirty: Some(Box::new(papercraft_tablet::android::take_pen_devices_dirty)),
            connected_pen_devices: Some(Box::new(|| {
                papercraft_tablet::android::connected_pen_devices()
                    .into_iter()
                    .map(|d| ConnectedStylusInfo {
                        name: d.name,
                        is_external: d.kind == papercraft_tablet::PenDeviceKind::External,
                    })
                    .collect()
            })),
            safe_insets: Some(Box::new(|| {
                map_android_insets(papercraft_tablet::android::safe_insets())
            })),
            poll_back_pressed: Some(Box::new(papercraft_tablet::android::take_back_pressed)),
            poll_lifecycle_flush: Some(Box::new(papercraft_tablet::android::take_lifecycle_flush)),
            notify_lifecycle_flush_complete: Some(Box::new(
                papercraft_tablet::android::mark_lifecycle_flush_complete,
            )),
            poll_text_edit_events: Some(Box::new(|| {
                papercraft_tablet::android::drain_text_edit_events()
                    .into_iter()
                    .map(map_text_edit_event)
                    .collect()
            })),
            sync_ime_session: Some(Box::new(|sess| {
                papercraft_tablet::android::sync_text_input_session(
                    &sess.text,
                    sess.selection_start_char,
                    sess.selection_end_char,
                    sess.is_password,
                    sess.is_multiline,
                );
            })),
            show_soft_keyboard: Some(Box::new(move || {
                show_ime_app.show_soft_input(false);
            })),
            hide_soft_keyboard: Some(Box::new(move || {
                hide_ime_app.hide_soft_input(false);
            })),
            prefer_touch_layout: true,
            prefer_compact_phone_layout: is_compact_phone_dp(
                papercraft_tablet::android::smallest_screen_width_dp(),
            ),
            smallest_screen_width_dp: Some(Box::new(
                papercraft_tablet::android::smallest_screen_width_dp,
            )),
            pick_open_file: Some(Box::new(|kind| {
                let mimes = mime_types_for_dialog_kind(kind);
                let exts = kind.open_extensions().join(",");
                papercraft_tablet::android::open_document_picker(mimes, &exts);
                None
            })),
            pick_image_file: Some(Box::new(|| {
                papercraft_tablet::android::open_image_picker();
                None
            })),
            save_bytes_dialog: Some(Box::new(|kind, default_name, bytes| {
                let mime = mime_type_for_save_kind(kind);
                let file_name = sanitize_android_filename(default_name, kind.extension());
                papercraft_tablet::android::save_document_bytes(mime, &file_name, &bytes);
            })),
            poll_file_events: Some(Box::new(|| {
                papercraft_tablet::android::poll_file_events()
                    .into_iter()
                    .map(map_file_event)
                    .collect()
            })),
            clipboard_text: Some(Box::new(papercraft_tablet::android::read_clipboard_text)),
            set_clipboard_text: Some(Box::new(|text| {
                papercraft_tablet::android::write_clipboard_text(text);
            })),
            open_url: Some(Box::new(|url| {
                let trimmed = url.trim();
                if is_safe_external_url(trimmed) {
                    papercraft_tablet::android::open_external_url(trimmed);
                }
            })),
            print_destination: PrintDestinationKind::AndroidPrintService,
            print_pdf: Some(Arc::new(
                |payload: PrintPdfPayload,
                 cancel_flag: Arc<AtomicBool>,
                 pages_done: Arc<AtomicUsize>,
                 repaint: Arc<dyn Fn() + Send + Sync>| {
                    if cancel_flag.load(Ordering::Relaxed) {
                        return Err("Print cancelled.".to_string());
                    }
                    let job_name = sanitize_android_print_job_name(&payload.job_title);
                    let page_count = payload.page_count.max(1);
                    papercraft_tablet::android::print_pdf_bytes(
                        &job_name,
                        &payload.pdf_bytes,
                        page_count.min(u32::MAX as usize) as u32,
                        payload.default_landscape,
                    )?;
                    pages_done.store(page_count, Ordering::Relaxed);
                    repaint();
                    let noun = if page_count == 1 { "page" } else { "pages" };
                    Ok(format!(
                        "Opened Android Print Service for {page_count} {noun}."
                    ))
                },
            )),
            enable_auto_update_check: false,
            is_fullscreen: Some(Box::new(papercraft_tablet::android::is_fullscreen)),
            set_fullscreen: Some(Box::new(papercraft_tablet::android::set_fullscreen)),
            ..PlatformHooks::default()
        }
    }

    /// Native entrypoint invoked by Android `GameActivity` (`android-activity`).
    // SAFETY: `android-activity`'s GameActivity loader resolves the `android_main(AndroidApp)` symbol by name.
    #[allow(unsafe_code)]
    #[unsafe(no_mangle)]
    pub fn android_main(app: AndroidApp) {
        let storage_dir = android_storage_dir(app.internal_data_path().as_deref());
        install_panic_logger(storage_dir.clone());

        if let Err(err) =
            papercraft_tablet::android::init_bridge(app.vm_as_ptr(), app.activity_as_ptr())
        {
            append_diagnostic_log(storage_dir.as_deref(), "jni_init", &err);
        }

        let session = match storage_dir.clone() {
            Some(dir) => Session::open_local_library(dir),
            None => Session::default(),
        };
        let hooks = build_platform_hooks(app.clone());
        let native_options = eframe::NativeOptions {
            android_app: Some(app),
            ..Default::default()
        };
        let result = eframe::run_native(
            "PaperCraft",
            native_options,
            Box::new(|cc| {
                let repaint_ctx = cc.egui_ctx.clone();
                papercraft_tablet::android::set_repaint_waker(Box::new(move || {
                    repaint_ctx.request_repaint();
                }));
                let mut ui_app = PaperCraftApp::new(session, hooks);
                ui_app.init_wgpu(cc.wgpu_render_state.as_ref());
                Ok(Box::new(ui_app))
            }),
        );
        if let Err(err) = result {
            append_diagnostic_log(storage_dir.as_deref(), "eframe_error", &err.to_string());
        }
    }
}

#[cfg(target_os = "android")]
pub use android_entry::android_main;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn android_storage_dir_and_filename_helpers_behave_safely() {
        assert_eq!(android_storage_dir(None), None);
        assert_eq!(
            android_storage_dir(Some(Path::new("/data/user/0/ink.papercraft.app/files"))),
            Some(PathBuf::from(
                "/data/user/0/ink.papercraft.app/files/library"
            ))
        );

        assert_eq!(
            sanitize_android_filename("exports/Bio Notes: 1?.pdf", "pdf"),
            "Bio Notes_ 1_.pdf"
        );
        assert_eq!(
            sanitize_android_filename("../Lecture", "pcraftpkg"),
            "Lecture.pcraftpkg"
        );
        assert_eq!(sanitize_android_filename("   ", "png"), "Quick_Notes.png");
        assert_eq!(
            sanitize_android_print_job_name("  \n\tBio\x07 Notes  "),
            "Bio Notes"
        );
        assert_eq!(
            sanitize_android_print_job_name("   \t\n "),
            "PaperCraft Notebook"
        );
        assert_eq!(
            sanitize_android_print_job_name(&"x".repeat(200))
                .chars()
                .count(),
            128
        );
    }

    #[test]
    fn mime_insets_and_url_validation_work_across_targets() {
        assert_eq!(
            mime_types_for_dialog_kind(FileDialogKind::Pdf),
            "application/pdf"
        );
        assert_eq!(
            mime_type_for_save_kind(FileDialogKind::Svg),
            "image/svg+xml"
        );

        assert!(is_safe_external_url("https://papercraft.ink/docs"));
        assert!(is_safe_external_url("mailto:contact@papercraft.ink"));
        assert!(!is_safe_external_url("javascript:alert(1)"));
        assert!(!is_safe_external_url("file:///etc/passwd"));
        assert!(!is_safe_external_url("https://example.com/a\nb"));

        let mapped = map_android_insets(AndroidInsets {
            top: 28.0,
            bottom: f32::NAN,
            left: -4.0,
            right: 16.0,
            ime_bottom: 300.0,
        });
        assert_eq!(mapped.top, 28.0);
        assert_eq!(mapped.left, 0.0);
        assert_eq!(mapped.right, 16.0);
        assert_eq!(mapped.ime_bottom, 300.0);
        assert_eq!(mapped.bottom, 300.0);
    }

    #[test]
    fn sample_pointer_and_file_event_conversions_preserve_fields() {
        let sample = map_tablet_sample(Sample {
            pressure: 0.72,
            tilt_x: 15.0,
            tilt_y: -12.0,
            rotation: 45.0,
            eraser: true,
            barrel: true,
            barrel_secondary: false,
            time_ms: Some(987.0),
            ..Default::default()
        });
        assert_eq!(sample.pressure, 0.72);
        assert!(sample.eraser && sample.barrel);

        assert_eq!(
            map_pointer_kind(AndroidPointerKind::Pen),
            PointerDeviceKind::Pen
        );
        assert_eq!(
            map_pointer_kind(AndroidPointerKind::Touch),
            PointerDeviceKind::Touch
        );

        let ev = map_file_event(AndroidFileEvent::Opened {
            name: "notes.pdf".into(),
            bytes: vec![1, 2, 3],
        });
        assert!(matches!(
            ev,
            AsyncFileEvent::Opened(PickedOpenFile::Bytes { ref name, ref bytes })
                if name == "notes.pdf" && bytes == &[1, 2, 3]
        ));

        let ext_ev = map_file_event(AndroidFileEvent::ExternalOpened {
            name: "PaperCraft_Complete_Package.pcraftpkg".into(),
            bytes: b"PCPK".to_vec(),
        });
        assert!(matches!(
            ext_ev,
            AsyncFileEvent::OpenedExternal(PickedOpenFile::Bytes { ref name, ref bytes })
                if name == "PaperCraft_Complete_Package.pcraftpkg" && bytes == b"PCPK"
        ));

        assert!(matches!(
            map_file_event(AndroidFileEvent::Preparing {
                name: "Uni.zip".into()
            }),
            AsyncFileEvent::Preparing { ref name } if name == "Uni.zip"
        ));
        let staged = std::path::PathBuf::from("/cache/papercraft-staged-imports/1/Uni.zip");
        assert!(matches!(
            map_file_event(AndroidFileEvent::OpenedPath {
                path: staged.clone(),
                external: false,
            }),
            AsyncFileEvent::Opened(PickedOpenFile::Path(ref p)) if p == &staged
        ));
        assert!(matches!(
            map_file_event(AndroidFileEvent::OpenedPath {
                path: staged.clone(),
                external: true,
            }),
            AsyncFileEvent::OpenedExternal(PickedOpenFile::Path(ref p)) if p == &staged
        ));

        assert_eq!(
            map_stylus_point_event(AndroidStylusPointEvent::HistoricalMove {
                pointer_id: 9,
                x_px: 123.5,
                y_px: 456.25,
                pressure: 0.75,
            }),
            PlatformStylusPointEvent::HistoricalMove {
                pointer_id: 9,
                x_px: 123.5,
                y_px: 456.25,
                pressure: 0.75,
            }
        );
        assert_eq!(
            map_stylus_point_event(AndroidStylusPointEvent::HoverExit),
            PlatformStylusPointEvent::HoverExit
        );
    }

    #[test]
    fn text_edit_event_conversion_preserves_every_variant() {
        assert_eq!(
            map_text_edit_event(AndroidTextEditEvent::InsertText("Karol".into())),
            PlatformTextEditEvent::InsertText("Karol".into())
        );
        assert_eq!(
            map_text_edit_event(AndroidTextEditEvent::Backspace(2)),
            PlatformTextEditEvent::Backspace(2)
        );
        assert_eq!(
            map_text_edit_event(AndroidTextEditEvent::DeleteForward(3)),
            PlatformTextEditEvent::DeleteForward(3)
        );
        assert_eq!(
            map_text_edit_event(AndroidTextEditEvent::MoveCaret(-4)),
            PlatformTextEditEvent::MoveCaret(-4)
        );
        assert_eq!(
            map_text_edit_event(AndroidTextEditEvent::SelectRight(5)),
            PlatformTextEditEvent::SelectRight(5)
        );
        assert_eq!(
            map_text_edit_event(AndroidTextEditEvent::Enter),
            PlatformTextEditEvent::Enter
        );
        assert_eq!(
            map_text_edit_event(AndroidTextEditEvent::KeyboardDismissed),
            PlatformTextEditEvent::KeyboardDismissed
        );
    }

    #[test]
    fn compact_phone_detection_distinguishes_phones_and_tablets() {
        assert!(!is_compact_phone_dp(0));
        assert!(is_compact_phone_dp(360));
        assert!(is_compact_phone_dp(390));
        assert!(is_compact_phone_dp(412));
        assert!(is_compact_phone_dp(599));
        assert!(!is_compact_phone_dp(600));
        assert!(!is_compact_phone_dp(768));
        assert!(!is_compact_phone_dp(1200));
    }

    #[test]
    fn touch_transition_conversion_preserves_every_class_and_phase() {
        assert_eq!(
            map_touch_transition(AndroidTouchTransition {
                pointer_id: 7,
                phase: AndroidTouchPhase::Start,
                class: AndroidTouchClass::Pen,
                x_px: Some(120.5),
                y_px: Some(240.25),
            }),
            PlatformTouchTransition {
                pointer_id: 7,
                kind: PlatformTouchTransitionKind::Start,
                class: PlatformTouchClass::Pen,
                pos_px: Some([120.5, 240.25]),
            }
        );
        assert_eq!(
            map_touch_transition(AndroidTouchTransition {
                pointer_id: 8,
                phase: AndroidTouchPhase::End,
                class: AndroidTouchClass::NonPen,
                x_px: None,
                y_px: Some(10.0),
            }),
            PlatformTouchTransition {
                pointer_id: 8,
                kind: PlatformTouchTransitionKind::End,
                class: PlatformTouchClass::NonPen,
                pos_px: None,
            }
        );
        assert_eq!(
            map_touch_transition(AndroidTouchTransition {
                pointer_id: 9,
                phase: AndroidTouchPhase::Cancel,
                class: AndroidTouchClass::HoverPhantom,
                x_px: Some(50.0),
                y_px: Some(60.0),
            }),
            PlatformTouchTransition {
                pointer_id: 9,
                kind: PlatformTouchTransitionKind::Cancel,
                class: PlatformTouchClass::HoverPhantom,
                pos_px: Some([50.0, 60.0]),
            }
        );
    }
}
