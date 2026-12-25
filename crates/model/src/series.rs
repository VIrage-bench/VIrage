// SPDX-License-Identifier: GPL-3.0-or-later
//! Multi-run series: `series_summary.json` / `series_summary.txt`, and the
//! A/B comparison of two series used by the runner.
//!
//! Aggregates are taken over *valid* runs only; invalid runs are listed with
//! their reason. Run-to-run noise is reported two ways:
//! - `cv_pct`: sample standard deviation / mean * 100,
//! - `spread_pct`: (max - min) / mean * 100.
//!
//! An A/B difference is judged with Welch's t-test at 95 % ([`crate::welch`]),
//! from the noise both series measured themselves: `range_pct` is where the
//! real change likely is, and the difference is `beyond_noise` when it is
//! larger than `noise_pct`, half of that range but at least
//! [`MIN_CHANGE_PCT`] (runs under a frame cap hardly vary: any difference
//! would count). A side with fewer than [`MIN_RUNS_FOR_VERDICT`] valid runs
//! says too little about its noise: then the comparison gives the numbers
//! without a range or a verdict (`null`). When one side's mean is zero (e.g. no
//! hitches at all), the difference counts only if the min..max ranges of A and
//! B do not overlap; from zero, `delta_pct` is undefined (`null`). Such a
//! change, hitch counts and the worst frame have no range: few and uneven
//! values, which the test's range does not fit.
//!
//! A comparison judges up to 19 numbers, and with that many some differ by
//! chance. The average FPS stands on its own; every other difference beyond
//! the noise is `maybe` real (`"chance"`) unless it also holds in Holm's test
//! over all of them (S. Holm, Scand. J. Statist. 6, 1979). Memory shifts with
//! every game start, so its differences are `maybe` (`"game_start"`) unless
//! every run of both sides had a game start of its own.
//!
//! `advice` says when a comparison is not fair (one side has too few runs for
//! the other, [`fair_minimum`]) or a rough estimate (3 runs on a side), and
//! what to run; or, as a plain note, that small differences may not show up.
//!
//! `warnings` are generated from the run documents (mixed routes, hosts,
//! labels or builds, runs that were the first flight of their game process,
//! suspected cold caches, frame generation that differs between runs, runs
//! with elevated background load, game settings that differ between runs)
//! and recomputed by the verifier, like `comparability`; `notes` are
//! free-form text from the caller.
//!
//! `comparability` and its warnings (frame generation, background load,
//! game settings) speak about the runs behind the aggregates, the valid
//! measured runs: a run that was skipped or invalidated does not make the
//! results incomparable. Its own values stay in its row of `runs`.

use crate::report::StoryIntro;
use serde_json::{Value, json};

pub const SERIES_SCHEMA: &str = "virage.series";
/// Legacy v0.1 series summary schema accepted across 1.x (#49).
pub const LEGACY_SERIES_SCHEMA: &str = "benchflight.series";
/// Valid runs each side needs for an A/B verdict.
pub const MIN_RUNS_FOR_VERDICT: u64 = 3;
/// The runs a side to recommend at least; the more, the better.
pub const RECOMMENDED_RUNS: u64 = 4;
/// With fewer runs than this on both sides together, a change of twice the
/// noise is found in less than 80 % of cases (simulated; 60 % at 4 and 4).
pub const SMALL_CHANGES_FROM_TOTAL: u64 = 12;
/// A smaller difference never counts, however little the runs vary.
pub const MIN_CHANGE_PCT: f64 = 0.25;
pub const COMPARE_SCHEMA: &str = "virage.compare";
/// 2: `noise_pct` is the smallest difference that counts (1: the larger
/// spread of the two sides).
pub const COMPARE_SCHEMA_VERSION: u32 = 2;
/// Legacy v0.1 comparison schema accepted across 1.x (#49).
pub const LEGACY_COMPARE_SCHEMA: &str = "benchflight.compare";

/// True when `(schema, mod.name)` form a valid series pair (`("virage.series", "VIrage")`
/// or legacy `("benchflight.series", "BenchFlight")`).
pub fn series_schema_matches_mod_name(schema: &str, mod_name: &str) -> bool {
    matches!(
        (schema, mod_name),
        (SERIES_SCHEMA, crate::report::MOD_NAME) | (LEGACY_SERIES_SCHEMA, crate::report::LEGACY_MOD_NAME)
    )
}

/// True for the current `virage.series` schema or legacy `benchflight.series`.
pub fn is_series_schema(schema: &str) -> bool {
    matches!(schema, SERIES_SCHEMA | LEGACY_SERIES_SCHEMA)
}

/// True for the current `virage.compare` schema or legacy `benchflight.compare`.
pub fn is_compare_schema(schema: &str) -> bool {
    matches!(schema, COMPARE_SCHEMA | LEGACY_COMPARE_SCHEMA)
}

/// Aggregated metrics and whether a higher value is better.
pub const METRICS: &[(&str, bool)] = &[
    ("avg_fps", true),
    ("low_1pct_avg_fps", true),
    ("low_0_1pct_avg_fps", true),
    ("p99_fps", true),
    ("p99_9_fps", true),
    ("p50_ms", false),
    ("p95_ms", false),
    ("p99_ms", false),
    ("p99_9_ms", false),
    ("worst_ms", false),
    ("delta_p95_ms", false),
    ("stutter_pct", false),
    ("hitches_50ms", false),
    ("hitches_100ms", false),
    ("hitches_250ms", false),
    ("vram_peak_mb", false),
    ("shared_vram_peak_mb", false),
    ("process_ram_peak_mb", false),
    ("commit_peak_mb", false),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    pub n: usize,
    pub mean: f64,
    pub median: f64,
    pub min: f64,
    pub max: f64,
    pub stddev: f64,
    pub cv_pct: f64,
    pub spread_pct: f64,
}

pub fn summarize(values: &[f64]) -> Option<Summary> {
    if values.is_empty() || values.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let n = values.len();
    let mean = values.iter().sum::<f64>() / n as f64;
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let median = if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    };
    let stddev = if n > 1 {
        (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1) as f64).sqrt()
    } else {
        0.0
    };
    let rel = |v: f64| {
        if mean.abs() > f64::EPSILON {
            v / mean.abs() * 100.0
        } else {
            0.0
        }
    };
    Some(Summary {
        n,
        mean,
        median,
        min: sorted[0],
        max: sorted[n - 1],
        stddev,
        cv_pct: rel(stddev),
        spread_pct: rel(sorted[n - 1] - sorted[0]),
    })
}

fn r(v: f64, d: i32) -> f64 {
    let f = 10f64.powi(d);
    (v * f).round() / f
}

fn summary_json(s: &Summary) -> Value {
    json!({
        "n": s.n,
        "mean": r(s.mean, 4),
        "median": r(s.median, 4),
        "min": r(s.min, 4),
        "max": r(s.max, 4),
        "stddev": r(s.stddev, 4),
        "cv_pct": r(s.cv_pct, 3),
        "spread_pct": r(s.spread_pct, 3),
    })
}

/// `FG:Off`, `FG:x2` or `FG:?` (not measured or unavailable).
fn fg_short(doc: &Value) -> String {
    doc.get("frame_generation")
        .and_then(crate::framegen::FrameGenCheck::from_json)
        .map_or_else(|| "FG:?".to_owned(), |f| f.short())
}

/// `CLEAN` / `ELEVATED_BACKGROUND_LOAD`, `None` when not sampled.
fn cleanliness(doc: &Value) -> Option<&str> {
    doc.pointer("/background/system_cleanliness").and_then(Value::as_str)
}

/// The first `max` items joined with `sep`, then `and N more`.
pub(crate) fn limited(items: &[String], max: usize, sep: &str) -> String {
    let shown = items.iter().take(max).cloned().collect::<Vec<_>>().join(sep);
    if items.len() > max {
        format!("{shown} and {} more", items.len() - max)
    } else {
        shown
    }
}

/// The settings comparison of the measured runs ([`crate::settings::compare`]).
fn settings_compare(runs: &[&(String, Value)]) -> Value {
    let pairs: Vec<(&str, &Value)> = runs.iter().map(|(f, d)| (f.as_str(), d)).collect();
    crate::settings::compare(&pairs)
}

/// What makes the results comparable: one frame generation state, a clean
/// machine and the same game settings in every run behind the aggregates
/// (`runs` = the valid measured runs).
fn comparability(runs: &[&(String, Value)]) -> Value {
    let mut fg: Vec<String> = runs.iter().map(|(_, d)| fg_short(d)).collect();
    fg.sort();
    fg.dedup();
    let elevated: Vec<u64> = runs
        .iter()
        .filter(|(_, d)| cleanliness(d) == Some(crate::background::ELEVATED))
        .map(|(_, d)| d.pointer("/run/index").and_then(Value::as_u64).unwrap_or(0))
        .collect();
    let sampled = runs.iter().filter(|(_, d)| cleanliness(d).is_some()).count();
    let cold_start: Vec<u64> = runs
        .iter()
        .filter(|(_, d)| d.get("first_flight_in_process") == Some(&Value::Bool(true)))
        .map(|(_, d)| d.pointer("/run/index").and_then(Value::as_u64).unwrap_or(0))
        .collect();
    let clean = if !elevated.is_empty() {
        crate::background::ELEVATED
    } else if sampled == 0 {
        "NOT_SAMPLED"
    } else if sampled < runs.len() {
        "INCOMPLETE"
    } else {
        crate::background::CLEAN
    };
    let settings = settings_compare(runs);
    let mut out = json!({
        "frame_generation": match fg.as_slice() {
            [] => "FG:?".to_owned(),
            [one] => one.clone(),
            _ => "MIXED".to_owned(),
        },
        "system_cleanliness": clean,
        "background_sampled_runs": sampled,
        "elevated_runs": elevated,
        "cold_start_runs": cold_start,
        "settings": settings["verdict"],
        "settings_differences": settings["differences"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| d["setting"].clone())
            .collect::<Vec<_>>(),
    });
    // The runs measured while the story introduction ran (a much lighter
    // scene). Only when the runs record it, so the summaries of runs written
    // before it was recorded recompute unchanged.
    if runs.iter().any(|(_, d)| d.get("story_intro").is_some()) {
        out["story_intro_runs"] = json!(story_intro_runs(runs, StoryIntro::Running));
    }
    // The port's settings, when the runs record them: those of the first run,
    // and the runs whose settings differ from it.
    let ports: Vec<(u64, &Value)> = runs
        .iter()
        .filter_map(|(_, d)| {
            let p = d.get("port_settings").filter(|p| !p.is_null())?;
            Some((d.pointer("/run/index").and_then(Value::as_u64).unwrap_or(0), p))
        })
        .collect();
    if let Some((_, first)) = ports.first() {
        out["port_settings"] = (*first).clone();
        out["port_settings_differ_runs"] = json!(
            ports
                .iter()
                .filter(|(_, p)| p.get("fingerprint") != first.get("fingerprint"))
                .map(|(i, _)| *i)
                .collect::<Vec<_>>()
        );
    }
    out
}

