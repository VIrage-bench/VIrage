// SPDX-License-Identifier: GPL-3.0-or-later
//! Puts the app icon into `VIrage-App.exe`, for the taskbar, Explorer and
//! shortcuts. The window icon alone does not reach them. Writes a small `.res`
//! file from the `.ico`, so no resource compiler or extra crate is needed.
use std::path::Path;

fn entry(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    let language: u16 = if data.is_empty() { 0 } else { 0x0409 };
    out.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for part in [0xFFFF, kind, 0xFFFF, id] {
        out.extend(part.to_le_bytes());
    }
    out.extend(0u32.to_le_bytes());
    out.extend(0x1010u16.to_le_bytes());
    out.extend(language.to_le_bytes());
    out.extend([0; 8]);
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

fn main() {
    let ico = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/brand/virage.ico");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed={}", ico.display());
    let target = |key: &str, value: &str| std::env::var(key).is_ok_and(|v| v == value);
    if !target("CARGO_CFG_TARGET_OS", "windows") || !target("CARGO_CFG_TARGET_ENV", "msvc") {
        return;
    }
    let ico = std::fs::read(ico).expect("assets/brand/virage.ico");
    let number = |at: usize| u32::from_le_bytes(ico[at..at + 4].try_into().unwrap()) as usize;
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    let mut out = Vec::new();
    entry(&mut out, 0, 0, &[]);
    // The group is the .ico header with ids in place of the file offsets.
    let mut group = ico[..6].to_vec();
    for i in 0..count {
        let at = 6 + 16 * usize::from(i);
        let (size, start) = (number(at + 8), number(at + 12));
        entry(&mut out, 3, i + 1, &ico[start..start + size]);
        group.extend(&ico[at..at + 12]);
        group.extend((i + 1).to_le_bytes());
    }
    entry(&mut out, 14, 1, &group);
    let res = Path::new(&std::env::var("OUT_DIR").unwrap()).join("icon.res");
    std::fs::write(&res, out).unwrap();
    println!("cargo::rustc-link-arg-bins={}", res.display());
}
