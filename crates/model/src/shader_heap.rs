// SPDX-License-Identifier: GPL-3.0-or-later
//! NVIDIA's per-program shader heap: what the driver profile says, and which
//! of a port's own commands sets it up. Pure logic; nothing here writes.

use std::path::{Path, PathBuf};

/// The size the ports ask for.
pub const WANTED_BYTES: u32 = 2048 * 1024 * 1024;
const VODKA_BIT: u32 = 0x4000_0000;

/// The setting in the driver profile that applies to one program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeapState {
    Set(u32),
    /// The driver answered: no value in the profile, its own default applies.
    NotSet,
    /// No NVIDIA driver, or it could not be read.
    Unavailable,
}

impl HeapState {
    pub fn bytes(self) -> Option<u32> {
        match self {
            Self::Set(n) => Some(n),
            _ => None,
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Set(_) => "set",
            Self::NotSet => "not_set",
            Self::Unavailable => "unavailable",
        }
    }
    /// Known to be less than what `program` asks for. VODKA reads one bit of
    /// the value instead of a size (found by the Leonida Test Lab).
    pub fn is_low(self, program: &Path) -> bool {
        let name = program.to_string_lossy().to_lowercase();
        let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
        match self {
            Self::Set(n) if name.starts_with("vodka") => n & VODKA_BIT == 0,
            Self::Set(n) => n < WANTED_BYTES,
            Self::NotSet => true,
            Self::Unavailable => false,
        }
    }
}

/// The arguments of the port's own setup command, chosen from the text of its
/// `nv-profile --help`. `None`: no command known here.
pub fn setup_args(help: &str) -> Option<Vec<String>> {
    let has = |flag: &str| {
        help.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .any(|word| word == flag)
    };
    let mut args = vec!["nv-profile".to_owned()];
    if has("--mb") {
        args.extend(["--mb".to_owned(), "2048".to_owned()]);
        for scope in ["--current-only", "--heap-only"] {
            if has(scope) {
                args.push(scope.to_owned());
                break;
            }
        }
    } else if has("--set") {
        args.extend(["--set".to_owned(), "2048".to_owned()]);
    } else if has("--dxcache-dir") {
        // Without arguments it sets everything for the account it runs under.
    } else {
        return None;
    }
    Some(args)
}

/// One command line from `args` for Windows' argument parser.
pub fn join_args(args: &[String]) -> String {
    let quote = |a: &String| {
        if !a.is_empty() && !a.contains([' ', '\t', '"']) {
            return a.clone();
        }
        let mut out = String::from("\"");
        let mut slashes = 0;
        for c in a.chars() {
            if c == '\\' {
                slashes += 1;
                continue;
            }
            // Backslashes count double only in front of a quote.
            out.extend(std::iter::repeat_n('\\', if c == '"' { slashes * 2 + 1 } else { slashes }));
            slashes = 0;
            out.push(c);
        }
        out.extend(std::iter::repeat_n('\\', slashes * 2));
        out.push('"');
        out
    };
    args.iter().map(quote).collect::<Vec<_>>().join(" ")
}

/// Every `.exe` a start script names with a path this can resolve: a full
/// path, or one beside the script (`%~dp0` or a variable set from it).
/// `dir` is the script's folder. Other variables are not guessed.
pub fn script_programs(script: &str, dir: &Path) -> Vec<PathBuf> {
    let mut here = dir.to_string_lossy().into_owned();
    if !here.ends_with(['\\', '/']) {
        here.push(std::path::MAIN_SEPARATOR);
    }
    // Name and value; None once a script gives a name two different values.
    let mut vars: Vec<(String, Option<String>)> = Vec::new();
    let mut found: Vec<PathBuf> = Vec::new();
    for line in script.lines() {
        let line = line.trim().trim_start_matches('@').trim_start();
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("rem ") || lower == "rem" || line.starts_with("::") {
            continue;
        }
        let expanded = expand(line, &here, &vars);
        if lower.starts_with("set ") {
            let body = expanded[4..].trim();
            let body = body
                .strip_prefix('"')
                .map_or(body, |b| b.rsplit_once('"').map_or(b, |(v, _)| v));
            if let Some((name, value)) = body.split_once('=') {
                let name = name.trim().to_ascii_lowercase();
                match vars.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, old)) if old.as_deref() != Some(value) => *old = None,
                    Some(_) => {}
                    None => vars.push((name, Some(value.to_owned()))),
                }
            }
            continue;
        }
        for word in words(&expanded) {
            if word.contains('%') || !word.to_ascii_lowercase().ends_with(".exe") {
                continue;
            }
            // The script's folder is already in there when it came from `%~dp0`.
            let path = dir.join(word.strip_prefix(&here).unwrap_or(&word));
            if !found.contains(&path) {
                found.push(path);
            }
        }
    }
    found
}

