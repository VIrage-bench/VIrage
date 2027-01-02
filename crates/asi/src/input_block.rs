// SPDX-License-Identifier: GPL-3.0-or-later
//! Keeps the player's input away from the game during a series (#190): one
//! wrong key opened the pause menu, stopped the world and cost the run.
//!
//! The title turns every keyboard, mouse and gamepad change into an event in
//! one queue, and `FUN_1441CB9E0` applies that queue to the control sources
//! once per input update. Menus, the map and every game control read those
//! sources, so an empty queue blocks them all at once, whatever the port
//! feeds the title from. VIrage's own hotkey does not go through the title,
//! and neither do Alt+Tab, the window's close button and a port's overlay.
//!
//! While a [`Block`] lives, the hook on that function empties the queue. On
//! the first blocked update it also calls the title's own "release everything
//! this device holds" (`FUN_1441C9850`, used when a device is taken away), so
//! a key held at that moment does not stay down for the whole series.
//!
//! The title calls the hooked function with its input lock held, and the
//! producers of the queue take the same lock. Every site is checked before
//! the hook is installed; a mismatch only turns this off.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::hook::Regs;
use crate::title::CodeSite;

/// `FUN_1441CB9E0`: applies the queued input events. Only the pushes and the
/// `sub rsp` are ever replaced (see [`crate::patched`]).
pub(crate) const APPLY_EVENTS: CodeSite = CodeSite {
    name: "input: apply queued events (FUN_1441CB9E0)",
    rva: 0x041C_B9E0,
    bytes: &[
        0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x78,
    ],
};
/// The same function after its prologue: `movzx ebp, word [EVENT_COUNT]`.
const READ_COUNT: CodeSite = CodeSite {
    name: "input: FUN_1441CB9E0+0x10",
    rva: 0x041C_B9F0,
    bytes: &[
        0xC5, 0xF8, 0x29, 0x7C, 0x24, 0x60, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x50, 0x0F, 0xB7, 0x2D, 0x45, 0xE8, 0x9A,
        0x06,
    ],
};
/// `FUN_1441C9850(device)`: queues a release for everything the device holds.
/// Takes the (recursive) input lock itself.
const RELEASE_DEVICE: CodeSite = CodeSite {
    name: "input: release a device (FUN_1441C9850)",
    rva: 0x041C_9850,
    bytes: &[
        0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCE, 0x48, 0x8D, 0x0D,
        0x32, 0xE3, 0x9A, 0x06, 0xE8, 0xD5, 0xB2, 0xE3, 0xFB, 0x48, 0x85, 0xF6, 0x0F, 0x84, 0x80, 0x00, 0x00, 0x00,
        0x48, 0x89, 0xF1, 0xE8,
    ],
};
/// `FUN_1441C9760(id)`, which stops listening to a device: it bounds the id,
/// reads the device table and compares the id with the first listener slot.
const DROP_DEVICE: CodeSite = CodeSite {
    name: "input: stop listening to a device (FUN_1441C9760)",
    rva: 0x041C_9760,
    bytes: &[
        0x56, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x80, 0xF9, 0x1F, 0x77, 0x35, 0x0F, 0xB6, 0xC1, 0x48, 0x8D, 0x15, 0x53,
        0x7D, 0x8E, 0x05, 0x48, 0x83, 0x3C, 0xC2, 0x00, 0x74, 0x24, 0x48, 0x8D, 0x05, 0x15, 0xE4, 0x9A, 0x06, 0x89,
        0xCB, 0x48, 0x89, 0xC1, 0xE8, 0xB3, 0xB3, 0xE3, 0xFB, 0x89, 0xD9, 0x38, 0x1D, 0x53, 0x09, 0x9B, 0x06,
    ],
};
const SITES: [CodeSite; 4] = [APPLY_EVENTS, READ_COUNT, RELEASE_DEVICE, DROP_DEVICE];

