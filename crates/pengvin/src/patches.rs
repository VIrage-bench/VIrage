// SPDX-License-Identifier: GPL-3.0-or-later
//! What PengVIn itself changes in the code the settings reader checks. The
//! reader runs only when that code is the title's own or exactly one of
//! these, so a PengVIn that writes anything else keeps it off.
//!
//! None of them changes what the reader relies on: the base profile still
//! goes to block `+0x6F0`, the output setting is still at part
//! `+0x204/+0x208` and still goes to the title's own output writer.

use virage::title::PortPatch;
use virage::title::settings::{APPLY_SYSTEM, BASE_PROFILE};

/// Where the output size is applied in [`APPLY_SYSTEM`].
const OUTPUT: usize = 0x8B;

pub const SETTINGS: [PortPatch; 4] = [
    // The console profile chosen in PengVIn, on any device type:
    // `cmp eax, 2; mov eax, <key>; mov edx, <key>`.
    PortPatch {
        site: BASE_PROFILE,
        offset: 0x11,
        code: &[0x83, 0xF8, 0x02, 0xB8, 0, 0, 0, 0, 0xBA, 0, 0, 0, 0],
        operands: &[4, 9],
    },
    // The output size chosen in PengVIn, written to the setting and applied:
    // `mov eax, <width>; mov [rsi+0x204], eax; mov edi, <height>;
    // mov [rsi+0x208], edi`, then the title's own calls.
    PortPatch {
        site: APPLY_SYSTEM,
        offset: OUTPUT,
        code: &[
            0xB8, 0, 0, 0, 0, 0x89, 0x86, 0x04, 0x02, 0x00, 0x00, 0xBF, 0, 0, 0, 0, 0x89, 0xBE, 0x08, 0x02, 0x00,
            0x00, 0x8B, 0x2D, 0x89, 0x03, 0x70, 0x08, 0x89, 0xC1, 0x89, 0xFA, 0xE8, 0xE0, 0x4B, 0x23, 0x00, 0x39,
            0xFD, 0x74, 0x14, 0xB1, 0x01, 0xE8, 0x45, 0x8E, 0xB4, 0xFE, 0xEB, 0x0B, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC,
            0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC,
        ],
        operands: &[1, 12],
    },
    // The same with a size of its own for the interface (part `+0x1E8`),
    // read from `[rip+<where PengVIn keeps it>]`.
    PortPatch {
        site: APPLY_SYSTEM,
        offset: OUTPUT,
        code: &[
            0x48, 0x8D, 0xBE, 0xE8, 0x01, 0x00, 0x00, 0xC6, 0x07, 0x01, 0x48, 0x8B, 0x05, 0, 0, 0, 0, 0x48, 0x89,
            0x47, 0x04, 0xB9, 0, 0, 0, 0, 0x89, 0x4F, 0x1C, 0xBA, 0, 0, 0, 0, 0x89, 0x57, 0x20, 0x89, 0xD7, 0x8B,
            0x2D, 0x78, 0x03, 0x70, 0x08, 0xE8, 0xD3, 0x4B, 0x23, 0x00, 0x39, 0xFD, 0x74, 0x07, 0xB1, 0x01, 0xE8,
            0x38, 0x8E, 0xB4, 0xFE,
        ],
        operands: &[13, 22, 30],
    },
    // Only the interface's size: the output stays the title's setting,
    // `mov ecx, [rdi+0x1C]; mov edx, [rdi+0x20]`.
    PortPatch {
        site: APPLY_SYSTEM,
        offset: OUTPUT,
        code: &[
            0x48, 0x8D, 0xBE, 0xE8, 0x01, 0x00, 0x00, 0xC6, 0x07, 0x01, 0x48, 0x8B, 0x05, 0, 0, 0, 0, 0x48, 0x89,
            0x47, 0x04, 0x8B, 0x4F, 0x1C, 0x8B, 0x57, 0x20, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
            0x90, 0x89, 0xD7, 0x8B, 0x2D, 0x78, 0x03, 0x70, 0x08, 0xE8, 0xD3, 0x4B, 0x23, 0x00, 0x39, 0xFD, 0x74,
            0x07, 0xB1, 0x01, 0xE8, 0x38, 0x8E, 0xB4, 0xFE,
        ],
        operands: &[13],
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use virage::title::settings::{OUTPUT_H, OUTPUT_WRITER, SITES};

    /// The address the 4-byte operand at `at` of the changed code points to.
    fn target(p: &PortPatch, at: usize) -> usize {
        let rel = i32::from_le_bytes(p.code[at..at + 4].try_into().unwrap());
        (p.site.rva + p.offset + at + 4).checked_add_signed(rel as isize).unwrap()
    }

    /// `(height read, output writer, height listener)` operands in the
    /// changed code, and where each jump over the listener lands.
    #[test]
    fn the_changed_code_still_calls_the_titles_own_functions() {
        let stock = PortPatch { site: APPLY_SYSTEM, offset: OUTPUT, code: &APPLY_SYSTEM.bytes[OUTPUT..OUTPUT + 61], operands: &[] };
        let listener = target(&stock, 57);
        for (p, [height, writer, call]) in SETTINGS[1..].iter().zip([[24, 33, 44], [41, 46, 57], [41, 46, 57]]) {
            assert_eq!(p.code.len(), stock.code.len(), "the whole block is replaced");
            assert_eq!(p.code[height - 2..height], [0x8B, 0x2D]);
            assert_eq!(target(p, height), OUTPUT_H);
            assert_eq!(p.code[writer - 1], 0xE8);
            assert_eq!(target(p, writer), OUTPUT_WRITER.rva);
            assert_eq!(p.code[call - 1], 0xE8);
            assert_eq!(target(p, call), listener);
            // `je` to the end of the block.
            assert_eq!(p.code[call - 5], 0x74);
            assert_eq!(call - 3 + usize::from(p.code[call - 4]), p.code.len());
        }
    }

    #[test]
    fn every_change_lies_in_a_checked_site_and_its_operands_are_blank() {
        for p in &SETTINGS {
            assert!(SITES.iter().any(|s| s.rva == p.site.rva));
            assert!(p.offset + p.code.len() <= p.site.bytes.len());
            let mut found = p.site.bytes.to_vec();
            found[p.offset..p.offset + p.code.len()].copy_from_slice(p.code);
            for &o in p.operands {
                assert_eq!(p.code[o..o + 4], [0; 4], "{} +{o:#x}", p.site.name);
                found[p.offset + o..p.offset + o + 4].copy_from_slice(&0xBEEF_BABE_u32.to_le_bytes());
            }
            assert_eq!(SETTINGS.iter().filter(|q| q.explains(&p.site, &found)).count(), 1, "one change, one entry");
        }
        // The profile's code is the title's with other keys.
        let p = &SETTINGS[0];
        assert!(p.explains(&BASE_PROFILE, BASE_PROFILE.bytes));
    }
}
