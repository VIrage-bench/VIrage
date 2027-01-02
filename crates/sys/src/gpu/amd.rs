// SPDX-License-Identifier: GPL-3.0-or-later
//! Read-only ADL2 queries. Windows ABI and PMLog sensor IDs from AMD's
//! https://github.com/GPUOpen-LibrariesAndSDKs/display-library/tree/master/include
use super::{Module, matches};
use std::ffi::c_void;
use std::mem::{size_of, size_of_val};
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

type Context = *mut c_void;
type Alloc = unsafe extern "system" fn(i32) -> *mut c_void;
type Create = unsafe extern "C" fn(Alloc, i32, *mut Context) -> i32;
type Destroy = unsafe extern "C" fn(Context) -> i32;
type Count = unsafe extern "C" fn(Context, *mut i32) -> i32;
type Info = unsafe extern "C" fn(Context, *mut Adapter, i32) -> i32;
type Query = unsafe extern "C" fn(Context, i32, *mut Log) -> i32;

unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
}

unsafe extern "system" fn allocate(bytes: i32) -> *mut c_void {
    if bytes <= 0 {
        return std::ptr::null_mut();
    }
    // SAFETY: ADL requires a C allocator. These queries use caller-owned output buffers.
    unsafe { malloc(bytes as usize) }
}

// ADL AdapterInfo on Windows. The driver reports one or more entries per GPU.
#[repr(C)]
#[derive(Clone)]
struct Adapter {
    size: i32,
    index: i32,
    udid: [u8; 256],
    bus: i32,
    device: i32,
    function: i32,
    vendor: i32,
    name: [u8; 256],
    display: [u8; 256],
    present: i32,
    exists: i32,
    driver_paths_and_pnp: [[u8; 256]; 3],
    display_index: i32,
}

impl Default for Adapter {
    fn default() -> Self {
        // SAFETY: the C layout contains only integers and byte arrays.
        Self {
            size: size_of::<Self>() as i32,
            ..unsafe { std::mem::zeroed() }
        }
    }
}

fn select(adapters: &[Adapter], name: &str) -> Option<i32> {
    let mut selected = None;
    for a in adapters {
        if a.present != 1 || a.vendor != 1002 {
            continue;
        }
        let end = a.name.iter().position(|&b| b == 0)?;
        if !matches(std::str::from_utf8(&a.name[..end]).ok()?, name) {
            continue;
        }
        if a.index < 0 || a.bus < 0 || a.device < 0 || a.function < 0 {
            return None;
        }
        let id = (a.bus, a.device, a.function);
        match selected {
            Some((other, _)) if other != id => return None,
            None => selected = Some((id, a.index)),
            _ => {}
        }
    }
    selected.map(|(_, index)| index)
}

#[repr(C)]
struct Log {
    size: i32,
    // ADLPMLogDataOutput holds 256 (supported, value) pairs.
    sensors: [[i32; 2]; 256],
}

impl Log {
    fn readings(&self) -> [Option<f64>; 4] {
        let read = |id: usize| {
            let [supported, value] = self.sensors[id];
            (supported == 1 && (0..i32::MAX).contains(&value)).then_some(f64::from(value))
        };
        // EDGE (°C), GFXCLK and MEMCLK (MHz), BOARD_POWER (W).
        // Never substitute hotspot temperature or ASIC-only power.
        [read(8), read(1), read(2), read(73)]
    }
}

pub(super) struct Adl {
    _module: Module,
    context: Context,
    destroy: Destroy,
    query: Query,
    index: i32,
}

impl Drop for Adl {
    fn drop(&mut self) {
        // SAFETY: this object's private context is destroyed once, before the DLL unloads.
        unsafe { (self.destroy)(self.context) };
    }
}

