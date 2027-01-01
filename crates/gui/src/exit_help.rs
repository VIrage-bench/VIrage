// SPDX-License-Identifier: GPL-3.0-or-later
//! Says in plain words why a test did not start or stopped: the port's exit
//! code, the notices of the in-game DLL and the reasons in the run documents.
//! `docs/failures.md` has the full table.

#![cfg_attr(not(windows), allow(dead_code))]

use std::path::{Path, PathBuf};

use virage_model::folder;
use virage_model::notices::{self, Kind, Notice};
use virage_model::reasons;

/// The run documents a series folder holds, with those of its track passes.
fn documents(series_dir: &Path) -> Vec<(PathBuf, serde_json::Value)> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(series_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("pass_")))
        .collect();
    dirs.sort();
    dirs.insert(0, series_dir.to_path_buf());
    dirs.iter()
        .flat_map(|d| folder::run_documents(d).0.into_iter().map(|(name, doc)| (d.join(name), doc)))
        .collect()
}

fn is_prewarm(doc: &serde_json::Value) -> bool {
    doc["is_warmup_run"] == true
}

/// How many run documents the series has so far: the measured ones, or the
/// prewarm ones for a step that measures nothing.
pub fn document_count(series_dir: &Path, prewarm: bool) -> usize {
    documents(series_dir).iter().filter(|(_, doc)| is_prewarm(doc) == prewarm).count()
}

/// The DLL's notices so far; none when it did not write any.
pub fn read_notices(series_dir: &Path) -> Vec<Notice> {
    std::fs::read_to_string(series_dir.join(notices::FILE)).map(|t| notices::parse(&t)).unwrap_or_default()
}

/// A reason of a run document in words. An unknown one is shown as it is.
fn in_words(reason: &str) -> &str {
    reasons::ALL.iter().find(|(id, _)| *id == reason).map_or(reason, |(_, meaning)| meaning)
}

/// `run_02: <reason>` for every run that is not valid. A prewarm run only
/// counts when nothing was measured: otherwise the DLL does not mind it.
fn invalid_runs(series_dir: &Path) -> Vec<String> {
    let documents = documents(series_dir);
    let measured = documents.iter().any(|(_, doc)| !is_prewarm(doc));
    documents
        .iter()
        .filter(|(_, doc)| doc["valid"] == false && !(measured && is_prewarm(doc)))
        .map(|(file, doc)| {
            let run = file.file_stem().unwrap_or_default().to_string_lossy();
            let pass = file.strip_prefix(series_dir).ok().and_then(Path::parent).filter(|p| !p.as_os_str().is_empty());
            let name = pass.map_or_else(|| run.to_string(), |p| format!("{} {run}", p.display()));
            format!("{name}: {}", in_words(doc["invalid_reason"].as_str().unwrap_or("no reason recorded")))
        })
        .collect()
}

/// What the DLL's own setup error means for the player.
fn setup_help(error: &str) -> &'static str {
    if error.contains("another tool") {
        "Another mod in the game uses the same place as VIrage. Remove other mods, and check that VIrage is installed only once."
    } else if error.contains("build check failed") {
        "This is not the game version VIrage supports (1.0.2.1), or something changed the game in memory."
    } else if error.contains("timed out") {
        "The port did not start the game in time. Check that it starts without VIrage."
    } else {
        "VIrage could not start in the game."
    }
}

/// Why a port that ended with `code` failed, in one or two sentences.
pub fn explain_exit(code: Option<i32>, series_dir: &Path) -> String {
    let Some(code) = code else {
        return "The port ended without an exit code.".into();
    };
    // Windows reports a crash as a negative number.
    match code.cast_unsigned() {
        1 => "The port stopped with an error of its own. Its last lines are in the log.".into(),
        2 => "The port did not accept its command line. Check that the build's .exe is the port itself, its game folder and its launch mode.".into(),
        21 => {
            let runs = invalid_runs(series_dir);
            match runs.as_slice() {
                [] => "The test was cancelled in the game, or a result could not be written.".into(),
                [one] => format!("A run is not valid. {one}"),
                [first, rest @ ..] => format!("{} runs are not valid. {first} (and {} more)", runs.len(), rest.len()),
            }
        }
        22 => match read_notices(series_dir).into_iter().rfind(|n| n.kind == Kind::SetupFailed) {
            Some(n) => format!("{} ({})", setup_help(&n.text), n.text),
            None => "VIrage could not start in the game. The reason is in VIrage.log, in the build's mods folder.".into(),
        },
        101 => "The port crashed (internal error). Its last lines are in the log.".into(),
        0xC000_0005 => "The game or the port crashed (access violation).".into(),
        0xC000_0409 => "The game or the port crashed (it stopped itself after an internal error).".into(),
        0xC000_0135 => "Windows did not find a DLL the port needs. Unpack the port completely, and install the Visual C++ runtime if the port asks for it.".into(),
        0xC000_0142 => "A DLL of the port could not start.".into(),
        0xC000_007B => "The port or one of its DLLs is damaged or not a 64-bit file.".into(),
        0xC000_013A | 0x4001_0004 => "The port was closed from outside.".into(),
        n if (0xC000_0000..0xD000_0000).contains(&n) => format!("The game or the port crashed (Windows error {n:#010X})."),
        n => format!("The port stopped with exit code {}, which is the port's own. Its last lines are in the log.", n.cast_signed()),
    }
}

