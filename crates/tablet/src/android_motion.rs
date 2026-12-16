//! Pure safe normalization and state machine for Android `MotionEvent`, window insets,
//! connected digitizer metadata, and Storage Access Framework file events.

use std::collections::VecDeque;

use crate::{ConnectedPenDevice, PenDeviceKind, Sample};

pub const TOOL_TYPE_UNKNOWN: i32 = 0;
pub const TOOL_TYPE_FINGER: i32 = 1;
pub const TOOL_TYPE_STYLUS: i32 = 2;
pub const TOOL_TYPE_MOUSE: i32 = 3;
pub const TOOL_TYPE_ERASER: i32 = 4;
pub const TOOL_TYPE_PALM: i32 = 5;

pub const ACTION_HISTORICAL_MOVE: i32 = -2;
pub const ACTION_DOWN: i32 = 0;
pub const ACTION_UP: i32 = 1;
pub const ACTION_MOVE: i32 = 2;
pub const ACTION_CANCEL: i32 = 3;
pub const ACTION_POINTER_DOWN: i32 = 5;
pub const ACTION_POINTER_UP: i32 = 6;
pub const ACTION_HOVER_MOVE: i32 = 7;
pub const ACTION_HOVER_ENTER: i32 = 9;
pub const ACTION_HOVER_EXIT: i32 = 10;
pub const ACTION_BUTTON_PRESS: i32 = 11;
pub const ACTION_BUTTON_RELEASE: i32 = 12;

pub const MOTION_FLAG_CANCELED: i32 = 0x20;
pub const POST_LIFT_PROXIMITY_GRACE_MS: i64 = 150;
pub const STALE_HOVER_PROXIMITY_MS: i64 = 500;
pub const HOVER_PHANTOM_MAX_PRESSURE: f32 = 0.005;

pub const BUTTON_STYLUS_PRIMARY: i32 = 32;
pub const BUTTON_STYLUS_SECONDARY: i32 = 64;

pub const MAX_SAMPLE_QUEUE: usize = 256;
const MAX_FILE_EVENT_QUEUE: usize = 64;
const MAX_CONNECTED_DEVICES: usize = 16;

/// Android `smallestScreenWidthDp` threshold below which a device is classified as a compact phone.
pub const COMPACT_PHONE_MAX_SMALLEST_WIDTH_DP: u32 = 600;

/// Sanitizes an Android `Configuration.smallestScreenWidthDp` reading (`0` when undefined or negative).
#[must_use]
pub fn sanitize_smallest_screen_width_dp(raw: i32) -> u32 {
    if raw > 0 { raw as u32 } else { 0 }
}

/// Returns `true` when `smallest_width_dp` is a positive phone width below `600dp`.
#[must_use]
pub fn is_compact_phone_width_dp(smallest_width_dp: u32) -> bool {
    smallest_width_dp > 0 && smallest_width_dp < COMPACT_PHONE_MAX_SMALLEST_WIDTH_DP
}

/// Pointer tool category inferred from Android `MotionEvent.getToolType`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AndroidPointerKind {
    #[default]
    Unknown,
    Mouse,
    Pen,
    Touch,
}

/// Classification of an Android touch contact transition captured before `GameActivity` dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AndroidTouchClass {
    Pen,
    NonPen,
    HoverPhantom,
}

/// Lifecycle phase of a captured Android touch contact transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AndroidTouchPhase {
    Start,
    End,
    Cancel,
}

/// Ordered per-contact transition captured synchronously from `MainActivity.dispatchTouchEvent`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AndroidTouchTransition {
    pub pointer_id: u64,
    pub phase: AndroidTouchPhase,
    pub class: AndroidTouchClass,
    pub x_px: Option<f32>,
    pub y_px: Option<f32>,
}

/// Safe-area insets (system bars, cutouts, and IME) in logical pixels (dp).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AndroidInsets {
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
    pub ime_bottom: f32,
}

impl AndroidInsets {
    /// Replaces non-finite or negative values with `0.0`.
    #[must_use]
    pub fn sanitized(self) -> Self {
        let clean = |v: f32| if v.is_finite() && v > 0.0 { v } else { 0.0 };
        let ime_bottom = clean(self.ime_bottom);
        Self {
            top: clean(self.top),
            bottom: clean(self.bottom).max(ime_bottom),
            left: clean(self.left),
            right: clean(self.right),
            ime_bottom,
        }
    }
}

/// Asynchronous file picker, SAF export, or external intent open event queued from the Android Activity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AndroidFileEvent {
    Opened {
        name: String,
        bytes: Vec<u8>,
    },
    ExternalOpened {
        name: String,
        bytes: Vec<u8>,
    },
    /// A large notebook archive is being copied into app storage before it is opened.
    Preparing {
        name: String,
    },
    /// A notebook archive copied into app storage, opened by path instead of through memory.
    OpenedPath {
        path: std::path::PathBuf,
        external: bool,
    },
    Saved {
        message: String,
    },
    Cancelled,
    Error(String),
}

/// High-frequency stylus geometry or hover events captured from Android `MotionEvent`
/// that `winit` does not forward natively (sub-frame historical points and hover moves).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AndroidStylusPointEvent {
    HistoricalMove {
        pointer_id: u64,
        x_px: f32,
        y_px: f32,
        pressure: f32,
    },
    MoveCommit {
        pointer_id: u64,
    },
    HoverMove {
        x_px: f32,
        y_px: f32,
    },
    HoverExit,
}

/// Raw pointer/stylus sample forwarded from Android `MotionEvent`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawAndroidSample {
    pub x_px: f32,
    pub y_px: f32,
    pub pressure: f32,
    pub tilt_rad: f32,
    pub orientation_rad: f32,
    pub distance: f32,
    pub pointer_id: i32,
    pub action: i32,
    pub tool_type: i32,
    pub button_state: i32,
    pub flags: i32,
    pub pointer_count: i32,
    pub event_time_ms: i64,
}

impl Default for RawAndroidSample {
    fn default() -> Self {
        Self {
            x_px: 0.0,
            y_px: 0.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            distance: 0.0,
            pointer_id: 0,
            action: 0,
            tool_type: 0,
            button_state: 0,
            flags: 0,
            pointer_count: 1,
            event_time_ms: 0,
        }
    }
}