/// The run numbers of `runs` whose `story_intro` is `state`.
fn story_intro_runs(runs: &[&(String, Value)], state: StoryIntro) -> Vec<u64> {
    runs.iter()
        .filter(|(_, d)| d.get("story_intro").and_then(Value::as_str) == Some(state.key()))
        .map(|(_, d)| d.pointer("/run/index").and_then(Value::as_u64).unwrap_or(0))
        .collect()
}

fn s(doc: &Value, ptr: &str) -> String {
    doc.pointer(ptr)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

/// Builds `series_summary.json` from `(file name, run document)` pairs.
/// A prewarm run (`"is_warmup_run": true`) is listed under `prewarm` and is
/// never part of the runs, aggregates or warnings.
pub fn series_summary(runs: &[(String, Value)], runs_planned: u32, notes: Vec<String>) -> Value {
    let is_prewarm = |d: &Value| d.get("is_warmup_run") == Some(&Value::Bool(true));
    let prewarm = runs.iter().find(|(_, d)| is_prewarm(d)).map(|(file, d)| {
        json!({
            "file": file,
            "valid": d.get("valid"),
            "invalid_reason": d.get("invalid_reason"),
            "avg_fps": d.get("avg_fps"),
            "hitches_250ms": d.get("hitches_250ms"),
            "suspected_cold_cache": d.get("suspected_cold_cache"),
            "report_sha256": d.pointer("/integrity/report_sha256"),
        })
    });
    let mut sorted: Vec<&(String, Value)> = runs.iter().filter(|(_, d)| !is_prewarm(d)).collect();
    sorted.sort_by_key(|(_, d)| {
        d.pointer("/run/index")
            .and_then(Value::as_u64)
            .unwrap_or(u64::MAX)
    });
    // The runs behind the aggregates and the comparability verdicts.
    let valid_runs: Vec<&(String, Value)> = sorted
        .iter()
        .copied()
        .filter(|(_, d)| d.get("valid") == Some(&Value::Bool(true)))
        .collect();
    let valid: Vec<&Value> = valid_runs.iter().map(|(_, d)| d).collect();
    let first = sorted.first().map(|(_, d)| d);
    let mut warnings: Vec<String> = Vec::new();
    for (what, ptr) in [
        ("route file (sha256)", "/route/sha256"),
        ("host executable", "/system/host_exe"),
        ("label", "/run/label"),
        ("title build", "/build/title_build"),
    ] {
        let mut seen: Vec<String> = sorted.iter().map(|(_, d)| s(d, ptr)).collect();
        seen.dedup();
        seen.sort();
        seen.dedup();
        if seen.len() > 1 {
            warnings.push(format!("runs differ in {what}: {}", seen.join(", ")));
        }
    }
    let mut fg: Vec<String> = valid_runs.iter().map(|(_, d)| fg_short(d)).collect();
    fg.sort();
    fg.dedup();
    if fg.len() > 1 {
        warnings.push(format!("runs differ in frame generation: {}", fg.join(", ")));
    }
    let mut port_cfg: Vec<String> = valid_runs
        .iter()
        .filter_map(|(_, d)| d.pointer("/port_settings/fingerprint").and_then(Value::as_str).map(str::to_owned))
        .collect();
    port_cfg.sort();
    port_cfg.dedup();
    if port_cfg.len() > 1 {
        warnings.push(format!("runs differ in port settings: {}", port_cfg.join(", ")));
    }
    // A window above the game can change how Windows composes its frames:
    // runs measured with and without the overlay on screen are named.
    let shown = |d: &Value| d.pointer("/overlay/shown_while_measuring").and_then(Value::as_bool);
    let with: Vec<String> = valid_runs
        .iter()
        .filter(|(_, d)| shown(d) == Some(true))
        .map(|(_, d)| d.pointer("/run/index").and_then(Value::as_u64).unwrap_or(0).to_string())
        .collect();
    if !with.is_empty() && valid_runs.iter().any(|(_, d)| shown(d) == Some(false)) {
        warnings.push(format!(
            "the overlay was on screen while run(s) {} measured and not while the others did",
            with.join(", ")
        ));
    }
    for (_, d) in &valid_runs {
        if cleanliness(d) == Some(crate::background::ELEVATED) {
            warnings.push(format!(
                "run {}: {}; other processes loaded the machine during the measurement",
                d.pointer("/run/index").and_then(Value::as_u64).unwrap_or(0),
                d.get("background").map_or_else(|| "n/a".to_owned(), crate::background::verdict_from_json),
            ));
        }
    }
    let cmp = settings_compare(&valid_runs);
    match cmp["verdict"].as_str() {
        Some(crate::settings::MISMATCH) => {
            // Frame generation has its own warning above.
            let items: Vec<String> = cmp["differences"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|d| d["setting"] != "frame_generation")
                .map(|d| {
                    let mut vals: Vec<String> = Vec::new();
                    for v in d["values"].as_array().into_iter().flatten() {
                        let v = crate::settings::value_text(v);
                        if !vals.contains(&v) {
                            vals.push(v);
                        }
                    }
                    format!("{} ({})", d["setting"].as_str().unwrap_or("?"), vals.join(" / "))
                })
                .collect();
            if !items.is_empty() {
                warnings.push(format!("runs differ in game settings: {}", limited(&items, 6, ", ")));
            }
        }
        Some(crate::settings::UNKNOWN) if !valid_runs.is_empty() => {
            let unknown: Vec<String> = cmp["unknown"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|u| u.as_str().map(str::to_owned))
                .collect();
            warnings.push(format!("game settings unknown, runs not compared: {}", limited(&unknown, 3, "; ")));
        }
        _ => {}
    }
    for (_, d) in &sorted {
        if d.get("first_flight_in_process") == Some(&Value::Bool(true)) {
            warnings.push(format!(
                "run {}: first flight of its game process; the title's shader, pipeline and streaming caches started cold (a prewarm run, warmup_runs = 1, avoids it)",
                d.pointer("/run/index").and_then(Value::as_u64).unwrap_or(0),
            ));
        }
    }
    for (state, text) in [
        (
            StoryIntro::Running,
            "the title's story introduction was running when it started; the title renders a much lighter scene then, so this run is not comparable with runs without it",
        ),
        (StoryIntro::Unknown, "whether the title's story introduction was running could not be read"),
    ] {
        for i in story_intro_runs(&sorted, state) {
            warnings.push(format!("run {i}: {text}"));
        }
    }
    let upscaler_sets: Vec<String> = valid_runs
        .iter()
        .filter_map(|(_, d)| {
            d.get("upscalers")
                .filter(|u| !u.is_null())
                .and_then(crate::report::UpscalerRecord::from_json)
                .map(|u| u.short())
        })
        .collect();
    if upscaler_sets.len() > 1 {
        let mut distinct = upscaler_sets.clone();
        distinct.sort();
        distinct.dedup();
        if distinct.len() > 1 {
            warnings.push(format!(
                "runs differ in loaded upscaler runtimes: {}",
                distinct.join(" / ")
            ));
        }
    }
    for (_, d) in &sorted {
        if d.get("suspected_cold_cache") == Some(&Value::Bool(true)) {
            warnings.push(format!(
                "run {}: suspected cold cache ({} early + {} warm-up compile spikes > 250 ms); repeat or discard this run",
                d.pointer("/run/index").and_then(Value::as_u64).unwrap_or(0),
                d.pointer("/cold_cache/early_spikes").and_then(Value::as_u64).unwrap_or(0),
                d.pointer("/cold_cache/warmup_spikes").and_then(Value::as_u64).unwrap_or(0),
            ));
        }
    }
    let mut metrics = serde_json::Map::new();
    for (name, _) in METRICS {
        let vals: Vec<f64> = valid
            .iter()
            .filter_map(|d| d.get(*name).and_then(Value::as_f64))
            .collect();
        metrics.insert(
            (*name).to_owned(),
            summarize(&vals)
                .filter(|_| vals.len() == valid.len())
                .map_or(Value::Null, |x| summary_json(&x)),
        );
    }
    let rows: Vec<Value> = sorted
        .iter()
        .map(|(file, d)| {
            json!({
                "index": d.pointer("/run/index"),
                "file": file,
                "valid": d.get("valid"),
                "invalid_reason": d.get("invalid_reason"),
                "avg_fps": d.get("avg_fps"),
                "low_1pct_avg_fps": d.get("low_1pct_avg_fps"),
                "p99_fps": d.get("p99_fps"),
                "p99_ms": d.get("p99_ms"),
                "stutter_pct": d.get("stutter_pct"),
                "hitches_250ms": d.get("hitches_250ms"),
                "vram_peak_mb": d.get("vram_peak_mb"),
                "suspected_cold_cache": d.get("suspected_cold_cache"),
                "streaming_pauses": d.get("streaming_pauses"),
                "restore_error_m": d.get("restore_error_m"),
                "frame_generation": fg_short(d),
                "system_cleanliness": cleanliness(d),
                "seal": d.pointer("/settings/seal"),
                "settings": d.pointer("/settings/fingerprint_short"),
            })
        })
        .collect();
    let completed = sorted.len();
    let hashes: Vec<Value> = sorted
        .iter()
        .map(|(file, d)| json!({ "file": file, "report_sha256": d.pointer("/integrity/report_sha256") }))
        .collect();
    let mut doc = json!({
        "schema": SERIES_SCHEMA,
        "schema_version": 1,
        "mod": { "name": crate::report::MOD_NAME, "version": env!("CARGO_PKG_VERSION") },
        "series_id": first.map_or(String::new(), |d| s(d, "/run/series_id")),
        "label": first.map_or(String::new(), |d| s(d, "/run/label")),
        "route": {
            "name": first.map_or(String::new(), |d| s(d, "/route/name")),
            "sha256": first.map_or(String::new(), |d| s(d, "/route/sha256")),
            "mode": first.map_or(String::new(), |d| s(d, "/route/mode")),
        },
        "host_exe": first.map_or(String::new(), |d| s(d, "/system/host_exe")),
        "runs_planned": runs_planned,
        "runs_completed": completed,
        "runs_valid": valid.len(),
        "runs": rows,
        "prewarm": prewarm,
        "metrics": metrics,
        "comparability": comparability(&valid_runs),
        "warnings": warnings,
        "notes": notes,
        "integrity": { "runs": hashes, "summary_sha256": "" },
    });
    crate::privacy::redact_json(&mut doc);
    doc["integrity"]["summary_sha256"] = json!(summary_sha256(&doc));
    doc
}

/// SHA-256 over the whole summary (compact, sorted keys) with
/// `integrity.summary_sha256` blanked. Public and recomputable.
pub fn summary_sha256(sum: &Value) -> String {
    let mut c = sum.clone();
    if let Some(i) = c.get_mut("integrity").and_then(Value::as_object_mut) {
        i.insert("summary_sha256".into(), json!(""));
    }
    let domain = if sum.get("schema").and_then(Value::as_str) == Some(LEGACY_SERIES_SCHEMA) {
        "benchflight.series.v1"
    } else {
        "virage.series.v1"
    };
    crate::report::sha256_hex(
        format!("{domain}\n{}", crate::report::canonical_json(&c)).as_bytes(),
    )
}

fn fmt_opt(v: Option<f64>, d: usize) -> String {
    v.map_or("-".to_owned(), |v| format!("{v:.d$}"))
}

/// `series_summary.txt` (UTF-8, copy-paste friendly; ASCII except the
/// middle dot of a `VALIDATED · <PRESET>` seal).
pub fn series_txt(sum: &Value) -> String {
    let mut t = format!(
        "VIrage {} series | {} | {} | host {}{}\nRuns: {} valid of {} completed ({} planned)\n",
        env!("CARGO_PKG_VERSION"),
        s(sum, "/route/name"),
        s(sum, "/series_id"),
        s(sum, "/host_exe"),
        if s(sum, "/label").is_empty() {
            String::new()
        } else {
            format!(" | label {}", s(sum, "/label"))
        },
        sum["runs_valid"],
        sum["runs_completed"],
        sum["runs_planned"],
    );
    if let Some(p) = sum.get("prewarm").filter(|p| !p.is_null()) {
        t += &format!(
            "Prewarm run (not measured): {}, avg {} fps, {} hitches > 250 ms\n",
            if p["valid"] == Value::Bool(true) { "completed" } else { "INVALID" },
            fmt_opt(p["avg_fps"].as_f64(), 1),
            p["hitches_250ms"].as_u64().map_or("-".into(), |v| v.to_string()),
        );
    }
    let c = &sum["comparability"];
    if c.is_object() {
        let runs_of = |key: &str| match c[key].as_array().map(Vec::as_slice) {
            Some([]) | None => None,
            Some(runs) => Some(runs.iter().map(|r| r.to_string()).collect::<Vec<_>>().join(", ")),
        };
        t += &format!(
            "Comparability: frame generation {} | background {}{} | {}{}\n",
            c["frame_generation"].as_str().unwrap_or("?"),
            c["system_cleanliness"].as_str().unwrap_or("?"),
            runs_of("elevated_runs").map_or(String::new(), |r| format!(" (runs {r})")),
            c["settings"].as_str().unwrap_or("settings ?"),
            runs_of("cold_start_runs").map_or(String::new(), |r| format!(" | COLD START runs {r}")),
        );
        if let Some(r) = runs_of("story_intro_runs") {
            t += &format!("Story introduction running at the start of runs {r}: a much lighter scene, not comparable\n");
        }
    }
    t += "\nRun  Valid  Avg FPS  1%avg  P99fps  P99 ms  Stut%  >250  VRAM MiB Cold  Stream  FG     Background  Invalid reason\n";
    for row in sum["runs"].as_array().into_iter().flatten() {
        t += &format!(
            "{:>3}  {:<5}  {:>7}  {:>5}  {:>6}  {:>6}  {:>5}  {:>4}  {:>7}  {:<4}  {:>6}  {:<6} {:<11} {}\n",
            row["index"].as_u64().unwrap_or(0),
            if row["valid"] == Value::Bool(true) {
                "yes"
            } else {
                "NO"
            },
            fmt_opt(row["avg_fps"].as_f64(), 1),
            fmt_opt(row["low_1pct_avg_fps"].as_f64(), 1),
            fmt_opt(row["p99_fps"].as_f64(), 1),
            fmt_opt(row["p99_ms"].as_f64(), 2),
            fmt_opt(row["stutter_pct"].as_f64(), 2),
            row["hitches_250ms"]
                .as_u64()
                .map_or("-".into(), |v| v.to_string()),
            fmt_opt(row["vram_peak_mb"].as_f64(), 0),
            if row["suspected_cold_cache"] == Value::Bool(true) {
                "YES"
            } else {
                "no"
            },
            row["streaming_pauses"]
                .as_u64()
                .map_or("-".into(), |v| v.to_string()),
            row["frame_generation"].as_str().unwrap_or("FG:?"),
            match row["system_cleanliness"].as_str() {
                Some(crate::background::ELEVATED) => "ELEVATED",
                Some(v) => v,
                None => "n/a",
            },
            row["invalid_reason"].as_str().unwrap_or(""),
        );
    }
    // The settings seal of each run: one line when all runs share it.
    let seals: Vec<(u64, &str, &str)> = sum["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some((
                row["index"].as_u64().unwrap_or(0),
                row["seal"].as_str()?,
                row["settings"].as_str().unwrap_or("settings not read"),
            ))
        })
        .collect();
    match seals.as_slice() {
        [] => {}
        [(_, seal, cfg), rest @ ..] if rest.iter().all(|r| (r.1, r.2) == (*seal, *cfg)) => {
            t += &format!("Settings (all runs): {seal} | {cfg}\n");
        }
        all => {
            for (i, seal, cfg) in all {
                t += &format!("Settings run {i}: {seal} | {cfg}\n");
            }
        }
    }
    t += "\nMetric               Mean      Median    Min       Max       CV %    Spread %\n";
    for (name, _) in METRICS {
        let m = &sum["metrics"][*name];
        if m.is_null() {
            t += &format!("{name:<19}  -\n");
            continue;
        }
        // Counts (hitches) are whole numbers at min and max.
        let d = if name.starts_with("hitches_") { 0 } else { 2 };
        let v = |k: &str| format!("{:.*}", d, m[k].as_f64().unwrap_or(0.0));
        t += &format!(
            "{name:<19}  {:<8.2}  {:<8.2}  {:<8}  {:<8}  {:<6.2}  {:.2}\n",
            m["mean"].as_f64().unwrap_or(0.0),
            m["median"].as_f64().unwrap_or(0.0),
            v("min"),
            v("max"),
            m["cv_pct"].as_f64().unwrap_or(0.0),
            m["spread_pct"].as_f64().unwrap_or(0.0),
        );
    }
    for w in sum["warnings"].as_array().into_iter().flatten() {
        t += &format!("Warning: {}\n", w.as_str().unwrap_or(""));
    }
    for n in sum["notes"].as_array().into_iter().flatten() {
        t += &format!("Note: {}\n", n.as_str().unwrap_or(""));
    }
    t
}