/// `u16`: events waiting in the queue.
const EVENT_COUNT: usize = 0x0AB7_A248;
/// Table of the title's input devices, indexed by device id.
const DEVICES: usize = 0x09AB_14C8;
const DEVICE_SLOTS: usize = 32;
/// The device ids the controls listen to: `u8` each, `0xFF` when free.
const LISTENERS: usize = 0x0AB7_A0E8;
const LISTENER_STRIDE: usize = 0x30;
const LISTENER_SLOTS: usize = 8;

type ReleaseFn = unsafe extern "system" fn(usize);

struct State {
    installed: AtomicBool,
    blocked: AtomicBool,
    /// The next blocked update releases what is held.
    release: AtomicBool,
    /// Events thrown away since the block began.
    dropped: AtomicU64,
}
static STATE: State = State {
    installed: AtomicBool::new(false),
    blocked: AtomicBool::new(false),
    release: AtomicBool::new(false),
    dropped: AtomicU64::new(0),
};

/// Where an update finds the queue and the devices; the title in the mod, a
/// fake in the tests.
trait Input {
    fn queued(&self) -> u16;
    fn clear_queue(&self);
    fn release_held(&self);
}

struct TitleInput(usize);

impl Input for TitleInput {
    fn queued(&self) -> u16 {
        // SAFETY: verified `.data` global, read under the title's input lock.
        unsafe { ((self.0 + EVENT_COUNT) as *const u16).read_volatile() }
    }

    fn clear_queue(&self) {
        // SAFETY: as above; the title empties its queue the same way.
        unsafe { ((self.0 + EVENT_COUNT) as *mut u16).write_volatile(0) }
    }

    fn release_held(&self) {
        // SAFETY: RELEASE_DEVICE was verified; it takes one device pointer.
        let release = unsafe { std::mem::transmute::<usize, ReleaseFn>(self.0 + RELEASE_DEVICE.rva) };
        for slot in 0..LISTENER_SLOTS {
            let id = crate::mem::read_u8(self.0 + LISTENERS + slot * LISTENER_STRIDE).map_or(usize::MAX, usize::from);
            if id >= DEVICE_SLOTS {
                continue;
            }
            if let Some(device) = crate::mem::read_u64(self.0 + DEVICES + id * 8)
                && crate::mem::ptr_ok(device)
            {
                // SAFETY: a live device of the title's own table, on the
                // title's input thread with its input lock held.
                unsafe { release(device as usize) };
            }
        }
    }
}

fn update(state: &State, input: &impl Input) {
    if !state.blocked.load(Ordering::Acquire) {
        return;
    }
    let queued = input.queued();
    if queued != 0 {
        state.dropped.fetch_add(u64::from(queued), Ordering::Relaxed);
        input.clear_queue();
    }
    // After the queue was emptied: the releases must reach the controls.
    if state.release.swap(false, Ordering::AcqRel) {
        input.release_held();
    }
}

/// Hook callback for [`APPLY_EVENTS`].
///
/// # Safety
/// Called only by the hook thunk.
unsafe extern "system" fn on_apply_events(_regs: *mut Regs) {
    let Some(rt) = crate::runtime::get() else { return };
    if rt.disabled.load(Ordering::Relaxed) {
        return;
    }
    if catch_unwind(AssertUnwindSafe(|| update(&STATE, &TitleInput(rt.title.base)))).is_err() {
        STATE.installed.store(false, Ordering::Release);
        STATE.blocked.store(false, Ordering::Release);
    }
}

/// Installs the hook if this build matches. Never fails the setup: without
/// it, runs are flown with the player's input reaching the game.
///
/// # Safety
/// `base` must be the verified image of build 1.0.2.1, in a pinned module.
pub(crate) unsafe fn install(base: usize) {
    let off = |why: String| crate::warn!("player input is not blocked during runs: {why}; do not touch the game while it runs");
    for s in SITES {
        let mut found = vec![0; s.bytes.len()];
        if !crate::mem::read_into(base + s.rva, &mut found) || found != s.bytes {
            return off(format!("{} does not match", s.name));
        }
    }
    if !crate::mem::range_writable(base + EVENT_COUNT, 2) {
        return off("the input queue is not writable".to_owned());
    }
    // SAFETY: the entry was verified just above; the callback is a static
    // function of this pinned module.
    match unsafe { crate::hook::install(base + APPLY_EVENTS.rva, APPLY_EVENTS.bytes, on_apply_events) } {
        Ok(_) => {
            STATE.installed.store(true, Ordering::Release);
            crate::info!("player input can be blocked during runs: all {} input sites match", SITES.len());
        }
        Err(e) => off(format!("cannot hook {}: {e}", APPLY_EVENTS.name)),
    }
}

