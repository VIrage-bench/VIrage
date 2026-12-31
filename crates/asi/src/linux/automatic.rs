// SPDX-License-Identifier: GPL-3.0-or-later
//! The automatic series: a port that started the title only for a benchmark
//! asks for it before the title starts and reads how it ended. The port owns
//! the start and the exit. As on Windows the title opens a new game (see
//! [`super::boot`]) and its start-up scripts are ended (see
//! [`crate::startup`]).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

use serde_json::{Value, json};

use super::boot::{TitleCode, direct_boot};
use crate::image::Process;

/// Where the automatic series of this session stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Automatic {
    /// Not asked for.
    Off,
    /// Asked for: it waits for the world or flies.
    Running,
    /// Over, with VIrage's exit code (`docs/failures.md`): 0 every measured
    /// run valid, 21 a run invalid or cancelled, 22 not started.
    Ended(u32),
}

// Above every exit code.
const OFF: u32 = u32::MAX;
const ASKED: u32 = u32::MAX - 1;
const RUNNING: u32 = u32::MAX - 2;

/// One automatic series per session.
pub(super) struct Request(AtomicU32);

impl Request {
    const fn new() -> Self {
        Self(AtomicU32::new(OFF))
    }

    fn ask(&self) -> bool {
        self.0.compare_exchange(OFF, ASKED, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }

    /// The worker takes the request, once.
    pub(super) fn take(&self) -> bool {
        self.0.compare_exchange(ASKED, RUNNING, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }

    pub(super) fn end(&self, code: u32) {
        self.0.store(code, Ordering::Release);
    }

    fn state(&self) -> Automatic {
        match self.0.load(Ordering::Acquire) {
            OFF => Automatic::Off,
            ASKED | RUNNING => Automatic::Running,
            code => Automatic::Ended(code),
        }
    }
}

pub(super) static REQUEST: Request = Request::new();

/// Asks for the automatic series, once per session and only after
/// [`Session::prepare`](super::session::Session::prepare) and before the
/// title at `base` starts: the title is changed to open a new game in the
/// world, without a save. After an error the title is unchanged and the port
/// must not start it for a benchmark.
pub fn request_automatic(base: usize, code: &dyn TitleCode) -> Result<(), String> {
    let again = "this session already had its automatic benchmark";
    if REQUEST.state() != Automatic::Off {
        return Err(again.into());
    }
    direct_boot(&Process, base, code)?;
    if REQUEST.ask() { Ok(()) } else { Err(again.into()) }
}

/// How the automatic series stands now.
pub fn automatic() -> Automatic {
    REQUEST.state()
}

static RESULTS: Mutex<Vec<Value>> = Mutex::new(Vec::new());

/// Before [`Request::end`], so that a port that saw the end finds them.
pub(super) fn set_results(root: &Path, written: &[(PathBuf, Value)]) {
    *RESULTS.lock().unwrap_or_else(PoisonError::into_inner) =
        written.iter().map(|(dir, sum)| result(root, dir, sum)).collect();
}

/// What the automatic series measured, as a JSON list with one entry per
/// route in flight order: `name`, `average_fps` and `low_1_percent_fps` (the
/// means of the valid runs, `null` without one), `valid` (every planned run
/// is) and `report`, its page in the port's data folder, if it was written.
pub fn automatic_results() -> String {
    Value::Array(RESULTS.lock().unwrap_or_else(PoisonError::into_inner).clone()).to_string()
}

fn result(root: &Path, dir: &Path, sum: &Value) -> Value {
    let page = dir.join("report.html");
    let report = page.is_file().then(|| page.strip_prefix(root).ok()?.to_str().map(str::to_owned)).flatten();
    json!({
        "name": sum["route"]["name"],
        "average_fps": sum["metrics"]["avg_fps"]["mean"],
        "low_1_percent_fps": sum["metrics"]["low_1pct_avg_fps"]["mean"],
        "valid": sum["runs_valid"] == sum["runs_planned"],
        "report": report,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_has_the_scores_of_the_valid_runs_and_the_page_inside_the_data_folder() {
        let root = std::env::temp_dir().join(format!("virage-result-{}", std::process::id()));
        let dir = root.join("VIrage").join("results").join("s1");
        std::fs::create_dir_all(&dir).unwrap();
        let run = |index: u32, fps: f64, valid: bool| {
            let doc = json!({
                "run": { "index": index }, "route": { "name": "city" }, "valid": valid,
                "avg_fps": fps, "low_1pct_avg_fps": fps - 10.0,
            });
            (format!("run_0{index}.json"), doc)
        };
        let sum = |runs: &[(String, Value)]| virage_model::series::series_summary(runs, 2, Vec::new());

        let r = result(&root, &dir, &sum(&[run(1, 60.0, true), run(2, 70.0, true)]));
        assert_eq!((r["name"].as_str(), r["valid"].as_bool()), (Some("city"), Some(true)));
        assert_eq!((r["average_fps"].as_f64(), r["low_1_percent_fps"].as_f64()), (Some(65.0), Some(55.0)));
        assert!(r["report"].is_null(), "no page was written");

        std::fs::write(dir.join("report.html"), "page").unwrap();
        let r = result(&root, &dir, &sum(&[run(1, 60.0, true), run(2, 70.0, false)]));
        assert_eq!((r["average_fps"].as_f64(), r["valid"].as_bool()), (Some(60.0), Some(false)));
        assert_eq!(r["report"], "VIrage/results/s1/report.html");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_session_has_one_automatic_series_and_tells_how_it_ended() {
        let r = Request::new();
        assert!(!r.take(), "nothing asked for");
        assert_eq!(r.state(), Automatic::Off);
        assert!(r.ask());
        assert_eq!(r.state(), Automatic::Running, "asked for counts as running");
        assert!(!r.ask(), "a second request while it waits");
        assert!(r.take());
        assert!(!r.take(), "taken once");
        assert_eq!(r.state(), Automatic::Running);
        r.end(21);
        assert_eq!(r.state(), Automatic::Ended(21));
        assert!(!r.ask() && !r.take(), "over for this session");
    }
}