/// The fewest runs that are fair against a side with `other` runs. With fewer,
/// Welch's t-test called a change that was not there in more than 7.5 % of
/// comparisons for at least one kind of data (simulated: 24 kinds, one side up
/// to 3 times noisier).
pub fn fair_minimum(other: u64) -> u64 {
    match other {
        0..=4 => 3,
        5 | 6 => 4,
        _ => other.div_ceil(2).max(5),
    }
}

/// What the reader should know about the number of runs, `null` when there is
/// nothing to say. It looks at the counts only, never at the result.
pub fn advice(names: (&str, &str), (a, b): (u64, u64), issues: &[String]) -> Value {
    let say = |kind: &str, text: String, needs: (u64, u64)| json!({ "kind": kind, "text": text, "a_needs": needs.0, "b_needs": needs.1 });
    if !issues.is_empty() {
        let fix = |issue: &String| match issue.as_str() {
            "different_route" => "Run both sides again on the same route.",
            "different_port_settings" => "Run both sides again with the same port settings.",
            "port_settings_vary_within_series" => "Keep the port's settings the same for every run.",
            "story_intro_running" => "Run again after the story introduction.",
            _ => "See the notes for what to change.",
        };
        let mut text = "More runs won't fix this comparison.".to_owned();
        for f in issues.iter().map(fix) {
            if !text.contains(f) {
                text += &format!(" {f}");
            }
        }
        return say("not_comparable", text, (0, 0));
    }
    let target = |own: u64, other: u64| own.max(fair_minimum(other.max(MIN_RUNS_FOR_VERDICT)));
    let (to_a, to_b) = (target(a, b), target(b, a));
    let needs = (to_a - a, to_b - b);
    let runs = |n: u64| if n == 1 { "1 run".to_owned() } else { format!("{n} runs") };
    let have = format!("{} has {} and {} has {}", names.0, runs(a), names.1, runs(b));
    let again = |side: &str, to: u64| format!("Run {side} again with at least {} runs", to.max(RECOMMENDED_RUNS));
    if needs != (0, 0) {
        let few = a.min(b) < MIN_RUNS_FOR_VERDICT;
        let todo = match needs {
            (n, 0) => format!("{} needs at least {n} more. {}.", names.0, again(names.0, to_a)),
            (0, n) => format!("{} needs at least {n} more. {}.", names.1, again(names.1, to_b)),
            (n, m) => format!("{} needs at least {n} more and {} at least {m} more. {} each.", names.0, names.1, again("both", to_a.max(to_b))),
        };
        return if few {
            say("too_few", format!("No verdict yet: {have}. {todo}"), needs)
        } else {
            say("unfair", format!("Not a fair comparison yet: {have}. {todo}"), needs)
        };
    }
    if a + b >= SMALL_CHANGES_FROM_TOTAL {
        return Value::Null;
    }
    let todo = match (a < RECOMMENDED_RUNS, b < RECOMMENDED_RUNS) {
        (true, true) => format!("{} each", again("both", 0)),
        (true, false) => again(names.0, 0),
        (false, true) => again(names.1, 0),
        (false, false) => {
            let with = if a == b { format!("{a} runs each") } else { format!("{a} and {b} runs") };
            return say("small_changes", format!("With {with}, small differences may not show up. Add more runs to catch them."), needs);
        }
    };
    say("rough", format!("Rough estimate: {have}. {todo} for more accurate results. The more, the better."), needs)
}

