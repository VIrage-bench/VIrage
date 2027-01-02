// SPDX-License-Identifier: GPL-3.0-or-later
//! What the in-game DLL tells the program that started it while the game still
//! runs, or when it could not start at all: one JSON object per line in
//! `virage-notices.jsonl` in the series folder. The run documents stay the
//! only results; this file only explains.

use serde_json::{Value, json};

/// The file in the series folder.
pub const FILE: &str = "virage-notices.jsonl";
/// Longest text of one notice, in characters.
const MAX_TEXT: usize = 1000;
/// Most notices read from one file.
const MAX_NOTICES: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The DLL could not start; the game ends with exit code 22.
    SetupFailed,
    /// The game's settings do not match the chosen preset. The run is flown
    /// anyway, but cannot get a rated seal.
    SettingsMismatch,
    /// VIrage was loaded twice into one game; this copy stepped aside.
    SecondCopy,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::SetupFailed, Self::SettingsMismatch, Self::SecondCopy];

    pub fn key(self) -> &'static str {
        match self {
            Self::SetupFailed => "setup_failed",
            Self::SettingsMismatch => "settings_mismatch",
            Self::SecondCopy => "second_copy",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.key() == s)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub kind: Kind,
    pub text: String,
}

/// One line of the file, with its line break. Local paths are redacted, as in
/// every file of a series folder.
pub fn line(kind: Kind, text: &str) -> String {
    let text: String = crate::privacy::redact_paths(text).chars().take(MAX_TEXT).collect();
    format!("{}\n", json!({ "event": kind.key(), "text": text }))
}

/// The notices of a file, each once, in order. A line that is cut off or of an
/// unknown kind is skipped: the DLL may be writing it, or be newer.
pub fn parse(file: &str) -> Vec<Notice> {
    let mut out: Vec<Notice> = Vec::new();
    for l in file.lines() {
        let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
        let (Some(kind), Some(text)) = (v["event"].as_str().and_then(Kind::parse), v["text"].as_str()) else {
            continue;
        };
        let n = Notice { kind, text: text.chars().take(MAX_TEXT).collect() };
        if !out.contains(&n) && out.len() < MAX_NOTICES {
            out.push(n);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_survives_the_file_without_local_paths() {
        let mut file = String::new();
        for k in Kind::ALL {
            assert_eq!(Kind::parse(k.key()), Some(k));
            file += &line(k, "two\nlines \"quoted\"");
        }
        file += &line(Kind::SetupFailed, r"route not found: C:\Users\Al\mods\x.flight");
        file += &line(Kind::SetupFailed, "two\nlines \"quoted\"");
        file += "{\"event\":\"from_the_future\",\"text\":\"x\"}\nnot json\n{\"event\":\"setup_fai";
        let all = parse(&file);
        assert_eq!(all.len(), 4, "each once, unknown and broken lines skipped: {all:?}");
        assert_eq!(all[0], Notice { kind: Kind::SetupFailed, text: "two\nlines \"quoted\"".into() });
        assert_eq!(all[1].kind, Kind::SettingsMismatch);
        assert!(!all[3].text.contains("Al") && all[3].text.contains("x.flight"), "{}", all[3].text);
        assert!(line(Kind::SetupFailed, &"x".repeat(5000)).len() < 1100);
    }
}
