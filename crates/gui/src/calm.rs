// SPDX-License-Identifier: GPL-3.0-or-later
//! Keeps the background load display calm. One reading per second jumps from
//! value to value, so the App shows the average of the last few, and changes
//! its verdict only when the load has clearly crossed the limit.

#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::{CheckIdleArgs, IdleReading, evaluate_idle};

/// Readings in the average, one per second.
const WINDOW: usize = 5;
/// Failed readings in a row before the error is shown.
const ERRORS_SHOWN: usize = 3;
/// Once busy, the load must fall to this share of a limit to count as idle.
const RELEASE: f64 = 0.8;
/// Or it stays below the limits themselves for this long: a PC that idles just
/// under a limit must not count as busy for ever.
const SETTLED: Duration = Duration::from_secs(5);

/// The last readings of the monitor thread.
#[derive(Default)]
pub struct Recent {
    readings: VecDeque<IdleReading>,
    errors: usize,
    error: String,
}

impl Recent {
    pub fn push(&mut self, reading: Result<IdleReading, String>) {
        match reading {
            Ok(r) => {
                self.errors = 0;
                if self.readings.len() == WINDOW {
                    self.readings.pop_front();
                }
                self.readings.push_back(r);
            }
            Err(e) => {
                self.errors += 1;
                self.error = e;
            }
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The newest reading with the average CPU and GPU load of the last few.
    /// `None` until the first one.
    pub fn latest(&self) -> Option<Result<IdleReading, String>> {
        if self.errors >= ERRORS_SHOWN || (self.errors > 0 && self.readings.is_empty()) {
            return Some(Err(self.error.clone()));
        }
        let mut out = self.readings.back()?.clone();
        let mean = |values: &[f64]| (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64);
        let cpu: Vec<f64> = self.readings.iter().map(|r| r.background_cpu_pct).collect();
        out.background_cpu_pct = mean(&cpu)?;
        // One missed GPU counter must not blank the line.
        if let Some(known) = self.readings.iter().rfind(|r| r.background_gpu_pct.is_some()) {
            let gpu: Vec<f64> = self.readings.iter().filter_map(|r| r.background_gpu_pct).collect();
            out.background_gpu_pct = mean(&gpu);
            out.gpu_status = known.gpu_status.clone();
        }
        if let Some(known) = self.readings.iter().rfind(|r| r.vram_other_mib.is_some()) {
            out.vram_other_mib = known.vram_other_mib;
            out.vram_status = known.vram_status.clone();
        }
        Some(Ok(out))
    }
}

/// Whether the PC counts as busy, from one look to the next.
#[derive(Default)]
pub struct Verdict {
    busy: bool,
    under_since: Option<Instant>,
}

impl Verdict {
    pub fn update(&mut self, sample: &IdleReading, args: &CheckIdleArgs, now: Instant) -> bool {
        if !evaluate_idle(sample, args).0 {
            self.under_since = None;
            self.busy = true;
        } else {
            let since = *self.under_since.get_or_insert(now);
            let settled = now.saturating_duration_since(since) >= SETTLED;
            self.busy = self.busy && !settled && busy(sample, args, true);
        }
        self.busy
    }
}

/// Whether the load counts as busy, given that it did (`was_busy`) before.
fn busy(sample: &IdleReading, args: &CheckIdleArgs, was_busy: bool) -> bool {
    if !was_busy {
        return !evaluate_idle(sample, args).0;
    }
    let lower = CheckIdleArgs {
        max_cpu_pct: args.max_cpu_pct * RELEASE,
        max_gpu_pct: args.max_gpu_pct * RELEASE,
        ..args.clone()
    };
    !evaluate_idle(sample, &lower).0
}

/// One line on the verdict, for a place that is always there.
pub fn verdict_line(sample: &IdleReading, args: &CheckIdleArgs, busy: bool) -> String {
    let (idle, reasons) = evaluate_idle(sample, args);
    if !busy {
        return "Below your limits.".into();
    }
    if idle {
        return "Just below your limits. Waiting for it to settle.".into();
    }
    let plain: Vec<String> = reasons
        .iter()
        .map(|r| match r.split_once('=') {
            Some(("background_cpu", v)) => format!("CPU {v}"),
            Some(("background_gpu", v)) => format!("GPU {v}"),
            Some(("background_vram", v)) => format!("video memory of other programs {v}"),
            Some(("ram_available", v)) => format!("only {v} memory free"),
            Some(("gpu_counter", _)) => "GPU load not readable".into(),
            Some(("vram_counter", _)) => "video memory not readable".into(),
            _ => r.clone(),
        })
        .collect();
    format!("Over your limits: {}", plain.join(", "))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn reading(cpu: f64, gpu: Option<f64>) -> IdleReading {
        IdleReading {
            qpc_ticks: 1,
            qpc_hz: 1,
            qpc_ns: None,
            interval_s: 1.0,
            background_cpu_pct: cpu,
            windows_system_cpu_pct: None,
            windows_memory_compression_cpu_pct: None,
            windows_dwm_cpu_pct: None,
            background_gpu_pct: gpu,
            background_gpu_other_adapters_pct: None,
            render_adapter: None,
            vram_other_mib: gpu.map(|v| 800.0 + v),
            ram_total_mib: 32768.0,
            ram_other_mib: 9000.0,
            ram_available_mib: 20000.0,
            process_count: 240,
            gpu_status: if gpu.is_some() { "ok".into() } else { "error: no counter instance matched this query".into() },
            vram_status: if gpu.is_some() { "ok".into() } else { "error: no counter".into() },
            invalid_gpu_counters: 0,
            sampling_cost_ms: 1.0,
        }
    }

    #[test]
    fn a_load_just_below_the_limit_is_released_after_a_while() {
        let args = CheckIdleArgs { max_cpu_pct: 5.0, max_gpu_pct: 10.0, ..CheckIdleArgs::default() };
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let mut v = Verdict::default();
        assert!(!v.update(&reading(4.5, Some(1.0)), &args, at(0)), "below the limit from the start");
        assert!(v.update(&reading(60.0, Some(1.0)), &args, at(1)));
        assert!(v.update(&reading(4.5, Some(1.0)), &args, at(2)));
        // Over the limit again: the wait starts anew.
        assert!(v.update(&reading(5.5, Some(1.0)), &args, at(6)));
        assert!(v.update(&reading(4.5, Some(1.0)), &args, at(7)));
        assert!(v.update(&reading(4.5, Some(1.0)), &args, at(11)));
        assert!(!v.update(&reading(4.5, Some(1.0)), &args, at(12)));
        // Clearly below: free at once.
        assert!(v.update(&reading(60.0, Some(1.0)), &args, at(13)));
        assert!(!v.update(&reading(1.0, Some(1.0)), &args, at(14)));
    }

    #[test]
    fn one_spike_or_one_failed_counter_changes_nothing() {
        let args = CheckIdleArgs { max_cpu_pct: 10.0, max_gpu_pct: 10.0, ..CheckIdleArgs::default() };
        let mut r = Recent::default();
        assert!(r.latest().is_none());
        for _ in 0..5 {
            r.push(Ok(reading(4.0, Some(3.0))));
        }
        r.push(Ok(reading(25.0, None)));
        let s = r.latest().unwrap().unwrap();
        assert!((s.background_cpu_pct - 8.2).abs() < 1e-9 && s.background_gpu_pct == Some(3.0));
        assert!(!busy(&s, &args, false), "a single second over the limit");
        r.push(Err("x".into()));
        r.push(Err("x".into()));
        assert!(r.latest().unwrap().is_ok());
        r.push(Err("gone".into()));
        assert_eq!(r.latest().unwrap().unwrap_err(), "gone");
        r.push(Ok(reading(4.0, Some(3.0))));
        assert!(r.latest().unwrap().is_ok());
        r.clear();
        assert!(r.latest().is_none());
        r.push(Err("first".into()));
        assert!(r.latest().unwrap().is_err());
    }

    #[test]
    fn a_load_around_the_limit_does_not_flip_the_verdict() {
        let args = CheckIdleArgs { max_cpu_pct: 10.0, max_gpu_pct: 10.0, ..CheckIdleArgs::default() };
        let mut state = false;
        let states: Vec<bool> = [9.0, 11.0, 9.5, 10.5, 9.0, 8.1, 7.9, 9.5, 10.1]
            .iter()
            .map(|cpu| {
                state = busy(&reading(*cpu, Some(1.0)), &args, state);
                state
            })
            .collect();
        assert_eq!(states, [false, true, true, true, true, true, false, false, true]);
        assert_eq!(verdict_line(&reading(12.0, Some(1.0)), &args, true), "Over your limits: CPU 12.0%");
        assert!(verdict_line(&reading(9.0, Some(1.0)), &args, true).starts_with("Just below"));
        assert!(verdict_line(&reading(12.0, None), &args, true).contains("GPU load not readable"));
    }
}