/// Words of a command line; double quotes keep blanks together.
fn words(line: &str) -> Vec<String> {
    let (mut out, mut word, mut quoted) = (Vec::new(), String::new(), false);
    for c in line.chars() {
        if c == '"' {
            quoted = !quoted;
        } else if !quoted && (c.is_whitespace() || matches!(c, '&' | '|' | '(' | ')' | '<' | '>')) {
            out.push(std::mem::take(&mut word));
        } else {
            word.push(c);
        }
    }
    out.push(word);
    out.retain(|w| !w.is_empty());
    out
}

/// Replaces `%~dp0` and the known variables; anything else stays as written.
fn expand(line: &str, here: &str, vars: &[(String, Option<String>)]) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        if tail.get(..5).is_some_and(|t| t.eq_ignore_ascii_case("%~dp0")) {
            out.push_str(here);
            rest = &tail[5..];
            continue;
        }
        let known = tail[1..].find('%').and_then(|end| {
            let name = tail[1..=end].to_ascii_lowercase();
            let value = vars.iter().find(|(n, _)| *n == name)?.1.as_ref()?;
            Some((value, end + 2))
        });
        if let Some((value, len)) = known {
            out.push_str(value);
            rest = &tail[len..];
        } else {
            out.push('%');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_set_is_low_but_an_unreadable_driver_is_unknown() {
        let larp = Path::new("larp.exe");
        assert!(HeapState::NotSet.is_low(larp));
        assert!(HeapState::Set(1024 << 20).is_low(larp));
        assert!(!HeapState::Set(WANTED_BYTES).is_low(larp));
        assert!(!HeapState::Unavailable.is_low(larp));
        let vodka = Path::new("D:\\larp\\Vodka.exe");
        assert!(!HeapState::Set(VODKA_BIT).is_low(vodka));
        assert!(HeapState::Set(WANTED_BYTES).is_low(vodka));
        assert!(HeapState::NotSet.is_low(vodka));
        assert_eq!(HeapState::NotSet.bytes(), None);
        assert_eq!(HeapState::Set(7).bytes(), Some(7));
    }

    #[test]
    fn each_ports_help_gives_its_own_command() {
        let args = |help| setup_args(help).map(|a| join_args(&a));
        let legend = "--mb <MB>  Set the heap\n--current-only  Repair only this\n--remove  Remove";
        assert_eq!(args(legend).unwrap(), "nv-profile --mb 2048 --current-only");
        let lmb8 = "      --mb <MB>\n      --heap-only  no cache";
        assert_eq!(args(lmb8).unwrap(), "nv-profile --mb 2048 --heap-only");
        let lmb9 = "--set <MB>  Defaults to 3072.\n--remove\n--force\n--status";
        assert_eq!(args(lmb9).unwrap(), "nv-profile --set 2048");
        let tequila = "--dxcache-dir <PATH>  Use this user's DXCache folder";
        assert_eq!(args(tequila).unwrap(), "nv-profile");
        assert_eq!(args("error: unrecognized subcommand 'nv-profile'"), None);
        assert_eq!(args("--settings --mbps --help"), None);
    }

    #[test]
    fn arguments_survive_windows_quoting() {
        let q = |s: &str| join_args(&[s.to_owned()]);
        assert_eq!(q("plain\\x"), "plain\\x");
        assert_eq!(q("a b\\"), "\"a b\\\\\"");
        assert_eq!(q("a\"b"), "\"a\\\"b\"");
        assert_eq!(q(""), "\"\"");
    }

    #[test]
    fn a_start_script_names_the_program_beside_it() {
        let dir = Path::new("ports").join("my port");
        let script = "@echo off\r\nset \"ROOT=%~dp0\"\r\nset \"RES=1\"\r\nif x==y (\r\n  set \"RES=2\"\r\n)\r\n\
            rem \"%ROOT%old.exe\"\r\n:: other.exe\r\n\
            \"%ROOT%Legend-FAC.exe\" run --execute \"C:\\g\\title.exe\" %*\r\n%RES%x.exe\r\n%UNKNOWN%\\y.exe\r\n";
        let found = script_programs(script, &dir);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0], dir.join("Legend-FAC.exe"));
        assert!(found[1].to_string_lossy().ends_with("title.exe"));
        assert_eq!(script_programs("larp.exe %*", &dir), [dir.join("larp.exe")]);
        assert!(script_programs("100% ä %", &dir).is_empty());
    }
}
