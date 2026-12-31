// SPDX-License-Identifier: GPL-3.0-or-later
//! VIrage: deterministic city-flight benchmark for title build 1.0.2.1,
//! independent of the port it is loaded in.
//!
//! On Windows this crate is `VIrage.asi` (`entry.rs` holds `DllMain` and the
//! exports). On Linux it is a library: a port that runs the title natively
//! loads a mod of its own kind (`crates/pengvin`), which starts the session
//! through [`linux`]. Routes, engine, measurement, documents and verifier are
//! the same code on both.

pub mod log;

pub mod background;
#[cfg(windows)]
pub mod boot;
pub mod collision;
pub mod mem;
pub mod title;

pub mod engine;
#[cfg(windows)]
mod entry;
#[cfg(windows)]
pub mod entry_gate;
pub mod envlock;
pub mod game;
#[cfg(windows)]
pub mod hook;
pub mod image;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(all(windows, feature = "interactive"))]
pub mod overlay;
#[cfg(windows)]
pub mod patched;
pub mod player;
#[cfg(windows)]
pub mod pre_exit;
#[cfg_attr(target_os = "linux", path = "linux/presents.rs")]
pub mod presents;
mod privacy;
pub mod runtime;
pub mod script;
pub mod settings;
pub mod snapshot;
pub mod startup;
#[cfg_attr(target_os = "linux", path = "linux/sysinfo.rs")]
pub mod sysinfo;
pub mod telemetry;
#[cfg(test)]
mod testmem;
pub mod upscaler;
pub mod worker;

#[cfg(windows)]
pub use entry::*;
