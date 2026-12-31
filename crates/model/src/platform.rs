// SPDX-License-Identifier: GPL-3.0-or-later
//! The system the title ran on. It decides how the numbers of a run were
//! read, so a run document names it and carries the definitions of its own
//! system; the verifier, which may run on another one, takes them from there.

use serde_json::{Value, json};

use crate::report::TELEMETRY_INTERVAL_S;
use crate::{background, framegen};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Platform {
    #[default]
    Windows,
    Linux,
}

impl Platform {
    /// The system this code was built for.
    pub const HOST: Self = if cfg!(target_os = "linux") { Self::Linux } else { Self::Windows };

    /// `measurement.platform`; a document of Windows has no such member.
    pub fn key(self) -> Option<&'static str> {
        match self {
            Self::Windows => None,
            Self::Linux => Some("linux"),
        }
    }

    /// The system of a run document, `None` for one this version does not know.
    pub fn of(doc: &Value) -> Option<Self> {
        match doc.pointer("/measurement/platform") {
            None => Some(Self::Windows),
            Some(v) => (v.as_str() == Self::Linux.key()).then_some(Self::Linux),
        }
    }

    /// `frame_generation.method`: how the presented pictures are counted.
    pub fn frame_generation_method(self) -> &'static str {
        match self {
            Self::Windows => framegen::METHOD,
            Self::Linux => framegen::METHOD_PORT,
        }
    }

    /// `telemetry.source` of the process's own memory.
    pub const fn memory_source(self) -> &'static str {
        match self {
            Self::Windows => "psapi",
            Self::Linux => "procfs",
        }
    }

    /// The definitions that differ from Windows' ([`crate::report::definitions_json`]).
    pub(crate) fn definitions(self) -> Vec<(&'static str, Value)> {
        match self {
            Self::Windows => Vec::new(),
            Self::Linux => linux_definitions(),
        }
    }
}

fn linux_definitions() -> Vec<(&'static str, Value)> {
    vec![
        ("telemetry", json!(format!("Sampled every {TELEMETRY_INTERVAL_S} s during the measurement (samples after the last measured frame are left out), from the kernel's /proc/self/status of this process: process_ram_mb = VmRSS (memory in RAM, file pages included), commit_mb = RssAnon + VmSwap (the process's own memory in RAM or swapped out; memory it reserved but never touched is not in it, so it is not Windows' private commit and the two are not comparable). vram_mb, shared_vram_mb and their budgets are null: video memory is not sampled. Every *_mb value is in MiB (2^20 bytes). *_peak_mb = maximum of the series."))),
        ("capture_qpc_window", json!("Monotonic measurement window under run.* (qpc_hz, capture_start_qpc_ticks, capture_end_qpc_ticks, capture_start_qpc_ns, capture_end_qpc_ns): external collectors align samples to the half-open interval [capture_start_qpc_ns, capture_end_qpc_ns). The clock is the one the port gives the title as its performance counter: CLOCK_MONOTONIC_RAW in ticks of 100 ns, checked against that clock before every series. Nanoseconds are derived from ticks and qpc_hz in 128-bit integer arithmetic. null when not recorded.")),
        ("overlay", json!("There is no status overlay on Linux: mode is always off. The port's own short messages are drawn into the title's frames, so a run starts only once the last one is gone and none is shown until the run is over: shown_while_measuring is always false. null = not recorded.")),
        ("frame_generation", json!(format!("Pictures the port sent to the screen in the measured window, generated ones included, divided by the title frames of the window (CSV rows). The port keeps the running total itself; VIrage reads it at every title frame and takes the difference between the two edges of the window. ratio >= {} = generated pictures (fg_detected), multiplier_est = round(ratio). swap_chains is null: the total does not tell them apart. status = unavailable when the port does not count its pictures.", framegen::FG_RATIO_THRESHOLD))),
        ("background", json!(background_definition())),
    ]
}

fn background_definition() -> String {
    format!(
        "Every process except the title's, numbers only (no names), from the kernel's /proc. Process count: the running processes without the kernel's own threads (average and peak; null when the kernel does not list its threads). RAM in use by others = MemTotal - MemAvailable - the title's resident memory; it therefore includes the kernel and drivers. CPU of others = busy time of all processors (/proc/stat) - the title's (/proc/self/stat), as a share of all processors; it therefore includes the kernel's own threads, and the windows_* members are null. The video memory and GPU load of others are not read (vram_status and gpu_status say so), so they decide nothing here. One sample every {} s from the start of the measurement plus a 1 s baseline before the run. ELEVATED_BACKGROUND_LOAD when cpu_other_avg >= {} % or ram_available_min < {} MiB.",
        background::INTERVAL_S,
        background::CPU_OTHER_AVG_MAX_PCT,
        background::RAM_AVAILABLE_MIN_MIB
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::report::definitions_json;
    use crate::report::tests::sample_report;

    #[test]
    fn a_linux_document_names_no_windows_source() {
        let mut r = sample_report(1, 60.0, true);
        r.platform = Platform::Linux;
        let doc = r.to_json(&Config::default());
        assert_eq!(Platform::of(&doc), Some(Platform::Linux));
        let text = doc["definitions"].to_string() + &doc["measurement"].to_string() + &doc["frame_generation"].to_string();
        for api in ["K32", "GetProcess", "GetSystem", "PDH", "DXGI IDXGI", "ETW", "etw_"] {
            assert!(!text.contains(api), "{api}: {text}");
        }
        // Every Linux text replaces one that exists, and only those differ.
        let windows = definitions_json(Platform::Windows);
        let own: Vec<&str> = Platform::Linux.definitions().iter().map(|d| d.0).collect();
        for (k, v) in doc["definitions"].as_object().unwrap() {
            assert_eq!(v != &windows[k], own.contains(&k.as_str()), "{k}");
        }
        assert!(own.iter().all(|k| windows.get(k).is_some()));
    }

    #[test]
    fn a_windows_document_is_as_it_was() {
        let doc = sample_report(1, 60.0, true).to_json(&Config::default());
        assert!(doc["measurement"].get("platform").is_none());
        assert_eq!(doc["frame_generation"]["method"], json!("etw_dxgi_present_events"));
        assert_eq!(Platform::of(&doc), Some(Platform::Windows));
        assert_eq!(Platform::of(&json!({ "measurement": { "platform": "beos" } })), None);
    }
}
