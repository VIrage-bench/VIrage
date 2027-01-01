//! Which port executable a series was measured with.
//!
//! Every run document records the SHA-256 of the port's `.exe`
//! (`/integrity/port_binary_sha256`). Port folders are often updated in place,
//! so the name of a side says little about the file behind it. This module
//! turns the hashes into short ids and finds sides that mix two files or carry
//! one name for two files. The `.exe` is only a part of a build: some ports
//! keep their code in DLLs, so nothing here claims "same build".

use std::collections::BTreeSet;

use serde_json::Value;

/// Shortest id shown.
const SHORT: usize = 8;

/// The recorded hash of the port's `.exe`, `None` when the run has none.
pub fn recorded(doc: &Value) -> Option<String> {
    doc.pointer("/integrity/port_binary_sha256")
        .and_then(Value::as_str)
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
}

/// One side of a comparison: its label, the name of its port and the `.exe`
/// files its runs were measured with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Side {
    pub label: String,
    pub port: Option<String>,
    ids: BTreeSet<String>,
    unrecorded: usize,
}

impl Side {
    pub fn new<'a>(label: &str, port: Option<String>, docs: impl IntoIterator<Item = &'a Value>) -> Self {
        let mut side = Self { label: label.to_owned(), port, ..Self::default() };
        for doc in docs {
            match recorded(doc) {
                Some(id) => {
                    side.ids.insert(id);
                }
                None => side.unrecorded += 1,
            }
        }
        side
    }

    /// The one file behind every run of this side.
    fn single(&self) -> Option<&str> {
        match (self.ids.len(), self.unrecorded) {
            (1, 0) => self.ids.first().map(String::as_str),
            _ => None,
        }
    }

    /// The recorded hashes in full, for a tooltip.
    pub fn full(&self) -> String {
        self.ids.iter().cloned().collect::<Vec<_>>().join(" ")
    }
}

/// What the sides say about their `.exe` files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Check {
    /// One text per side: its short id, or why there is none.
    pub texts: Vec<String>,
    /// Per side the first earlier side that ran the same `.exe` file.
    pub same_as: Vec<Option<usize>>,
    /// The runs of a side do not belong together.
    pub warnings: Vec<String>,
    /// Sides with one port name and different `.exe` files.
    pub notes: Vec<String>,
}

pub fn check(sides: &[Side]) -> Check {
    let all: BTreeSet<&str> = sides.iter().flat_map(|s| &s.ids).map(String::as_str).collect();
    // Different files must never show the same id.
    let len = (SHORT..64)
        .find(|n| all.iter().map(|id| &id[..*n]).collect::<BTreeSet<_>>().len() == all.len())
        .unwrap_or(64);
    let join = |s: &Side| s.ids.iter().map(|id| &id[..len]).collect::<Vec<_>>().join(", ");
    let mut out = Check::default();
    for (i, s) in sides.iter().enumerate() {
        out.texts.push(match (s.ids.len(), s.unrecorded) {
            (0, _) => "not recorded".to_owned(),
            (1, 0) => join(s),
            (1, n) => format!("{} (not recorded in {n} run{})", join(s), if n == 1 { "" } else { "s" }),
            (n, _) => format!("{n} different files"),
        });
        out.same_as.push(s.single().and_then(|id| sides[..i].iter().position(|o| o.single() == Some(id))));
        if s.ids.len() > 1 {
            out.warnings.push(format!(
                "{}: its runs were measured with {} different port .exe files ({}), so the average mixes them",
                s.label,
                s.ids.len(),
                join(s)
            ));
        }
    }
    let mut named: Vec<(&str, Vec<&Side>)> = Vec::new();
    for s in sides {
        if let (Some(port), Some(_)) = (s.port.as_deref(), s.single()) {
            match named.iter_mut().find(|(n, _)| *n == port) {
                Some((_, list)) => list.push(s),
                None => named.push((port, vec![s])),
            }
        }
    }
    for (port, list) in named {
        if list.iter().map(|s| s.single()).collect::<BTreeSet<_>>().len() > 1 {
            let files: Vec<String> = list.iter().map(|s| format!("{}: {}", s.label, join(s))).collect();
            out.notes.push(format!("{port} was measured with different port .exe files ({})", files.join(", ")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn docs(hashes: &[&str]) -> Vec<Value> {
        hashes.iter().map(|h| json!({ "integrity": { "port_binary_sha256": h } })).collect()
    }

    fn side(label: &str, port: &str, hashes: &[&str]) -> Side {
        Side::new(label, Some(port.to_owned()), &docs(hashes))
    }

    #[test]
    fn mixed_renamed_and_equal_files_are_told_apart() {
        let (a, b) = ("a1".repeat(32), "b2".repeat(32));
        let c = check(&[side("A", "Legend", &[&a, &a]), side("B", "Legend", &[&b]), side("C", "Other", &[&a]), side("D", "Mixed", &[&a, &b])]);
        assert_eq!(c.texts, ["a1a1a1a1", "b2b2b2b2", "a1a1a1a1", "2 different files"]);
        assert_eq!(c.same_as, [None, None, Some(0), None]);
        assert_eq!(c.warnings, ["D: its runs were measured with 2 different port .exe files (a1a1a1a1, b2b2b2b2), so the average mixes them"]);
        assert_eq!(c.notes, ["Legend was measured with different port .exe files (A: a1a1a1a1, B: b2b2b2b2)"]);
    }

    #[test]
    fn runs_without_a_hash_say_so_and_never_warn() {
        let a = "a1".repeat(32);
        // Old runs, a hash the game could not read, and text that is no hash.
        for bad in ["", "abc", &"zz".repeat(32), &"\u{e9}".repeat(32)] {
            let c = check(&[side("A", "X", &[bad]), side("B", "X", &[&a]), side("C", "X", &[&a, bad])]);
            assert_eq!(c.texts, ["not recorded", "a1a1a1a1", "a1a1a1a1 (not recorded in 1 run)"], "{bad:?}");
            assert_eq!(c.same_as, [None, None, None], "{bad:?}");
            assert!(c.warnings.is_empty() && c.notes.is_empty(), "{bad:?}");
        }
        let none = check(&[Side::new("A", None, &[json!({})]), Side::new("B", None, &[])]);
        assert_eq!(none.texts, ["not recorded", "not recorded"]);
        assert_eq!(check(&[]), Check::default());
    }

    #[test]
    fn different_files_never_share_a_short_id() {
        let a = format!("{}{}", "0".repeat(20), "1".repeat(44));
        let b = format!("{}{}", "0".repeat(20), "2".repeat(44));
        let c = check(&[side("A", "X", &[&a]), side("B", "Y", &[&b, &b.to_uppercase()])]);
        assert_eq!(c.texts, [&a[..21], &b[..21]]);
        assert_eq!(c.same_as, [None, None]);
        assert!(c.warnings.is_empty(), "upper and lower case are one file");
    }
}
