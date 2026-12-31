// SPDX-License-Identifier: GPL-3.0-or-later
//! Load of every other process during a run on Linux, as plain numbers (see
//! `virage_model::background` for the report side and the verdict).
//!
//! Privacy by construction: the only per-process files read are this
//! process's own and, to leave the kernel's threads out of the count, the
//! numbers of process 2. Of the others only the count is taken; nothing that
//! could name one is opened.
//!
//! Sources: `/proc/stat` and `/proc/self/stat` (CPU), `/proc/meminfo` and
//! `/proc/self/statm` (RAM). The kernel offers no total of the other
//! processes' GPU load or video memory without opening each one's files, so
//! both stay `null` with the reason, never a guessed 0.

use std::time::Instant;

use virage_model::background::{BackgroundLoad, INTERVAL_S, Sample};

const NO_GPU: &str = "unavailable: other processes' GPU use is not read on Linux";

/// `(total, idle)` ticks of all processors from the text of `/proc/stat`.
/// Guest time is already part of user time.
fn system_ticks(stat: &str) -> Option<(u64, u64)> {
    let v: Vec<u64> = stat
        .lines()
        .next()?
        .strip_prefix("cpu ")?
        .split_ascii_whitespace()
        .take(8)
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    // user nice system idle iowait irq softirq steal
    (v.len() >= 5).then(|| (v.iter().sum(), v[3] + v[4]))
}

/// User + system ticks of a process from the text of its `stat` file. The
/// second field may hold spaces and brackets: counted after its last `)`.
fn process_ticks(stat: &str) -> Option<u64> {
    let mut rest = stat.rsplit_once(')')?.1.split_ascii_whitespace().skip(11);
    Some(rest.next()?.parse::<u64>().ok()? + rest.next()?.parse::<u64>().ok()?)
}

/// CPU shares (percent of all processors) between two readings of
/// `(total, idle, title)`: `(others, title)`.
fn cpu_split(from: (u64, u64, u64), to: (u64, u64, u64)) -> Option<(f64, f64)> {
    let total = to.0.checked_sub(from.0).filter(|&t| t > 0)?;
    // The kernel may take back a little idle or I/O wait time.
    let busy = total.saturating_sub(to.1.saturating_sub(from.1)) as f64;
    let title = to.2.saturating_sub(from.2) as f64;
    let pct = |x: f64| (x / total as f64 * 100.0).clamp(0.0, 100.0);
    Some((pct((busy - title).max(0.0)), pct(title)))
}

/// The value of `key` in the text of `/proc/meminfo`, MiB.
fn meminfo_mib(text: &str, key: &str) -> Option<f64> {
    let rest = text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))?;
    Some(rest.split_ascii_whitespace().next()?.parse::<f64>().ok()? / 1024.0)
}

/// `(total, available)` physical RAM in MiB.
pub fn ram_mib() -> Option<(f64, f64)> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    Some((meminfo_mib(&text, "MemTotal")?, meminfo_mib(&text, "MemAvailable")?))
}

fn own_ram_mib() -> Option<f64> {
    let text = std::fs::read_to_string("/proc/self/statm").ok()?;
    let pages: f64 = text.split_ascii_whitespace().nth(1)?.parse().ok()?;
    // SAFETY: plain query.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    Some(pages * page as f64 / (1024.0 * 1024.0))
}

/// The kernel's own threads, which `/proc` lists like processes: process 2,
/// which starts all of them, and its children. None in a container, where
/// process 2 is a program: only a kernel thread has no memory of its own.
/// `None` when the kernel does not list children.
fn kernel_threads() -> Option<Vec<u32>> {
    match std::fs::read_to_string("/proc/2/statm") {
        Ok(memory) if memory.split_ascii_whitespace().all(|n| n == "0") => {}
        _ => return Some(Vec::new()),
    }
    let children = std::fs::read_to_string("/proc/2/task/2/children").ok()?;
    children.split_ascii_whitespace().map(|p| p.parse().ok()).chain([Some(2)]).collect()
}

/// Processes running now except the kernel's own threads and `excluded`: a
/// count only.
pub fn process_count(excluded: &[u32]) -> Option<u32> {
    let kernel = kernel_threads()?;
    let pids = std::fs::read_dir("/proc").ok()?.flatten();
    let others = pids
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|p| !excluded.contains(p) && !kernel.contains(p));
    Some(others.count() as u32)
}

fn ticks() -> Option<(u64, u64, u64)> {
    let (total, idle) = system_ticks(&std::fs::read_to_string("/proc/stat").ok()?)?;
    Some((total, idle, process_ticks(&std::fs::read_to_string("/proc/self/stat").ok()?)?))
}

/// Samples the other processes' load for one run.
pub struct Sampler {
    mark: Option<(u64, u64, u64)>,
    next_t: f64,
    load: BackgroundLoad,
}

impl Sampler {
    /// `adapter`: the title's GPU and its dedicated VRAM, if known.
    pub fn new(adapter: Option<((u32, i32), f64)>) -> Self {
        Self {
            mark: None,
            next_t: f64::INFINITY,
            load: BackgroundLoad {
                ram_total_mib: ram_mib().map_or(0.0, |r| r.0),
                vram_total_mib: adapter.map(|a| a.1),
                vram_status: NO_GPU.into(),
                gpu_status: NO_GPU.into(),
                ..BackgroundLoad::default()
            },
        }
    }

    /// Starts a rate interval.
    pub fn prime(&mut self) {
        self.mark = ticks();
    }

