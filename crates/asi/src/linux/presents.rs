// SPDX-License-Identifier: GPL-3.0-or-later
//! The frame-generation check on Linux: not available. The Windows check
//! counts the presents Windows itself logs; there is no such record here, so
//! every run says `unavailable` instead of guessing.

use std::time::Duration;

/// Why the count is not available.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceError(&'static str);

impl TraceError {
    /// The `frame_generation.status` text of the report.
    pub fn status(&self) -> String {
        format!("unavailable: {}", self.0)
    }
}

/// The presents counted in a window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowCount {
    pub presented: u64,
    pub swap_chains: u32,
    pub dropped: u64,
    pub lost: u64,
}

impl WindowCount {
    /// Every present of the window was seen.
    pub fn complete(&self) -> bool {
        self.dropped == 0 && self.lost == 0
    }
}

/// A running count: never one on Linux.
pub enum PresentTrace {}

impl PresentTrace {
    pub fn start() -> Result<Self, TraceError> {
        Err(TraceError("presents are not counted on Linux"))
    }

    pub fn count(&self, _start_qpc: i64, _end_qpc: i64, _wait: Duration) -> WindowCount {
        match *self {}
    }

    pub fn foreign_events(&self) -> u64 {
        match *self {}
    }
}
