// SPDX-License-Identifier: GPL-3.0-or-later
//! Optional driver queries, owned and polled by the sampling thread.
mod amd;
use virage_model::gpu::Source;
use std::ffi::c_void;
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

type Device = *mut c_void;
type Status = unsafe extern "C" fn() -> i32;
type Count = unsafe extern "C" fn(*mut u32) -> i32;
type ByIndex = unsafe extern "C" fn(u32, *mut Device) -> i32;
type Name = unsafe extern "C" fn(Device, *mut u8, u32) -> i32;
type Query = unsafe extern "C" fn(Device, *mut u32) -> i32;
type Sensor = unsafe extern "C" fn(Device, u32, *mut u32) -> i32;

struct Module(HMODULE);
impl Drop for Module {
    fn drop(&mut self) {
        // SAFETY: exactly one matching load from System32.
        unsafe {
            FreeLibrary(self.0);
        }
    }
}

pub struct Sensors {
    backend: Backend,
    pub limits_w: [Option<f64>; 2],
}

enum Backend {
    Nvidia(Nvml),
    Radeon(amd::Adl),
}

impl Sensors {
    pub fn open(adapter: &str) -> Option<Self> {
        if adapter.to_ascii_lowercase().contains("radeon") {
            let device = amd::Adl::open(adapter)?;
            return Some(Self { backend: Backend::Radeon(device), limits_w: [None; 2] });
        }
        let device = Nvml::open(adapter)?;
        Some(Self { limits_w: device.limits_w, backend: Backend::Nvidia(device) })
    }

    pub fn source(&self) -> Source {
        match self.backend {
            Backend::Nvidia(_) => Source::Nvml,
            Backend::Radeon(_) => Source::AmdAdl,
        }
    }

    pub fn values(&self) -> [Option<f64>; 4] {
        match &self.backend {
            Backend::Nvidia(device) => device.values(),
            Backend::Radeon(device) => device.values(),
        }
    }
}

struct Nvml {
    _module: Module,
    shutdown: Status,
    device: Device,
    temperature: Option<Sensor>,
    clock: Option<Sensor>,
    power: Option<Query>,
    pub limits_w: [Option<f64>; 2],
}
impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY: one successful initialization, before dropping the module.
        unsafe {
            (self.shutdown)();
        }
    }
}

fn reading(query: Option<Query>, device: Device) -> Option<f64> {
    let call = query?;
    let mut value = 0;
    // SAFETY: each function uses a live NVML handle and writes one unsigned integer.
    let rc = unsafe { call(device, &mut value) };
    (rc == 0 && value != u32::MAX).then_some(f64::from(value) / 1000.)
}

fn matches(device: &str, adapter: &str) -> bool {
    !adapter.trim().is_empty() && adapter.trim().eq_ignore_ascii_case(device.trim())
}

impl Nvml {
    fn open(adapter: &str) -> Option<Self> {
        if !adapter.to_ascii_lowercase().contains("nvidia") {
            return None;
        }
        let lib = crate::system_library("nvml.dll");
        if lib.is_null() {
            return None;
        }
        let module = Module(lib);
        macro_rules! symbol {
            ($name:literal,$ty:ty) => {{
                // SAFETY: exact NVML C exports, their documented signatures, and
                // a live module loaded from System32. Missing symbols stay absent.
                unsafe {
                    GetProcAddress(lib, $name.as_ptr().cast()).map(|f| {
                        std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(f)
                    })
                }
            }};
        }
        let init = symbol!(c"nvmlInit_v2", Status)?;
        let shutdown = symbol!(c"nvmlShutdown", Status)?;
        let count = symbol!(c"nvmlDeviceGetCount_v2", Count)?;
        let by_index = symbol!(c"nvmlDeviceGetHandleByIndex_v2", ByIndex)?;
        let name = symbol!(c"nvmlDeviceGetName", Name)?;
        // SAFETY: all non-optional functions were resolved before this call.
        if unsafe { init() } != 0 {
            return None;
        }
        let mut sensors = Self {
            _module: module,
            shutdown,
            device: std::ptr::null_mut(),
            temperature: symbol!(c"nvmlDeviceGetTemperature", Sensor),
            clock: symbol!(c"nvmlDeviceGetClockInfo", Sensor),
            power: symbol!(c"nvmlDeviceGetPowerUsage", Query),
            limits_w: [None; 2],
        };
        let mut n = 0;
        // SAFETY: NVML is initialized and the out-parameter is writable.
        if unsafe { count(&mut n) } != 0 {
            return None;
        }
        for i in 0..n {
            let mut dev = std::ptr::null_mut();
            let mut buf = [0u8; 256];
            // SAFETY: device and buffer have the exact expected sizes. The handle
            // is queried only after successful enumeration.
            if unsafe {
                by_index(i, &mut dev) != 0
                    || dev.is_null()
                    || name(dev, buf.as_mut_ptr(), buf.len() as u32) != 0
            } {
                return None;
            }
            let end = buf.iter().position(|v| *v == 0)?;
            if matches(std::str::from_utf8(&buf[..end]).ok()?, adapter) {
                if !sensors.device.is_null() {
                    return None;
                }
                sensors.device = dev;
            }
        }
        if sensors.device.is_null() {
            return None;
        }
        sensors.limits_w = [
            reading(
                symbol!(c"nvmlDeviceGetPowerManagementLimit", Query),
                sensors.device,
            ),
            reading(
                symbol!(c"nvmlDeviceGetPowerManagementDefaultLimit", Query),
                sensors.device,
            ),
        ];
        Some(sensors)
    }
    pub fn values(&self) -> [Option<f64>; 4] {
        let read = |query: Option<Sensor>, kind: u32| {
            let mut value = 0;
            let f = query?;
            // SAFETY: live device, NVML GPU temperature or graphics/memory clock
            // selector, writable 32-bit result.
            let rc = unsafe { f(self.device, kind, &mut value) };
            (rc == 0 && value != u32::MAX).then_some(f64::from(value))
        };
        [
            read(self.temperature, 0),
            read(self.clock, 0),
            read(self.clock, 2),
            reading(self.power, self.device),
        ]
    }
}

#[test]
fn no_substitute_for_an_unknown_adapter() {
    assert!(Sensors::open("").is_none());
    assert!(Sensors::open("AMD Radeon").is_none());
    assert!(!matches(
        "NVIDIA GeForce RTX 4080",
        "NVIDIA GeForce RTX 4080 SUPER"
    ));
}
