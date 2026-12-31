// SPDX-License-Identifier: GPL-3.0-or-later
//! Read-only NVAPI DRS access. Interface IDs and V1 layouts are from NVIDIA's
//! nvapi_interface.h and nvapi.h. No setting or profile is created or saved.
use std::ffi::c_void;
use std::path::Path;
use virage_model::shader_heap::HeapState;
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

type Handle = *mut c_void;
type Query = unsafe extern "C" fn(u32) -> *const c_void;
type Status = unsafe extern "C" fn() -> i32;
type Create = unsafe extern "C" fn(*mut Handle) -> i32;
type Session = unsafe extern "C" fn(Handle) -> i32;
type Find = unsafe extern "C" fn(Handle, *const u16, *mut Handle, *mut Application) -> i32;
type Global = unsafe extern "C" fn(Handle, *mut Handle) -> i32;
type Get = unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> i32;

#[repr(C)]
struct Application {
    version: u32,
    predefined: u32,
    strings: [u16; 3 * 2048],
}

// Each 4-byte aligned V1 value union holds a length and 4096 bytes of binary data.
#[repr(C)]
struct Setting {
    version: u32,
    name: [u16; 2048],
    id: u32,
    kind: u32,
    location: u32,
    predefined: u32,
    valid: u32,
    default_value: [u32; 1025],
    current_value: [u32; 1025],
}
struct Module(HMODULE);
impl Drop for Module {
    fn drop(&mut self) {
        // SAFETY: this module owns one successful System32 load.
        unsafe {
            FreeLibrary(self.0);
        }
    }
}

fn read_profile(query: Query, exe: &[u16]) -> Option<HeapState> {
    macro_rules! function {
        ($id:expr,$ty:ty) => {{
            // SAFETY: the query entry point belongs to the loaded NVAPI module.
            let ptr = unsafe { query($id) };
            if ptr.is_null() {
                return None;
            }
            // SAFETY: each ID below is paired with its C signature from nvapi.h.
            unsafe { std::mem::transmute::<*const c_void, $ty>(ptr) }
        }};
    }
    let initialize = function!(0x0150e828, Status);
    let unload = function!(0xd22bdd7e, Status);
    let create = function!(0x0694d52e, Create);
    let destroy = function!(0xdad9cff8, Session);
    let load = function!(0x375dbd6b, Session);
    let find = function!(0xeee566b2, Find);
    let global = function!(0x617bff9f, Global);
    let get = function!(0x73bf8338, Get);
    let mut session = std::ptr::null_mut();
    let mut profile = std::ptr::null_mut();
    // SAFETY: all structs contain only integer arrays with the documented sizes.
    // The UTF-16 executable is terminated. Handles are used only after success
    // and the library remains loaded until both cleanup calls have returned.
    unsafe {
        if initialize() != 0 {
            return None;
        }
        let mut result = None;
        if create(&mut session) == 0 {
            if load(session) == 0 {
                let mut app: Application = std::mem::zeroed();
                app.version = std::mem::size_of::<Application>() as u32 | 1 << 16;
                let found = find(session, exe.as_ptr(), &mut profile, &mut app);
                if found == 0 || (found == -166 && global(session, &mut profile) == 0) {
                    let mut setting: Setting = std::mem::zeroed();
                    setting.version = std::mem::size_of::<Setting>() as u32 | 1 << 16;
                    // Port convention: 0x001ABC0F stores bytes, not the disk cache size.
                    result = match get(session, profile, 0x001abc0f, &mut setting) {
                        0 if setting.kind == 0 => Some(HeapState::Set(setting.current_value[0])),
                        // NVAPI_SETTING_NOT_FOUND: the driver's own default applies.
                        -160 => Some(HeapState::NotSet),
                        _ => None,
                    };
                }
            }
            destroy(session);
        }
        unload();
        result
    }
}

/// The value of the profile that applies to `executable`. A profile without
/// one is `NotSet`; a driver that cannot be read is `Unavailable`.
pub fn shader_heap_state(executable: &Path) -> HeapState {
    read_state(executable).unwrap_or(HeapState::Unavailable)
}

fn read_state(executable: &Path) -> Option<HeapState> {
    let path = executable.to_str()?;
    let mut exe: Vec<_> = path.encode_utf16().collect();
    if exe.is_empty() || exe.len() >= 2048 || exe.contains(&0) {
        return None;
    }
    exe.push(0);
    let lib = crate::system_library("nvapi64.dll");
    if lib.is_null() {
        return None;
    }
    let module = Module(lib);
    // SAFETY: constant NUL-terminated export, from a live System32 NVAPI module.
    let entry = unsafe { GetProcAddress(module.0, c"nvapi_QueryInterface".as_ptr().cast()) }?;
    // SAFETY: this is the single public NVAPI function lookup ABI.
    let query =
        unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, Query>(entry) };
    read_profile(query, &exe)
}

#[test]
fn drs_layout_and_missing_path() {
    assert_eq!(std::mem::size_of::<Application>(), 12296);
    assert_eq!(std::mem::size_of::<Setting>(), 12320);
    assert_eq!(shader_heap_state(Path::new("")), HeapState::Unavailable);
}
