// SPDX-License-Identifier: GPL-3.0-or-later
//! System information for the run document on Linux: distribution and kernel,
//! CPU, RAM, and every GPU the kernel's display drivers list.

use std::convert::Infallible;
use std::path::Path;

use virage_model::report::{GpuInfo, SystemInfo};
pub use virage_sys::logical_cores;

fn read(path: impl AsRef<Path>) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_owned())
}

/// The value of `key` in the text of an os-release file, unquoted.
fn os_release_value(text: &str, key: &str) -> Option<String> {
    let value = text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='))?;
    Some(value.trim().trim_matches(['"', '\'']).to_owned())
}

/// `(os, os_build)`, e.g. `("Fedora Linux 44", "7.3.4-200.fc44.x86_64")`.
pub fn os_version() -> (String, String) {
    let os = read("/etc/os-release")
        .and_then(|t| os_release_value(&t, "PRETTY_NAME"))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "Linux".into());
    (os, read("/proc/sys/kernel/osrelease").unwrap_or_default())
}

/// Processor name from the text of `/proc/cpuinfo`.
fn cpu_name(cpuinfo: &str) -> Option<String> {
    let line = cpuinfo.lines().find(|l| l.starts_with("model name"))?;
    let name = line.split_once(':')?.1;
    Some(name.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Installed RAM in MiB.
pub fn ram_mb() -> u64 {
    virage_sys::background::ram_mib().map_or(0, |(total, _)| total as u64)
}

/// The marketing name of an AMD card in the text of libdrm's `amdgpu.ids`
/// (`device, revision, name` in hex): one device ID covers several cards.
fn amd_name(ids: &str, device: u32, revision: u32) -> Option<String> {
    ids.lines().find_map(|l| {
        let mut f = l.splitn(3, ',').map(str::trim);
        let hex = |s: Option<&str>| u32::from_str_radix(s?, 16).ok();
        (hex(f.next())? == device && hex(f.next())? == revision).then(|| f.next().map(str::to_owned))?
    })
}

/// The device's name in the text of `pci.ids`: vendors start a line, their
/// devices follow indented by one tab.
fn pci_name(ids: &str, vendor: u32, device: u32) -> Option<String> {
    let (vendor, device) = (format!("{vendor:04x}  "), format!("\t{device:04x}  "));
    ids.lines()
        .skip_while(|l| !l.starts_with(&vendor))
        .skip(1)
        .take_while(|l| l.starts_with(['\t', '#']) || l.is_empty())
        .find_map(|l| l.strip_prefix(&device))
        .map(|n| n.trim().to_owned())
}

/// One GPU from its folder below `/sys/bus/pci/devices`.
fn gpu(dir: &Path) -> Option<GpuInfo> {
    let hex = |file: &str| u32::from_str_radix(read(dir.join(file))?.trim_start_matches("0x"), 16).ok();
    // 0 where the driver has no such file: the report then names no size.
    let mib = |file: &str| read(dir.join(file)).and_then(|v| v.parse::<u64>().ok()).map_or(0, |b| b >> 20);
    let (vendor_id, device_id) = (hex("vendor")?, hex("device")?);
    let name = hex("revision")
        .filter(|_| vendor_id == 0x1002)
        .and_then(|rev| amd_name(&read("/usr/share/libdrm/amdgpu.ids")?, device_id, rev))
        .or_else(|| {
            ["/usr/share/hwdata/pci.ids", "/usr/share/misc/pci.ids"]
                .iter()
                .find_map(|p| pci_name(&String::from_utf8_lossy(&std::fs::read(p).ok()?), vendor_id, device_id))
        })
        .unwrap_or_else(|| format!("PCI {vendor_id:04x}:{device_id:04x}"));
    // The kernel driver: its own version, or the kernel's for a driver that
    // ships with it.
    let driver = std::fs::read_link(dir.join("driver"))
        .ok()
        .and_then(|l| l.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let version = read(format!("/sys/module/{driver}/version")).filter(|_| !driver.is_empty());
    let driver_version = match version {
        Some(v) => format!("{driver} {v}"),
        None if driver.is_empty() => String::new(),
        None => format!("{driver}, kernel {}", os_version().1),
    };
    Some(GpuInfo {
        name,
        vendor_id,
        device_id,
        driver_version,
        dedicated_vram_mb: mib("mem_info_vram_total"),
        shared_memory_mb: mib("mem_info_gtt_total"),
    })
}

/// Every PCI GPU with a display driver, in the order of its card number.
fn gpus() -> Vec<GpuInfo> {
    let mut cards: Vec<(u32, std::path::PathBuf)> = std::fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            // `card1`, not its connectors (`card1-DP-3`).
            let n = e.file_name().to_str()?.strip_prefix("card")?.parse().ok()?;
            Some((n, e.path().join("device")))
        })
        .collect();
    cards.sort();
    cards.iter().filter_map(|(_, dir)| gpu(dir)).collect()
}

/// `DXGI_QUERY_VIDEO_MEMORY_INFO` of the Windows build.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VideoMemory {
    pub budget: u64,
    pub current_usage: u64,
}

