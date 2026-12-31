// SPDX-License-Identifier: GPL-3.0-or-later
//! What the player sees and presses on Linux: the port's key action and its
//! toasts. There is no overlay window and no sound.
//!
//! A toast is drawn into the title's frames, so none is shown from the start
//! of a flight to its end, and a flight waits for the last one before it to
//! go ([`message_left`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;
use virage_model::config::{Config, OverlayMode};
use virage_model::report::OverlayRecord;

use crate::worker::Context;

/// Shows a message for that many milliseconds.
pub type Toast = Box<dyn Fn(&str, u32) + Send + Sync>;

static TOAST: OnceLock<Toast> = OnceLock::new();
static TOGGLE: AtomicBool = AtomicBool::new(false);
/// When the last toast is gone.
static MESSAGES_END: Mutex<Option<Instant>> = Mutex::new(None);

/// The player's key: starts a series, or cancels the one that flies.
pub fn request_toggle() {
    TOGGLE.store(true, Ordering::Release);
}

pub(crate) fn set_toast(toast: Toast) {
    let _ = TOAST.set(toast);
}

pub(crate) fn toast(msg: &str, ms: u32) {
    if let Some(t) = TOAST.get() {
        t(msg, ms);
        let gone = Instant::now() + Duration::from_millis(ms.into());
        let mut end = MESSAGES_END.lock().unwrap_or_else(PoisonError::into_inner);
        *end = (*end).max(Some(gone));
    }
}

/// How long a toast stays on the screen from now on.
pub(crate) fn message_left() -> Duration {
    let end = *MESSAGES_END.lock().unwrap_or_else(PoisonError::into_inner);
    end.map_or(Duration::ZERO, |end| end.saturating_duration_since(Instant::now()))
}

pub(crate) struct Hotkey;

impl Hotkey {
    pub(crate) fn pressed(&mut self) -> bool {
        TOGGLE.swap(false, Ordering::AcqRel)
    }
}

pub(crate) fn beep_start(_on: bool) {}
pub(crate) fn beep_fail(_on: bool) {}
pub(crate) fn beep_result(_on: bool, _ok: bool) {}

pub(crate) fn set_session_view(_ctx: &Context, _c: &Config) {}
/// The port that asked for the automatic series shows its own progress.
pub(crate) fn set_waiting(_startup: bool) {}
/// Warnings are in the log and in the run's report.
pub(crate) fn warn_panel(_msg: impl Into<String>) {}
pub(crate) fn clear_series_notices() {}

pub(crate) fn set_folder_failed() {
    toast("VIrage: the results folder cannot be made. See VIrage.log", 8_000);
}

pub(crate) fn set_pause(next: usize, pause: Duration) {
    // Gone before the pause is over.
    if pause >= Duration::from_secs(3) {
        toast(&format!("VIrage: run {} starts soon", next + 1), 2_000);
    }
}

pub(crate) fn set_preparing(_index: usize) {}
pub(crate) fn set_flying(_index: usize) {}
pub(crate) fn set_writing(_index: usize) {}
pub(crate) fn ensure_overlay_hidden() {}

pub(crate) fn overlay_record(_run_id: u64) -> Option<OverlayRecord> {
    Some(OverlayRecord {
        mode: OverlayMode::Off,
        shown_while_measuring: false,
    })
}

/// The measured runs of a series as its last toast sums them up.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Tally {
    measured: usize,
    valid: usize,
    /// Means over the valid measured runs (as the series summary takes them).
    avg_fps: Option<f64>,
    low_1pct_fps: Option<f64>,
}

impl Tally {
    pub(crate) fn of(docs: &[(String, Value)]) -> Self {
        let measured: Vec<&Value> = docs.iter().map(|(_, d)| d).filter(|d| d["is_warmup_run"] != Value::Bool(true)).collect();
        let valid: Vec<&Value> = measured.iter().copied().filter(|d| d["valid"] == Value::Bool(true)).collect();
        let mean = |key: &str| {
            let v: Vec<f64> = valid.iter().filter_map(|d| d[key].as_f64()).collect();
            (!v.is_empty() && v.len() == valid.len()).then(|| v.iter().sum::<f64>() / v.len() as f64)
        };
        Self {
            measured: measured.len(),
            valid: valid.len(),
            avg_fps: mean("avg_fps"),
            low_1pct_fps: mean("low_1pct_avg_fps"),
        }
    }

    fn text(&self, ok: bool, cancelled: bool, files_ok: bool) -> String {
        if !files_ok {
            "VIrage: a result file is missing or failed its check. See VIrage.log".to_owned()
        } else if cancelled {
            format!("VIrage: cancelled, {} measured run(s) written", self.measured)
        } else if !ok {
            format!("VIrage: {} of {} runs valid. See VIrage.log", self.valid, self.measured)
        } else {
            match (self.avg_fps, self.low_1pct_fps) {
                (Some(a), Some(l)) => format!("VIrage: done. Average {a:.1} fps, 1% low {l:.1}"),
                _ => "VIrage: done".to_owned(),
            }
        }
    }

    pub(crate) fn finish(self, ok: bool, cancelled: bool, files_ok: bool, _folder: &str) {
        toast(&self.text(ok, cancelled, files_ok), 10_000);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_flight_waits_for_the_longest_toast() {
        set_toast(Box::new(|_, _| {}));
        toast("long", 60_000);
        toast("short", 1_000);
        let left = message_left();
        assert!(left > Duration::from_secs(50) && left <= Duration::from_secs(60), "{left:?}");
    }

    #[test]
    fn the_last_toast_sums_up_the_valid_measured_runs() {
        let doc = |warm: bool, valid: bool, fps: f64| {
            ("run.json".to_owned(), json!({"is_warmup_run": warm, "valid": valid, "avg_fps": fps, "low_1pct_avg_fps": fps / 2.0}))
        };
        // The prewarm and the invalid run count in no mean.
        let t = Tally::of(&[doc(true, true, 10.0), doc(false, true, 60.0), doc(false, true, 80.0), doc(false, false, 5.0)]);
        assert_eq!((t.measured, t.valid), (3, 2));
        assert_eq!(t.text(true, false, true), "VIrage: done. Average 70.0 fps, 1% low 35.0");
        assert_eq!(t.text(false, false, true), "VIrage: 2 of 3 runs valid. See VIrage.log");
        assert_eq!(t.text(false, true, true), "VIrage: cancelled, 3 measured run(s) written");
        assert!(t.text(true, false, false).contains("failed its check"));
    }
}