/// Holm's test over the `p` of several numbers: which still hold when all of
/// them are looked at together.
fn hold_together(p: &[f64]) -> Vec<bool> {
    let mut order: Vec<usize> = (0..p.len()).collect();
    order.sort_by(|x, y| p[*x].total_cmp(&p[*y]));
    let mut holds = vec![false; p.len()];
    for (k, i) in order.into_iter().enumerate() {
        if p[i] >= crate::welch::ALPHA / (p.len() - k) as f64 {
            break;
        }
        holds[i] = true;
    }
    holds
}

/// Compares series B against baseline A (both `series_summary` documents).
pub fn compare(a: &Value, b: &Value) -> Value {
    compare_sides(a, b, ("A", "B"))
}

/// [`compare`] with the names of the two sides in its `notes` (the report
/// compares sides C, D, ... against A).
pub fn compare_sides(a: &Value, b: &Value, names: (&str, &str)) -> Value {
    let at_least = |x: &Value, runs: u64| x["runs_valid"].as_u64().unwrap_or(0) >= runs;
    let route_mismatch = a.pointer("/route/sha256") != b.pointer("/route/sha256");
    let intro_list = |x: &Value| -> Vec<String> {
        x.pointer("/comparability/story_intro_runs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(Value::to_string)
            .collect()
    };
    let intro_a = intro_list(a);
    let intro_b = intro_list(b);
    let mut comparability_issues = Vec::new();
    if route_mismatch {
        comparability_issues.push("different_route".to_owned());
    }
    if !intro_a.is_empty() || !intro_b.is_empty() {
        comparability_issues.push("story_intro_running".to_owned());
    }
    let port_a = a.pointer("/comparability/port_settings").unwrap_or(&Value::Null);
    let port_b = b.pointer("/comparability/port_settings").unwrap_or(&Value::Null);
    let port_diff = crate::port_settings::differences(port_a, port_b);
    if !port_diff.is_empty() {
        comparability_issues.push("different_port_settings".to_owned());
    }
    // Comparing two ports is a use of VIrage, not a mismatch: named only.
    let ports = crate::port_settings::different_ports(port_a, port_b);
    let drift = |x: &Value| {
        x.pointer("/comparability/port_settings_differ_runs")
            .and_then(Value::as_array)
            .map(|l| l.iter().map(Value::to_string).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    let (drift_a, drift_b) = (drift(a), drift(b));
    if !drift_a.is_empty() || !drift_b.is_empty() {
        comparability_issues.push("port_settings_vary_within_series".to_owned());
    }
    let comparable = comparability_issues.is_empty();
    let has_enough = at_least(a, MIN_RUNS_FOR_VERDICT) && at_least(b, MIN_RUNS_FOR_VERDICT);
    let judged = has_enough && comparable;
    // Every valid run was the first of its game process.
    let own_starts = [a, b].iter().all(|x| x.pointer("/comparability/cold_start_runs").and_then(Value::as_array).is_some_and(|l| l.len() as u64 == x["runs_valid"]));
    let mut metrics = serde_json::Map::new();
    let mut others: Vec<(&str, f64)> = Vec::new();
    for (name, higher_better) in METRICS {
        let (ma, mb) = (&a["metrics"][*name], &b["metrics"][*name]);
        let (Some(am), Some(bm)) = (ma["mean"].as_f64(), mb["mean"].as_f64()) else {
            metrics.insert((*name).to_owned(), Value::Null);
            continue;
        };
        let delta = bm - am;
        // Relative to A; undefined when A's mean is zero and B's is not.
        let pct = |v: f64| {
            if am.abs() > f64::EPSILON {
                Some(v / am.abs() * 100.0)
            } else {
                (v.abs() <= f64::EPSILON).then_some(0.0)
            }
        };
        let side = |m: &Value| Some((m["stddev"].as_f64()?, m["n"].as_u64()?));
        let zero = (am.abs() <= f64::EPSILON) != (bm.abs() <= f64::EPSILON);
        let half = match (side(ma), side(mb)) {
            (Some(a), Some(b)) if judged && a.1.min(b.1) >= MIN_RUNS_FOR_VERDICT => crate::welch::half_width(a, b),
            _ => None,
        };
        let delta_pct = pct(delta);
        // Counts and the worst frame are too uneven for a trustworthy range.
        // No metric is negative: nothing can fall by more than 100 %.
        let ranged = !zero && !name.starts_with("hitches_") && *name != "worst_ms";
        let range_pct = half
            .filter(|_| ranged)
            .and_then(|h| Some([pct(delta - h)?.max(-100.0), pct(delta + h)?].map(|v| r(v, 3) + 0.0)));
        let noise = half.filter(|_| !zero).and_then(pct).map(|h| h.max(MIN_CHANGE_PCT));
        let f = |m: &Value, k: &str| m[k].as_f64().unwrap_or(0.0);
        let beyond = half.map(|_| match (delta_pct, noise) {
            (Some(d), Some(n)) => d.abs() > n,
            // To or from zero: the ranges must separate.
            _ => f(mb, "min") > f(ma, "max") || f(mb, "max") < f(ma, "min"),
        });
        if let (Some(beyond), true, Some(sa), Some(sb)) = (beyond, *name != "avg_fps", side(ma), side(mb)) {
            let p = match (beyond, zero) {
                (false, _) => 1.0,
                (true, false) => crate::welch::p_value(delta, sa, sb).unwrap_or(1.0),
                // Separated ranges: the share of all ways to split the runs.
                (true, true) => 2.0 / (1..=sa.1).fold(1.0, |c, i| c * (sb.1 + i) as f64 / i as f64),
            };
            others.push((name, p));
        }
        metrics.insert(
            (*name).to_owned(),
            json!({
                "a_mean": r(am, 4),
                "b_mean": r(bm, 4),
                "delta": r(delta, 4),
                "delta_pct": delta_pct.map(|d| r(d, 3)),
                "range_pct": range_pct,
                "b_better": if *higher_better { bm > am } else { bm < am },
                "noise_pct": noise.map(|n| r(n, 3)),
                "beyond_noise": beyond,
                "maybe": Value::Null,
            }),
        );
    }
    let holds = hold_together(&others.iter().map(|o| o.1).collect::<Vec<_>>());
    for ((name, _), holds) in others.iter().zip(holds) {
        let m = &mut metrics[*name];
        if m["beyond_noise"] == Value::Bool(true) {
            m["maybe"] = if name.ends_with("_mb") && !own_starts {
                json!("game_start")
            } else if holds {
                Value::Null
            } else {
                json!("chance")
            };
        }
    }
    let side = |x: &Value| {
        json!({
            "series_id": x["series_id"],
            "label": x["label"],
            "host_exe": x["host_exe"],
            "runs_valid": x["runs_valid"],
        })
    };
    let mut notes = Vec::new();
    if !has_enough {
        notes.push(format!(
            "no verdict: {} has {} and {} has {} valid run(s); the noise between runs needs at least {MIN_RUNS_FOR_VERDICT} per side",
            names.0, a["runs_valid"], names.1, b["runs_valid"]
        ));
    }
    if route_mismatch {
        notes.push(format!(
            "{} and {} used different route files: results are not comparable",
            names.0, names.1
        ));
    }
    if !port_diff.is_empty() {
        notes.push(format!(
            "{} vs {}: {} in {}: results are not comparable",
            names.1,
            names.0,
            crate::port_settings::MISMATCH,
            limited(&port_diff, 5, ", ")
        ));
    }
    if let Some((pa, pb)) = &ports {
        notes.push(format!(
            "{} ran on {pa} and {} on {pb}: a comparison between ports; their own settings are listed, not compared",
            names.0, names.1
        ));
    }
    for (side, d) in [(names.0, &drift_a), (names.1, &drift_b)] {
        if !d.is_empty() {
            notes.push(format!(
                "{side}: the port's settings changed between runs (runs {}): results are not comparable",
                d.join(", ")
            ));
        }
    }
    for (side, intro) in [(names.0, &intro_a), (names.1, &intro_b)] {
        if !intro.is_empty() {
            notes.push(format!(
                "{side} has runs measured during the title's story introduction ({}): the title renders a much lighter scene then, so they are not comparable with runs without it",
                intro.join(", ")
            ));
        }
    }
    for (side, x) in [(names.0, a), (names.1, b)] {
        let cold: Vec<String> = x["runs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["suspected_cold_cache"] == Value::Bool(true))
            .map(|r| r["index"].to_string())
            .collect();
        if !cold.is_empty() {
            notes.push(format!(
                "{side} has runs with a suspected cold cache ({}): compare warm runs only",
                cold.join(", ")
            ));
        }
    }
    let valid = |x: &Value| x["runs_valid"].as_u64().unwrap_or(0);
    let advice = advice(names, (valid(a), valid(b)), &comparability_issues);
    json!({
        "schema": COMPARE_SCHEMA,
        "schema_version": COMPARE_SCHEMA_VERSION,
        "route": a["route"]["name"],
        "comparable": comparable,
        "comparability_issues": comparability_issues,
        "a": side(a),
        "b": side(b),
        "metrics": metrics,
        "advice": advice,
        "notes": notes,
    })
}

pub fn compare_txt(c: &Value) -> String {
    let name = |side: &str| {
        let l = c[side]["label"].as_str().unwrap_or("");
        if l.is_empty() {
            c[side]["host_exe"].as_str().unwrap_or("?").to_owned()
        } else {
            l.to_owned()
        }
    };
    let mut t = format!(
        "VIrage A/B | route {} | A = {} | B = {}\nMetric               A          B          Delta %   Likely range %      Verdict\n",
        c["route"].as_str().unwrap_or("?"),
        name("a"),
        name("b"),
    );
    let not_comparable = c["comparable"] == Value::Bool(false);
    for (metric, _) in METRICS {
        let m = &c["metrics"][*metric];
        if m.is_null() {
            t += &format!("{metric:<19}  -\n");
            continue;
        }
        let verdict = match (m["beyond_noise"].as_bool(), m["b_better"].as_bool()) {
            (None, _) if not_comparable => "no verdict (not comparable)",
            (None, _) => "no verdict (too few runs)",
            // The range is on one side of zero: a change, but below the minimum.
            (Some(false), _) if m["range_pct"][0].as_f64().zip(m["range_pct"][1].as_f64()).is_some_and(|(lo, hi)| lo * hi > 0.0) => {
                "too small to count"
            }
            (Some(false), _) => "within noise",
            (Some(true), Some(true)) if m["maybe"].is_string() => "B maybe better",
            (Some(true), _) if m["maybe"].is_string() => "B maybe worse",
            (Some(true), Some(true)) => "B better",
            _ => "B worse",
        };
        t += &format!(
            "{metric:<19}  {:<9.3}  {:<9.3}  {:>8}   {:<18}  {verdict}\n",
            m["a_mean"].as_f64().unwrap_or(0.0),
            m["b_mean"].as_f64().unwrap_or(0.0),
            m["delta_pct"]
                .as_f64()
                .map_or("n/a".to_owned(), |d| format!("{d:+.3}")),
            match (m["range_pct"][0].as_f64(), m["range_pct"][1].as_f64()) {
                (Some(lo), Some(hi)) => format!("{lo:+.2} to {hi:+.2}"),
                _ => "n/a".to_owned(),
            },
        );
    }
    if let Some(text) = c["advice"]["text"].as_str() {
        t += &format!("{text}\n");
    }
    for n in c["notes"].as_array().into_iter().flatten() {
        t += &format!("Note: {}\n", n.as_str().unwrap_or(""));
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::report::tests::sample_report;

    /// Measured runs 1..; `fg[i]` = presented frames per title frame
    /// (1 = off, 2 = x2), `cpu[i]` = other processes' CPU % (`None` = the
    /// background was not sampled).
    fn comparable_docs(fg: &[u64], cpu: &[Option<f64>]) -> Vec<(String, Value)> {
        let c = Config::default();
        fg.iter()
            .zip(cpu)
            .enumerate()
            .map(|(i, (m, cpu))| {
                let idx = i as u32 + 1;
                let mut rep = sample_report(idx, 60.0, true);
                rep.frame_generation = crate::framegen::FrameGenCheck::measured(3600 * m, 1, 3600);
                rep.background = cpu.map(|c| crate::background::tests::sample_load(c, Some(400.0)));
                (format!("run_{idx:02}.json"), rep.to_json(&c))
            })
            .collect()
    }

    #[test]
    fn runs_measured_with_and_without_the_overlay_on_screen_are_named() {
        use crate::config::OverlayMode;
        use crate::report::OverlayRecord;
        let c = Config::default();
        let docs = |shown: &[Option<bool>]| -> Vec<(String, Value)> {
            shown
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let idx = i as u32 + 1;
                    let mut rep = sample_report(idx, 60.0, true);
                    rep.overlay = s.map(|shown_while_measuring| OverlayRecord { mode: OverlayMode::On, shown_while_measuring });
                    (format!("run_{idx:02}.json"), rep.to_json(&c))
                })
                .collect()
        };
        let warned = |shown: &[Option<bool>]| -> Vec<String> {
            series_summary(&docs(shown), 3, Vec::new())["warnings"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|w| w.as_str().filter(|w| w.contains("overlay")).map(str::to_owned))
                .collect()
        };
        assert_eq!(
            warned(&[Some(false), Some(true), Some(true)]),
            ["the overlay was on screen while run(s) 2, 3 measured and not while the others did"]
        );
        for same in [[Some(true); 3], [Some(false); 3], [None; 3], [None, Some(true), None]] {
            assert!(warned(&same).is_empty(), "{same:?}");
        }
    }

    #[test]
    fn different_port_settings_make_two_series_not_comparable() {
        use crate::port_settings::PortSettings;
        let with = |refresh: &str| {
            let mut docs = comparable_docs(&[1, 1, 1], &[Some(1.0), Some(1.0), Some(1.0)]);
            let p = PortSettings::from_environment(Some("victory"), [("VICTORY_LIGHT_REFRESH", refresh)]).to_json();
            for (_, d) in &mut docs {
                d["port_settings"] = p.clone();
            }
            series_summary(&docs, 3, Vec::new())
        };
        let on = |port: &str, var: &str| {
            let mut docs = comparable_docs(&[1, 1, 1], &[Some(1.0), Some(1.0), Some(1.0)]);
            let p = PortSettings::from_environment(Some(port), [(var, "2")]).to_json();
            for (_, d) in &mut docs {
                d["port_settings"] = p.clone();
            }
            series_summary(&docs, 3, Vec::new())
        };
        // Two ports: compared, with a note, never "not comparable" for that alone.
        let cross = compare(&on("victory", "VICTORY_X"), &on("vodka", "VODKA_X"));
        assert_eq!(cross["comparable"], json!(true), "{cross}");
        assert!(cross["notes"].to_string().contains("a comparison between ports"));
        // Settings that change inside one series.
        let mut mixed = comparable_docs(&[1, 1, 1], &[Some(1.0), Some(1.0), Some(1.0)]);
        for (i, (_, d)) in mixed.iter_mut().enumerate() {
            let v = if i == 0 { "1" } else { "2" };
            d["port_settings"] = PortSettings::from_environment(Some("victory"), [("VICTORY_LIGHT_REFRESH", v)]).to_json();
        }
        let mixed = series_summary(&mixed, 3, Vec::new());
        assert!(mixed["warnings"].to_string().contains("runs differ in port settings"), "{mixed}");
        let m = compare(&mixed, &with("1"));
        assert_eq!(m["comparable"], json!(false));
        assert_eq!(m["comparability_issues"], json!(["port_settings_vary_within_series"]));
        let (a, b) = (with("1"), with("2"));
        assert_eq!(a["comparability"]["port_settings_differ_runs"], json!([]));
        let same = compare(&a, &with("1"));
        assert_eq!(same["comparable"], json!(true), "{same}");
        let c = compare(&a, &b);
        assert_eq!(c["comparable"], json!(false));
        assert_eq!(c["comparability_issues"], json!(["different_port_settings"]));
        let notes = c["notes"].to_string();
        assert!(notes.contains("PORT SETTINGS MISMATCH in VICTORY_LIGHT_REFRESH"), "{notes}");
        // Runs that do not record them compare as before.
        let plain = series_summary(&comparable_docs(&[1, 1, 1], &[Some(1.0); 3]), 3, Vec::new());
        assert!(plain["comparability"].get("port_settings").is_none());
        assert_eq!(compare(&a, &plain)["comparable"], json!(true));
    }

    #[test]
    fn frame_generation_and_background_decide_comparability() {
        let clean = series_summary(&comparable_docs(&[1, 1, 1], &[Some(1.0), Some(2.0), Some(0.5)]), 3, Vec::new());
        assert_eq!(
            clean["comparability"],
            json!({
                "frame_generation": "FG:Off",
                "system_cleanliness": "CLEAN",
                "background_sampled_runs": 3,
                "elevated_runs": [],
                "cold_start_runs": [],
                "story_intro_runs": [],
                "settings": crate::settings::FAIR_MATCH,
                "settings_differences": [],
            })
        );
        assert_eq!(clean["warnings"], json!([]));
        assert_eq!(clean["runs"][1]["frame_generation"], json!("FG:Off"));
        assert_eq!(clean["runs"][1]["system_cleanliness"], json!("CLEAN"));
        let txt = series_txt(&clean);
        assert!(
            txt.contains("Comparability: frame generation FG:Off | background CLEAN | FAIR MATCH (Identical Settings)\n"),
            "{txt}"
        );
        let cfg = clean["runs"][0]["settings"].as_str().unwrap();
        assert!(cfg.starts_with("cfg#") && cfg.len() == 16, "{cfg}");
        assert_eq!(clean["runs"][2]["seal"], json!("CUSTOM / UNRANKED"));
        assert!(txt.contains(&format!("Settings (all runs): CUSTOM / UNRANKED | {cfg}\n")), "{txt}");

        // Frame generation switched on in run 3, run 2 under background load.
        let mixed = series_summary(&comparable_docs(&[1, 1, 2], &[Some(1.0), Some(9.5), Some(0.5)]), 3, Vec::new());
        let c = &mixed["comparability"];
        assert_eq!((c["frame_generation"].as_str(), c["system_cleanliness"].as_str()), (Some("MIXED"), Some("ELEVATED_BACKGROUND_LOAD")));
        assert_eq!(c["elevated_runs"], json!([2]));
        let w: Vec<&str> = mixed["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert!(w.contains(&"runs differ in frame generation: FG:Off, FG:x2"), "{w:?}");
        assert!(w.iter().any(|w| w.starts_with("run 2: ELEVATED_BACKGROUND_LOAD (")), "{w:?}");
        // Frame generation also decides the settings verdict, but is warned once.
        assert_eq!(c["settings"], json!(crate::settings::MISMATCH));
        assert_eq!(c["settings_differences"], json!(["frame_generation"]));
        assert!(!w.iter().any(|w| w.contains("game settings")), "{w:?}");
        assert_eq!(mixed["runs"][2]["frame_generation"], json!("FG:x2"));
        let txt = series_txt(&mixed);
        assert!(txt.contains("background ELEVATED_BACKGROUND_LOAD (runs 2)"), "{txt}");
        assert!(txt.contains("FG:x2"), "{txt}");

        // Background sampled in some runs only, or in none.
        let partial = series_summary(&comparable_docs(&[1, 1], &[Some(1.0), None]), 2, Vec::new());
        assert_eq!(partial["comparability"]["system_cleanliness"], json!("INCOMPLETE"));
        assert_eq!(partial["runs"][1]["system_cleanliness"], Value::Null);
        let none = series_summary(&comparable_docs(&[1], &[None]), 1, Vec::new());
        assert_eq!(none["comparability"]["system_cleanliness"], json!("NOT_SAMPLED"));
    }

    #[test]
    fn only_the_runs_behind_the_aggregates_decide_comparability() {
        use crate::settings::{FAIR_MATCH, SettingsRecord};
        let c = Config::default();
        let mut runs = comparable_docs(&[1, 1, 1, 1], &[Some(1.0), Some(2.0), Some(0.5), Some(0.7)]);
        // Run 2 was skipped: invalid, nothing measured, nothing read.
        let mut skipped = sample_report(2, 60.0, false);
        skipped.frame_generation = crate::framegen::FrameGenCheck::unavailable("run not flown");
        skipped.background = None;
        skipped.settings = SettingsRecord::unavailable("run not flown");
        runs[1].1 = skipped.to_json(&c);
        // Run 3 was aborted with frame generation on, under background load
        // and with other settings.
        let mut aborted = sample_report(3, 60.0, false);
        aborted.frame_generation = crate::framegen::FrameGenCheck::measured(3600 * 2, 1, 3600);
        aborted.background = Some(crate::background::tests::sample_load(9.5, Some(400.0)));
        let mut low_hair = crate::settings::tests::sample_snapshot().to_json();
        low_hair["graphics"]["hairQuality"] = json!("Low");
        let low_hair = crate::settings::Snapshot::from_json(&low_hair).unwrap();
        aborted.settings = SettingsRecord { start: Ok(low_hair.clone()), end: Ok(low_hair), prewarm: None };
        runs[2].1 = aborted.to_json(&c);

        let sum = series_summary(&runs, 4, Vec::new());
        assert_eq!((sum["runs_valid"].as_u64(), sum["runs_completed"].as_u64()), (Some(2), Some(4)));
        assert_eq!(
            sum["comparability"],
            json!({
                "frame_generation": "FG:Off",
                "system_cleanliness": "CLEAN",
                "background_sampled_runs": 2,
                "elevated_runs": [],
                "cold_start_runs": [],
                "story_intro_runs": [],
                "settings": FAIR_MATCH,
                "settings_differences": [],
            })
        );
        assert_eq!(sum["warnings"], json!([]));
        // Their rows keep what they recorded.
        let row = |i: usize, k: &str| sum["runs"][i][k].clone();
        assert_eq!((row(1, "valid"), row(1, "frame_generation"), row(1, "system_cleanliness"), row(1, "settings")), (json!(false), json!("FG:?"), Value::Null, Value::Null));
        assert_eq!((row(2, "frame_generation"), row(2, "system_cleanliness")), (json!("FG:x2"), json!("ELEVATED_BACKGROUND_LOAD")));
        assert_ne!(row(2, "settings"), row(0, "settings"));
        let txt = series_txt(&sum);
        assert!(txt.contains("Comparability: frame generation FG:Off | background CLEAN | FAIR MATCH (Identical Settings)\n"), "{txt}");
        // All four runs valid: the same documents decide every verdict.
        for (_, d) in &mut runs {
            d["valid"] = json!(true);
        }
        let all = series_summary(&runs, 4, Vec::new());
        let c = &all["comparability"];
        assert_eq!(
            (c["frame_generation"].as_str(), c["system_cleanliness"].as_str(), c["settings"].as_str()),
            (Some("MIXED"), Some("ELEVATED_BACKGROUND_LOAD"), Some(crate::settings::UNKNOWN))
        );
    }

    #[test]
    fn game_settings_decide_comparability() {
        use crate::settings::{MISMATCH, SettingsRecord, Snapshot, UNKNOWN, tests::sample_snapshot};
        let c = Config::default();
        let with = |idx: u32, settings: SettingsRecord| {
            let mut rep = sample_report(idx, 60.0, true);
            rep.settings = settings;
            (format!("run_{idx:02}.json"), rep.to_json(&c))
        };
        let read = |s: Snapshot| SettingsRecord { start: Ok(s.clone()), end: Ok(s), prewarm: None };
        let mut low_hair = sample_snapshot().to_json();
        low_hair["graphics"]["hairQuality"] = json!("Low");
        let low_hair = Snapshot::from_json(&low_hair).unwrap();
        let mut smaller = sample_snapshot();
        smaller.render = [1280, 720];

        // Run 2 with low hair, run 3 rendering at 720p.
        let runs = vec![with(1, read(sample_snapshot())), with(2, read(low_hair)), with(3, read(smaller))];
        let sum = series_summary(&runs, 3, Vec::new());
        assert_eq!(sum["comparability"]["settings"], json!(MISMATCH));
        assert_eq!(sum["comparability"]["settings_differences"], json!(["graphics.hairQuality", "applied.render"]));
        let w: Vec<&str> = sum["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert_eq!(
            w,
            ["runs differ in game settings: graphics.hairQuality (High / Low), applied.render (1706x960 / 1280x720)"]
        );
        let fp = |i: usize| sum["runs"][i]["settings"].as_str().unwrap().to_owned();
        assert_ne!(fp(0), fp(1), "hair quality is fingerprinted");
        assert_eq!(fp(0), fp(2), "the applied render size is compared, not fingerprinted");
        let txt = series_txt(&sum);
        assert!(txt.contains("| SETTINGS MISMATCH\n"), "{txt}");
        for i in 0..3 {
            assert!(txt.contains(&format!("Settings run {}: CUSTOM / UNRANKED | {}\n", i + 1, fp(i))), "{txt}");
        }

        // Settings not read in run 2: nothing is compared.
        let runs = vec![with(1, read(sample_snapshot())), with(2, SettingsRecord::default())];
        let sum = series_summary(&runs, 2, Vec::new());
        assert_eq!(sum["comparability"]["settings"], json!(UNKNOWN));
        assert_eq!(sum["comparability"]["settings_differences"], json!([]));
        assert_eq!(sum["warnings"], json!(["game settings unknown, runs not compared: run_02.json: unavailable: not read"]));
        let txt = series_txt(&sum);
        assert!(txt.contains("| SETTINGS UNKNOWN\n") && txt.contains("Settings run 2: CUSTOM / UNRANKED | settings not read\n"), "{txt}");

        // More than six differences are cut off.
        let items: Vec<String> = (1..=8).map(|i| i.to_string()).collect();
        assert_eq!(limited(&items, 6, ", "), "1, 2, 3, 4, 5, 6 and 2 more");
        assert_eq!(limited(&items[..2], 6, ", "), "1, 2");
    }

    fn docs(fps: &[f64], invalid_at: Option<usize>) -> Vec<(String, Value)> {
        let c = Config::default();
        fps.iter()
            .enumerate()
            .map(|(i, f)| {
                let idx = i as u32 + 1;
                let doc = sample_report(idx, *f, invalid_at != Some(i)).to_json(&c);
                (format!("run_{idx:02}.json"), doc)
            })
            .collect()
    }

    #[test]
    fn summary_statistics() {
        let s = summarize(&[10.0, 12.0, 11.0, 13.0]).unwrap();
        assert_eq!(
            (s.n, s.min, s.max, s.median, s.mean),
            (4, 10.0, 13.0, 11.5, 11.5)
        );
        assert!((s.stddev - 1.290_994_448_7).abs() < 1e-9);
        assert!((s.cv_pct - 11.226_038_68).abs() < 1e-6);
        assert!((s.spread_pct - 3.0 / 11.5 * 100.0).abs() < 1e-9);
        let one = summarize(&[5.0]).unwrap();
        assert_eq!((one.stddev, one.cv_pct, one.spread_pct), (0.0, 0.0, 0.0));
        assert_eq!(summarize(&[]), None);
        assert_eq!(summarize(&[1.0, f64::NAN]), None);
    }

    #[test]
    fn series_aggregates_valid_runs_and_lists_invalid_ones() {
        let runs = docs(&[60.0, 62.0, 30.0, 61.0], Some(2));
        let sum = series_summary(&runs, 5, vec!["series aborted by user".into()]);
        assert_eq!(sum["schema"], json!(SERIES_SCHEMA));
        assert_eq!(
            (sum["runs_valid"].as_u64(), sum["runs_completed"].as_u64()),
            (Some(3), Some(4))
        );
        assert_eq!(sum["runs_planned"], json!(5));
        assert_eq!(sum["runs"].as_array().unwrap().len(), 4);
        let fps = &sum["metrics"]["avg_fps"];
        assert_eq!(fps["n"], json!(3));
        assert!(
            fps["min"].as_f64().unwrap() > 50.0,
            "invalid run excluded: {fps}"
        );
        assert!(fps["spread_pct"].as_f64().unwrap() > 0.0);
        assert_eq!(sum["notes"].as_array().unwrap().len(), 1);
        let txt = series_txt(&sum);
        assert!(txt.is_ascii() && txt.contains("avg_fps") && txt.contains("NO"));
        assert_eq!(txt.lines().filter(|l| l.starts_with("  ")).count(), 4);
    }

    #[test]
    fn series_notes_mixed_routes_and_sorts_by_index() {
        let mut runs = docs(&[60.0, 61.0], None);
        runs.swap(0, 1);
        runs[1].1["route"]["sha256"] = json!("b".repeat(64));
        let sum = series_summary(&runs, 2, vec![]);
        assert_eq!(sum["runs"][0]["index"], json!(1));
        assert!(sum["warnings"][0].as_str().unwrap().contains("route file"));
        assert!(sum["notes"].as_array().unwrap().is_empty());
        let empty = series_summary(&[], 3, vec![]);
        assert_eq!(empty["runs_valid"], json!(0));
        assert!(empty["metrics"]["avg_fps"].is_null());
    }

    #[test]
    fn ab_comparison_separates_signal_from_noise() {
        let a = series_summary(&docs(&[60.0, 61.0, 60.5], None), 3, vec![]);
        let b = series_summary(&docs(&[70.0, 70.5, 69.5], None), 3, vec![]);
        let same = series_summary(&docs(&[60.2, 60.9, 60.4], None), 3, vec![]);
        let c = compare(&a, &b);
        assert_eq!((&c["schema"], &c["schema_version"]), (&json!("virage.compare"), &json!(2)));
        let fps = &c["metrics"]["avg_fps"];
        assert!(fps["delta_pct"].as_f64().unwrap() > 10.0);
        assert_eq!(
            (fps["b_better"].as_bool(), fps["beyond_noise"].as_bool()),
            (Some(true), Some(true))
        );
        let p99 = &c["metrics"]["p99_ms"];
        assert_eq!(p99["b_better"], json!(true), "lower frame time is better");
        let n = compare(&a, &same);
        assert_eq!(n["metrics"]["avg_fps"]["beyond_noise"], json!(false));
        let txt = compare_txt(&c);
        assert!(txt.contains("B better") && compare_txt(&n).contains("within noise"));
        let mut other = b.clone();
        other["route"]["sha256"] = json!("c".repeat(64));
        assert_eq!(
            compare(&a, &other)["notes"],
            json!(["A and B used different route files: results are not comparable"])
        );
        // The report names the side it compares against A.
        let named = compare_sides(&a, &other, ("A", "C"));
        assert_eq!(named["notes"], json!(["A and C used different route files: results are not comparable"]));
        assert_eq!(named["metrics"], compare(&a, &other)["metrics"]);
    }

    /// A summary with only what `compare` reads: `(n, mean, stddev)`.
    fn side(metric: &str, n: u64, mean: f64, sd: f64) -> Value {
        json!({"runs_valid": n, "route": {"name": "r", "sha256": "r"}, "metrics": {metric: {"n": n, "mean": mean, "stddev": sd}}})
    }

    #[test]
    fn a_verdict_needs_three_runs_and_four_are_recommended() {
        let of = |n: u64| {
            let c = compare(&side("avg_fps", n, 60.0, 0.5), &side("avg_fps", n, 70.0, 0.5));
            (c["metrics"]["avg_fps"].clone(), c["notes"].to_string())
        };
        let (m, notes) = of(2);
        assert_eq!((&m["beyond_noise"], &m["range_pct"], &m["noise_pct"]), (&Value::Null, &Value::Null, &Value::Null));
        assert!(m["delta_pct"].is_f64() && notes.contains("at least 3 per side"), "{notes}");
        let (m, notes) = of(3);
        assert_eq!(m["beyond_noise"], json!(true));
        assert_eq!((notes.as_str(), of(4).1.as_str()), ("[]", "[]"), "the count is in `advice`");
    }

    #[test]
    fn the_advice_follows_the_counts_at_every_edge() {
        let of = |a: u64, b: u64| {
            let v = advice(("A", "B"), (a, b), &[]);
            let n = |k: &str| v[k].as_u64().unwrap_or(0);
            (v["kind"].as_str().unwrap_or("none").to_owned(), n("a_needs"), n("b_needs"))
        };
        for ((a, b), kind, needs) in [
            ((0, 4), "too_few", (3, 0)),
            ((2, 2), "too_few", (1, 1)),
            ((2, 4), "too_few", (1, 0)),
            ((2, 10), "too_few", (3, 0)),
            ((3, 3), "rough", (0, 0)),
            ((3, 4), "rough", (0, 0)),
            ((3, 5), "unfair", (1, 0)),
            ((3, 10), "unfair", (2, 0)),
            ((4, 4), "small_changes", (0, 0)),
            ((4, 5), "small_changes", (0, 0)),
            ((5, 5), "small_changes", (0, 0)),
            ((4, 6), "small_changes", (0, 0)),
            ((4, 7), "unfair", (1, 0)),
            ((5, 6), "small_changes", (0, 0)),
            ((5, 7), "none", (0, 0)),
            ((5, 10), "none", (0, 0)),
            ((6, 6), "none", (0, 0)),
            ((5, 11), "unfair", (1, 0)),
            ((6, 12), "none", (0, 0)),
            ((10, 20), "none", (0, 0)),
            ((10, 21), "unfair", (1, 0)),
            ((50, 100), "none", (0, 0)),
        ] {
            assert_eq!(of(a, b), (kind.to_owned(), needs.0, needs.1), "{a} v {b}");
            assert_eq!(of(b, a), (kind.to_owned(), needs.1, needs.0), "{b} v {a}");
        }
        // What it asks for is enough, and one run less is not.
        for a in 0..=100 {
            for b in 0..=100 {
                let (_, x, y) = of(a, b);
                assert!((of(a + x, b + y).1, of(a + x, b + y).2) == (0, 0), "{a} v {b}");
                assert!(x == 0 || of(a + x - 1, b + y).1 > 0, "{a} v {b}");
            }
        }
    }

    #[test]
    fn the_advice_names_the_side_and_the_runs() {
        let text = |a: u64, b: u64| advice(("A", "C"), (a, b), &[])["text"].as_str().unwrap_or("").to_owned();
        assert_eq!(text(1, 4), "No verdict yet: A has 1 run and C has 4 runs. A needs at least 2 more. Run A again with at least 4 runs.");
        assert_eq!(text(2, 2), "No verdict yet: A has 2 runs and C has 2 runs. A needs at least 1 more and C at least 1 more. Run both again with at least 4 runs each.");
        assert_eq!(text(10, 3), "Not a fair comparison yet: A has 10 runs and C has 3 runs. C needs at least 2 more. Run C again with at least 5 runs.");
        assert_eq!(text(3, 5), "Not a fair comparison yet: A has 3 runs and C has 5 runs. A needs at least 1 more. Run A again with at least 4 runs.");
        assert_eq!(text(3, 3), "Rough estimate: A has 3 runs and C has 3 runs. Run both again with at least 4 runs each for more accurate results. The more, the better.");
        assert_eq!(text(4, 4), "With 4 runs each, small differences may not show up. Add more runs to catch them.");
        assert_eq!(text(4, 5), "With 4 and 5 runs, small differences may not show up. Add more runs to catch them.");
        let issues = ["different_route".to_owned(), "different_port_settings".to_owned(), "different_route".to_owned()];
        let v = advice(("A", "B"), (3, 10), &issues);
        assert_eq!((v["kind"].as_str(), v["a_needs"].as_u64()), (Some("not_comparable"), Some(0)));
        assert_eq!(v["text"], json!("More runs won't fix this comparison. Run both sides again on the same route. Run both sides again with the same port settings."));
    }

    #[test]
    fn a_difference_that_only_holds_on_its_own_is_maybe() {
        assert_eq!(hold_together(&[0.04, 0.001, 0.02, 1.0]), [false, true, false, false], "0.02 > 0.05 / 3 stops it");
        assert_eq!(hold_together(&[0.012, 0.001, 0.016]), [true, true, true]);
        assert!(hold_together(&[]).is_empty());

        let of = |b: [(f64, f64); 3], starts: usize| {
            let make = |v: [(f64, f64); 3]| {
                let names = ["avg_fps", "p99_ms", "vram_peak_mb"];
                let m: serde_json::Map<String, Value> = names.iter().zip(v).map(|(k, (mean, sd))| ((*k).to_owned(), json!({ "n": 4, "mean": mean, "stddev": sd }))).collect();
                json!({ "runs_valid": 4, "comparability": { "cold_start_runs": vec![1; starts] }, "route": { "sha256": "r" }, "metrics": m })
            };
            let c = compare(&make([(60.0, 0.5), (20.0, 0.5), (8000.0, 10.0)]), &make(b));
            (["avg_fps", "p99_ms", "vram_peak_mb"].map(|k| c["metrics"][k]["maybe"].clone()), compare_txt(&c))
        };
        // p of about 0.035: a verdict for the average FPS, "maybe" for the P99.
        let (maybe, txt) = of([(61.0, 0.5), (21.0, 0.5), (8000.0, 10.0)], 4);
        assert_eq!(maybe, [Value::Null, json!("chance"), Value::Null]);
        assert!(txt.contains("B better") && txt.contains("B maybe worse"), "{txt}");
        // Far beyond the noise: full. Memory only with a game start per run.
        let far = [(61.0, 0.5), (30.0, 0.5), (9000.0, 10.0)];
        assert_eq!(of(far, 4).0, [Value::Null, Value::Null, Value::Null]);
        assert_eq!(of(far, 1).0, [Value::Null, Value::Null, json!("game_start")]);
    }

    #[test]
    fn memory_has_a_full_verdict_only_with_a_game_start_per_run() {
        let of = |first: &[bool]| {
            let side = |vram: f64| {
                let mut runs = docs(&vec![60.0; first.len()], None);
                for (i, (_, d)) in runs.iter_mut().enumerate() {
                    d["first_flight_in_process"] = json!(first[i]);
                    d["vram_peak_mb"] = json!(vram + i as f64);
                }
                series_summary(&runs, first.len() as u32, vec![])
            };
            compare(&side(5000.0), &side(6000.0))["metrics"]["vram_peak_mb"]["maybe"].clone()
        };
        assert_eq!(of(&[false; 4]), json!("game_start"), "after a prewarm run");
        assert_eq!(of(&[true, false, false, false]), json!("game_start"), "restarted after the prewarm run");
        assert_eq!(of(&[true; 4]), Value::Null, "a fresh process per run");
    }

    #[test]
    fn the_summary_keeps_its_members() {
        // The verifier recomputes a saved summary: a new member here makes
        // every folder saved before it fail.
        let sum = series_summary(&docs(&[60.0], None), 1, vec![]);
        let keys: Vec<&str> = sum.as_object().unwrap().keys().map(String::as_str).collect();
        let want = [
            "comparability", "host_exe", "integrity", "label", "metrics", "mod", "notes", "prewarm", "route", "runs",
            "runs_completed", "runs_planned", "runs_valid", "schema", "schema_version", "series_id", "warnings",
        ];
        assert_eq!(keys, want);
    }

    #[test]
    fn a_minimum_change_applies_when_the_runs_do_not_vary() {
        let cmp = |b: f64, sd: f64| {
            let c = compare(&side("avg_fps", 4, 30.0, sd), &side("avg_fps", 4, b, sd));
            c["metrics"]["avg_fps"].clone()
        };
        // Capped at 30 fps: no spread at all, or next to none.
        for sd in [0.0, 0.0001] {
            assert_eq!(cmp(30.0, sd)["beyond_noise"], json!(false));
            assert_eq!(cmp(30.05, sd)["beyond_noise"], json!(false), "0.17 %");
            assert_eq!(cmp(29.9, sd)["beyond_noise"], json!(true), "0.33 %");
            assert_eq!(cmp(29.9, sd)["noise_pct"], json!(MIN_CHANGE_PCT));
        }
        assert_eq!(cmp(29.9, 0.0)["range_pct"], json!([-0.333, -0.333]));
        // A side that varies keeps its own, larger limit.
        assert_eq!(cmp(29.9, 0.3)["beyond_noise"], json!(false));
    }

    #[test]
    fn ranges_fit_the_metric() {
        // Nothing can fall by more than 100 %.
        let c = compare(&side("stutter_pct", 3, 1.0, 1.7), &side("stutter_pct", 5, 0.2, 0.4));
        let range = &c["metrics"]["stutter_pct"]["range_pct"];
        assert_eq!(range[0], json!(-100.0), "{range}");
        assert!(range[1].as_f64().unwrap() > 0.0, "{range}");
        for name in ["hitches_50ms", "hitches_100ms", "hitches_250ms", "worst_ms"] {
            let m = compare(&side(name, 5, 8.0, 2.0), &side(name, 5, 9.0, 2.0))["metrics"][name].clone();
            assert_eq!((&m["range_pct"], &m["delta_pct"]), (&Value::Null, &json!(12.5)), "{name}");
        }
    }

    #[test]
    fn a_change_below_the_minimum_is_not_called_noise() {
        let text = |b: f64| compare_txt(&compare(&side("avg_fps", 4, 100.0, 0.02), &side("avg_fps", 4, b, 0.02)));
        assert!(text(100.2).contains("too small to count"), "{}", text(100.2));
        assert!(text(100.0).contains("within noise") && text(100.5).contains("B better"));
    }

    #[test]
    fn every_metric_is_judged() {
        let a = series_summary(&docs(&[60.0, 61.0, 60.5], None), 3, vec![]);
        let b = series_summary(&docs(&[70.0, 70.5, 69.5], None), 3, vec![]);
        let c = compare(&a, &b);
        for (name, _) in METRICS {
            let m = &c["metrics"][*name];
            assert!(m["beyond_noise"].is_boolean(), "{name}: {m}");
        }
        assert_eq!(c["metrics"]["low_1pct_avg_fps"]["range_pct"].as_array().map(Vec::len), Some(2));
    }

    #[test]
    fn new_metrics_are_aggregated_and_cold_runs_are_flagged() {
        let mut runs = docs(&[60.0, 61.0, 62.0], None);
        runs[0].1["suspected_cold_cache"] = json!(true);
        runs[0].1["cold_cache"]["early_spikes"] = json!(2);
        let sum = series_summary(&runs, 3, vec![]);
        for k in ["stutter_pct", "hitches_250ms", "p99_fps", "low_1pct_avg_fps", "vram_peak_mb", "commit_peak_mb"] {
            assert_eq!(sum["metrics"][k]["n"], json!(3), "{k}");
        }
        assert_eq!(sum["metrics"]["vram_peak_mb"]["max"], json!(5190.8));
        let w = sum["warnings"].as_array().unwrap();
        assert_eq!(w.len(), 1);
        assert!(w[0].as_str().unwrap().starts_with("run 1: suspected cold cache (2 early"));
        assert_eq!(sum["runs"][0]["suspected_cold_cache"], json!(true));
        let txt = series_txt(&sum);
        assert!(txt.contains("Warning: run 1: suspected cold cache") && txt.contains("YES"));
        // The A/B comparison tells the reader to compare warm runs only.
        let b = series_summary(&docs(&[60.0, 61.0, 62.0], None), 3, vec![]);
        let c = compare(&sum, &b);
        assert!(c["notes"][0].as_str().unwrap().starts_with("A has runs with a suspected cold cache (1)"));
    }

    #[test]
    fn prewarm_run_is_listed_but_never_aggregated() {
        let c = Config::default();
        let mut runs = docs(&[60.0, 61.0], None);
        let mut pre = sample_report(0, 30.0, true);
        pre.is_warmup_run = true;
        pre.warmup.push(400.0, 0); // a cold prewarm run, as intended
        runs.insert(0, ("prewarm.json".into(), pre.to_json(&c)));
        let sum = series_summary(&runs, 2, vec![]);
        assert_eq!((sum["runs_valid"].as_u64(), sum["runs_completed"].as_u64()), (Some(2), Some(2)));
        assert_eq!(sum["metrics"]["avg_fps"]["n"], json!(2));
        assert!(sum["metrics"]["avg_fps"]["min"].as_f64().unwrap() > 50.0, "30 fps prewarm excluded");
        assert_eq!(sum["prewarm"]["file"], json!("prewarm.json"));
        assert_eq!(sum["prewarm"]["suspected_cold_cache"], json!(true));
        assert!(sum["warnings"].as_array().unwrap().is_empty(), "a cold prewarm is expected");
        assert_eq!(sum["integrity"]["runs"].as_array().unwrap().len(), 2);
        assert!(series_txt(&sum).contains("Prewarm run (not measured): completed, avg 29.9 fps"));
        assert!(series_summary(&docs(&[60.0], None), 1, vec![])["prewarm"].is_null());
    }

    #[test]
    fn comparison_with_zero_uses_separated_ranges() {
        let a = series_summary(&docs(&[60.0, 61.0, 60.5], None), 3, vec![]);
        let mut runs_b = docs(&[60.0, 61.0, 60.5], None);
        for (_, d) in &mut runs_b {
            d["hitches_250ms"] = json!(2);
        }
        let b = series_summary(&runs_b, 3, vec![]);
        let c = compare(&a, &b);
        let h = &c["metrics"]["hitches_250ms"];
        assert_eq!(h["delta_pct"], Value::Null);
        assert_eq!(h["delta"], json!(2.0));
        assert_eq!((&h["range_pct"], &h["noise_pct"]), (&Value::Null, &Value::Null));
        assert_eq!((h["beyond_noise"].as_bool(), h["b_better"].as_bool()), (Some(true), Some(false)));
        // Overlapping ranges (0..2 vs 0..0) are not beyond noise.
        runs_b[0].1["hitches_250ms"] = json!(0);
        runs_b[1].1["hitches_250ms"] = json!(0);
        let b2 = series_summary(&runs_b, 3, vec![]);
        for c in [compare(&a, &b2), compare(&b2, &a)] {
            assert_eq!(c["metrics"]["hitches_250ms"]["beyond_noise"], json!(false));
        }
        // From B's side the relative change exists again.
        assert_eq!(compare(&b, &a)["metrics"]["hitches_250ms"]["delta_pct"], json!(-100.0));
        // Every run of one side has hitches, no run of the other: both ways.
        for (doc, n) in runs_b.iter_mut().zip([1, 1, 2]) {
            doc.1["hitches_250ms"] = json!(n);
        }
        let b3 = series_summary(&runs_b, 3, vec![]);
        for (c, better) in [(compare(&a, &b3), false), (compare(&b3, &a), true)] {
            let h = &c["metrics"]["hitches_250ms"];
            assert_eq!((h["beyond_noise"].as_bool(), h["b_better"].as_bool()), (Some(true), Some(better)), "{h}");
            assert_eq!(h["noise_pct"], Value::Null);
        }
        // Zero against zero: no change.
        let z = compare(&a, &a);
        assert_eq!(z["metrics"]["hitches_250ms"]["delta_pct"], json!(0.0));
        assert!(compare_txt(&c).contains("n/a"));
    }

    #[test]
    fn story_intro_incomparability_blocks_verdicts_and_marks_not_comparable() {
        let mut runs_a = docs(&[60.0, 61.0, 60.5], None);
        for (_, d) in &mut runs_a {
            d["story_intro"] = json!("not_running");
        }
        let mut runs_b = docs(&[80.0, 81.0, 80.5], None);
        runs_b[0].1["story_intro"] = json!("running");
        runs_b[1].1["story_intro"] = json!("not_running");
        runs_b[2].1["story_intro"] = json!("not_running");
        let a = series_summary(&runs_a, 3, vec![]);
        let b = series_summary(&runs_b, 3, vec![]);
        let c = compare(&a, &b);
        assert_eq!(c["comparable"], json!(false));
        assert_eq!(c["comparability_issues"], json!(["story_intro_running"]));
        assert_eq!(c["metrics"]["avg_fps"]["beyond_noise"], Value::Null);
        assert!(compare_txt(&c).contains("no verdict (not comparable)"));
    }
}