impl Adl {
    pub(super) fn open(name: &str) -> Option<Self> {
        let lib = crate::system_library("atiadlxx.dll");
        if lib.is_null() {
            return None;
        }
        let module = Module(lib);
        macro_rules! symbol {
            ($name:literal, $ty:ty) => {{
                // SAFETY: exact ADL2 C export and signature, kept live by module.
                unsafe {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(
                        GetProcAddress(lib, $name.as_ptr().cast())?,
                    )
                }
            }};
        }
        let create = symbol!(c"ADL2_Main_Control_Create", Create);
        let destroy = symbol!(c"ADL2_Main_Control_Destroy", Destroy);
        let count = symbol!(c"ADL2_Adapter_NumberOfAdapters_Get", Count);
        let info = symbol!(c"ADL2_Adapter_AdapterInfo_Get", Info);
        let query = symbol!(c"ADL2_New_QueryPMLogData_Get", Query);
        let mut context = std::ptr::null_mut();
        // SAFETY: static allocation callback, connected adapters only, writable context.
        if unsafe { create(allocate, 1, &mut context) } != 0 || context.is_null() {
            return None;
        }
        let mut device = Self {
            _module: module,
            context,
            destroy,
            query,
            index: -1,
        };
        let mut n = 0;
        // SAFETY: live context and writable count.
        if unsafe { count(context, &mut n) } != 0 || !(1..=256).contains(&n) {
            return None;
        }
        let mut adapters = vec![Adapter::default(); n as usize];
        let bytes = size_of_val(adapters.as_slice()) as i32;
        // SAFETY: contiguous initialized buffer, size in bytes bounded above.
        if unsafe { info(context, adapters.as_mut_ptr(), bytes) } != 0 {
            return None;
        }
        device.index = select(&adapters, name)?;
        device
            .values()
            .iter()
            .any(Option::is_some)
            .then_some(device)
    }

    pub(super) fn values(&self) -> [Option<f64>; 4] {
        let mut log = Log {
            size: size_of::<Log>() as i32,
            sensors: [[0; 2]; 256],
        };
        // SAFETY: live context, enumerated adapter index, full ADLPMLogDataOutput buffer.
        if unsafe { (self.query)(self.context, self.index, &mut log) } == 0 {
            log.readings()
        } else {
            [None; 4]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(index: i32, bus: i32) -> Adapter {
        let mut a = Adapter {
            index,
            bus,
            vendor: 1002,
            present: 1,
            ..Default::default()
        };
        a.name[..10].copy_from_slice(b"AMD Radeon");
        a
    }

    #[test]
    fn display_aliases_are_allowed_but_two_matching_cards_are_ambiguous() {
        let mut cards = [card(2, 1), card(3, 1)];
        assert_eq!(select(&cards, " amd radeon "), Some(2));
        assert_eq!(select(&cards, "AMD Radeon Pro"), None);
        cards[1].bus = 2;
        assert_eq!(select(&cards, "AMD Radeon"), None);
        cards[0].present = 0;
        assert_eq!(select(&cards, "AMD Radeon"), Some(3));
        cards[1].vendor = 0;
        assert_eq!(select(&cards, "AMD Radeon"), None);
    }

    #[test]
    fn pmlog_uses_only_supported_board_channels() {
        assert_eq!(size_of::<Adapter>(), 1572);
        assert_eq!(size_of::<Log>(), 2052);
        let mut log = Log {
            size: size_of::<Log>() as i32,
            sensors: [[0; 2]; 256],
        };
        log.sensors[8] = [1, 53];
        log.sensors[1] = [1, 2012];
        log.sensors[2] = [1, 1250];
        log.sensors[73] = [1, 175];
        assert_eq!(
            log.readings(),
            [Some(53.), Some(2012.), Some(1250.), Some(175.)]
        );
        log.sensors[8] = [0, 90];
        log.sensors[1] = [1, -1];
        log.sensors[2] = [1, i32::MAX];
        log.sensors[73] = [0, 250];
        log.sensors[23] = [1, 170];
        assert_eq!(log.readings(), [None; 4]);
    }
}
