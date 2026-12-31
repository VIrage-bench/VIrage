// SPDX-License-Identifier: GPL-3.0-or-later
//! Upscaler runtime detection inside the title's own process (ROADMAP F9).
//!
//! Probes ONLY a fixed, compile-time whitelist of known upscaler runtime DLL
//! names via `GetModuleHandleW` on the current process:
//! - Zero module enumeration APIs.
//! - Zero foreign process inspection.
//! - Zero file paths read from the OS (`GetModuleFileNameW` is never called).
//! - Zero `user32`/`gdi32`/`dxgi` imports (works in both interactive and
//!   headless builds).

use virage_model::report::UpscalerRecord;

/// `(fixed lowercase DLL name, canonical technology tag)`.
pub const KNOWN_UPSCALERS: &[(&str, &str)] = &[
    // NVIDIA DLSS & Streamline
    ("nvngx_dlss.dll", "DLSS"),
    ("nvngx_dlssg.dll", "DLSS-G"),
    ("nvngx_dlssd.dll", "DLSS-RR"),
    ("sl.interposer.dll", "Streamline"),
    ("sl.dlss.dll", "Streamline-DLSS"),
    ("sl.dlss_g.dll", "Streamline-DLSS-G"),
    ("sl.reflex.dll", "Reflex"),
    // AMD FidelityFX Super Resolution
    ("amd_fidelityfx_dx12.dll", "FSR"),
    ("amd_fidelityfx_upscaler_dx12.dll", "FSR-Upscaler"),
    ("amd_fidelityfx_framegeneration_dx12.dll", "FSR-FG"),
    ("ffx_fsr2_api_x64.dll", "FSR2"),
    ("ffx_fsr3upscaler_x64.dll", "FSR3"),
    ("ffx_frameinterpolation_x64.dll", "FSR3-FG"),
    // Intel XeSS
    ("libxess.dll", "XeSS"),
    ("libxess_fg.dll", "XeSS-FG"),
];

/// Returns `true` iff a module with the exact fixed ASCII DLL name is already
/// loaded in the current process (never loads or enumerates modules).
#[cfg(windows)]
pub(crate) fn probe_module_loaded(dll_name: &str) -> bool {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    let mut wide: Vec<u16> = dll_name.encode_utf16().collect();
    wide.push(0);
    // SAFETY: NUL-terminated UTF-16 module name; `GetModuleHandleW` only
    // queries the current process's already-loaded modules and does not
    // increment reference counts.
    unsafe { !GetModuleHandleW(wide.as_ptr()).is_null() }
}

/// Evaluates [`KNOWN_UPSCALERS`] using an injected probe function (unit-testable).
pub fn detect_with_probe(mut is_loaded: impl FnMut(&str) -> bool) -> UpscalerRecord {
    let mut tags = Vec::new();
    let mut modules = Vec::new();
    for &(dll, tag) in KNOWN_UPSCALERS {
        if is_loaded(dll) {
            tags.push(tag.to_owned());
            modules.push(dll.to_owned());
        }
    }
    UpscalerRecord::new(tags, modules)
}

/// Probes the current process for loaded upscaler runtimes using fixed
/// `GetModuleHandleW` lookups only.
#[cfg(windows)]
pub fn detect_loaded() -> Option<UpscalerRecord> {
    Some(detect_with_probe(probe_module_loaded))
}

/// A native port has its upscalers built in, not in DLLs with these names:
/// not probed, which is not the same as none.
#[cfg(not(windows))]
pub fn detect_loaded() -> Option<UpscalerRecord> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use virage_model::report::UPSCALER_METHOD;

    #[cfg(windows)]
    #[test]
    fn probe_module_loaded_finds_kernel32_and_rejects_missing_dll() {
        assert!(probe_module_loaded("kernel32.dll"));
        assert!(!probe_module_loaded("benchflight_nonexistent_upscaler_12345.dll"));
    }

    #[test]
    fn detect_with_probe_sorts_deduplicates_and_formats_short_summary() {
        let none = detect_with_probe(|_| false);
        assert_eq!(none.method, UPSCALER_METHOD);
        assert!(none.detected.is_empty() && none.modules.is_empty());
        assert_eq!(none.short(), "none");

        let dlss = detect_with_probe(|dll| {
            matches!(dll, "nvngx_dlss.dll" | "nvngx_dlssg.dll" | "sl.interposer.dll")
        });
        assert_eq!(dlss.detected, vec!["DLSS", "DLSS-G", "Streamline"]);
        assert_eq!(
            dlss.modules,
            vec!["nvngx_dlss.dll", "nvngx_dlssg.dll", "sl.interposer.dll"]
        );
        assert_eq!(dlss.short(), "DLSS + DLSS-G + Streamline");

        assert_eq!(detect_loaded().map(|live| live.method), cfg!(windows).then(|| UPSCALER_METHOD.to_owned()));
    }
}