/// Player input stays blocked until this is dropped, so every way out of a
/// series (end, failure, cancel, panic) gives the controls back.
pub(crate) struct Block(());

pub(crate) fn begin() -> Block {
    if STATE.installed.load(Ordering::Acquire) {
        STATE.dropped.store(0, Ordering::Relaxed);
        STATE.release.store(true, Ordering::Release);
        STATE.blocked.store(true, Ordering::Release);
        crate::info!("player input blocked until the end of the series (pause menu, map and every game control)");
    }
    Block(())
}

impl Drop for Block {
    fn drop(&mut self) {
        if STATE.blocked.swap(false, Ordering::AcqRel) {
            crate::info!(
                "player input given back to the game ({} input events ignored)",
                STATE.dropped.load(Ordering::Relaxed)
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[derive(Default)]
    struct Fake {
        queued: Cell<u16>,
        held: Cell<u16>,
    }
    impl Input for Fake {
        fn queued(&self) -> u16 {
            self.queued.get()
        }
        fn clear_queue(&self) {
            self.queued.set(0);
        }
        fn release_held(&self) {
            self.queued.set(self.queued.get() + self.held.replace(0));
        }
    }

    fn state(blocked: bool) -> State {
        State {
            installed: AtomicBool::new(true),
            blocked: AtomicBool::new(blocked),
            release: AtomicBool::new(blocked),
            dropped: AtomicU64::new(0),
        }
    }

    #[test]
    fn nothing_changes_without_a_block() {
        let (s, f) = (state(false), Fake::default());
        f.queued.set(3);
        f.held.set(1);
        update(&s, &f);
        assert_eq!((f.queued.get(), f.held.get()), (3, 1));
    }

    #[test]
    fn a_block_releases_held_keys_once_and_drops_every_event() {
        let (s, f) = (state(true), Fake::default());
        f.queued.set(3);
        f.held.set(2);
        update(&s, &f);
        assert_eq!(f.queued.get(), 2, "only the releases reach the controls");
        f.queued.set(4);
        f.held.set(1);
        update(&s, &f);
        assert_eq!((f.queued.get(), f.held.get()), (0, 1), "released once per block");
        assert_eq!(s.dropped.load(Ordering::Relaxed), 7);
        s.blocked.store(false, Ordering::Release);
        f.queued.set(5);
        update(&s, &f);
        assert_eq!(f.queued.get(), 5, "given back");
    }

    /// RVA of the rip-relative operand whose 4 bytes start at `at`.
    fn operand(s: &CodeSite, at: usize) -> usize {
        let rel = i32::from_le_bytes(s.bytes[at..at + 4].try_into().unwrap());
        (s.rva + at + 4).checked_add_signed(rel as isize).unwrap()
    }

    #[test]
    fn the_checked_code_proves_every_address() {
        assert_eq!(APPLY_EVENTS.rva + APPLY_EVENTS.bytes.len(), READ_COUNT.rva);
        assert_eq!(operand(&READ_COUNT, 15), EVENT_COUNT);
        assert_eq!(operand(&DROP_DEVICE, 17), DEVICES);
        assert_eq!(usize::from(DROP_DEVICE.bytes[8]) + 1, DEVICE_SLOTS);
        assert_eq!(operand(&DROP_DEVICE, 49), LISTENERS);
        assert!(crate::hook::steal_len(APPLY_EVENTS.bytes, 14).is_some());
    }
}
