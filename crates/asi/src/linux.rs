// SPDX-License-Identifier: GPL-3.0-or-later
//! The Linux side: what `DllMain`, the hooks, the hotkey and the overlay are
//! on Windows is done by the port's own mod loader here. A loader mod starts
//! a [`session::Session`], routes its two title hooks to [`hooks`] and
//! forwards the player's key with [`request_toggle`]. A port that started the
//! title only for a benchmark asks with [`request_automatic`] instead.

mod automatic;
mod boot;
pub mod hooks;
pub mod memory;
pub mod session;
pub(crate) mod ui;

pub use automatic::{Automatic, automatic, automatic_results, request_automatic};
pub use boot::TitleCode;
pub use ui::request_toggle;

/// Lowers the calling thread below the title's threads: a sampler must never
/// compete with the frames being measured.
pub fn below_normal_priority() {
    // SAFETY: plain calls; on Linux a thread ID names one thread's priority.
    unsafe { libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, 5) };
}

/// The sum of `keys` in the text of `/proc/self/status`, MiB.
fn status_mib(text: &str, keys: &[&str]) -> Option<f64> {
    let kib = |key: &str| {
        let rest = text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))?;
        rest.split_ascii_whitespace().next()?.parse::<f64>().ok()
    };
    keys.iter().map(|k| kib(k)).sum::<Option<f64>>().map(|k| k / 1024.0)
}

/// `(resident MB, private MB)` of this process: private is the memory only
/// it holds, in RAM or swapped out, the nearest to Windows' private commit.
pub fn process_memory() -> Option<(f64, f64)> {
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    Some((status_mib(&text, &["VmRSS"])?, status_mib(&text, &["RssAnon", "VmSwap"])?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_memory_is_read_from_the_kernels_text() {
        let text = "Name:\tport\nVmRSS:\t    4096 kB\nRssAnon:\t    1024 kB\nVmSwap:\t     512 kB\n";
        assert_eq!(status_mib(text, &["VmRSS"]), Some(4.0));
        assert_eq!(status_mib(text, &["RssAnon", "VmSwap"]), Some(1.5));
        assert_eq!(status_mib(text, &["RssAnon", "VmMissing"]), None);
    }
}
