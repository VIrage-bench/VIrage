// SPDX-License-Identifier: GPL-3.0-or-later
//! The two title hooks as the port's mod calls them, open only while a
//! series flies, with their own cost measured.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::presents;
use crate::runtime::{self, Runtime, qpc_now};

/// Nonzero while the hooks have work. The port checks it before it calls
/// them, so in normal play they cost that check and nothing else.
pub static GATE: AtomicU64 = AtomicU64::new(0);

/// Calls of one hook with the time spent in them, in clock ticks.
struct Cost {
    calls: AtomicU64,
    ticks: AtomicU64,
    worst: AtomicU64,
}

static CAMERA: Cost = Cost::new();
static SCRIPT: Cost = Cost::new();

impl Cost {
    const fn new() -> Self {
        Self {
            calls: AtomicU64::new(0),
            ticks: AtomicU64::new(0),
            worst: AtomicU64::new(0),
        }
    }

    fn add(&self, ticks: u64) {
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.ticks.fetch_add(ticks, Ordering::Relaxed);
        self.worst.fetch_max(ticks, Ordering::Relaxed);
    }

    /// `(calls, average, worst)` in microseconds since the last call of this.
    fn take(&self, freq: u64) -> (u64, f64, f64) {
        let us = |t: u64| t as f64 * 1e6 / freq as f64;
        let calls = self.calls.swap(0, Ordering::Relaxed);
        let ticks = self.ticks.swap(0, Ordering::Relaxed);
        let worst = self.worst.swap(0, Ordering::Relaxed);
        (calls, us(ticks) / calls.max(1) as f64, us(worst))
    }
}

/// `camManager::CommitRenderedFrame` is about to run on this thread.
///
/// # Safety
/// As [`runtime::commit_frame`].
pub unsafe fn camera(frame: usize) {
    let from = qpc_now();
    if let Some(rt) = runtime::get() {
        presents::note_frame(rt.title.engine_qpc());
    }
    // SAFETY: the caller's.
    unsafe { runtime::commit_frame(frame) };
    CAMERA.add(qpc_now().saturating_sub(from));
}

/// `scrThread::UpdateAll` is about to run on this thread.
///
/// # Safety
/// As [`runtime::script_tick`].
pub unsafe fn script() {
    let from = qpc_now();
    // SAFETY: the caller's.
    unsafe { runtime::script_tick() };
    SCRIPT.add(qpc_now().saturating_sub(from));
}

pub(super) fn open() {
    GATE.store(1, Ordering::Release);
}

/// Closes the gate for good: the session is over.
pub(super) fn close() {
    GATE.store(0, Ordering::Release);
}

/// Closes the gate once nothing is left to do (a player or an environment
/// still to be restored keeps it open); `true` if it closed now.
pub(super) fn close_when_settled(rt: &Runtime) -> bool {
    GATE.load(Ordering::Relaxed) != 0 && rt.settled() && {
        GATE.store(0, Ordering::Release);
        true
    }
}

/// What the hooks cost since the last call, for the log.
pub(super) fn cost_text(freq: u64) -> String {
    [("camera", &CAMERA), ("script", &SCRIPT)]
        .map(|(name, cost)| {
            let (calls, average, worst) = cost.take(freq);
            format!("{name} hook: {calls} calls, average {average:.1} us, worst {worst:.1} us")
        })
        .join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hook_cost_is_averaged_and_starts_over() {
        let c = Cost::new();
        for t in [10, 20, 60] {
            c.add(t);
        }
        // 10 MHz: 10 ticks are a microsecond.
        assert_eq!(c.take(10_000_000), (3, 3.0, 6.0));
        assert_eq!(c.take(10_000_000), (0, 0.0, 0.0));
    }
}
