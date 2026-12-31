// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs one program as administrator after Windows asked the user.

use std::path::Path;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, GetLastError, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Elevated {
    Exited(u32),
    /// The user said no to the administrator prompt.
    Declined,
    /// Still running after the time limit; it is left alone.
    TimedOut,
}

/// Starts `program` with the finished command line `args` through Windows'
/// administrator prompt and waits for it. Call it from a thread of its own:
/// it blocks while the prompt is open.
pub fn run_as_admin(program: &Path, args: &str, limit: Duration) -> Result<Elevated, String> {
    let wide = |s: &str| -> Result<Vec<u16>, String> {
        if s.contains('\0') {
            return Err("a NUL character in the command".to_owned());
        }
        Ok(s.encode_utf16().chain([0]).collect())
    };
    if !program.is_absolute() {
        return Err("the program needs a full path".to_owned());
    }
    let file = wide(program.to_str().ok_or("the program path is not valid text")?)?;
    let dir = program.parent().and_then(Path::to_str).unwrap_or_default();
    let (dir, params, verb) = (wide(dir)?, wide(args)?, wide("runas")?);

    // SAFETY: plain call; undone below exactly when it succeeded. Shell
    // extensions may need COM on the calling thread.
    let com = unsafe {
        CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    };
    // SAFETY: integers, handles and pointers only; all zero is valid.
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = params.as_ptr();
    info.lpDirectory = dir.as_ptr();
    info.nShow = SW_HIDE;
    // SAFETY: the structure and its NUL-terminated strings outlive the call;
    // the last error is read before any other call.
    let error = unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            GetLastError()
        } else {
            0
        }
    };
    if com >= 0 {
        // SAFETY: balances the successful CoInitializeEx on this thread.
        unsafe { CoUninitialize() };
    }
    match error {
        0 => {}
        ERROR_CANCELLED => return Ok(Elevated::Declined),
        code => return Err(format!("Windows could not start it (error {code})")),
    }
    if info.hProcess.is_null() {
        return Err("Windows gave no handle to the started program".to_owned());
    }
    let ms = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX - 1);
    // SAFETY: the handle is ours from the successful start, closed once here.
    unsafe {
        let result = match WaitForSingleObject(info.hProcess, ms) {
            WAIT_OBJECT_0 => {
                let mut code = 0;
                if GetExitCodeProcess(info.hProcess, &mut code) == 0 {
                    Err("its exit code could not be read".to_owned())
                } else {
                    Ok(Elevated::Exited(code))
                }
            }
            WAIT_TIMEOUT => Ok(Elevated::TimedOut),
            _ => Err("waiting for it failed".to_owned()),
        };
        CloseHandle(info.hProcess);
        result
    }
}

#[test]
fn a_bad_command_is_refused_before_any_prompt() {
    let limit = Duration::from_millis(1);
    assert!(run_as_admin(Path::new("larp.exe"), "", limit).is_err());
    assert!(run_as_admin(Path::new("C:\\none\\larp.exe"), "a\0b", limit).is_err());
}
