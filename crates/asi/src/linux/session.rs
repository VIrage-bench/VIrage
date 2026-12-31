// SPDX-License-Identifier: GPL-3.0-or-later
//! A session in a native Linux port: the port's mod loader names the title's
//! base, installs the two hooks before the title starts and runs the worker
//! loop on a thread of the mod.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use virage_model::config::{Config, OverlayMode, SHIPPED_INI};
use virage_model::reasons;
use virage_model::report::{BuildInfo, SystemInfo};

use super::automatic::{self, REQUEST};
use super::boot;
use super::hooks;
use super::memory::{self, Access};
use super::ui::{self, Hotkey, Toast};
use crate::image::{self, BuildCheck, Probe, Process};
use crate::presents::{self, PicturesSent};
use crate::runtime::{self, Runtime};
use crate::settings::Reader;
use crate::worker::{
    self, Context, EXIT_INVALID_RUN, EXIT_OK, EXIT_SETUP_FAILED, Paths, STOP, Waited, file_name_of, file_sha256,
};
use crate::{error, info, log, sysinfo, title, warn};

/// What the port's mod tells about its surroundings.
pub struct Port {
    /// Its name as the notes of every run give it.
    pub name: &'static str,
    /// The mapped title image.
    pub title_base: usize,
    /// What the port itself changes in the title's settings code.
    pub settings_patches: &'static [title::PortPatch],
    /// The mod's own writable folder: `VIrage.ini` (optional), `routes` and
    /// `tracks` of the player's, and `VIrage/` for the log and the results.
    pub data_dir: PathBuf,
    /// The mod's library file (hashed into every run).
    pub module: PathBuf,
    pub memory: Box<dyn Access>,
    pub toast: Toast,
    /// Its running total of pictures sent to the screen.
    pub pictures_sent: PicturesSent,
}

/// A verified title with its runtime in place.
pub struct Session {
    port: &'static str,
    data_dir: PathBuf,
    module: PathBuf,
    check: BuildCheck,
    rt: &'static Runtime,
}

impl Session {
    /// Checks that the image is the supported build with every used entry
    /// intact, and sets up the runtime the hooks call into. To be called
    /// before the title runs and before the hooks are placed.
    pub fn prepare(port: Port) -> Result<Self, String> {
        memory::set_access(port.memory);
        ui::set_toast(port.toast);
        let img = match image::probe_hint(&Process, port.title_base) {
            Probe::Found(img) => img,
            other => return Err(format!("no title build {} at the port's base: {other:?}", title::BUILD_NAME)),
        };
        let check = image::verify_build_in_port(&Process, img, port.settings_patches);
        if !check.verified() {
            return Err(format!("build check failed: {}", check.problems().join("; ")));
        }
        // SAFETY: the image and every site were verified just above; the
        // start-up entries and the idle camera only if their own sites and
        // globals checked out.
        let access = unsafe { crate::game::Title::new(img.base, check.startup_ready(), check.idle_ready()) };
        let rt = runtime::init(access)?;
        presents::set_counter(port.pictures_sent);
        Ok(Self { port: port.name, data_dir: port.data_dir, module: port.module, check, rt })
    }

