// SPDX-License-Identifier: GPL-3.0-or-later
//! VIrage as a mod of PengVIn. The benchmark is [`virage`]'s; this crate
//! gives it what PengVIn's mod interface offers: the title's base, guarded
//! memory, two gated entry hooks, a key, settings, toasts and a data folder.

mod patches;

use std::panic::catch_unwind;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;

use pengvin_mod::actions::{ActionId, KeyChord};
use pengvin_mod::config::ConfigId;
use pengvin_mod::hooks::{HookCallback, Memory, Regs};
use pengvin_mod::input::{MOD_CTRL, VK_F8};
use pengvin_mod::regions::{MemoryRegion, RegionsApi};
use pengvin_mod::{Host, LogLevel, NativeMod, declare_mod};
use virage::linux::memory::Access;
use virage::linux::session::{Port, Session, stop};
use virage::linux::{Automatic, TitleCode, automatic, automatic_results, hooks, request_automatic, request_toggle};
use virage::mem::Region;
use virage::title::{COMMIT_RENDERED_FRAME, SCR_THREAD_UPDATE_ALL};
use virage_model::config::Config;

/// The file `mod.toml` names.
const LIBRARY: &str = "libvirage_pengvin.so";

/// The shipped routes as the settings name them. One more choice follows
/// them: the route of `VIrage.ini`.
const ROUTES: [(&str, &str); 7] = [
    ("City, 60 s", "city_60s.flight"),
    ("City reversed, 60 s", "city_60s_reverse.flight"),
    ("City, camera only, 60 s", "city_60s_camera.flight"),
    ("City, short test, 30 s", "city_30s_smoke.flight"),
    ("City slow, 60 s", "city_brickell_50kmh_60s.flight"),
    ("Standing still, 30 s", "static_gpu_30s.flight"),
    ("Night and fog, 60 s", "night_fog_60s.flight"),
];
const ROUTE_OF_INI: &str = "From VIrage.ini";

/// What the mod's settings decide, over `VIrage.ini`.
fn configure(route: u32, runs: i64, c: &mut Config) {
    if let Some((_, file)) = ROUTES.get(route as usize) {
        c.route = Path::new("routes").join(file);
    }
    if let Ok(runs) = u32::try_from(runs) {
        c.measured_runs = runs;
    }
}

/// The host's guarded access. Both tables are plain functions of the host,
/// which outlive the mod.
struct TitleMemory {
    memory: Memory,
    regions: RegionsApi,
}

impl Access for TitleMemory {
    fn read(&self, addr: usize, out: &mut [u8]) -> bool {
        self.memory.read(addr, out)
    }

    fn write(&self, addr: usize, data: &[u8]) -> bool {
        // SAFETY: the engine writes only values the title itself puts there
        // (the depth-of-field mode, no time without input), at an address of
        // its verified build.
        unsafe { self.memory.write(addr, data) }
    }

    fn query(&self, addr: usize) -> Option<Region> {
        let mut r = MemoryRegion {
            size: size_of::<MemoryRegion>() as u32,
            ..MemoryRegion::default()
        };
        // SAFETY: `r` is as large as its `size` says.
        unsafe { (self.regions.query)(self.regions.ctx, addr, &mut r) }.then(|| {
            Region::from_query(r.base, r.allocation_base, r.region_size as usize, r.state, r.protect)
        })
    }
}

struct Virage {
    host: Host,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl NativeMod for Virage {
    fn init(host: Host) -> Result<Self, String> {
        Ok(Self { host, worker: Mutex::new(None) })
    }

    fn register(&self, host: Host) -> Result<(), String> {
        let (route, runs) = register_settings(host)?;
        register_commands(host)?;
        let session = Session::prepare(Port {
            name: "PengVIn",
            title_base: host.title_base(),
            settings_patches: &patches::SETTINGS,
            data_dir: host.data_dir().into(),
            module: Path::new(host.mod_dir()).join(LIBRARY),
            memory: Box::new(TitleMemory { memory: host.memory(), regions: host.raw().regions }),
            toast: Box::new(move |text, ms| host.toast(text, ms)),
            pictures_sent: Box::new(move || host.pictures_sent()),
        })?;
        for (site, callback) in [(COMMIT_RENDERED_FRAME, on_camera as HookCallback), (SCR_THREAD_UPDATE_ALL, on_script)] {
            // SAFETY: the build check just matched the entry's bytes, whole
            // instructions nothing jumps into. Callback and gate are statics
            // of a library that is never unloaded.
            let staged = unsafe {
                host.hooks()
                    .stage_entry(host.title_base() + site.rva, site.bytes, Some(callback), None, 0, Some(&hooks::GATE))
            };
            if !staged {
                return Err(format!("the hook of {} was refused", site.name));
            }
        }
        let worker = std::thread::Builder::new()
            .name("virage".into())
            .spawn(move || {
                let settings = host.config();
                session.run(|c| configure(settings.get_choice(route), settings.get_int(runs), c));
            })
            .map_err(|e| format!("cannot start the worker thread: {e}"))?;
        *self.worker.lock().unwrap_or_else(PoisonError::into_inner) = Some(worker);
        host.log(LogLevel::Info, "the title's build is verified; the benchmark waits for its key");
        Ok(())
    }

    fn shutdown(&self) {
        stop();
        let worker = self.worker.lock().unwrap_or_else(PoisonError::into_inner).take();
        if worker.is_some_and(|w| w.join().is_err()) {
            self.host.log(LogLevel::Error, "the worker thread panicked; see VIrage.log");
        }
    }
}

/// The key, and the settings `(route, runs)`.
fn register_settings(host: Host) -> Result<(ConfigId, ConfigId), String> {
    let refused = |what: &str| format!("the host refused {what}");
    host.actions()
        .action("benchmark", "Start or cancel the benchmark")
        .description("Flies the route from wherever the player is, then puts the player back. Press again to cancel.")
        .default_key(KeyChord::new(VK_F8, MOD_CTRL))
        .on_trigger(on_key, 0)
        .ok_or_else(|| refused("the key"))?;
    let labels: Vec<&str> = ROUTES.iter().map(|r| r.0).chain([ROUTE_OF_INI]).collect();
    let route = host
        .config()
        .register_choice("route", "Route", "The route the benchmark flies.", &labels, 0, None, 0)
        .ok_or_else(|| refused("the route setting"))?;
    let runs = host
        .config()
        .register_int(
            "runs",
            "Measured runs",
            "How often the route is measured. With more than one run, the route is flown once unmeasured first.",
            3,
            1,
            20,
            1,
            None,
            0,
        )
        .ok_or_else(|| refused("the runs setting"))?;
    Ok((route, runs))
}

/// The host's writes to the title's code.
struct HostCode(Host);

impl TitleCode for HostCode {
    fn patch(&self, addr: usize, expected: &[u8], new: &[u8]) -> bool {
        // SAFETY: the engine writes its verified patches, and only before the
        // title's first instruction.
        unsafe { self.0.memory_ext().patch_live(addr, Some(expected), new) }
    }

