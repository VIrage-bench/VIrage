// SPDX-License-Identifier: GPL-3.0-or-later
//! Looks for other mods of a port before a test (#211): a second copy of
//! VIrage can stop the test, any other mod can change what is measured. Only
//! reads folder listings of the port; nothing is moved, changed or loaded.

#![cfg_attr(not(windows), allow(dead_code))]

use std::path::{Path, PathBuf};

use virage_model::report::sha256_hex;

use crate::installer::ASI_NAME;

/// DLLs next to a port that mod loaders use, because Windows or the loader
/// picks them up there. Not `dxgi.dll` or `d3d12.dll`: ports ship those.
const LOADERS: &[&str] = &[
    "vicehook.dll",
    "vise_core.dll",
    "xinput1_3.dll",
    "xinput1_4.dll",
    "xinput9_1_0.dll",
    "dinput8.dll",
    "winmm.dll",
    "version.dll",
    "winhttp.dll",
    "dsound.dll",
    "dwmapi.dll",
];
/// Largest file compared by content with the installed VIrage.
const MAX_COMPARED: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Copies of VIrage besides the installed one.
    pub second_virage: Vec<PathBuf>,
    /// File names of other mods and mod loaders.
    pub others: Vec<String>,
    /// VIrage is in the chosen mods folder.
    pub installed: bool,
}

/// The `.asi` and `.dll` files of a folder. Its other files, thousands in some
/// ports, cost no look of their own.
fn modules(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| is_module(Path::new(&e.file_name())) && e.file_type().is_ok_and(|t| !t.is_dir()))
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

fn lower_name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().to_lowercase()
}

fn is_module(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("asi") || e.eq_ignore_ascii_case("dll"))
}

/// A copy of VIrage by its name, or by its content when it was renamed.
fn is_virage(p: &Path, installed: &Path) -> bool {
    let name = lower_name(p);
    if name.starts_with("virage") || name.starts_with("benchflight") {
        return true;
    }
    let size = |f: &Path| std::fs::metadata(f).map(|m| m.len()).ok();
    let hash = |f: &Path| std::fs::read(f).ok().map(|b| sha256_hex(&b));
    size(p).is_some_and(|n| n <= MAX_COMPARED && Some(n) == size(installed)) && hash(p) == hash(installed)
}

/// Folders a port or a mod loader of it may load modules from.
fn port_folders(port_exe: &Path, mods_dir: &Path) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(dir) = port_exe.parent().filter(|d| !d.as_os_str().is_empty()) {
        roots.push(dir.to_path_buf());
        // `bin\port.exe` and `native\port.exe` belong to the folder above.
        if ["bin", "native"].contains(&lower_name(dir).as_str())
            && let Some(up) = dir.parent()
        {
            roots.push(up.to_path_buf());
        }
    }
    if let Some(up) = mods_dir.parent().filter(|d| !d.as_os_str().is_empty()) {
        roots.push(up.to_path_buf());
    }
    roots
}

pub fn scan(port_exe: &Path, mods_dir: &Path) -> Found {
    let mut found = Found::default();
    if mods_dir.as_os_str().is_empty() {
        return found;
    }
    let same = |a: &Path, b: &Path| match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    };
    let installed = mods_dir.join(ASI_NAME);
    found.installed = installed.is_file();
    let roots = port_folders(port_exe, mods_dir);
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut visit = |dir: PathBuf, loaded: bool| {
        if seen.iter().any(|s| same(s, &dir)) {
            return;
        }
        seen.push(dir.clone());
        // Beside the port's own DLLs only a mod's ending or a loader's name
        // tells a mod.
        let root = roots.iter().any(|r| same(r, &dir));
        for f in modules(&dir) {
            if root && !f.extension().is_some_and(|e| e.eq_ignore_ascii_case("asi")) && !LOADERS.contains(&lower_name(&f).as_str()) {
                continue;
            }
            if same(&f, &installed) {
                continue;
            }
            if is_virage(&f, &installed) {
                found.second_virage.push(f);
            } else if loaded {
                found.others.push(f.file_name().unwrap_or_default().to_string_lossy().into_owned());
            }
        }
    };
    visit(mods_dir.to_path_buf(), true);
    for root in &roots {
        // Mod loaders beside the port load `.asi` files from there.
        visit(root.clone(), true);
        visit(root.join("plugins"), true);
        visit(root.join("scripts"), true);
        // Another `mods` folder is only of interest when VIrage is in it: the
        // port may read the chosen one instead.
        visit(root.join("mods"), false);
    }
    found.others.sort_by_key(|n| n.to_lowercase());
    found.others.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    found
}

