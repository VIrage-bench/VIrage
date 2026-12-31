// SPDX-License-Identifier: GPL-3.0-or-later
//! Clock and processor count on Linux.

/// Logical processors online.
pub fn logical_cores() -> u32 {
    // SAFETY: plain query.
    u32::try_from(unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) }).unwrap_or(0)
}

/// Ticks per second of [`qpc_now`]: 100 ns units, as Windows 10 and later count.
pub fn qpc_frequency() -> u64 {
    10_000_000
}

/// The raw monotonic clock in ticks of [`qpc_frequency`]: never stepped or
/// slewed by time synchronization, like Windows' performance counter.
pub fn qpc_now() -> u64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: valid out-pointer; this clock exists on every supported kernel.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC_RAW, &mut t) };
    t.tv_sec as u64 * qpc_frequency() + t.tv_nsec as u64 / 100
}