/// Why Windows could not start the program at all.
pub fn explain_spawn(error: &std::io::Error) -> &'static str {
    match error.raw_os_error() {
        Some(2 | 3) => "The port's .exe was not found. Check its path in the build's setup.",
        Some(5) => "Windows refused to start the port. An antivirus may block it.",
        Some(193 | 216) => "The port's .exe is not a program Windows can run.",
        Some(740) => "The port asks for administrator rights. Start VIrage-App as administrator, or use another .exe of the port.",
        _ => "Windows could not start the port.",
    }
}

/// Why a port that ended normally left `measured` of `wanted` runs.
pub fn explain_missing(measured: usize, wanted: usize, series_dir: &Path) -> String {
    if measured > 0 {
        format!("The game was closed before the test was finished: {measured} of {wanted} runs are there.")
    } else if !documents(series_dir).is_empty() || !read_notices(series_dir).is_empty() {
        "The game was closed before the first run was finished.".into()
    } else {
        NO_RESULT.into()
    }
}

/// The port ended normally, and nothing shows that VIrage was ever loaded.
pub const NO_RESULT: &str = "The port closed without a result. If you did not close the game yourself, the .exe may be a launcher that starts the game and closes itself: choose the port's own .exe. Or VIrage was not loaded: check the mods folder.";

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("virage-exit-help-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn an_invalid_run_says_why_also_inside_a_track() {
        let d = dir("invalid");
        assert!(explain_exit(Some(21), &d).contains("could not be written"));
        // An invalid prewarm run is only the reason when nothing else was flown.
        std::fs::write(d.join("prewarm.json"), r#"{"valid":false,"is_warmup_run":true,"invalid_reason":"engine_stall"}"#).unwrap();
        assert!(explain_exit(Some(21), &d).contains("prewarm: one frame took longer"));
        std::fs::write(d.join("run_01.json"), r#"{"valid":true}"#).unwrap();
        assert!(explain_exit(Some(21), &d).contains("cancelled in the game"));
        std::fs::write(d.join("run_02.json"), r#"{"valid":false,"invalid_reason":"user_abort"}"#).unwrap();
        assert_eq!(explain_exit(Some(21), &d), "A run is not valid. run_02: cancelled with the hotkey");
        std::fs::create_dir_all(d.join("pass_03_downtown")).unwrap();
        std::fs::write(d.join("pass_03_downtown/run_01.json"), r#"{"valid":false}"#).unwrap();
        assert_eq!((document_count(&d, false), document_count(&d, true)), (3, 1));
        let two = explain_exit(Some(21), &d);
        assert!(two.starts_with("2 runs are not valid. run_02: cancelled"), "{two}");
        assert_eq!(invalid_runs(&d)[1], "pass_03_downtown run_01: no reason recorded");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_failed_setup_names_the_cause_the_dll_gave() {
        let d = dir("setup");
        assert!(explain_exit(Some(22), &d).contains("VIrage.log"));
        for (error, help) in [
            ("build check failed: scrThread::UpdateAll (rva 0x3dec110): hooked by another tool (jmp rel32 -> 0x7ff5)", "Another mod"),
            ("cannot hook scrThread::UpdateAll: entry bytes changed while installing (another tool patched them); not chaining", "Another mod"),
            ("build check failed: PE timestamp", "not the game version"),
            ("timed out after 600 s waiting for title code to start", "in time"),
            ("route missing", "could not start"),
        ] {
            std::fs::write(d.join(notices::FILE), notices::line(Kind::SetupFailed, error)).unwrap();
            let text = explain_exit(Some(22), &d);
            assert!(text.contains(help) && text.contains(error), "{text}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn crashes_and_start_errors_are_explained() {
        let d = Path::new("nowhere");
        assert!(explain_exit(Some(2), d).contains("command line"));
        assert!(explain_exit(Some(0xC000_0005_u32.cast_signed()), d).contains("crashed"));
        assert!(explain_exit(Some(0xC000_0135_u32.cast_signed()), d).contains("did not find a DLL"));
        assert!(explain_exit(Some(0xC000_0374_u32.cast_signed()), d).contains("0xC0000374"));
        assert!(explain_exit(Some(77), d).contains("exit code 77"));
        assert!(explain_exit(Some(-1), d).contains("exit code -1,"));
        assert!(explain_exit(None, d).contains("without an exit code"));
        assert!(explain_spawn(&std::io::Error::from_raw_os_error(740)).contains("administrator"));
        assert!(explain_spawn(&std::io::Error::from_raw_os_error(2)).contains("not found"));
    }
}