/// Converts Android spherical `(AXIS_TILT, AXIS_ORIENTATION)` in radians into W3C `(tilt_x, tilt_y)` degrees.
#[must_use]
pub fn tilt_orientation_to_xy_deg(tilt_rad: f32, orientation_rad: f32) -> (f32, f32) {
    if !tilt_rad.is_finite() || !orientation_rad.is_finite() {
        return (0.0, 0.0);
    }
    let clamped_tilt = tilt_rad.clamp(0.0, std::f32::consts::FRAC_PI_2);
    let sin_tilt = clamped_tilt.sin();
    let tilt_x = (sin_tilt * orientation_rad.sin())
        .clamp(-1.0, 1.0)
        .asin()
        .to_degrees();
    let tilt_y = (-sin_tilt * orientation_rad.cos())
        .clamp(-1.0, 1.0)
        .asin()
        .to_degrees();
    (tilt_x.clamp(-90.0, 90.0), tilt_y.clamp(-90.0, 90.0))
}

#[must_use]
pub fn is_stylus_tool(tool_type: i32) -> bool {
    matches!(tool_type, TOOL_TYPE_STYLUS | TOOL_TYPE_ERASER)
}

#[must_use]
pub fn classify_pointer_kind(tool_type: i32) -> AndroidPointerKind {
    match tool_type {
        TOOL_TYPE_STYLUS | TOOL_TYPE_ERASER => AndroidPointerKind::Pen,
        TOOL_TYPE_FINGER => AndroidPointerKind::Touch,
        TOOL_TYPE_MOUSE => AndroidPointerKind::Mouse,
        _ => AndroidPointerKind::Unknown,
    }
}