    /// The worker loop, on a thread of its own until [`stop`]: every request
    /// flies one series. `configure` sets what the port's own settings decide,
    /// over `VIrage.ini` and the environment.
    pub fn run(self, configure: impl Fn(&mut Config)) {
        let Self { port, data_dir, module, check, rt } = self;
        log::install_panic_hook();
        let host_exe = std::env::current_exe().unwrap_or_default();
        let paths = Paths {
            ini: data_dir.join("VIrage.ini"),
            log: data_dir.join("VIrage").join("VIrage.log"),
            root: data_dir,
            module,
            host_exe,
        };
        let _ = log::open(&paths.log);
        info!("==================== session {} ====================", worker::now_utc_ms());
        info!("VIrage {} (GPL-3.0-or-later) in {port}", env!("CARGO_PKG_VERSION"));
        info!("title build {} verification: passed", title::BUILD_NAME);
        match Reader::new(&check) {
            Ok(_) => info!("settings reader on: every settings site is the title's code or a known change of {port}"),
            Err(e) => warn!("{e}: every run records its settings as unavailable"),
        }
        if !check.startup_ready() {
            warn!("start-up scripts: not noted ({})", check.startup_problems().join("; "));
        }
        if !check.idle_ready() {
            warn!("idle camera: not handled ({})", check.idle_problems().join("; "));
        }
        let host_name = file_name_of(&paths.host_exe);
        let system = sysinfo::collect(None, &host_name);
        info!("system: {} {} | {} | {} MiB", system.os, system.os_build, system.cpu, system.ram_mb);
        // The running program itself, also after an update replaced its file.
        let port_sha256 = file_sha256(Path::new("/proc/self/exe")).unwrap_or_default();
        let mod_sha256 = file_sha256(&paths.module).unwrap_or_default();
        info!("sha256 of {host_name}: {port_sha256}");
        info!("sha256 of {}: {mod_sha256}", file_name_of(&paths.module));
        let fixed = Fixed { port, paths, check, system, mod_sha256, port_sha256 };
        let mut hotkey = Hotkey;
        let mut broken = false;
        while !STOP.load(Ordering::Relaxed) {
            log::flush();
            let automatic = REQUEST.take();
            if (automatic || hotkey.pressed()) && !broken {
                let series = AssertUnwindSafe(|| {
                    if automatic {
                        REQUEST.end(fixed.automatic(rt, &mut hotkey, &configure));
                    } else {
                        fixed.requested(rt, &mut hotkey, &configure);
                    }
                });
                if catch_unwind(series).is_err() {
                    // The hooks stay open until the player is back.
                    broken = true;
                    rt.with_engine(|e| e.cancel(reasons::INTERNAL_ERROR));
                    error!("internal error in the worker thread (see the PANIC line): no further series");
                    ui::toast("VIrage stopped after an internal error. Restart the game", 6_000);
                }
            }
            if automatic && broken {
                REQUEST.end(EXIT_INVALID_RUN);
            }
            if hooks::close_when_settled(rt) {
                info!("hooks closed until the next series");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        hooks::close();
        log::flush();
    }
}

/// Ends [`Session::run`]: a flight ends at once, without waiting for another
/// frame, and its run is written as invalid. The caller joins the thread.
pub fn stop() {
    STOP.store(true, Ordering::Relaxed);
}

/// INI (the shipped settings when there is none), environment, then the
/// port's own settings.
fn session_config(
    ini: Option<&[u8]>,
    env: impl Fn(&str) -> Option<String>,
    configure: impl Fn(&mut Config),
    warnings: &mut Vec<String>,
) -> Config {
    let mut c = Config::parse(&ini.map_or(SHIPPED_INI.into(), String::from_utf8_lossy), warnings);
    c.apply_env(env, warnings);
    configure(&mut c);
    // A PortWatch preset fixes the route and the runs, over the port's too.
    c.apply_portwatch();
    if c.auto_start || c.exit_after_run {
        // Both belong to an unattended run, which must never use the player's
        // save. That is decided before the title starts, so only the port
        // asks for one (`request_automatic`).
        warnings.push("auto_start and exit_after_run are not available on this port: ignored".to_owned());
        (c.auto_start, c.exit_after_run) = (false, false);
    }
    // Not there on this port: its key is in its own settings, and there is
    // no overlay window and no sound.
    c.hotkey_name.clear();
    c.overlay = OverlayMode::Off;
    c.beep = false;
    c
}

/// The frame stamp the title took last and VIrage's clock right after it are
/// readings of the same clock: at most `limit` ticks apart, never reversed.
/// Another start or another rate would put them far apart.
fn same_clock(stamp: u64, now: u64, limit: u64) -> bool {
    now.checked_sub(stamp).is_some_and(|age| age <= limit)
}

/// Whether the frame times can be read with VIrage's clock. A frame may take
/// long just now, so it is tried for two seconds.
fn clock_agrees(rt: &Runtime) -> bool {
    (0..20).any(|n| {
        if n > 0 {
            std::thread::sleep(Duration::from_millis(100));
        }
        let stamp = rt.title.engine_qpc();
        same_clock(stamp, runtime::qpc_now(), rt.qpc_freq / 2)
    })
}

/// What stays the same for every series of the session.
struct Fixed {
    port: &'static str,
    paths: Paths,
    check: BuildCheck,
    system: SystemInfo,
    mod_sha256: String,
    port_sha256: String,
}

impl Fixed {
    fn requested(&self, rt: &'static Runtime, hotkey: &mut Hotkey, configure: impl Fn(&mut Config)) {
        if let Some(why) = worker::runtime_fault(rt) {
            warn!("start ignored: {why}");
            return ui::toast("VIrage stopped after an internal error. Restart the game", 6_000);
        }
        if !rt.title.live().world_live() {
            warn!("start ignored: the world is not live (menu, pause or loading)");
            return ui::toast("VIrage: not in the game world", 4_000);
        }
        if !clock_agrees(rt) {
            error!("start refused: the title's frame stamps do not follow this clock, so frame times would be wrong");
            return ui::toast("VIrage cannot measure here. See VIrage.log", 6_000);
        }
        if let Some(mut ctx) = self.context_or_told(configure) {
            info!("route {} ({} run(s))", ctx.config.route.display(), ctx.config.run_plan().len());
            ui::toast("VIrage: starting. Press the key again to cancel", 2_000);
            hooks::open();
            worker::run_passes(&mut ctx, rt, hotkey);
            info!("{}", hooks::cost_text(rt.qpc_freq));
        }
    }

    /// The series of a session the port started for it and ends after it:
    /// VIrage's exit code.
    fn automatic(&self, rt: &'static Runtime, hotkey: &mut Hotkey, configure: impl Fn(&mut Config)) -> u32 {
        let Some(mut ctx) = self.context_or_told(configure) else {
            return EXIT_SETUP_FAILED;
        };
        // The runs say so, and the title's start-up scripts are ended.
        (ctx.config.auto_start, ctx.config.exit_after_run) = (true, true);
        ctx.notes.push(boot::note());
        info!("automatic series: route {} ({} run(s))", ctx.config.route.display(), ctx.config.run_plan().len());
        // The script hook has to run for the start-up scripts.
        hooks::open();
        if worker::start_unattended(&mut ctx, rt) != Waited::Ready {
            return EXIT_INVALID_RUN;
        }
        if !clock_agrees(rt) {
            error!("start refused: the title's frame stamps do not follow this clock, so frame times would be wrong");
            return EXIT_SETUP_FAILED;
        }
        let ok = worker::run_passes(&mut ctx, rt, hotkey);
        info!("{}", hooks::cost_text(rt.qpc_freq));
        let written = ctx.written.into_inner().unwrap_or_else(PoisonError::into_inner);
        automatic::set_results(&self.paths.root, &written);
        if ok { EXIT_OK } else { EXIT_INVALID_RUN }
    }

    /// [`Self::context`], or `None` once the log and the player know why not.
    fn context_or_told(&self, configure: impl Fn(&mut Config)) -> Option<Context> {
        self.context(configure)
            .map_err(|e| {
                // A track's errors quote its full path.
                let e = e.replace(&*self.paths.root.to_string_lossy(), "<path>");
                error!("series not started: {e}");
                ui::toast(&format!("VIrage: {e}"), 8_000);
            })
            .ok()
    }

    /// Settings and route as they are now, so a change needs no restart.
    fn context(&self, configure: impl Fn(&mut Config)) -> Result<Context, String> {
        let mut warnings = Vec::new();
        let ini = std::fs::read(&self.paths.ini).ok();
        let config = session_config(ini.as_deref(), |k| std::env::var(k).ok(), configure, &mut warnings);
        for w in &warnings {
            warn!("{w}");
        }
        let passes = worker::load_routes(&self.paths.root, &config)?;
        let route = passes[0].clone();
        let mut notes: Vec<String> = warnings.iter().map(|w| format!("config: {w}")).collect();
        notes.push(format!(
            "flown in {} on Linux: its upscaler is not checked, and GPU load and video memory are not sampled",
            self.port
        ));
        if !worker::is_track(&config) {
            notes.extend(route.note.clone());
        }
        let img = self.check.image;
        Ok(Context {
            env: worker::effective_env(&config, &route.route),
            config,
            paths: self.paths.clone(),
            route,
            passes,
            build: BuildInfo {
                title_build: title::BUILD_NAME.to_owned(),
                verified: true,
                image_base: img.base as u64,
                base_source: img.source.name().to_owned(),
                pe_timestamp: img.pe.map(|p| p.timestamp),
                sites: self.check.site_list(),
            },
            system: self.system.clone(),
            mod_sha256: self.mod_sha256.clone(),
            port_sha256: self.port_sha256.clone(),
            shader_heap_bytes: None,
            notes,
            dxgi: None,
            settings: Reader::new(&self.check),
            written: Mutex::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ports_settings_win_and_unattended_switches_are_refused() {
        let ini = b"[VIrage]\nmeasured_runs = 4\nlabel = mine\nauto_start = true\n";
        let env = |k: &str| match k {
            "VIRAGE_RUNS" => Some("5".to_owned()),
            "VIRAGE_EXIT" => Some("1".to_owned()),
            _ => None,
        };
        let mut warnings = Vec::new();
        let c = session_config(Some(ini), env, |c| c.measured_runs = 3, &mut warnings);
        assert_eq!((c.measured_runs, c.label.as_str()), (3, "mine"));
        assert!(!c.auto_start && !c.exit_after_run);
        assert!(warnings.iter().any(|w| w.contains("not available on this port")), "{warnings:?}");

        // Without an INI the shipped settings apply, without a warning.
        let mut warnings = Vec::new();
        let c = session_config(None, |_| None, |_| {}, &mut warnings);
        assert_eq!(c.route, Path::new(r"routes\city_60s.flight"));
        assert!(warnings.is_empty(), "{warnings:?}");
        // What this port does not have is not in the run's settings either.
        let j = virage_model::report::config_json(&c);
        assert_eq!((j["hotkey"].as_str(), j["overlay"].as_str(), j["beep"].as_bool()), (Some(""), Some("off"), Some(false)));
    }

    #[test]
    fn a_portwatch_preset_keeps_its_route_and_runs() {
        let ini = b"[VIrage]\npreset = portwatch-series-x\n";
        let mut warnings = Vec::new();
        let port = |c: &mut Config| {
            c.route = r"routes\city_60s.flight".into();
            c.measured_runs = 5;
        };
        let c = session_config(Some(ini), |_| None, port, &mut warnings);
        assert_eq!(c.route, Path::new(virage_model::track::REFERENCE_PATH));
        assert_eq!((c.measured_runs, c.warmup_runs), (1, Some(1)));
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn a_title_on_another_clock_is_noticed() {
        let hour = 3600 * 10_000_000_u64;
        assert!(same_clock(hour, hour + 166_667, 5_000_000));
        assert!(!same_clock(hour, hour - 1, 5_000_000), "the stamp lies ahead");
        assert!(!same_clock(hour, hour * 100, 5_000_000), "nanoseconds against 100 ns ticks");
        assert!(!same_clock(0, hour, 5_000_000), "no frame yet");
    }

    #[test]
    fn a_base_without_the_title_is_refused() {
        let port = Port {
            name: "test",
            title_base: 0x1_0000,
            settings_patches: &[],
            data_dir: PathBuf::new(),
            module: PathBuf::new(),
            memory: Box::new(crate::testmem::OwnProcess),
            toast: Box::new(|_, _| {}),
            pictures_sent: Box::new(|| None),
        };
        let e = Session::prepare(port).err().expect("no title is mapped there");
        assert!(e.contains(title::BUILD_NAME), "{e}");
    }
}
