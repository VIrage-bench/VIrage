// SPDX-License-Identifier: GPL-3.0-or-later
//! The direct boot of [`crate::title::direct`] in a native port: the same
//! patches as on Windows, written through the port's own mod interface before
//! the title starts. The title then opens a new game in the world, loads no
//! save and writes none.

use crate::image::{self, Memory, SiteState};
use crate::title::{self, direct};

/// The port's checked writes to the title's code.
pub trait TitleCode {
    /// Replaces `expected` at `addr` by `new` of the same length; `false`,
    /// with nothing written, if other bytes are there.
    fn patch(&self, addr: usize, expected: &[u8], new: &[u8]) -> bool;
    /// Executable memory with `code`, within ±2 GB of the title.
    fn place_near(&self, code: &[u8]) -> Option<usize>;
}

/// Applies every patch or, on an error, none.
pub(super) fn direct_boot(m: &impl Memory, base: usize, code: &dyn TitleCode) -> Result<(), String> {
    // Zero until the title's first frame.
    let mut stamp = [0; 8];
    if !m.read(base + title::ENGINE_FRAME_QPC, &mut stamp) {
        return Err("the title's memory cannot be read".into());
    }
    if stamp != [0; 8] {
        return Err("the title already runs: an automatic benchmark has to be asked for before it starts".into());
    }
    let other: Vec<String> = image::check_sites(m, base, direct::SITES.into_iter())
        .into_iter()
        .filter(|s| s.state != SiteState::Ok)
        .map(|s| format!("{} (rva {:#x}): {}", s.name, s.rva, s.state.describe()))
        .collect();
    if !other.is_empty() {
        return Err(format!("direct boot: {}", other.join("; ")));
    }
    let stub = direct::start_script(base)
        .and_then(|original| code.place_near(&direct::script_filter(original)))
        .ok_or("direct boot: no memory near the title")?;
    let writer = direct::redirected_writer(base, stub).ok_or("direct boot: the script filter is out of reach")?;
    let patches: Vec<_> = std::iter::once((direct::START_SCRIPT_WRITER, &writer[..])).chain(direct::PATCHES).collect();
    for (i, (site, new)) in patches.iter().enumerate() {
        if code.patch(base + site.rva, &site.bytes[..new.len()], new) {
            continue;
        }
        let stuck: Vec<&str> = patches[..i]
            .iter()
            .rev()
            .filter(|(s, new)| !code.patch(base + s.rva, new, &s.bytes[..new.len()]))
            .map(|(s, _)| s.name)
            .collect();
        let rest = if stuck.is_empty() { String::new() } else { format!(", and still changed: {}", stuck.join(", ")) };
        return Err(format!("direct boot: {} could not be written{rest}", site.name));
    }
    Ok(())
}

/// The note of every run after [`direct_boot`].
pub(super) fn note() -> String {
    format!("boot: VIrage direct boot applied {} patch(es): {}", direct::SITES.len(), direct::SKIPPED)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::image::Process;
    use crate::image::tests::Reservation;
    use crate::mem;
    use crate::testmem::{Protection, protect};

    /// Unused pages of the synthetic title.
    const STUB: usize = 0x1_0000;
    /// Where the writer's own `lea` points: the title's start function.
    const START: usize = 0x29D_E990;

    /// The synthetic title as a port writes it; `refused` fails once.
    struct Code<'a> {
        r: &'a Reservation,
        refused: Cell<usize>,
    }

    impl TitleCode for Code<'_> {
        fn patch(&self, addr: usize, expected: &[u8], new: &[u8]) -> bool {
            assert_eq!(expected.len(), new.len(), "the port takes equal lengths only");
            let mut now = vec![0; expected.len()];
            if addr == self.r.base + self.refused.get() {
                self.refused.set(0);
                return false;
            }
            mem::read_into(addr, &mut now) && now == expected && {
                self.r.write(addr, new);
                true
            }
        }

        fn place_near(&self, code: &[u8]) -> Option<usize> {
            let at = self.r.base + STUB;
            self.r.write(at, code);
            protect(at, code.len(), Protection::ReadExecute);
            Some(at)
        }
    }

    fn title() -> Reservation {
        let r = Reservation::new();
        for s in direct::SITES {
            r.write(r.base + s.rva, s.bytes);
        }
        r
    }

    fn at(r: &Reservation, rva: usize, len: usize) -> Vec<u8> {
        let mut b = vec![0; len];
        assert!(mem::read_into(r.base + rva, &mut b));
        b
    }

    fn unchanged(r: &Reservation) -> bool {
        direct::SITES.iter().all(|s| at(r, s.rva, s.bytes.len()) == s.bytes)
    }

    #[test]
    fn every_patch_is_written_and_only_the_prologue_scripts_are_refused() {
        let r = title();
        // The start function returns its second argument: mov rax,rdx; ret.
        r.write(r.base + START, &[0x48, 0x89, 0xD0, 0xC3]);
        direct_boot(&Process, r.base, &Code { r: &r, refused: Cell::new(0) }).unwrap();
        for (s, new) in direct::PATCHES {
            assert_eq!(at(&r, s.rva, new.len()), new, "{}", s.name);
            assert_eq!(at(&r, s.rva + new.len(), s.bytes.len() - new.len()), s.bytes[new.len()..], "{}", s.name);
        }
        let writer = direct::START_SCRIPT_WRITER.rva;
        let disp = i32::from_le_bytes(at(&r, writer + 3, 4).try_into().unwrap());
        assert_eq!((r.base + writer + 7).checked_add_signed(disp as isize), Some(r.base + STUB));
        protect(r.base + START, 4, Protection::ReadExecute);
        // SAFETY: the filter just placed and the start function above, both
        // with the title's calling convention.
        let start = unsafe { std::mem::transmute::<usize, extern "win64" fn(u64, u64) -> u64>(r.base + STUB) };
        for hash in direct::PROLOGUE_SCRIPTS {
            assert_eq!(start(u64::from(hash), 42), 0);
        }
        assert_eq!(start(0, 42), 42);
    }

    #[test]
    fn a_refused_write_takes_every_earlier_one_back() {
        let r = title();
        let last = direct::PATCHES[direct::PATCHES.len() - 1].0;
        let e = direct_boot(&Process, r.base, &Code { r: &r, refused: Cell::new(last.rva) }).unwrap_err();
        assert!(e.contains(last.name) && !e.contains("still changed"), "{e}");
        assert!(unchanged(&r));
    }

    #[test]
    fn a_running_title_and_other_code_are_left_alone() {
        let r = title();
        let code = Code { r: &r, refused: Cell::new(0) };
        r.write(r.base + title::ENGINE_FRAME_QPC, &1_u64.to_le_bytes());
        assert!(direct_boot(&Process, r.base, &code).unwrap_err().contains("already runs"));
        assert!(unchanged(&r));
        r.write(r.base + title::ENGINE_FRAME_QPC, &0_u64.to_le_bytes());
        let last = direct::PATCHES[direct::PATCHES.len() - 1].0;
        r.write(r.base + last.rva, &[0xCC]);
        assert!(direct_boot(&Process, r.base, &code).unwrap_err().contains(last.name));
        r.write(r.base + last.rva, &last.bytes[..1]);
        assert!(unchanged(&r));
    }
}