    fn place_near(&self, code: &[u8]) -> Option<usize> {
        // SAFETY: the engine passes its own complete function.
        unsafe { self.0.hooks().alloc_near_stub(code) }
    }
}

/// The commands `pengvin run --benchmark-mod` drives an automatic series with:
/// the first before the title starts, the second until the series ended, the
/// third once after that.
fn register_commands(host: Host) -> Result<(), String> {
    let run = host.register_command(
        "benchmark-run",
        "Start in a new game without saves and fly the benchmark. Only before the title starts.",
        "[]",
        move |_| request_automatic(host.title_base(), &HostCode(host)).map(|()| "asked for".into()),
    );
    let status = host.register_command(
        "benchmark-status",
        "How the automatic benchmark stands: off, running, or ended with its exit code.",
        "[]",
        |_| Ok(status_text(automatic())),
    );
    let results = host.register_command(
        "benchmark-results",
        "What the automatic benchmark measured, as JSON. Once it ended.",
        "[]",
        |_| Ok(automatic_results()),
    );
    if run && status && results { Ok(()) } else { Err("the host refused the benchmark commands".into()) }
}

/// The reply of `benchmark-status`: `off`, `running` or `ended <code>`.
fn status_text(automatic: Automatic) -> String {
    match automatic {
        Automatic::Off => "off".into(),
        Automatic::Running => "running".into(),
        Automatic::Ended(code) => format!("ended {code}"),
    }
}

unsafe extern "C" fn on_key(_user: usize, _id: ActionId) {
    let _ = catch_unwind(request_toggle);
}

unsafe extern "C" fn on_camera(_user: usize, regs: *mut Regs) {
    // SAFETY: the host passes the live registers of the hooked call, whose
    // first argument is the camera frame being committed.
    let _ = catch_unwind(|| unsafe { hooks::camera((*regs).rcx as usize) });
}

unsafe extern "C" fn on_script(_user: usize, _regs: *mut Regs) {
    // SAFETY: called by the hooked function's entry, on its own thread.
    let _ = catch_unwind(|| unsafe { hooks::script() });
}

declare_mod!(Virage);

#[cfg(test)]
mod tests {
    use super::*;
    use virage_model::route::SHIPPED_ROUTES;

    #[test]
    fn every_shipped_route_can_be_chosen() {
        let offered: Vec<&str> = ROUTES.iter().map(|r| r.1).collect();
        let shipped: Vec<&str> = SHIPPED_ROUTES.iter().map(|r| r.0).collect();
        assert_eq!(offered, shipped);
    }

    #[test]
    fn the_settings_win_over_the_ini_except_for_its_own_route() {
        let ini = Config::parse("route = tracks\\mine.toml\nmeasured_runs = 9\n", &mut Vec::new());
        let mut c = ini.clone();
        configure(3, 2, &mut c);
        assert_eq!((c.route.as_path(), c.measured_runs), (Path::new("routes/city_30s_smoke.flight"), 2));
        let mut c = ini.clone();
        configure(ROUTES.len() as u32, 5, &mut c);
        assert_eq!((c.route, c.measured_runs), (ini.route, 5));
    }

    /// PengVIn reads these words and closes the title with the code.
    #[test]
    fn the_status_is_the_text_pengvin_reads() {
        let told = [Automatic::Off, Automatic::Running, Automatic::Ended(0), Automatic::Ended(21)].map(status_text);
        assert_eq!(told, ["off", "running", "ended 0", "ended 21"]);
    }

    #[test]
    fn mod_toml_names_this_library_and_version() {
        let manifest = include_str!("../mod.toml");
        assert!(manifest.contains(&format!("library = \"{LIBRARY}\"")));
        assert!(manifest.contains(&format!("version = \"{}\"", env!("CARGO_PKG_VERSION"))));
        assert_eq!(LIBRARY, format!("lib{}.so", env!("CARGO_CRATE_NAME")));
    }
}