/// Parses encoded `"Name|external"` / `"Name|integrated"` lines into bounded device descriptors.
#[must_use]
pub fn parse_connected_devices_summary(summary: &str) -> Vec<ConnectedPenDevice> {
    let mut out = Vec::new();
    for line in summary.lines() {
        if out.len() >= MAX_CONNECTED_DEVICES {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (name_raw, kind_raw) = trimmed.rsplit_once('|').unwrap_or((trimmed, "integrated"));
        let name = name_raw.trim();
        if name.is_empty() {
            continue;
        }
        let kind = if kind_raw.trim().eq_ignore_ascii_case("external") {
            PenDeviceKind::External
        } else {
            PenDeviceKind::Integrated
        };
        out.push(ConnectedPenDevice {
            name: name.to_string(),
            kind,
        });
    }
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PenProximityState {
    #[default]
    None,
    Contact,
    Hovering {
        last_event_ms: i64,
    },
    PostLift {
        lifted_at_ms: i64,
    },
}

/// Pure-Rust stylus state accumulator shared by JNI callbacks and unit tests.
#[derive(Debug, Default)]
pub struct AndroidMotionState {
    samples: VecDeque<Sample>,
    point_events: VecDeque<AndroidStylusPointEvent>,
    touch_transitions: VecDeque<AndroidTouchTransition>,
    pen_pointer_id: Option<u64>,
    phantom_pen_pointer_id: Option<u64>,
    proximity: PenProximityState,
    pen_end_eraser: Option<bool>,
    barrel_down: bool,
    secondary_barrel_down: bool,
    barrel_press_count: u32,
    secondary_barrel_press_count: u32,
    pointer_kind: AndroidPointerKind,
    file_events: VecDeque<AndroidFileEvent>,
}

impl AndroidMotionState {
    fn push_touch_transition(&mut self, ev: AndroidTouchTransition) {
        if self.touch_transitions.len() >= MAX_SAMPLE_QUEUE {
            self.touch_transitions.pop_front();
        }
        self.touch_transitions.push_back(ev);
    }

    fn push_point_event(&mut self, ev: AndroidStylusPointEvent) {
        if matches!(ev, AndroidStylusPointEvent::HoverMove { .. })
            && matches!(
                self.point_events.back(),
                Some(AndroidStylusPointEvent::HoverMove { .. })
            )
        {
            if let Some(back) = self.point_events.back_mut() {
                *back = ev;
            }
            return;
        }
        if self.point_events.len() >= MAX_SAMPLE_QUEUE {
            self.point_events.pop_front();
        }
        self.point_events.push_back(ev);
    }

    fn clear_trailing_hover_events(&mut self) {
        self.point_events.retain(|ev| {
            !matches!(
                ev,
                AndroidStylusPointEvent::HoverMove { .. } | AndroidStylusPointEvent::HoverExit
            )
        });
    }

    fn clear_proximity_and_buttons(&mut self) {
        self.proximity = PenProximityState::None;
        self.pen_pointer_id = None;
        self.phantom_pen_pointer_id = None;
        self.barrel_down = false;
        self.secondary_barrel_down = false;
        if self.pointer_kind == AndroidPointerKind::Pen {
            self.pointer_kind = AndroidPointerKind::Unknown;
        }
    }

    fn maybe_expire_proximity(&mut self, event_time_ms: i64, multi_finger: bool) {
        let should_expire = match self.proximity {
            PenProximityState::None | PenProximityState::Contact => false,
            PenProximityState::PostLift { lifted_at_ms } => {
                multi_finger
                    || event_time_ms < lifted_at_ms
                    || event_time_ms.saturating_sub(lifted_at_ms) > POST_LIFT_PROXIMITY_GRACE_MS
            }
            PenProximityState::Hovering { last_event_ms } => {
                event_time_ms < last_event_ms
                    || event_time_ms.saturating_sub(last_event_ms) > STALE_HOVER_PROXIMITY_MS
                    || (multi_finger
                        && event_time_ms.saturating_sub(last_event_ms)
                            > POST_LIFT_PROXIMITY_GRACE_MS)
            }
        };
        if should_expire {
            self.clear_proximity_and_buttons();
        }
    }

    /// Expires post-lift (`POST_LIFT_PROXIMITY_GRACE_MS`) or stale hover
    /// (`STALE_HOVER_PROXIMITY_MS`) proximity when wall-clock time has elapsed.
    pub fn expire_post_lift_if_elapsed(&mut self, elapsed_ms: i64) {
        let should_expire = match self.proximity {
            PenProximityState::None | PenProximityState::Contact => false,
            PenProximityState::PostLift { .. } => {
                !(0..=POST_LIFT_PROXIMITY_GRACE_MS).contains(&elapsed_ms)
            }
            PenProximityState::Hovering { .. } => {
                !(0..=STALE_HOVER_PROXIMITY_MS).contains(&elapsed_ms)
            }
        };
        if should_expire {
            self.clear_proximity_and_buttons();
        }
    }

    /// Resets transient proximity, contact, and barrel button state (for pause or focus loss).
    pub fn reset_input_state(&mut self) -> bool {
        let was_active = self.pen_in_proximity()
            || self.pen_pointer_id.is_some()
            || self.phantom_pen_pointer_id.is_some()
            || self.barrel_down
            || self.secondary_barrel_down;
        if self.pen_in_proximity() {
            self.push_point_event(AndroidStylusPointEvent::HoverExit);
        }
        self.clear_proximity_and_buttons();
        self.pointer_kind = AndroidPointerKind::Unknown;
        was_active
    }

    fn handle_non_pen_sample(&mut self, raw: &RawAndroidSample, kind: AndroidPointerKind) {
        self.maybe_expire_proximity(raw.event_time_ms, raw.pointer_count >= 2);
        if !self.pen_in_proximity() && self.pen_pointer_id.is_none() {
            self.pointer_kind = kind;
        }
        let Some(pid) = (raw.pointer_id >= 0).then_some(raw.pointer_id as u64) else {
            return;
        };
        let phase = match raw.action {
            ACTION_DOWN | ACTION_POINTER_DOWN => Some(AndroidTouchPhase::Start),
            ACTION_UP | ACTION_POINTER_UP => Some(
                if (raw.flags & MOTION_FLAG_CANCELED) != 0 || raw.tool_type == TOOL_TYPE_PALM {
                    AndroidTouchPhase::Cancel
                } else {
                    AndroidTouchPhase::End
                },
            ),
            ACTION_CANCEL => Some(AndroidTouchPhase::Cancel),
            _ => None,
        };
        if let Some(phase) = phase {
            self.push_touch_transition(AndroidTouchTransition {
                pointer_id: pid,
                phase,
                class: AndroidTouchClass::NonPen,
                x_px: raw.x_px.is_finite().then_some(raw.x_px),
                y_px: raw.y_px.is_finite().then_some(raw.y_px),
            });
        }
    }

    fn update_pen_buttons(&mut self, button_state: i32) -> bool {
        let primary_down = (button_state & BUTTON_STYLUS_PRIMARY) != 0;
        let secondary_down = (button_state & BUTTON_STYLUS_SECONDARY) != 0;
        let changed =
            primary_down != self.barrel_down || secondary_down != self.secondary_barrel_down;
        if primary_down && !self.barrel_down {
            self.barrel_press_count = self.barrel_press_count.saturating_add(1);
        }
        if secondary_down && !self.secondary_barrel_down {
            self.secondary_barrel_press_count = self.secondary_barrel_press_count.saturating_add(1);
        }
        self.barrel_down = primary_down;
        self.secondary_barrel_down = secondary_down;
        changed
    }

    fn emit_pen_transition(
        &mut self,
        pointer_id: Option<u64>,
        phase: AndroidTouchPhase,
        class: AndroidTouchClass,
        raw: &RawAndroidSample,
    ) {
        if let Some(pid) = pointer_id {
            self.push_touch_transition(AndroidTouchTransition {
                pointer_id: pid,
                phase,
                class,
                x_px: raw.x_px.is_finite().then_some(raw.x_px),
                y_px: raw.y_px.is_finite().then_some(raw.y_px),
            });
        }
    }

    fn handle_pen_down(
        &mut self,
        raw: &RawAndroidSample,
        pointer_id: Option<u64>,
        is_hover_phantom: bool,
    ) -> bool {
        if is_hover_phantom {
            self.pen_pointer_id = None;
            self.phantom_pen_pointer_id = pointer_id;
            self.proximity = PenProximityState::Hovering {
                last_event_ms: raw.event_time_ms,
            };
            self.emit_pen_transition(
                pointer_id,
                AndroidTouchPhase::Start,
                AndroidTouchClass::HoverPhantom,
                raw,
            );
            return true;
        }
        self.phantom_pen_pointer_id = None;
        self.pen_pointer_id = pointer_id;
        self.proximity = PenProximityState::Contact;
        self.emit_pen_transition(
            pointer_id,
            AndroidTouchPhase::Start,
            AndroidTouchClass::Pen,
            raw,
        );
        false
    }

    fn handle_pen_up(&mut self, raw: &RawAndroidSample, pointer_id: Option<u64>) {
        let phase = if raw.action == ACTION_POINTER_UP && (raw.flags & MOTION_FLAG_CANCELED) != 0 {
            AndroidTouchPhase::Cancel
        } else {
            AndroidTouchPhase::End
        };
        if self.phantom_pen_pointer_id.is_some() && self.phantom_pen_pointer_id == pointer_id {
            self.phantom_pen_pointer_id = None;
            self.proximity = PenProximityState::Hovering {
                last_event_ms: raw.event_time_ms,
            };
            self.emit_pen_transition(pointer_id, phase, AndroidTouchClass::HoverPhantom, raw);
            return;
        }
        if self.pen_pointer_id == pointer_id || pointer_id.is_none() {
            self.pen_pointer_id = None;
        }
        if self.pen_pointer_id.is_none() {
            self.proximity = PenProximityState::PostLift {
                lifted_at_ms: raw.event_time_ms,
            };
        }
        self.emit_pen_transition(pointer_id, phase, AndroidTouchClass::Pen, raw);
    }

    fn handle_pen_move(
        &mut self,
        raw: &RawAndroidSample,
        pointer_id: Option<u64>,
        is_hover_phantom: bool,
    ) -> bool {
        if self.phantom_pen_pointer_id.is_none() || self.phantom_pen_pointer_id != pointer_id {
            return false;
        }
        if is_hover_phantom {
            self.proximity = PenProximityState::Hovering {
                last_event_ms: raw.event_time_ms,
            };
            return true;
        }
        self.phantom_pen_pointer_id = None;
        self.pen_pointer_id = pointer_id;
        self.proximity = PenProximityState::Contact;
        self.emit_pen_transition(
            pointer_id,
            AndroidTouchPhase::Start,
            AndroidTouchClass::Pen,
            raw,
        );
        false
    }

    fn apply_pen_action(&mut self, raw: &RawAndroidSample, pointer_id: Option<u64>) -> bool {
        let is_hover_phantom = raw.distance.is_finite()
            && raw.distance > 0.0
            && (!raw.pressure.is_finite() || raw.pressure <= HOVER_PHANTOM_MAX_PRESSURE);

        match raw.action {
            ACTION_HOVER_EXIT => {
                self.clear_proximity_and_buttons();
                false
            }
            ACTION_CANCEL => {
                let class = if pointer_id.is_some() && self.phantom_pen_pointer_id == pointer_id {
                    AndroidTouchClass::HoverPhantom
                } else {
                    AndroidTouchClass::Pen
                };
                self.emit_pen_transition(pointer_id, AndroidTouchPhase::Cancel, class, raw);
                self.clear_proximity_and_buttons();
                false
            }
            ACTION_HOVER_ENTER | ACTION_HOVER_MOVE => {
                self.pen_pointer_id = None;
                self.phantom_pen_pointer_id = None;
                self.proximity = PenProximityState::Hovering {
                    last_event_ms: raw.event_time_ms,
                };
                false
            }
            ACTION_BUTTON_PRESS | ACTION_BUTTON_RELEASE => {
                if self.pen_pointer_id.is_none() {
                    self.proximity = PenProximityState::Hovering {
                        last_event_ms: raw.event_time_ms,
                    };
                }
                false
            }
            ACTION_DOWN | ACTION_POINTER_DOWN => {
                self.handle_pen_down(raw, pointer_id, is_hover_phantom)
            }
            ACTION_UP | ACTION_POINTER_UP => {
                self.handle_pen_up(raw, pointer_id);
                false
            }
            ACTION_MOVE | ACTION_HISTORICAL_MOVE => {
                self.handle_pen_move(raw, pointer_id, is_hover_phantom)
            }
            _ => false,
        }
    }

    fn record_point_event(
        &mut self,
        raw: &RawAndroidSample,
        pointer_id: Option<u64>,
        emit_phantom_hover: bool,
    ) {
        let clean_pressure = if raw.pressure.is_finite() {
            raw.pressure.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let valid_xy = raw.x_px.is_finite() && raw.y_px.is_finite();
        if emit_phantom_hover {
            if valid_xy {
                self.push_point_event(AndroidStylusPointEvent::HoverMove {
                    x_px: raw.x_px,
                    y_px: raw.y_px,
                });
            }
            return;
        }
        match raw.action {
            ACTION_HISTORICAL_MOVE => {
                self.clear_trailing_hover_events();
                if let Some(pid) = pointer_id
                    && valid_xy
                {
                    self.push_point_event(AndroidStylusPointEvent::HistoricalMove {
                        pointer_id: pid,
                        x_px: raw.x_px,
                        y_px: raw.y_px,
                        pressure: clean_pressure,
                    });
                }
            }
            ACTION_MOVE => {
                self.clear_trailing_hover_events();
                if let Some(pid) = pointer_id {
                    self.push_point_event(AndroidStylusPointEvent::MoveCommit { pointer_id: pid });
                }
            }
            ACTION_DOWN | ACTION_POINTER_DOWN | ACTION_UP | ACTION_POINTER_UP | ACTION_CANCEL => {
                self.clear_trailing_hover_events();
            }
            ACTION_HOVER_ENTER | ACTION_HOVER_MOVE => {
                if valid_xy {
                    self.push_point_event(AndroidStylusPointEvent::HoverMove {
                        x_px: raw.x_px,
                        y_px: raw.y_px,
                    });
                }
            }
            ACTION_HOVER_EXIT => {
                self.push_point_event(AndroidStylusPointEvent::HoverExit);
            }
            _ => {}
        }
    }

    /// Decodes a raw Android `MotionEvent` sample, updating pen proximity, buttons, and queued telemetry.
    ///
    /// Returns `true` when the caller should wake the UI loop (for example on hover updates or
    /// barrel-button transitions that `winit` does not natively report).
    pub fn push_raw_sample(&mut self, raw: RawAndroidSample) -> bool {
        let kind = classify_pointer_kind(raw.tool_type);
        let pen_tool = is_stylus_tool(raw.tool_type);
        let is_hover = matches!(
            raw.action,
            ACTION_HOVER_MOVE | ACTION_HOVER_ENTER | ACTION_HOVER_EXIT
        );
        let is_button_action = matches!(raw.action, ACTION_BUTTON_PRESS | ACTION_BUTTON_RELEASE);

        if !pen_tool {
            self.handle_non_pen_sample(&raw, kind);
            return false;
        }

        self.pointer_kind = AndroidPointerKind::Pen;
        let pointer_id = (raw.pointer_id >= 0).then_some(raw.pointer_id as u64);
        let eraser = raw.tool_type == TOOL_TYPE_ERASER;
        let buttons_changed = self.update_pen_buttons(raw.button_state);
        self.pen_end_eraser = Some(eraser);

        let emit_phantom_hover = self.apply_pen_action(&raw, pointer_id);
        let in_contact = self.pen_pointer_id.is_some();

        // Only actual contact may contribute sub-frame drawing points. Hover and button actions
        // remain a separate pointer-only stream and cannot inject historical touches or move commits.
        let contact_pointer_id = if is_hover || is_button_action {
            None
        } else {
            self.pen_pointer_id
        };
        self.record_point_event(&raw, contact_pointer_id, emit_phantom_hover);

        let (tilt_x, tilt_y) = tilt_orientation_to_xy_deg(raw.tilt_rad, raw.orientation_rad);
        let sample = Sample {
            x_px: raw
                .x_px
                .is_finite()
                .then_some(raw.x_px.round().clamp(i32::MIN as f32, i32::MAX as f32) as i32),
            y_px: raw
                .y_px
                .is_finite()
                .then_some(raw.y_px.round().clamp(i32::MIN as f32, i32::MAX as f32) as i32),
            pressure: if is_hover || is_button_action || !in_contact {
                0.0
            } else {
                raw.pressure
            },
            tilt_x,
            tilt_y,
            rotation: 0.0,
            eraser,
            barrel: self.barrel_down,
            barrel_secondary: self.secondary_barrel_down,
            time_ms: (raw.event_time_ms >= 0).then_some(raw.event_time_ms as f64),
        }
        .sanitized();

        if self.samples.len() >= MAX_SAMPLE_QUEUE {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);

        is_hover || emit_phantom_hover || buttons_changed
    }

    pub fn drain_samples(&mut self) -> Vec<Sample> {
        self.samples.drain(..).collect()
    }

    pub fn drain_point_events(&mut self) -> Vec<AndroidStylusPointEvent> {
        self.point_events.drain(..).collect()
    }

    pub fn drain_touch_transitions(&mut self) -> Vec<AndroidTouchTransition> {
        self.touch_transitions.drain(..).collect()
    }

    #[must_use]
    pub fn pen_pointer_id(&self) -> Option<u64> {
        self.pen_pointer_id
    }

    #[must_use]
    pub fn pen_in_proximity(&self) -> bool {
        self.proximity != PenProximityState::None
    }

    #[must_use]
    pub fn pen_in_contact(&self) -> bool {
        self.pen_pointer_id.is_some()
    }

    #[must_use]
    pub fn pointer_device_kind(&self) -> AndroidPointerKind {
        self.pointer_kind
    }

    #[must_use]
    pub fn pen_end(&self) -> Option<bool> {
        self.pen_end_eraser
    }

    #[must_use]
    pub fn barrel_down(&self) -> bool {
        self.barrel_down
    }

    #[must_use]
    pub fn secondary_barrel_down(&self) -> bool {
        self.secondary_barrel_down
    }

    pub fn take_barrel_press_count(&mut self) -> u32 {
        std::mem::take(&mut self.barrel_press_count)
    }

    pub fn take_secondary_barrel_press_count(&mut self) -> u32 {
        std::mem::take(&mut self.secondary_barrel_press_count)
    }

    pub fn push_file_event(&mut self, event: AndroidFileEvent) {
        if self.file_events.len() >= MAX_FILE_EVENT_QUEUE {
            self.file_events.pop_front();
        }
        self.file_events.push_back(event);
    }

    pub fn drain_file_events(&mut self) -> Vec<AndroidFileEvent> {
        self.file_events.drain(..).collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_6, PI};

    #[test]
    fn spherical_tilt_and_orientation_decode_accurately() {
        let (tx0, ty0) = tilt_orientation_to_xy_deg(0.0, 0.0);
        assert!(tx0.abs() < 1e-4 && ty0.abs() < 1e-4);

        // Tilted 30 degrees toward +X (orientation = PI/2).
        let (tx_r, ty_r) = tilt_orientation_to_xy_deg(FRAC_PI_6, FRAC_PI_2);
        assert!((tx_r - 30.0).abs() < 0.05);
        assert!(ty_r.abs() < 0.05);

        // Tilted 30 degrees toward +Y / down (orientation = PI).
        let (tx_d, ty_d) = tilt_orientation_to_xy_deg(FRAC_PI_6, PI);
        assert!(tx_d.abs() < 0.05);
        assert!((ty_d - 30.0).abs() < 0.05);

        // Hostile NaN/Inf inputs sanitize safely.
        assert_eq!(tilt_orientation_to_xy_deg(f32::NAN, 1.0), (0.0, 0.0));
        assert_eq!(tilt_orientation_to_xy_deg(1.0, f32::INFINITY), (0.0, 0.0));
    }

    #[test]
    fn stylus_motion_tracks_proximity_eraser_barrel_and_palm_isolation() {
        let mut state = AndroidMotionState::default();

        // Hover enter sets proximity but must not claim an active contact pointer ID.
        state.push_raw_sample(RawAndroidSample {
            x_px: 120.4,
            y_px: 240.6,
            pressure: 0.25,
            tilt_rad: FRAC_PI_6,
            orientation_rad: 0.0,
            pointer_id: 7,
            action: ACTION_HOVER_ENTER,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 100,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_proximity());
        assert_eq!(state.pen_pointer_id(), None);
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Pen);
        assert_eq!(state.pen_end(), Some(false));

        // Finger resting while pen hovers must NOT steal pointer kind or clear pen_in_proximity.
        state.push_raw_sample(RawAndroidSample {
            x_px: 300.0,
            y_px: 300.0,
            pressure: 1.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 1,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_FINGER,
            button_state: 0,
            event_time_ms: 105,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_proximity());
        assert_eq!(state.pen_pointer_id(), None);
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Pen);

        // Eraser end touching down with barrel buttons triggers rising-edge press counts.
        state.push_raw_sample(RawAndroidSample {
            x_px: 130.0,
            y_px: 250.0,
            pressure: 0.62,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 7,
            action: ACTION_POINTER_DOWN,
            tool_type: TOOL_TYPE_ERASER,
            button_state: BUTTON_STYLUS_PRIMARY | BUTTON_STYLUS_SECONDARY,
            pointer_count: 2,
            event_time_ms: 112,
            ..RawAndroidSample::default()
        });
        assert_eq!(state.pen_end(), Some(true));
        assert!(state.barrel_down());
        assert!(state.secondary_barrel_down());
        assert_eq!(state.take_barrel_press_count(), 1);
        assert_eq!(state.take_secondary_barrel_press_count(), 1);
        assert_eq!(state.take_barrel_press_count(), 0);

        // Hover exit clears proximity and buttons.
        state.push_raw_sample(RawAndroidSample {
            x_px: 130.0,
            y_px: 250.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 7,
            action: ACTION_HOVER_EXIT,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 120,
            ..RawAndroidSample::default()
        });
        assert!(!state.pen_in_proximity());
        assert_eq!(state.pen_pointer_id(), None);
        assert!(!state.barrel_down());

        let drained = state.drain_samples();
        assert_eq!(drained.len(), 3);
        assert_eq!(drained[0].pressure, 0.0); // Hover sample forced to 0 pressure.
        assert!((drained[1].pressure - 0.62).abs() < 1e-4);
        assert!(drained[1].eraser);
    }

    #[test]
    fn hover_and_mixed_zero_pressure_motion_never_become_pen_contact() {
        let mut state = AndroidMotionState::default();
        let raw = |action, pressure| RawAndroidSample {
            x_px: 120.0,
            y_px: 240.0,
            pressure,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 7,
            action,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 100,
            ..RawAndroidSample::default()
        };

        state.push_raw_sample(raw(ACTION_HOVER_ENTER, 0.0));
        assert!(state.pen_in_proximity());
        assert_eq!(state.pen_pointer_id(), None);
        let _ = state.drain_point_events();

        // Samsung-style mixed touch batches can contain a hovering stylus while fingers move.
        // Neither current nor historical zero-pressure motion may acquire its pointer ID.
        state.push_raw_sample(raw(ACTION_HISTORICAL_MOVE, 0.0));
        state.push_raw_sample(raw(ACTION_MOVE, 0.0));
        assert_eq!(state.pen_pointer_id(), None);
        assert!(state.drain_point_events().is_empty());

        // A real DOWN still supports hardware whose first contact reports zero pressure, and its
        // historical samples remain eligible until the matching UP.
        state.push_raw_sample(raw(ACTION_DOWN, 0.0));
        assert_eq!(state.pen_pointer_id(), Some(7));
        state.push_raw_sample(raw(ACTION_HISTORICAL_MOVE, 0.0));
        state.push_raw_sample(raw(ACTION_MOVE, 0.0));
        assert_eq!(state.pen_pointer_id(), Some(7));
        assert_eq!(
            state.drain_point_events(),
            vec![
                AndroidStylusPointEvent::HistoricalMove {
                    pointer_id: 7,
                    x_px: 120.0,
                    y_px: 240.0,
                    pressure: 0.0,
                },
                AndroidStylusPointEvent::MoveCommit { pointer_id: 7 },
            ]
        );

        state.push_raw_sample(raw(ACTION_UP, 0.0));
        assert_eq!(state.pen_pointer_id(), None);
        assert!(state.pen_in_proximity());
        state.push_raw_sample(raw(ACTION_HOVER_MOVE, 0.0));
        assert_eq!(state.pen_pointer_id(), None);
        state.push_raw_sample(raw(ACTION_HOVER_EXIT, 0.0));
        assert!(!state.pen_in_proximity());
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Unknown);
    }

    #[test]
    fn sample_and_file_queues_stay_bounded_and_parse_devices() {
        let mut state = AndroidMotionState::default();
        for i in 0..(MAX_SAMPLE_QUEUE + 32) {
            state.push_raw_sample(RawAndroidSample {
                x_px: i as f32,
                y_px: 10.0,
                pressure: 0.5,
                tilt_rad: 0.0,
                orientation_rad: 0.0,
                pointer_id: 1,
                action: ACTION_MOVE,
                tool_type: TOOL_TYPE_STYLUS,
                button_state: 0,
                event_time_ms: i as i64,
                ..RawAndroidSample::default()
            });
        }
        assert_eq!(state.drain_samples().len(), MAX_SAMPLE_QUEUE);

        let devices =
            parse_connected_devices_summary("S Pen|integrated\nWacom Intuos|external\n|invalid\n");
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].kind, PenDeviceKind::Integrated);
        assert_eq!(devices[1].kind, PenDeviceKind::External);
    }

    #[test]
    fn historical_move_and_hover_events_queue_and_wake_correctly() {
        let mut state = AndroidMotionState::default();

        // Consecutive hover moves coalesce cleanly and signal UI repaint wake.
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 200.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_HOVER_ENTER,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 10,
            ..RawAndroidSample::default()
        }));
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 120.0,
            y_px: 210.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 14,
            ..RawAndroidSample::default()
        }));
        assert_eq!(
            state.drain_point_events(),
            vec![AndroidStylusPointEvent::HoverMove {
                x_px: 120.0,
                y_px: 210.0,
            }]
        );

        // Pre-contact hover in the same frame as DOWN + MOVE is cleared before stroke moves.
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 150.0,
            y_px: 220.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 18,
            ..RawAndroidSample::default()
        }));
        assert!(!state.push_raw_sample(RawAndroidSample {
            x_px: 150.0,
            y_px: 220.0,
            pressure: 0.4,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 20,
            ..RawAndroidSample::default()
        }));

        // Historical sub-frame moves followed by the final ACTION_MOVE emit ordered geometry.
        assert!(!state.push_raw_sample(RawAndroidSample {
            x_px: 155.0,
            y_px: 225.0,
            pressure: 0.45,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_HISTORICAL_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 22,
            ..RawAndroidSample::default()
        }));
        assert!(!state.push_raw_sample(RawAndroidSample {
            x_px: 160.0,
            y_px: 230.0,
            pressure: 0.5,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 24,
            ..RawAndroidSample::default()
        }));
        assert_eq!(
            state.drain_point_events(),
            vec![
                AndroidStylusPointEvent::HistoricalMove {
                    pointer_id: 5,
                    x_px: 155.0,
                    y_px: 225.0,
                    pressure: 0.45,
                },
                AndroidStylusPointEvent::MoveCommit { pointer_id: 5 },
            ]
        );
        assert_eq!(state.drain_samples().len(), 6);

        // Post-lift hover + hover exit remain intact, and NaN coordinates are dropped.
        assert!(!state.push_raw_sample(RawAndroidSample {
            x_px: 160.0,
            y_px: 230.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_UP,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 28,
            ..RawAndroidSample::default()
        }));
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: f32::NAN,
            y_px: 240.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 30,
            ..RawAndroidSample::default()
        }));
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 170.0,
            y_px: 240.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 32,
            ..RawAndroidSample::default()
        }));
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 170.0,
            y_px: 240.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_HOVER_EXIT,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 36,
            ..RawAndroidSample::default()
        }));
        assert_eq!(
            state.drain_point_events(),
            vec![
                AndroidStylusPointEvent::HoverMove {
                    x_px: 170.0,
                    y_px: 240.0,
                },
                AndroidStylusPointEvent::HoverExit,
            ]
        );
    }

    #[test]
    fn point_events_queue_stays_bounded() {
        let mut state = AndroidMotionState::default();
        state.push_raw_sample(RawAndroidSample {
            x_px: 0.0,
            y_px: 10.0,
            pressure: 0.5,
            pointer_id: 3,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 0,
            ..RawAndroidSample::default()
        });
        for i in 0..(MAX_SAMPLE_QUEUE + 40) {
            state.push_raw_sample(RawAndroidSample {
                x_px: i as f32,
                y_px: 10.0,
                pressure: 0.5,
                tilt_rad: 0.0,
                orientation_rad: 0.0,
                pointer_id: 3,
                action: ACTION_HISTORICAL_MOVE,
                tool_type: TOOL_TYPE_STYLUS,
                button_state: 0,
                event_time_ms: (i + 1) as i64,
                ..RawAndroidSample::default()
            });
        }
        assert_eq!(state.drain_point_events().len(), MAX_SAMPLE_QUEUE);
    }

    #[test]
    fn compact_phone_dp_classification_respects_600dp_boundary() {
        assert_eq!(sanitize_smallest_screen_width_dp(-1), 0);
        assert_eq!(sanitize_smallest_screen_width_dp(0), 0);
        assert_eq!(sanitize_smallest_screen_width_dp(390), 390);

        assert!(!is_compact_phone_width_dp(0));
        assert!(is_compact_phone_width_dp(360));
        assert!(is_compact_phone_width_dp(390));
        assert!(is_compact_phone_width_dp(412));
        assert!(is_compact_phone_width_dp(599));
        assert!(!is_compact_phone_width_dp(600));
        assert!(!is_compact_phone_width_dp(768));
        assert!(!is_compact_phone_width_dp(1024));
    }

    #[test]
    fn file_events_preserve_external_open_payloads_within_queue_bound() {
        let mut state = AndroidMotionState::default();
        state.push_file_event(AndroidFileEvent::ExternalOpened {
            name: "Backup.pcraftpkg".into(),
            bytes: b"PCPK".to_vec(),
        });
        state.push_file_event(AndroidFileEvent::Opened {
            name: "Local.pcraft".into(),
            bytes: b"PCFT".to_vec(),
        });
        assert_eq!(
            state.drain_file_events(),
            vec![
                AndroidFileEvent::ExternalOpened {
                    name: "Backup.pcraftpkg".into(),
                    bytes: b"PCPK".to_vec(),
                },
                AndroidFileEvent::Opened {
                    name: "Local.pcraft".into(),
                    bytes: b"PCFT".to_vec(),
                },
            ]
        );
    }

    #[test]
    fn post_lift_and_stale_hover_proximity_expire_cleanly() {
        let mut state = AndroidMotionState::default();
        state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 100.0,
            pressure: 0.5,
            pointer_id: 0,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 1000,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_proximity());
        assert!(state.pen_in_contact());

        state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 100.0,
            pressure: 0.0,
            pointer_id: 0,
            action: ACTION_UP,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 1010,
            ..RawAndroidSample::default()
        });
        assert!(!state.pen_in_contact());
        assert!(state.pen_in_proximity());

        // Single finger within POST_LIFT_PROXIMITY_GRACE_MS keeps brief post-lift proximity.
        state.push_raw_sample(RawAndroidSample {
            x_px: 200.0,
            y_px: 200.0,
            pointer_id: 0,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_FINGER,
            pointer_count: 1,
            event_time_ms: 1050,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_proximity());

        // Second finger arriving (multi-finger zoom) expires post-lift proximity immediately.
        state.push_raw_sample(RawAndroidSample {
            x_px: 300.0,
            y_px: 200.0,
            pointer_id: 1,
            action: ACTION_POINTER_DOWN,
            tool_type: TOOL_TYPE_FINGER,
            pointer_count: 2,
            event_time_ms: 1060,
            ..RawAndroidSample::default()
        });
        assert!(!state.pen_in_proximity());
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Touch);

        // Post-lift also expires on wall-clock / timestamp timeout.
        state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 100.0,
            pressure: 0.4,
            pointer_id: 0,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 2000,
            ..RawAndroidSample::default()
        });
        state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 100.0,
            pressure: 0.0,
            pointer_id: 0,
            action: ACTION_UP,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 2010,
            ..RawAndroidSample::default()
        });
        state.expire_post_lift_if_elapsed(POST_LIFT_PROXIMITY_GRACE_MS + 1);
        assert!(!state.pen_in_proximity());
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Unknown);

        // Stale hover expires after STALE_HOVER_PROXIMITY_MS when finger touches.
        state.push_raw_sample(RawAndroidSample {
            x_px: 120.0,
            y_px: 120.0,
            distance: 5.0,
            pointer_id: 0,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 3000,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_proximity());
        state.push_raw_sample(RawAndroidSample {
            x_px: 400.0,
            y_px: 400.0,
            pointer_id: 0,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_FINGER,
            pointer_count: 1,
            event_time_ms: 3000 + STALE_HOVER_PROXIMITY_MS + 10,
            ..RawAndroidSample::default()
        });
        assert!(!state.pen_in_proximity());
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Touch);
    }

    #[test]
    fn hover_phantom_down_stays_hover_until_real_contact_and_zero_pressure_on_glass_draws() {
        let mut state = AndroidMotionState::default();

        // Phantom ACTION_DOWN while hovering above glass (`distance > 0`, `pressure <= 0.005`)
        // must NOT claim pen_pointer_id or emit non-zero pressure, and emits HoverPhantom + HoverMove.
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 150.0,
            y_px: 260.0,
            pressure: 0.002,
            distance: 3.5,
            pointer_id: 4,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 100,
            ..RawAndroidSample::default()
        }));
        assert!(!state.pen_in_contact());
        assert_eq!(state.pen_pointer_id(), None);
        assert!(state.pen_in_proximity());
        assert_eq!(
            state.drain_touch_transitions(),
            vec![AndroidTouchTransition {
                pointer_id: 4,
                phase: AndroidTouchPhase::Start,
                class: AndroidTouchClass::HoverPhantom,
                x_px: Some(150.0),
                y_px: Some(260.0),
            }]
        );
        assert_eq!(
            state.drain_point_events(),
            vec![AndroidStylusPointEvent::HoverMove {
                x_px: 150.0,
                y_px: 260.0,
            }]
        );

        // Once distance drops to 0.0 / pressure rises above threshold, it seamlessly promotes to contact.
        state.push_raw_sample(RawAndroidSample {
            x_px: 155.0,
            y_px: 265.0,
            pressure: 0.15,
            distance: 0.0,
            pointer_id: 4,
            action: ACTION_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 108,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_contact());
        assert_eq!(state.pen_pointer_id(), Some(4));
        assert_eq!(
            state.drain_touch_transitions(),
            vec![AndroidTouchTransition {
                pointer_id: 4,
                phase: AndroidTouchPhase::Start,
                class: AndroidTouchClass::Pen,
                x_px: Some(155.0),
                y_px: Some(265.0),
            }]
        );
        state.push_raw_sample(RawAndroidSample {
            x_px: 155.0,
            y_px: 265.0,
            pressure: 0.0,
            distance: 0.0,
            pointer_id: 4,
            action: ACTION_UP,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 120,
            ..RawAndroidSample::default()
        });
        let _ = state.drain_touch_transitions();

        // Zero-pressure pen WITHOUT hover distance (`distance == 0.0`) still acquires contact on DOWN.
        state.push_raw_sample(RawAndroidSample {
            x_px: 180.0,
            y_px: 280.0,
            pressure: 0.0,
            distance: 0.0,
            pointer_id: 4,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 140,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_contact());
        assert_eq!(state.pen_pointer_id(), Some(4));
        assert_eq!(
            state.drain_touch_transitions(),
            vec![AndroidTouchTransition {
                pointer_id: 4,
                phase: AndroidTouchPhase::Start,
                class: AndroidTouchClass::Pen,
                x_px: Some(180.0),
                y_px: Some(280.0),
            }]
        );
    }

    #[test]
    fn mixed_batch_residual_move_button_actions_cancel_flag_and_reset_work_safely() {
        let mut state = AndroidMotionState::default();

        // Residual pressure on ACTION_MOVE without ACTION_DOWN must NEVER acquire contact.
        state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 100.0,
            pressure: 0.08,
            pointer_id: 9,
            action: ACTION_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 10,
            ..RawAndroidSample::default()
        });
        assert_eq!(state.pen_pointer_id(), None);
        assert!(!state.pen_in_contact());
        let samples = state.drain_samples();
        assert_eq!(samples[0].pressure, 0.0);

        // Hovering button press/release updates barrel state without acquiring contact or pressure.
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 105.0,
            y_px: 105.0,
            pressure: 0.25,
            distance: 4.0,
            pointer_id: 9,
            action: ACTION_BUTTON_PRESS,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: BUTTON_STYLUS_PRIMARY,
            event_time_ms: 20,
            ..RawAndroidSample::default()
        }));
        assert!(!state.pen_in_contact());
        assert!(state.pen_in_proximity());
        assert!(state.barrel_down());
        assert_eq!(state.drain_samples()[0].pressure, 0.0);

        // Non-pen ACTION_POINTER_UP with MOTION_FLAG_CANCELED emits Cancel transition.
        state.push_raw_sample(RawAndroidSample {
            x_px: 300.0,
            y_px: 300.0,
            pointer_id: 2,
            action: ACTION_POINTER_UP,
            tool_type: TOOL_TYPE_FINGER,
            flags: MOTION_FLAG_CANCELED,
            event_time_ms: 30,
            ..RawAndroidSample::default()
        });
        assert_eq!(
            state.drain_touch_transitions(),
            vec![AndroidTouchTransition {
                pointer_id: 2,
                phase: AndroidTouchPhase::Cancel,
                class: AndroidTouchClass::NonPen,
                x_px: Some(300.0),
                y_px: Some(300.0),
            }]
        );

        // reset_input_state clears proximity, buttons, and emits HoverExit.
        assert!(state.reset_input_state());
        assert!(!state.pen_in_proximity());
        assert!(!state.barrel_down());
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Unknown);
        assert_eq!(
            state.drain_point_events().last(),
            Some(&AndroidStylusPointEvent::HoverExit)
        );
    }

    #[test]
    fn hover_proximity_expires_faster_on_multitouch_and_palm_lift_emits_cancel() {
        let mut state = AndroidMotionState::default();
        state.push_raw_sample(RawAndroidSample {
            x_px: 120.0,
            y_px: 120.0,
            distance: 4.0,
            pointer_id: 1,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 1000,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_proximity());

        // Single finger keeps hover alive below STALE_HOVER_PROXIMITY_MS (500ms).
        state.push_raw_sample(RawAndroidSample {
            x_px: 300.0,
            y_px: 300.0,
            pointer_id: 2,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_FINGER,
            pointer_count: 1,
            event_time_ms: 1200,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_proximity());

        // Multi-finger within POST_LIFT_PROXIMITY_GRACE_MS (150ms) preserves active hover.
        state.push_raw_sample(RawAndroidSample {
            x_px: 120.0,
            y_px: 120.0,
            distance: 4.0,
            pointer_id: 1,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 2000,
            ..RawAndroidSample::default()
        });
        state.push_raw_sample(RawAndroidSample {
            x_px: 350.0,
            y_px: 300.0,
            pointer_id: 3,
            action: ACTION_POINTER_DOWN,
            tool_type: TOOL_TYPE_FINGER,
            pointer_count: 2,
            event_time_ms: 2000 + POST_LIFT_PROXIMITY_GRACE_MS,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_proximity());

        // Multi-finger past POST_LIFT_PROXIMITY_GRACE_MS expires stale hover immediately.
        state.push_raw_sample(RawAndroidSample {
            x_px: 360.0,
            y_px: 300.0,
            pointer_id: 3,
            action: ACTION_POINTER_DOWN,
            tool_type: TOOL_TYPE_FINGER,
            pointer_count: 2,
            event_time_ms: 2000 + POST_LIFT_PROXIMITY_GRACE_MS + 1,
            ..RawAndroidSample::default()
        });
        assert!(!state.pen_in_proximity());
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Touch);

        // TOOL_TYPE_PALM on ACTION_UP / ACTION_POINTER_UP maps to AndroidTouchPhase::Cancel.
        let _ = state.drain_touch_transitions();
        state.push_raw_sample(RawAndroidSample {
            x_px: 400.0,
            y_px: 400.0,
            pointer_id: 8,
            action: ACTION_UP,
            tool_type: TOOL_TYPE_PALM,
            event_time_ms: 2500,
            ..RawAndroidSample::default()
        });
        state.push_raw_sample(RawAndroidSample {
            x_px: 410.0,
            y_px: 410.0,
            pointer_id: 9,
            action: ACTION_POINTER_UP,
            tool_type: TOOL_TYPE_PALM,
            event_time_ms: 2505,
            ..RawAndroidSample::default()
        });
        assert_eq!(
            state.drain_touch_transitions(),
            vec![
                AndroidTouchTransition {
                    pointer_id: 8,
                    phase: AndroidTouchPhase::Cancel,
                    class: AndroidTouchClass::NonPen,
                    x_px: Some(400.0),
                    y_px: Some(400.0),
                },
                AndroidTouchTransition {
                    pointer_id: 9,
                    phase: AndroidTouchPhase::Cancel,
                    class: AndroidTouchClass::NonPen,
                    x_px: Some(410.0),
                    y_px: Some(410.0),
                },
            ]
        );
    }

    #[test]
    fn expire_post_lift_if_elapsed_expires_stale_hover_too() {
        let mut state = AndroidMotionState::default();
        state.push_raw_sample(RawAndroidSample {
            x_px: 120.0,
            y_px: 140.0,
            distance: 6.0,
            pointer_id: 0,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 1000,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_proximity());

        state.expire_post_lift_if_elapsed(STALE_HOVER_PROXIMITY_MS);
        assert!(state.pen_in_proximity());

        state.expire_post_lift_if_elapsed(STALE_HOVER_PROXIMITY_MS + 1);
        assert!(!state.pen_in_proximity());
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Unknown);

        // Contact state must not expire via hover/post-lift wall timeout.
        state.push_raw_sample(RawAndroidSample {
            x_px: 120.0,
            y_px: 140.0,
            pressure: 0.5,
            pointer_id: 0,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 2000,
            ..RawAndroidSample::default()
        });
        state.expire_post_lift_if_elapsed(STALE_HOVER_PROXIMITY_MS + 1000);
        assert!(state.pen_in_contact());
        assert!(state.pen_in_proximity());
    }
}
