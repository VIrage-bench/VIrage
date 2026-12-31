// SPDX-License-Identifier: GPL-3.0-or-later
//! Address space for the tests' synthetic title images: reserve the whole
//! `SizeOfImage`, commit and protect single pages of it.

pub(crate) const PAGE: usize = 0x1000;

#[derive(Clone, Copy)]
pub(crate) enum Protection {
    ReadOnly,
    ReadExecute,
}

fn pages(addr: usize, len: usize) -> (usize, usize) {
    let start = addr & !(PAGE - 1);
    (start, ((addr + len + PAGE - 1) & !(PAGE - 1)) - start)
}

/// `size` bytes of address space nothing may touch yet.
#[cfg(windows)]
pub(crate) fn reserve(size: usize) -> usize {
    use windows_sys::Win32::System::Memory::{MEM_RESERVE, PAGE_NOACCESS, VirtualAlloc};
    // SAFETY: a plain reservation of free address space.
    let base = unsafe { VirtualAlloc(std::ptr::null(), size, MEM_RESERVE, PAGE_NOACCESS) } as usize;
    assert_ne!(base, 0);
    base
}

/// Makes the pages of `[addr, addr + len)` of a reservation read-write.
#[cfg(windows)]
pub(crate) fn commit(addr: usize, len: usize) {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, PAGE_READWRITE, VirtualAlloc};
    let (start, len) = pages(addr, len);
    // SAFETY: inside the caller's own reservation.
    assert!(!unsafe { VirtualAlloc(start as _, len, MEM_COMMIT, PAGE_READWRITE) }.is_null());
}

#[cfg(windows)]
pub(crate) fn protect(addr: usize, len: usize, to: Protection) {
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READ, PAGE_READONLY, VirtualProtect};
    let (start, len) = pages(addr, len);
    let to = match to {
        Protection::ReadOnly => PAGE_READONLY,
        Protection::ReadExecute => PAGE_EXECUTE_READ,
    };
    let mut old = 0;
    // SAFETY: committed pages of the caller's own reservation.
    assert_ne!(unsafe { VirtualProtect(start as _, len, to, &mut old) }, 0);
}

#[cfg(windows)]
pub(crate) fn release(base: usize, _size: usize) {
    use windows_sys::Win32::System::Memory::{MEM_RELEASE, VirtualFree};
    // SAFETY: the caller's own reservation.
    assert_ne!(unsafe { VirtualFree(base as _, 0, MEM_RELEASE) }, 0);
}

/// This test process as a port's guarded access shows the title: copies
/// through the kernel, which reports a bad address, and `/proc/self/maps`.
#[cfg(target_os = "linux")]
pub(crate) struct OwnProcess;

#[cfg(target_os = "linux")]
fn iovec(addr: usize, len: usize) -> libc::iovec {
    libc::iovec {
        iov_base: addr as *mut libc::c_void,
        iov_len: len,
    }
}

#[cfg(target_os = "linux")]
impl crate::linux::memory::Access for OwnProcess {
    fn read(&self, addr: usize, out: &mut [u8]) -> bool {
        let (local, remote) = (iovec(out.as_mut_ptr() as usize, out.len()), iovec(addr, out.len()));
        // SAFETY: one valid entry per side; the kernel writes only into the
        // borrowed buffer and fails on an address it may not read.
        let n = unsafe { libc::process_vm_readv(libc::getpid(), &local, 1, &remote, 1, 0) };
        usize::try_from(n) == Ok(out.len())
    }

    fn write(&self, addr: usize, data: &[u8]) -> bool {
        let (local, remote) = (iovec(data.as_ptr() as usize, data.len()), iovec(addr, data.len()));
        // SAFETY: one valid entry per side; the kernel only reads the
        // borrowed slice and fails on an address it may not write.
        let n = unsafe { libc::process_vm_writev(libc::getpid(), &local, 1, &remote, 1, 0) };
        usize::try_from(n) == Ok(data.len())
    }

    fn query(&self, addr: usize) -> Option<crate::mem::Region> {
        let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
        let hex = |s| usize::from_str_radix(s, 16).unwrap();
        let mut gap = 0;
        for line in maps.lines() {
            let (range, rest) = line.split_once(' ').unwrap();
            let (base, end) = range.split_once('-').map(|(a, b)| (hex(a), hex(b))).unwrap();
            if addr < base {
                return Some(crate::mem::Region::from_query(gap, 0, base - gap, 0x1_0000, 0));
            }
            if addr < end {
                let can = |c| rest[..4].contains(c);
                return Some(crate::mem::Region {
                    base,
                    alloc_base: base,
                    size: end - base,
                    readable: can('r'),
                    writable: can('w'),
                    executable: can('x'),
                    free: false,
                });
            }
            gap = end;
        }
        None
    }
}

/// `size` bytes of address space nothing may touch yet.
#[cfg(target_os = "linux")]
pub(crate) fn reserve(size: usize) -> usize {
    let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE;
    // SAFETY: a new anonymous mapping at an address the kernel picks.
    let base = unsafe { libc::mmap(std::ptr::null_mut(), size, libc::PROT_NONE, flags, -1, 0) };
    assert_ne!(base, libc::MAP_FAILED);
    base as usize
}

/// Makes the pages of `[addr, addr + len)` of a reservation read-write.
#[cfg(target_os = "linux")]
pub(crate) fn commit(addr: usize, len: usize) {
    set(addr, len, libc::PROT_READ | libc::PROT_WRITE);
}

#[cfg(target_os = "linux")]
pub(crate) fn protect(addr: usize, len: usize, to: Protection) {
    set(
        addr,
        len,
        match to {
            Protection::ReadOnly => libc::PROT_READ,
            Protection::ReadExecute => libc::PROT_READ | libc::PROT_EXEC,
        },
    );
}

#[cfg(target_os = "linux")]
fn set(addr: usize, len: usize, prot: i32) {
    let (start, len) = pages(addr, len);
    // SAFETY: pages of the caller's own reservation.
    assert_eq!(unsafe { libc::mprotect(start as _, len, prot) }, 0);
}

#[cfg(target_os = "linux")]
pub(crate) fn release(base: usize, size: usize) {
    // SAFETY: the caller's own reservation.
    assert_eq!(unsafe { libc::munmap(base as _, size) }, 0);
}