impl Found {
    /// What the player should know, the serious part first.
    pub fn messages(&self) -> Vec<(bool, String)> {
        let mut out = Vec::new();
        for p in &self.second_virage {
            out.push(if self.installed {
                (true, format!("VIrage is installed twice. Remove {} or the test may fail.", p.display()))
            } else {
                (false, format!("VIrage is not in the chosen mods folder, but here: {}. Check the build's mods folder.", p.display()))
            });
        }
        if !self.others.is_empty() {
            const SHOWN: usize = 4;
            let more = self.others.len().saturating_sub(SHOWN);
            let names = self.others.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
            out.push((
                false,
                format!(
                    "Other mods found: {names}{}. They can change the result or stop the test.",
                    if more > 0 { format!(" and {more} more") } else { String::new() }
                ),
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(name: &str, list: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("virage-other-mods-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (file, text) in list {
            let f = root.join(file);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        }
        root
    }

    #[test]
    fn a_clean_port_has_nothing_to_say() {
        let r = port(
            "clean",
            &[("bin/larp.exe", ""), ("bin/dxgi.dll", ""), ("bin/nvngx_dlss.dll", ""), ("mods/VIrage.asi", "v"), ("mods/VIrage.ini", ""), ("mods/VIrage/x.dll", "")],
        );
        let f = scan(&r.join("bin/larp.exe"), &r.join("mods"));
        assert_eq!((&f, f.messages()), (&Found { installed: true, ..Found::default() }, Vec::new()));
        assert_eq!(scan(Path::new(""), Path::new("")), Found::default());
        std::fs::remove_dir_all(&r).unwrap();
    }

    /// The case of #211: one copy in `mods`, one in `plugins` for VISE.
    #[test]
    fn a_second_virage_is_found_by_name_and_by_content() {
        let r = port(
            "twice",
            &[
                ("tequila.exe", ""),
                ("ViceHook.dll", ""),
                ("mods/VIrage.asi", "same bytes"),
                ("mods/other.asi", "different!"),
                ("plugins/VIrage.asi", "older"),
                ("plugins/bench.asi", "same bytes"),
                ("plugins/menu.dll", ""),
            ],
        );
        let f = scan(&r.join("tequila.exe"), &r.join("mods"));
        assert_eq!(f.second_virage, [r.join("plugins").join("VIrage.asi"), r.join("plugins").join("bench.asi")]);
        assert_eq!(f.others, ["menu.dll", "other.asi", "ViceHook.dll"]);
        let m = f.messages();
        assert!(m[0].0 && m[0].1.contains("plugins"));
        assert!(!m[2].0 && m[2].1.starts_with("Other mods found: menu.dll, other.asi, ViceHook.dll."), "{m:?}");
        std::fs::remove_dir_all(&r).unwrap();
    }

    #[test]
    fn mods_beside_the_port_are_found_and_its_own_dlls_are_not() {
        let r = port(
            "beside",
            &[
                ("larp.exe", ""),
                ("dxgi.dll", ""),
                ("nvngx_dlss.dll", ""),
                ("dinput8.dll", "loader"),
                ("VIrage.asi", "older"),
                ("trainer.asi", ""),
                ("notes.asi/readme.txt", ""),
                ("mods/VIrage.asi", "new"),
            ],
        );
        let f = scan(&r.join("larp.exe"), &r.join("mods"));
        assert_eq!(f.second_virage, [r.join("VIrage.asi")]);
        assert_eq!(f.others, ["dinput8.dll", "trainer.asi"]);
        // The port's own folder as its mods folder: the same mods, no DLL of the port.
        let f = scan(&r.join("larp.exe"), &r);
        assert_eq!(f.second_virage, [r.join("mods").join("VIrage.asi")]);
        assert_eq!(f.others, ["dinput8.dll", "trainer.asi"]);
        std::fs::remove_dir_all(&r).unwrap();
    }

    #[test]
    fn the_only_copy_in_another_folder_is_not_called_the_second() {
        let r = port("only", &[("larp.exe", ""), ("mods/readme.txt", ""), ("plugins/VIrage.asi", "x")]);
        let m = scan(&r.join("larp.exe"), &r.join("mods")).messages();
        assert!(m.len() == 1 && !m[0].0 && m[0].1.starts_with("VIrage is not in the chosen mods folder"), "{m:?}");
        std::fs::remove_dir_all(&r).unwrap();
    }

    #[test]
    fn another_mods_folder_counts_only_for_virage() {
        let r = port(
            "elsewhere",
            &[("port/bin/larp.exe", ""), ("port/mods/trainer.asi", ""), ("port/mods/VIrage.asi", "old"), ("test/mods/VIrage.asi", "new")],
        );
        let f = scan(&r.join("port/bin/larp.exe"), &r.join("test/mods"));
        assert_eq!(f.second_virage, [r.join("port").join("mods").join("VIrage.asi")]);
        assert!(f.others.is_empty(), "{f:?}");
        std::fs::remove_dir_all(&r).unwrap();
    }
}
