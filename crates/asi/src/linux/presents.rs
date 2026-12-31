// SPDX-License-Identifier: GPL-3.0-or-later
//! The frame-generation check on Linux: the port's own running total of the
//! pictures it sent to the screen. The camera hook notes the total at every
//! title frame, so the pictures of the measured window are the difference
//! between the totals at its two edges.

use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use virage_model::framegen::FrameGenCheck;

/// The pictures sent to the screen since the port started, generated ones
/// included; `None` when the port does not count them.
pub type PicturesSent = Box<dyn Fn() -> Option<u64> + Send + Sync>;

/// `(frame stamp, total)` of every title frame since the trace started.
type Totals = Vec<(u64, u64)>;

/// Room for nine minutes at 120 fps before the list has to grow.
const ROOM: usize = 1 << 16;

static SENT: OnceLock<PicturesSent> = OnceLock::new();
/// `Some` while a trace runs.
static TOTALS: Mutex<Option<Totals>> = Mutex::new(None);

pub(super) fn set_counter(sent: PicturesSent) {
    let _ = SENT.set(sent);
}

fn sent() -> Option<u64> {
    SENT.get().and_then(|sent| sent())
}

fn totals() -> MutexGuard<'static, Option<Totals>> {
    TOTALS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The camera hook: the title frame stamped `qpc` is being committed.
pub(super) fn note_frame(qpc: u64) {
    if let Some(totals) = totals().as_mut()
        && let Some(sent) = sent()
    {
        totals.push((qpc, sent));
    }
}

/// The pictures sent between the title frames stamped `start` and `end`.
fn sent_between(totals: &[(u64, u64)], start: u64, end: u64) -> Option<u64> {
    let at = |edge: u64| totals[..totals.partition_point(|t| t.0 <= edge)].last().map(|t| t.1);
    at(end)?.checked_sub(at(start)?)
}

/// Why the count is not available.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceError(&'static str);

impl TraceError {
    /// The `frame_generation.status` text of the report.
    pub fn status(&self) -> String {
        format!("unavailable: {}", self.0)
    }
}

/// The pictures sent in a window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowCount {
    /// `None`: the total was not noted at both edges.
    pub presented: Option<u64>,
    pub dropped: u64,
    pub lost: u64,
}

impl WindowCount {
    /// Every picture of the window was seen: a running total loses none.
    pub fn complete(&self) -> bool {
        self.dropped == 0 && self.lost == 0
    }

    /// The verdict against the title's frames in the window.
    pub fn check(&self, title_frames: u64) -> FrameGenCheck {
        match self.presented {
            Some(sent) => FrameGenCheck::sent_by_port(sent, title_frames),
            None => FrameGenCheck::unavailable("the port's picture total was not read at both ends of the measured window"),
        }
    }
}

/// A running count, one at a time.
pub struct PresentTrace(());

impl PresentTrace {
    pub fn start() -> Result<Self, TraceError> {
        if sent().is_none() {
            return Err(TraceError("the port does not count the pictures it sends to the screen"));
        }
        *totals() = Some(Vec::with_capacity(ROOM));
        Ok(Self(()))
    }

    /// Nothing is still on its way, so nothing is waited for.
    pub fn count(&self, start_qpc: i64, end_qpc: i64, _wait: Duration) -> WindowCount {
        WindowCount {
            presented: totals().as_deref().and_then(|t| sent_between(t, start_qpc as u64, end_qpc as u64)),
            ..WindowCount::default()
        }
    }

    pub fn foreign_events(&self) -> u64 {
        0
    }
}

impl Drop for PresentTrace {
    fn drop(&mut self) {
        // Freed after the lock is given back.
        let noted = totals().take();
        drop(noted);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn the_window_is_the_difference_between_the_totals_at_its_edges() {
        let totals = [(100, 7), (110, 9), (120, 11), (130, 13)];
        assert_eq!(sent_between(&totals, 110, 130), Some(4));
        // The last total noted by then, when a frame has none of its own.
        assert_eq!(sent_between(&totals, 115, 130), Some(4));
        assert_eq!(sent_between(&totals, 90, 130), None, "nothing noted before the start");
        assert_eq!(sent_between(&[], 110, 130), None);
    }

    #[test]
    fn a_trace_counts_what_the_port_sent_while_frames_were_committed() {
        static TOTAL: AtomicU64 = AtomicU64::new(0);
        assert_eq!(
            PresentTrace::start().err().map(|e| e.status()).as_deref(),
            Some("unavailable: the port does not count the pictures it sends to the screen")
        );
        set_counter(Box::new(|| Some(TOTAL.load(Ordering::Relaxed)).filter(|&n| n != 0)));
        assert!(PresentTrace::start().is_err(), "nothing sent yet");

        // Two pictures for each title frame.
        TOTAL.store(1000, Ordering::Relaxed);
        note_frame(1);
        let trace = PresentTrace::start().expect("the port counts");
        for qpc in 10..=20 {
            TOTAL.fetch_add(2, Ordering::Relaxed);
            note_frame(qpc);
        }
        let c = trace.count(12, 20, Duration::ZERO);
        assert_eq!(c.presented, Some(16));
        assert_eq!(c.check(8).short(), "FG:x2");
        assert_eq!(trace.count(1, 20, Duration::ZERO).presented, None, "noted before the trace");
        assert_eq!(trace.count(1, 20, Duration::ZERO).check(8).detected(), None);
        drop(trace);
        assert!(totals().is_none(), "nothing is noted without a trace");
    }
}