/// A source of the title's own video memory use: none on Linux. The kernel
/// gives each process's share only through its open files' `fdinfo`, which
/// takes locks the title's submissions need, so a run is not sampled that way.
pub enum Dxgi {}

impl Dxgi {
    pub fn open() -> Option<Self> {
        None
    }

    pub fn adapters(&self) -> Vec<Adapter> {
        match *self {}
    }
}

/// An adapter of [`Dxgi`]: never one on Linux.
pub struct Adapter {
    pub info: GpuInfo,
    pub luid: (u32, i32),
    never: Infallible,
}

impl Adapter {
    pub fn memory(&self) -> Option<(VideoMemory, VideoMemory)> {
        match self.never {}
    }
}

/// Everything except the host executable's name.
pub fn collect(_dxgi: Option<&Dxgi>, host_exe: &str) -> SystemInfo {
    let (os, os_build) = os_version();
    SystemInfo {
        os,
        os_build,
        cpu: read("/proc/cpuinfo").and_then(|t| cpu_name(&t)).unwrap_or_else(|| "unknown CPU".into()),
        logical_cores: logical_cores(),
        ram_mb: ram_mb(),
        gpus: gpus(),
        host_exe: host_exe.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_and_cpu_names_are_read_from_their_files() {
        let text = "NAME=\"Fedora Linux\"\nVERSION_ID=44\nPRETTY_NAME=\"Fedora Linux 44 (KDE)\"\n";
        assert_eq!(os_release_value(text, "PRETTY_NAME").as_deref(), Some("Fedora Linux 44 (KDE)"));
        assert_eq!(os_release_value(text, "VERSION_ID").as_deref(), Some("44"));
        // `NAME` is not the end of `PRETTY_NAME`, and a missing key is none.
        assert_eq!(os_release_value(text, "NAME").as_deref(), Some("Fedora Linux"));
        assert_eq!(os_release_value(text, "VERSION"), None);
        let cpu = "processor\t: 0\nvendor_id\t: AuthenticAMD\nmodel name\t: AMD Ryzen 7   7700X  8-Core\nflags\t: a b\n";
        assert_eq!(cpu_name(cpu).as_deref(), Some("AMD Ryzen 7 7700X 8-Core"));
        assert_eq!(cpu_name("processor : 0\n"), None);
    }

    #[test]
    fn gpu_names_come_from_the_id_lists() {
        let amd = "# List\n1.0.0\n7550,\tC0,\tAMD Radeon RX 9070 XT\n7550,\tC3,\tAMD Radeon RX 9070\n";
        assert_eq!(amd_name(amd, 0x7550, 0xC3).as_deref(), Some("AMD Radeon RX 9070"));
        assert_eq!(amd_name(amd, 0x7550, 0xC0).as_deref(), Some("AMD Radeon RX 9070 XT"));
        assert_eq!(amd_name(amd, 0x7550, 0x01), None);
        let pci = "1001  Other\n\t2704  Wrong vendor\n10de  NVIDIA Corporation\n\t2703  Card A\n\t\t1043 88e2  Board\n\t2704  Card B\n10df  Next\n\t2705  Wrong too\n";
        assert_eq!(pci_name(pci, 0x10DE, 0x2704).as_deref(), Some("Card B"));
        assert_eq!(pci_name(pci, 0x10DE, 0x2705), None);
        assert_eq!(pci_name(pci, 0x9999, 0x2704), None);
    }

    #[test]
    fn this_machine_reports_real_values() {
        let info = collect(None, "port");
        assert!(!info.os.is_empty() && !info.os.contains('"'), "{}", info.os);
        assert!(info.os_build.starts_with(|c: char| c.is_ascii_digit()), "{}", info.os_build);
        assert!(info.cpu.len() > 4 && info.logical_cores >= 1 && info.ram_mb >= 1024);
        assert!(info.gpus.iter().all(|g| g.vendor_id != 0 && !g.name.is_empty()));
        assert_eq!(info.host_exe, "port");
        eprintln!("{info:?}");
    }
}
