// SPDX-License-Identifier: GPL-3.0-or-later
//! Naming a foreign patch found at a function entry.

use std::fmt;

/// A foreign patch found at a function entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Collision {
    JmpRel32 { target: usize },
    CallRel32 { target: usize },
    JmpRel8,
    JmpIndirect { slot: usize },
    MovRaxJmp { target: usize },
    MovR11Jmp { target: usize },
    PushRet { target: usize },
    Int3,
    Unknown,
}

impl fmt::Display for Collision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::JmpRel32 { target } => write!(f, "jmp rel32 -> {target:#x}"),
            Self::CallRel32 { target } => write!(f, "call rel32 -> {target:#x}"),
            Self::JmpRel8 => write!(f, "jmp rel8"),
            Self::JmpIndirect { slot } => write!(f, "jmp [rip] via {slot:#x}"),
            Self::MovRaxJmp { target } => write!(f, "mov rax; jmp rax -> {target:#x}"),
            Self::MovR11Jmp { target } => write!(f, "mov r11; jmp r11 -> {target:#x}"),
            Self::PushRet { target } => write!(f, "push; ret -> {target:#x}"),
            Self::Int3 => write!(f, "int3 breakpoint"),
            Self::Unknown => write!(f, "unknown bytes"),
        }
    }
}

/// Recognizes the patch styles of common hooking libraries and debuggers.
pub fn classify(at: usize, b: &[u8]) -> Collision {
    let rel32 = |o: usize| i64::from(i32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]));
    let abs64 = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap_or_default()) as usize;
    let after = |len: usize, rel: i64| (at as i64).wrapping_add(len as i64).wrapping_add(rel) as usize;
    match b {
        [0xE9, _, _, _, _, ..] => Collision::JmpRel32 { target: after(5, rel32(1)) },
        [0xE8, _, _, _, _, ..] => Collision::CallRel32 { target: after(5, rel32(1)) },
        [0xEB, ..] => Collision::JmpRel8,
        [0xFF, 0x25, _, _, _, _, ..] => Collision::JmpIndirect { slot: after(6, rel32(2)) },
        [0x48, 0xB8, _, _, _, _, _, _, _, _, 0xFF, 0xE0, ..] => Collision::MovRaxJmp { target: abs64(2) },
        [0x49, 0xBB, _, _, _, _, _, _, _, _, 0x41, 0xFF, 0xE3, ..] => Collision::MovR11Jmp { target: abs64(2) },
        [0x68, a, b1, c, d, 0xC3, ..] => Collision::PushRet {
            target: u32::from_le_bytes([*a, *b1, *c, *d]) as usize,
        },
        [0xCC, ..] => Collision::Int3,
        _ => Collision::Unknown,
    }
}