    /// One sample over the interval since `prime` or the last sample.
    pub fn sample(&mut self, t_s: f64) -> Option<Sample> {
        let started = Instant::now();
        let before = self.mark?;
        let now = ticks()?;
        self.mark = Some(now);
        let (cpu_other_pct, cpu_game_pct) = cpu_split(before, now)?;
        let (total, available) = ram_mib()?;
        let own = own_ram_mib()?;
        let s = Sample {
            t_s,
            process_count: process_count(&[std::process::id()]),
            ram_other_mib: (total - available - own).max(0.0),
            ram_game_mib: own,
            ram_available_mib: available,
            cpu_other_pct,
            cpu_game_pct,
            ..Sample::default()
        };
        self.load.cost_ms.push(started.elapsed().as_secs_f64() * 1000.0);
        Some(s)
    }

    /// The pre-run baseline: one second, taken by the caller as `prime`, a
    /// one-second wait, then this.
    pub fn set_baseline(&mut self) {
        self.load.baseline = self.sample(-INTERVAL_S);
    }

    /// The verdict of the baseline alone (logged and shown before a run).
    pub fn baseline_verdict(&self) -> String {
        match self.load.baseline_cleanliness() {
            Some((v, r)) if r.is_empty() => v.to_owned(),
            Some((v, r)) => format!("{v} ({})", r.join(", ")),
            None => "n/a (no baseline sample)".into(),
        }
    }

    /// Called at the start of the measured window.
    pub fn start_measurement(&mut self) {
        self.prime();
        self.next_t = INTERVAL_S;
    }

    /// Samples when `t_s` (seconds since the measurement start) reached the
    /// next whole second.
    pub fn poll(&mut self, t_s: f64) {
        if t_s + 1e-9 < self.next_t {
            return;
        }
        if let Some(s) = self.sample(t_s) {
            self.load.samples.push(s);
        }
        self.next_t = ((t_s / INTERVAL_S).floor() + 1.0) * INTERVAL_S;
    }

    pub fn finish(self) -> BackgroundLoad {
        self.load
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processor_times_are_read_from_the_kernels_text() {
        let stat = "cpu  100 5 50 800 20 3 2 10 40 0\ncpu0 1 2 3 4 5 6 7 8 9 0\n";
        assert_eq!(system_ticks(stat), Some((990, 820)));
        assert_eq!(system_ticks("cpu  1 2 x 4 5\n"), None);
        assert_eq!(system_ticks("intr 5\n"), None);
        // Fields 14 and 15, also behind a second field with `) ` in it.
        let own = "42 (a) b) R 1 2 3 4 5 6 7 8 9 10 700 30 0 0 20 0 5 0 9";
        assert_eq!(process_ticks(own), Some(730));
        assert_eq!(process_ticks("42 (a) R 1 2"), None);
    }

    #[test]
    fn the_title_is_taken_out_of_the_load() {
        // 1000 ticks passed, 600 idle: 40 % busy, 30 % of it the title's.
        assert_eq!(cpu_split((0, 0, 0), (1000, 600, 300)), Some((10.0, 30.0)));
        // Coarse ticks may give the title more than was busy: never negative.
        assert_eq!(cpu_split((0, 0, 0), (100, 90, 12)), Some((0.0, 12.0)));
        assert_eq!(cpu_split((5, 5, 5), (5, 5, 5)), None);
    }

    #[test]
    fn memory_is_read_in_mib() {
        let text = "MemTotal:       32768 kB\nMemFree:  1 kB\nMemAvailable:    2048 kB\n";
        assert_eq!(meminfo_mib(text, "MemTotal"), Some(32.0));
        assert_eq!(meminfo_mib(text, "MemAvailable"), Some(2.0));
        assert_eq!(meminfo_mib(text, "Mem"), None);
    }

    #[test]
    fn the_count_has_this_process_and_none_of_the_kernels_threads() {
        // Programs have a command line, the kernel's threads have none.
        let programs = || {
            let pids = std::fs::read_dir("/proc").unwrap().flatten().filter(|e| e.file_name().to_string_lossy().parse::<u32>().is_ok());
            pids.filter(|e| std::fs::read(e.path().join("cmdline")).is_ok_and(|c| !c.is_empty())).count() as i64
        };
        let Some(all) = process_count(&[]) else {
            return assert!(!std::path::Path::new("/proc/2/task/2/children").exists());
        };
        // Other processes start and end between the readings.
        assert!((i64::from(all) - programs()).abs() <= 20, "{all} counted, {} programs", programs());
        let threads = kernel_threads().unwrap();
        assert!(!threads.contains(&std::process::id()) && !threads.contains(&1));
    }

    #[test]
    fn a_run_is_sampled_once_a_second_with_real_values() {
        let mut s = Sampler::new(None);
        assert!(s.sample(0.0).is_none(), "no interval was started");
        s.prime();
        // Busy for long enough to show in 10 ms ticks.
        let end = Instant::now() + std::time::Duration::from_millis(200);
        while Instant::now() < end {
            std::hint::spin_loop();
        }
        s.set_baseline();
        assert_ne!(s.baseline_verdict(), "n/a (no baseline sample)");
        s.start_measurement();
        std::thread::sleep(std::time::Duration::from_millis(50));
        for t in [0.5, 1.0, 1.4, 2.1] {
            s.poll(t);
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let load = s.finish();
        let base = load.baseline.expect("baseline");
        assert!(base.cpu_game_pct > 0.0 && base.ram_game_mib > 1.0, "{base:?}");
        assert!(base.ram_available_mib > 0.0 && load.ram_total_mib > base.ram_available_mib);
        assert_eq!(load.samples.iter().map(|x| x.t_s).collect::<Vec<_>>(), [1.0, 2.1]);
        assert!(load.samples.iter().all(|x| x.gpu_other_pct.is_none() && x.vram_other_mib.is_none()));
        assert!(load.gpu_status.starts_with("unavailable: "));
    }
}
