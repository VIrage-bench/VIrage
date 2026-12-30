// SPDX-License-Identifier: GPL-3.0-or-later
//! Native Windows `egui` / `eframe` companion runner UI (ROADMAP F3 / Issue #43).
//!
//! Compiled strictly on Windows (`#[cfg(windows)]`) so Linux CI builds stay
//! headless with zero windowing or display-server dependencies. Uses zero
//! `unsafe` code, zero bundled third-party fonts, and reads no foreign process,
//! window, or account names.

mod kit;
mod library;
mod manager;
mod picker;
mod workspace;
use workspace::Workspace;

use picker::{Field as PathField, PathPicker};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, Frame, Margin, Pos2, Rect, RichText, Sense, Stroke,
    Ui, Vec2,
};
use virage_model::config::{OverlayMode, local_absolute_dir};
use virage_model::report::utc_iso8601;
use virage_model::route::{FlightRoute, SHIPPED_ROUTES};
use virage_model::settings::{self, Preset};
use virage_sys::background::HostSampler;

use crate::app_state::{GuiConfig, PortProfile, RunMode, RunSettings};
use crate::gui_theme::{
    Palette, Tone, apply_theme, build_app_icon, font_bold, font_mono, font_regular, font_semibold,
    hairline, install_system_fonts,
};
use crate::installer::{
    check_target_safe, find_source_asi, install_mod, list_ini_backups, restore_latest_ini_backup,
    uninstall_mod,
};
use crate::orchestrator::{SeriesRunner, build_launch_plan};
use crate::results::{
    ComparisonPreview, ReportOutcome, SeriesRow, compare_selected_settings,
    generate_report_for_folders, scan_results_dir, verify_folder_detail,
};
use crate::{CheckIdleArgs, IdleReading, evaluate_idle};

const URL_FLUXER: &str = "https://fluxer.fixafail.dev/";
const URL_VIRAGE_REPO: &str = "https://github.com/VIrage-bench/VIrage";
const URL_VIRAGE_ISSUES: &str = "https://github.com/VIrage-bench/VIrage/issues";
const URL_VIRAGE_DISCUSSIONS: &str = "https://github.com/VIrage-bench/VIrage/discussions";
const URL_BENCHFLIGHT_REPO: &str = "https://github.com/fixafail/BenchFlight";
const URL_FIXAFAIL: &str = "https://github.com/fixafail";
const URL_ENZO: &str = "https://github.com/enzofrnt";
const URL_SCRIPTHOOK_VI: &str = "https://hexm.net/";
const URL_GTAVI_BENCH: &str = "https://github.com/Kiloutre/GTAVI-Bench";

const URL_FREY: &str = "https://github.com/freyandere";
const ALLOWED_EXTERNAL_URLS: &[&str] = &[
    URL_FREY,
    URL_FLUXER,
    URL_VIRAGE_REPO,
    URL_VIRAGE_ISSUES,
    URL_VIRAGE_DISCUSSIONS,
    URL_BENCHFLIGHT_REPO,
    URL_FIXAFAIL,
    URL_ENZO,
    URL_SCRIPTHOOK_VI,
    URL_GTAVI_BENCH,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Profiles,
    Settings,
    Benchmark,
    Results,
    Detail,
    Compare,
    Reports,
    About,
}

#[derive(Clone, Debug)]
struct RouteMeta {
    rel_path: String,
    mode: String,
    duration_s: f64,
    speed_kmh: f64,
    weather: Option<String>,
    time_of_day: Option<(u8, u8)>,
}

fn load_shipped_route_meta() -> Vec<RouteMeta> {
    SHIPPED_ROUTES
        .iter()
        .map(|(file, text)| {
            let rel_path = format!(r"routes\{file}");
            match FlightRoute::parse(text) {
                Ok(r) => RouteMeta {
                    rel_path,
                    mode: r.mode_name().to_owned(),
                    duration_s: r.duration_s,
                    speed_kmh: r.speed_kmh,
                    weather: r.weather,
                    time_of_day: r.time_of_day,
                },
                Err(_) => RouteMeta {
                    rel_path,
                    mode: "route".to_owned(),
                    duration_s: 0.0,
                    speed_kmh: 0.0,
                    weather: None,
                    time_of_day: None,
                },
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QueueStatus {
    Pending,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl QueueStatus {
    fn label(self) -> &'static str {
        match self {
            Self::Pending => "Pending",
            Self::Running => "Running",
            Self::Done => "Done",
            Self::Failed => "Failed",
            Self::Cancelled => "Cancelled",
        }
    }

}

#[derive(Clone, Debug)]
struct QueueJob {
    id: u64,
    profile: PortProfile,
    settings: RunSettings,
    status: QueueStatus,
    note: String,
}

impl QueueJob {
    fn route_stem(&self) -> String {
        Path::new(self.settings.route.trim())
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&self.settings.route)
            .to_owned()
    }
}

/// Live host background-load sampler running in a dedicated 1 Hz thread.
/// Automatically pauses PDH queries while a benchmark series is running so
/// `VIrage-App.exe` never adds background sampler noise to measured runs.
struct LiveIdleMonitor {
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    latest: Arc<Mutex<Option<Result<IdleReading, String>>>>,
    join: Option<thread::JoinHandle<()>>,
}

impl LiveIdleMonitor {
    fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let latest = Arc::new(Mutex::new(None));
        let stop_bg = Arc::clone(&stop);
        let paused_bg = Arc::clone(&paused);
        let latest_bg = Arc::clone(&latest);
        let join = thread::spawn(move || {
            let mut sampler = HostSampler::new(Vec::new(), Vec::new());
            while !stop_bg.load(Ordering::Relaxed) {
                if paused_bg.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(200));
                    continue;
                }
                for _ in 0..10 {
                    if stop_bg.load(Ordering::Relaxed) || paused_bg.load(Ordering::Relaxed) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
                if stop_bg.load(Ordering::Relaxed) || paused_bg.load(Ordering::Relaxed) {
                    continue;
                }
                let reading = sampler.sample().map(IdleReading::from);
                if let Ok(mut guard) = latest_bg.lock() {
                    *guard = Some(reading);
                }
            }
        });
        Self {
            stop,
            paused,
            latest,
            join: Some(join),
        }
    }

    fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    fn clear_latest(&self) {
        if let Ok(mut guard) = self.latest.lock() {
            *guard = None;
        }
    }

    fn latest(&self) -> Option<Result<IdleReading, String>> {
        self.latest.lock().ok().and_then(|g| g.clone())
    }
}

impl Drop for LiveIdleMonitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.join.take() {
            let _ = h.join();
        }
    }
}

type PendingResult<T> = Arc<Mutex<Option<T>>>;
type VerifyOutcome = (String, Result<(String, bool), String>);

#[derive(Clone, Debug)]
struct MatrixRow {
    label: &'static str,
    cells: Vec<String>,
    delta_text: String,
}

#[derive(Clone, Debug)]
struct CachedCsvMatrix {
    headers: Vec<String>,
    has_ab: bool,
    rows: Vec<MatrixRow>,
}

#[derive(Clone, Debug, PartialEq)]
struct PlanCacheKey {
    profile: Option<PortProfile>,
    settings: RunSettings,
    results_root: String,
}

struct CompanionApp {
    config_path: PathBuf,
    config: GuiConfig,
    picker: PathPicker,
    applied_dark_mode: Option<bool>,
    window_fitted_to_screen: bool,
    tab: Tab,
    route_meta: Vec<RouteMeta>,
    source_asi_path: String,
    cached_source_asi_exists: bool,
    licenses_path: Option<PathBuf>,
    status_line: String,
    status_is_error: bool,
    install_log: Vec<String>,
    runner: Option<SeriesRunner>,
    runner_was_active: bool,
    // Sequential unattended benchmark queue
    queue: Vec<QueueJob>,
    next_queue_id: u64,
    active_queue_job_id: Option<u64>,
    queue_running: bool,
    queue_waiting_idle: bool,
    // Live host telemetry
    idle_monitor: LiveIdleMonitor,
    // Results & A/B compare
    results: Vec<SeriesRow>,
    external_folder_input: String,
    verify_detail_title: String,
    verify_detail_text: String,
    verify_detail_ok: Option<bool>,
    last_report_path: Option<PathBuf>,
    dirty: bool,
    // Cached Tab 1 filesystem checks (invalidated only on path edit / install / uninstall).
    cached_target_key: (String, String),
    cached_target_safety: Result<(), String>,
    cached_backups: Vec<PathBuf>,
    cached_target_asi_installed: bool,
    cached_target_dirty: bool,
    // Cached Tab 2 Launch Plan preview (zero per-frame filesystem stat / plan rebuild).
    cached_plan_key: Option<PlanCacheKey>,
    cached_plan_steps: Result<Vec<String>, String>,
    // Cached Tab 3 A/B comparison preview & CSV matrix (invalidated on selection / scan change).
    cached_comparison: Option<ComparisonPreview>,
    cached_csv_matrix: Option<CachedCsvMatrix>,
    comparison_dirty: bool,
    // Non-blocking background tasks so heavy I/O never stalls the UI thread.
    pending_scan: Option<PendingResult<library::Library>>,
    workspace: Workspace,
    pending_report: Option<PendingResult<Result<ReportOutcome, String>>>,
    pending_verify: Option<PendingResult<VerifyOutcome>>,
    // Close confirmation modal when a benchmark series or queue is running.
    confirm_close_modal: bool,
    allow_close_while_running: bool,
}

impl CompanionApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Result<Self, String> {
        let sys_root = system_root_dir();
        install_system_fonts(&cc.egui_ctx, &sys_root)?;
        Self::load_workspace(&cc.egui_ctx, GuiConfig::default_path())
    }
    fn load_workspace(ctx: &egui::Context, config_path: PathBuf) -> Result<Self, String> {
        let (config, load_warn) = GuiConfig::load(&config_path);
        apply_theme(ctx, config.dark_mode);

        let runner_dir = config_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let source_asi_path = find_source_asi(runner_dir)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let cached_source_asi_exists =
            !source_asi_path.is_empty() && Path::new(&source_asi_path).is_file();

        let licenses_candidate = runner_dir.join("THIRD_PARTY_LICENSES.txt");
        let licenses_path = licenses_candidate.is_file().then_some(licenses_candidate);

        let (status_line, status_is_error) = match load_warn {
            Some(w) => {
                let is_err = !w.starts_with("loaded legacy ");
                (w, is_err)
            }
            None => (
                format!(
                    "Ready · {} ({} profile{})",
                    config_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(crate::app_state::GUI_CONFIG_FILENAME),
                    config.profiles.len(),
                    if config.profiles.len() == 1 { "" } else { "s" },
                ),
                false,
            ),
        };

        let applied_dark = config.dark_mode;
        let mut app = Self {
            config_path,
            config,
            applied_dark_mode: Some(applied_dark),
            window_fitted_to_screen: false,
            tab: Tab::Benchmark,
            route_meta: load_shipped_route_meta(),
            source_asi_path,
            cached_source_asi_exists,
            licenses_path,
            status_line,
            status_is_error,
            install_log: Vec::new(),
            runner: None,
            runner_was_active: false,
            queue: Vec::new(),
            next_queue_id: 1,
            active_queue_job_id: None,
            queue_running: false,
            queue_waiting_idle: false,
            idle_monitor: LiveIdleMonitor::start(),
            results: Vec::new(),
            external_folder_input: String::new(),
            verify_detail_title: String::new(),
            verify_detail_text: String::new(),
            verify_detail_ok: None,
            last_report_path: None,
            dirty: false,
            cached_target_key: (String::new(), String::new()),
            cached_target_safety: Err("mods folder path is empty".to_owned()),
            cached_backups: Vec::new(),
            cached_target_asi_installed: false,
            cached_target_dirty: true,
            cached_plan_key: None,
            cached_plan_steps: Err("no profile selected".to_owned()),
            cached_comparison: None,
            cached_csv_matrix: None,
            comparison_dirty: false,
            pending_scan: None,
            workspace: Workspace::default(),
            pending_report: None,
            pending_verify: None,
            picker: PathPicker::default(),
            confirm_close_modal: false,
            allow_close_while_running: false,
        };
        app.workspace.builds.insert(app.config.selected_profile);
        app.start_results_scan();
        Ok(app)
    }

    fn set_ok(&mut self, msg: impl Into<String>) {
        self.status_line = msg.into();
        self.status_is_error = false;
        self.workspace.toast = Some(std::time::Instant::now());
    }

    fn set_err(&mut self, msg: impl Into<String>) {
        self.status_line = msg.into();
        self.status_is_error = true;
    }

    fn open_link(&mut self, url: &str) {
        if let Err(e) = open_external_https(url) {
            self.set_err(e);
        }
    }

    fn start_results_scan(&mut self) {
        if self.pending_scan.is_some()
            || self.queue_running
            || self.runner.as_ref().is_some_and(SeriesRunner::is_running)
        {
            self.workspace.rescan = true;
            return;
        }
        self.workspace.rescan = false;
        let cfg = self.config.clone();
        let added = self.workspace.external.clone();
        let slot = Arc::new(Mutex::new(None));
        let bg = Arc::clone(&slot);
        thread::spawn(move || {
            let lib = library::discover(&cfg, &added);
            if let Ok(mut guard) = bg.lock() {
                *guard = Some(lib);
            }
        });
        self.pending_scan = Some(slot);
    }

    fn poll_background_tasks(&mut self) {
        let ready = self
            .pending_scan
            .as_ref()
            .and_then(|s| s.lock().ok()?.take());
        if let Some(mut lib) = ready {
            self.pending_scan = None;
            let selected: std::collections::BTreeSet<_> = self
                .results
                .iter()
                .filter(|r| r.selected)
                .map(|r| r.dir.clone())
                .collect();
            for row in &mut lib.rows {
                row.selected = selected.contains(&row.dir);
            }
            if let Some(reference) = self.results.iter().find(|r|r.selected) {
                lib.rows.sort_by_key(|r| r.dir!=reference.dir);
            }
            self.results = std::mem::take(&mut lib.rows);
            self.workspace.lib = lib;
            self.comparison_dirty = true;
        }
        // Avoid verifying all stored CSV files between queued measurements.
        if self.workspace.rescan
            && self.pending_scan.is_none()
            && !self.queue_running
            && !self.runner.as_ref().is_some_and(SeriesRunner::is_running)
        {
            self.start_results_scan();
        }
        let report_ready = self
            .pending_report
            .as_ref()
            .and_then(|slot| slot.lock().ok()?.take());
        if let Some(outcome) = report_ready {
            self.pending_report = None;
            match outcome {
                Ok(outcome) => {
                    self.last_report_path = Some(outcome.out_path.clone());
                    self.start_results_scan();
                    let msg = format!(
                        "Report ready: {} ({}/{} verified, {} series issue(s))",
                        outcome.out_path.display(),
                        outcome.passed,
                        outcome.total,
                        outcome.problems
                    );
                    if let Err(e) = open_file_default(&outcome.out_path) {
                        self.set_err(format!("{msg}; could not open browser: {e}"));
                    } else {
                        self.set_ok(msg);
                    }
                }
                Err(e) => self.set_err(e),
            }
        }

        let verify_ready = self
            .pending_verify
            .as_ref()
            .and_then(|slot| slot.lock().ok()?.take());
        if let Some((title, res)) = verify_ready {
            self.pending_verify = None;
            match res {
                Ok((text, ok)) => {
                    self.verify_detail_title = title.clone();
                    self.verify_detail_text = text;
                    self.verify_detail_ok = Some(ok);
                    if ok {
                        self.set_ok(format!("Verification PASSED: {title}"));
                    } else {
                        self.set_err(format!("Verification FAILED: {title}"));
                    }
                }
                Err(e) => self.set_err(e),
            }
        }
    }

    fn refresh_target_cache_if_needed(&mut self, mods_str: &str, game_str: &str) {
        let key = (mods_str.trim().to_owned(), game_str.trim().to_owned());
        if !self.cached_target_dirty && self.cached_target_key == key {
            return;
        }
        let mods_path = PathBuf::from(&key.0);
        let game_opt = (!key.1.is_empty()).then(|| PathBuf::from(&key.1));
        self.cached_target_safety = check_target_safe(&mods_path, game_opt.as_deref());
        self.cached_backups = if mods_path.is_dir() {
            list_ini_backups(&mods_path)
        } else {
            Vec::new()
        };
        self.cached_target_asi_installed =
            mods_path.is_dir() && mods_path.join(crate::installer::ASI_NAME).is_file();
        self.cached_target_key = key;
        self.cached_target_dirty = false;
    }

    fn install_active_profile(&mut self, mods_path: &Path, game_opt: Option<&Path>) {
        let src = PathBuf::from(self.source_asi_path.trim());
        let ini_cfg = self.config.settings.to_config();
        let tag = Self::timestamp_slug();
        match install_mod(&src, mods_path, game_opt, &ini_cfg, &tag) {
            Ok(rep) => {
                let bak_note = rep.backup_path.as_ref().map_or_else(
                    || "no new backup needed".to_owned(),
                    |b| format!("backed up prior INI to {}", b.display()),
                );
                let moved = if rep.removed_legacy.is_empty() {
                    String::new()
                } else {
                    format!(
                        ", moved over the old install: removed {}",
                        rep.removed_legacy
                            .iter()
                            .filter_map(|p| p.file_name())
                            .map(|n| n.to_string_lossy())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                };
                let line = format!(
                    "Installed {} ({} routes, sha256 {}..., {bak_note}{moved})",
                    rep.asi_path.display(),
                    rep.routes_written,
                    &rep.asi_sha256[..12]
                );
                self.install_log.push(line.clone());
                self.set_ok(line);
            }
            Err(e) => {
                self.install_log.push(format!("INSTALL ERROR: {e}"));
                self.set_err(e);
            }
        }
        self.cached_target_dirty = true;
    }

    fn uninstall_active_profile(&mut self, mods_path: &Path, game_opt: Option<&Path>) {
        match uninstall_mod(mods_path, game_opt, true) {
            Ok(rep) => {
                let msg = format!(
                    "Uninstalled: asi_removed={}, routes_removed={}, routes_preserved={}, ini_restored={}, ini_removed={}, ini_preserved={}",
                    rep.removed_asi,
                    rep.removed_routes,
                    rep.preserved_modified_routes,
                    rep.restored_backup.is_some(),
                    rep.removed_ini,
                    rep.preserved_modified_ini
                );
                self.install_log.push(msg.clone());
                self.set_ok(msg);
            }
            Err(e) => {
                self.install_log.push(format!("UNINSTALL ERROR: {e}"));
                self.set_err(e);
            }
        }
        self.cached_target_dirty = true;
    }

    fn start_report_for_dirs(&mut self, dirs: Vec<PathBuf>) {
        if dirs.is_empty() || self.pending_report.is_some() {
            return;
        }
        let out = if dirs.len() == 1 {
            dirs[0].join("report.html")
        } else {
            let primary = self.config.effective_results_root();
            let root = if primary.is_dir() {
                primary
            } else {
                dirs[0].clone()
            };
            root.join(format!(
                "ab_report_{}_{}.html",
                Self::timestamp_slug(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .subsec_nanos()
            ))
        };
        match verified_local_path(&out) {
            Ok(safe_out) => {
                let slot: PendingResult<Result<ReportOutcome, String>> = Arc::new(Mutex::new(None));
                let slot_bg = Arc::clone(&slot);
                thread::spawn(move || {
                    let res = if safe_out.symlink_metadata().is_ok()
                        && library::Saved::from_path(safe_out.clone(), "").is_none()
                    {
                        Err("A different file already uses this report name. Keep it safe by renaming it before exporting.".into())
                    } else {
                        generate_report_for_folders(&dirs, &safe_out)
                    };
                    if let Ok(mut guard) = slot_bg.lock() {
                        *guard = Some(res);
                    }
                });
                self.pending_report = Some(slot);
                self.set_ok("Building report.html in background...");
            }
            Err(e) => self.set_err(e),
        }
    }

    fn start_single_benchmark_series(&mut self, host_is_busy: bool, idle_waiting: bool) {
        if self.config.idle_limits.block_launch_when_busy && host_is_busy {
            if idle_waiting {
                self.set_err("Launch blocked: waiting for initial host idle counter sample");
            } else {
                self.set_err("Launch blocked: host background load exceeds idle thresholds");
            }
        } else if let Some(profile) = self.config.active_profile().cloned() {
            let settings = self.config.settings.clone();
            if let Err(e) = self.launch_job(&profile, &settings, None) {
                self.set_err(e);
            }
        }
    }

    fn cancel_active_run_or_queue(&mut self, is_running: bool) {
        if self.queue_waiting_idle && !is_running {
            self.queue_waiting_idle = false;
            self.queue_running = false;
            self.set_err("Queue stopped (cancelled while waiting for host idle)");
        } else {
            if let Some(r) = &self.runner {
                r.request_cancel();
            } else {
                self.queue_running = false;
            }
            self.set_err("Cancellation requested...");
        }
    }

    fn timestamp_slug() -> String {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        utc_iso8601(secs).replace(':', "-")
    }

    fn sanitize_slug(raw: &str) -> String {
        let s: String = raw
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let trimmed = s.trim_matches('_');
        if trimmed.is_empty() {
            "run".to_owned()
        } else {
            trimmed.chars().take(32).collect()
        }
    }

    /// Recheck the executable on path edits and again at launch in case it moved.
    fn preview_dir_for(&self, profile: &PortProfile) -> Result<PathBuf, String> {
        check_port_file(&profile.port_exe)?;
        let root = self.config.effective_results_root_for(Some(profile));
        let abs_root = std::path::absolute(&root)
            .map_err(|e| format!("cannot resolve results folder {}: {e}", root.display()))?;
        Ok(abs_root.join("__preview__"))
    }

    fn refresh_plan_cache_if_needed(&mut self) {
        let key = PlanCacheKey {
            profile: self.config.active_profile().map(|p| self.config.with_game(p)),
            settings: self.config.settings.clone(),
            results_root: self.config.results_root.clone(),
        };
        if self.cached_plan_key.as_ref() == Some(&key) {
            return;
        }
        self.cached_plan_steps = match &key.profile {
            Some(profile) => self
                .preview_dir_for(profile)
                .and_then(|dir| build_launch_plan(profile, &key.settings, &dir))
                .map(|steps| steps.into_iter().map(|s| s.label).collect()),
            None => Err("no active profile selected".to_owned()),
        };
        self.cached_plan_key = Some(key);
    }

    fn make_series_dir_for(
        &self,
        profile: &PortProfile,
        settings: &RunSettings,
    ) -> Result<PathBuf, String> {
        let root = self.config.effective_results_root_for(Some(profile));
        let abs_root = std::path::absolute(&root)
            .map_err(|e| format!("cannot resolve results folder {}: {e}", root.display()))?;
        let profile_slug = Self::sanitize_slug(&profile.name);
        let route_stem = Path::new(settings.route.trim())
            .file_stem()
            .and_then(|s| s.to_str())
            .map_or_else(|| "route".to_owned(), Self::sanitize_slug);
        let base_slug = format!("{}_{}_{}", Self::timestamp_slug(), profile_slug, route_stem);
        let first = abs_root.join(&base_slug);
        if !first.exists() {
            return Ok(first);
        }
        for n in 2..=999u32 {
            let candidate = abs_root.join(format!("{base_slug}-{n}"));
            if !candidate.exists() {
                return Ok(candidate);
            }
        }
        Err(format!(
            "cannot pick a unique series folder name under {}",
            abs_root.display()
        ))
    }

    fn idle_args(&self) -> CheckIdleArgs {
        CheckIdleArgs {
            max_cpu_pct: self.config.idle_limits.max_cpu_pct,
            max_gpu_pct: self.config.idle_limits.max_gpu_pct,
            max_vram_mib: self.config.idle_limits.max_vram_mib,
            min_ram_mib: self.config.idle_limits.min_ram_mib,
            ..CheckIdleArgs::default()
        }
    }

    fn enqueue_current(&mut self) {
        let Some(profile) = self.config.active_profile().cloned() else {
            self.set_err("No active profile selected");
            return;
        };
        let settings = self.config.settings.clone();
        let profile = self.config.with_game(&profile);
        // Reject a missing port before adding a job to the queue.
        let preview_dir = match self.preview_dir_for(&profile) {
            Ok(d) => d,
            Err(e) => {
                self.set_err(format!("Cannot queue job: {e}"));
                return;
            }
        };
        if let Err(e) = build_launch_plan(&profile, &settings, &preview_dir) {
            self.set_err(format!("Cannot queue job: {e}"));
            return;
        }
        let id = self.next_queue_id;
        self.next_queue_id += 1;
        let job = QueueJob {
            id,
            profile,
            settings,
            status: QueueStatus::Pending,
            note: String::new(),
        };
        let summary = format!(
            "Queued #{id}: {} · {} ({}x)",
            job.profile.name,
            job.route_stem(),
            job.settings.measured_runs
        );
        self.queue.push(job);
        self.set_ok(summary);
    }

    fn launch_job(
        &mut self,
        profile: &PortProfile,
        settings: &RunSettings,
        job_id: Option<u64>,
    ) -> Result<(), String> {
        let profile = &self.config.with_game(profile);
        check_port_file(&profile.port_exe)?;
        let dir = self.make_series_dir_for(profile, settings)?;
        let steps = build_launch_plan(profile, settings, &dir)?;
        let count = steps.len();
        let pause = settings.between_runs_pause_s;
        self.idle_monitor.set_paused(true);
        self.runner = Some(SeriesRunner::start(steps, dir.clone(), pause));
        self.runner_was_active = true;
        self.active_queue_job_id = job_id;
        if let Some(qid) = job_id
            && let Some(job) = self.queue.iter_mut().find(|j| j.id == qid)
        {
            job.status = QueueStatus::Running;
            job.note = format!(
                "-> {}",
                dir.file_name().and_then(|n| n.to_str()).unwrap_or("series")
            );
        }
        self.set_ok(format!(
            "Running {} ({count}-step series -> {})",
            profile.name,
            dir.display()
        ));
        Ok(())
    }

    fn start_next_queued_job(&mut self) {
        let mut last_err: Option<String> = None;
        loop {
            let next = self
                .queue
                .iter()
                .find(|j| j.status == QueueStatus::Pending)
                .map(|j| (j.id, j.profile.clone(), j.settings.clone()));
            let Some((id, profile, settings)) = next else {
                self.queue_running = false;
                self.queue_waiting_idle = false;
                self.active_queue_job_id = None;
                let done = self
                    .queue
                    .iter()
                    .filter(|j| j.status == QueueStatus::Done)
                    .count();
                let failed = self
                    .queue
                    .iter()
                    .filter(|j| j.status == QueueStatus::Failed)
                    .count();
                if failed > 0 {
                    let detail = last_err.map(|e| format!(" ({e})")).unwrap_or_default();
                    self.set_err(format!(
                        "Queue finished: {done} done, {failed} failed{detail}"
                    ));
                } else {
                    self.set_ok(format!("Queue completed: {done} done, 0 failed"));
                }
                return;
            };
            match self.launch_job(&profile, &settings, Some(id)) {
                Ok(()) => return,
                Err(e) => {
                    if let Some(job) = self.queue.iter_mut().find(|j| j.id == id) {
                        job.status = QueueStatus::Failed;
                        job.note = e.clone();
                    }
                    last_err = Some(format!("job #{id}: {e}"));
                }
            }
        }
    }

    fn handle_runner_completion(&mut self) {
        let snap = self.runner.as_ref().map(SeriesRunner::snapshot);
        let was_cancelled = snap.as_ref().is_some_and(|s| s.cancelled);
        let finished_ok = snap.as_ref().and_then(|s| s.finished_ok).unwrap_or(false);

        if let Some(qid) = self.active_queue_job_id.take()
            && let Some(job) = self.queue.iter_mut().find(|j| j.id == qid)
        {
            if was_cancelled {
                job.status = QueueStatus::Cancelled;
                job.note = "Cancelled by user".to_owned();
            } else if finished_ok {
                job.status = QueueStatus::Done;
                job.note = snap
                    .as_ref()
                    .and_then(|s| s.screenshot_warning.clone())
                    .unwrap_or_else(|| "Completed OK".to_owned());
            } else {
                job.status = QueueStatus::Failed;
                job.note = "Finished with errors".to_owned();
            }
        }

        self.start_results_scan();

        if self.queue_running {
            if was_cancelled {
                self.queue_running = false;
                self.queue_waiting_idle = false;
                self.set_err("Queue stopped (cancelled by user)");
            } else if self.config.idle_limits.block_launch_when_busy
                && self.queue.iter().any(|j| j.status == QueueStatus::Pending)
            {
                // Re-verify host idle before starting the next queued job.
                self.idle_monitor.clear_latest();
                self.idle_monitor.set_paused(false);
                self.queue_waiting_idle = true;
                self.set_ok("Waiting for host to settle idle before starting next queued job...");
            } else {
                self.start_next_queued_job();
            }
        }
    }

}

impl eframe::App for CompanionApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // Ensure chosen Dark/Light palette stays locked even if OS theme changes.
        if self.applied_dark_mode != Some(self.config.dark_mode) {
            apply_theme(ctx, self.config.dark_mode);
            self.applied_dark_mode = Some(self.config.dark_mode);
        }

        // Adapt initial window size dynamically to the active monitor's native
        // logical resolution once `eframe` reports `monitor_size` (only `InnerSize`,
        // never overriding `OuterPosition` so multi-monitor setups stay on the
        // launch display instead of jumping to Monitor 0).
        if !self.window_fitted_to_screen
            && let Some(mon) = ctx.input(|i| i.viewport().monitor_size)
            && mon.x > 0.0
            && mon.y > 0.0
        {
            let size = compute_adaptive_window_size(mon);
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
            self.window_fitted_to_screen = true;
        }

        self.poll_background_tasks();
        self.picker.poll(&self.config);

        let mut is_running = self.runner.as_ref().is_some_and(SeriesRunner::is_running);

        // Handle run completion & unattended queue progression.
        if self.runner_was_active && !is_running {
            self.runner_was_active = false;
            self.handle_runner_completion();
            is_running = self.runner.as_ref().is_some_and(SeriesRunner::is_running);
            if !is_running && !self.queue_running && !self.queue_waiting_idle {
                self.confirm_close_modal = false;
            }
        }

        // If waiting between queued jobs for host idle, check the latest fresh counter reading.
        if self.queue_waiting_idle && !is_running {
            let idle_args = self.idle_args();
            if let Some(Ok(sample)) = self.idle_monitor.latest() {
                let (idle, _) = evaluate_idle(&sample, &idle_args);
                if idle {
                    self.queue_waiting_idle = false;
                    self.start_next_queued_job();
                    is_running = self.runner.as_ref().is_some_and(SeriesRunner::is_running);
                }
            }
        }

        // Pause PDH sampling while a benchmark series is running so we add zero
        // background counter noise to the game's measurement.
        self.idle_monitor.set_paused(is_running);

        // Ask for confirmation before terminating an active benchmark series or queue on `[X]`.
        let any_active = is_running || self.queue_running || self.queue_waiting_idle;
        if ctx.input(|i| i.viewport().close_requested())
            && any_active
            && !self.allow_close_while_running
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_close_modal = true;
        }

        // Fast poll while background UI tasks finish; slow 0.5 Hz cadence while
        // the game is actively benchmarking to keep OpenGL submissions minimal.
        let bg_task_active = self.pending_scan.is_some()
            || self.pending_report.is_some()
            || self.pending_verify.is_some();
        let repaint_interval = if bg_task_active {
            Duration::from_millis(100)
        } else if is_running {
            Duration::from_millis(2000)
        } else {
            Duration::from_millis(500)
        };
        ctx.request_repaint_after(repaint_interval);

        let p = Palette::for_mode(self.config.dark_mode);
        self.draw_workspace(ctx, &p);

        self.picker.finish_frame(ctx, frame, &self.config);

        // Re-sync PDH pause immediately if a UI click launched a benchmark on this frame.
        let running_after_ui = self.runner.as_ref().is_some_and(SeriesRunner::is_running);
        self.idle_monitor.set_paused(running_after_ui);

        if self.confirm_close_modal {
            let (mut stay, mut leave) = (false, false);
            let away = kit::dialog(ctx, &p, "close_while_testing", 440., |ui| {
                kit::head(ui, &p, "Stop the test and close?", 18.);
                kit::body(ui, &p, "The game closes too, and queued tests do not run. Finished runs are kept.");
                ui.add_space(12.);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    leave = kit::Btn::new("Stop and close", kit::Kind::Raised).show(ui, &p).clicked();
                    stay = kit::Btn::new("Keep testing", kit::Kind::Quiet).show(ui, &p).clicked();
                });
            });
            if leave {
                self.queue_running = false;
                self.queue_waiting_idle = false;
                if let Some(r) = &self.runner {
                    r.request_cancel();
                }
                self.allow_close_while_running = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            if stay || leave || away {
                self.confirm_close_modal = false;
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.dirty {
            let _ = self.config.save(&self.config_path);
        }
    }
}

/// A vertical list that shows up to `height` points before it scrolls.
///
/// `two_col_responsive` starts its columns with a height of 0. A `ScrollArea`
/// with no height left falls back to egui's minimum of 64 points, however tall
/// the window is, so the minimum is set to `height` too. A shorter list still
/// shrinks to its content.
fn list_scroll(salt: &str, height: f32) -> egui::ScrollArea {
    egui::ScrollArea::vertical()
        .id_salt(salt)
        .max_height(height)
        .min_scrolled_height(height)
}

/// Computes the Excel/CSV comparison matrix from discovered series rows (cached
/// in `CompanionApp` and recomputed only when results or selection change).
fn build_csv_matrix(results: &[SeriesRow], lib: &library::Library) -> Option<CachedCsvMatrix> {
    let picked_indices: Vec<usize> = {
        let sel: Vec<usize> = results
            .iter()
            .enumerate()
            .filter(|(_, r)| r.selected)
            .map(|(i, _)| i)
            .collect();
        if sel.is_empty() {
            (0..results.len().min(virage_model::html::MAX_GROUPS)).collect()
        } else {
            sel
        }
    };
    if picked_indices.is_empty() || picked_indices.len() > virage_model::html::MAX_GROUPS {
        return None;
    }

    let rows: Vec<&SeriesRow> = picked_indices.iter().map(|&i| &results[i]).collect();
    let has_ab = rows.len() >= 2;
    let letters = virage_model::html::LETTERS;

    let mean_doc_metric = |row: &SeriesRow, key: &str| -> Option<f64> {
        let mut sum = 0.0;
        let mut n = 0usize;
        for (_, doc) in &row.valid_docs {
            if let Some(v) = doc.get(key).and_then(serde_json::Value::as_f64)
                && v.is_finite()
            {
                sum += v;
                n += 1;
            }
        }
        (n > 0).then(|| sum / (n as f64))
    };

    let fmt_opt = |v: Option<f64>, decimals: usize, unit: &str| -> String {
        match v {
            Some(x) => {
                if unit.is_empty() {
                    format!("{x:.decimals$}")
                } else {
                    format!("{x:.decimals$} {unit}")
                }
            }
            None => "—".to_owned(),
        }
    };

    let make_num_row = |label: &'static str,
                        vals: Vec<Option<f64>>,
                        decimals: usize,
                        unit: &str,
                        higher_is_better: bool|
     -> MatrixRow {
        let cells = vals.iter().map(|&v| fmt_opt(v, decimals, unit)).collect();
        let delta_text = if has_ab {
            format_metric_delta(vals[0], vals[1], decimals, higher_is_better).0
        } else {
            String::new()
        };
        MatrixRow {
            label,
            cells,
            delta_text,
        }
    };

    let make_text_row = |label: &'static str, cells: Vec<String>| -> MatrixRow {
        let delta_text = if has_ab {
            if cells[0] == cells[1] {
                "same".to_owned()
            } else {
                "differs".to_owned()
            }
        } else {
            String::new()
        };
        MatrixRow {
            label,
            cells,
            delta_text,
        }
    };

    let matrix = vec![
        make_text_row("Route", rows.iter().map(|r| r.route.clone()).collect()),
        make_text_row(
            "Valid / Measured",
            rows.iter()
                .map(|r| {
                    let pre = if r.has_prewarm { " + prewarm" } else { "" };
                    format!("{}/{}{pre}", r.valid_runs, r.measured_runs)
                })
                .collect(),
        ),
        make_num_row(
            "Average FPS",
            rows.iter().map(|r| r.avg_fps).collect(),
            1,
            "FPS",
            true,
        ),
        make_num_row(
            "1% Low FPS",
            rows.iter().map(|r| r.low_1pct_fps).collect(),
            1,
            "FPS",
            true,
        ),
        make_num_row(
            "0.1% Low FPS",
            rows.iter()
                .map(|r| mean_doc_metric(r, "low_0_1pct_avg_fps"))
                .collect(),
            1,
            "FPS",
            true,
        ),
        make_num_row(
            "P50 Frame Time",
            rows.iter().map(|r| mean_doc_metric(r, "p50_ms")).collect(),
            2,
            "ms",
            false,
        ),
        make_num_row(
            "P95 Frame Time",
            rows.iter().map(|r| mean_doc_metric(r, "p95_ms")).collect(),
            2,
            "ms",
            false,
        ),
        make_num_row(
            "P99 Frame Time",
            rows.iter().map(|r| r.p99_ms).collect(),
            2,
            "ms",
            false,
        ),
        make_num_row(
            "Worst Frame",
            rows.iter()
                .map(|r| mean_doc_metric(r, "worst_ms"))
                .collect(),
            2,
            "ms",
            false,
        ),
        make_num_row(
            "Stutter Share",
            rows.iter()
                .map(|r| mean_doc_metric(r, "stutter_pct"))
                .collect(),
            2,
            "%",
            false,
        ),
        make_num_row(
            "Hitches (>50 ms)",
            rows.iter()
                .map(|r| mean_doc_metric(r, "hitches_50ms"))
                .collect(),
            1,
            "",
            false,
        ),
        make_num_row(
            "VRAM Peak",
            rows.iter()
                .map(|r| mean_doc_metric(r, "vram_peak_mb"))
                .collect(),
            0,
            "MB",
            false,
        ),
        make_num_row(
            "Process RAM Peak",
            rows.iter()
                .map(|r| mean_doc_metric(r, "process_ram_peak_mb"))
                .collect(),
            0,
            "MB",
            false,
        ),
        make_text_row(
            "Settings Seal",
            rows.iter().map(|r| r.seal.clone()).collect(),
        ),
        make_text_row(
            "Upscaler DLLs",
            rows.iter().map(|r| r.upscalers.clone()).collect(),
        ),
        make_text_row(
            "Story Intro",
            rows.iter().map(|r| r.story_intro.clone()).collect(),
        ),
        make_text_row(
            "Verification",
            rows.iter()
                .map(|r| {
                    if r.all_passed {
                        format!("PASS {}/{}", r.verified_runs, r.total_runs)
                    } else {
                        format!("FAIL {}/{}", r.verified_runs, r.total_runs)
                    }
                })
                .collect(),
        ),
    ];

    let headers: Vec<String> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let id = char::from(letters[i]);
            match lib.info.get(&r.dir) {
                Some(e) if e.build != r.name => format!("{id}: {} · {}", e.build, r.name),
                _ => format!("{id}: {}", r.name),
            }
        })
        .collect();

    Some(CachedCsvMatrix {
        headers,
        has_ab,
        rows: matrix,
    })
}

/// Formats the delta between baseline `a` and comparison `b`, explicitly
/// handling `a == 0.0` (e.g. `0` hitches / `0%` stutter) so regressions from a
/// clean zero baseline are highlighted clearly instead of hidden as `"—"`.
pub(crate) fn format_metric_delta(
    a_opt: Option<f64>,
    b_opt: Option<f64>,
    decimals: usize,
    higher_is_better: bool,
) -> (String, Tone) {
    let (Some(a), Some(b)) = (a_opt, b_opt) else {
        return ("—".to_owned(), Tone::Neutral);
    };
    if !a.is_finite() || !b.is_finite() {
        return ("—".to_owned(), Tone::Neutral);
    }
    let diff = b - a;
    if a.abs() <= f64::EPSILON {
        if diff.abs() <= f64::EPSILON {
            return ("0".to_owned(), Tone::Neutral);
        }
        let tone = if (diff > 0.0) == higher_is_better {
            Tone::Success
        } else {
            Tone::Danger
        };
        return (format!("{diff:+.decimals$}"), tone);
    }
    let pct = (diff / a) * 100.0;
    let tone = if pct.abs() < 0.25 {
        Tone::Neutral
    } else if (diff > 0.0) == higher_is_better {
        Tone::Success
    } else {
        Tone::Danger
    };
    (format!("{diff:+.decimals$} ({pct:+.1}%)"), tone)
}

/// Escapes a field according to RFC 4180 CSV rules and neutralizes OWASP
/// spreadsheet formula-injection prefixes (`=`, `+`, `-`, `@`, `\t`, `\r`)
/// unless the entire field is a plain finite numeric literal.
pub(crate) fn csv_escape(field: &str) -> String {
    let is_plain_number = field.parse::<f64>().is_ok_and(f64::is_finite);
    let needs_formula_guard =
        !is_plain_number && field.starts_with(['=', '+', '-', '@', '\t', '\r']);
    let safe = if needs_formula_guard {
        format!("'{field}")
    } else {
        field.to_owned()
    };
    if safe.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
    }
}

/// Computes an initial logical window size tailored to the active monitor's
/// DPI-scaled resolution while respecting `with_min_inner_size([720, 520])`.
pub(crate) fn compute_adaptive_window_size(monitor: Vec2) -> Vec2 {
    let max_w = (monitor.x - 48.0).max(720.0);
    let max_h = (monitor.y - 84.0).max(520.0);
    let target_w = (monitor.x * 0.78).clamp(960.0, 1520.0).min(max_w);
    let target_h = (monitor.y * 0.80).clamp(640.0, 940.0).min(max_h);
    Vec2::new(target_w.round(), target_h.round())
}

fn system_root_dir() -> PathBuf {
    std::env::var_os("SystemRoot")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
}

/// Full path to `%SystemRoot%\explorer.exe` so the current directory is never
/// searched when opening a local report, folder, or allowlisted HTTPS link.
fn system_explorer_exe() -> PathBuf {
    system_root_dir().join("explorer.exe")
}

/// Validates that `url` is an explicitly allowlisted `https://` URL free of
/// control characters, whitespace, or shell metacharacters.
pub(crate) fn validate_external_https_url(url: &str) -> Result<&'static str, String> {
    if !url.starts_with("https://")
        || url.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c, '"' | '\'' | '&' | '|' | '<' | '>' | '`')
        })
    {
        return Err("refused malformed external URL".to_owned());
    }
    ALLOWED_EXTERNAL_URLS
        .iter()
        .copied()
        .find(|&allowed| allowed == url)
        .ok_or_else(|| "refused non-allowlisted external URL".to_owned())
}

/// Opens an explicitly allowlisted external `https://` URL in the user's
/// default browser via `%SystemRoot%\explorer.exe` (only when clicked by the user).
fn open_external_https(url: &str) -> Result<(), String> {
    let safe = validate_external_https_url(url)?;
    Command::new(system_explorer_exe())
        .arg(safe)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot open browser link: {e}"))
}

/// Validates and resolves `path` to an absolute local drive path (refusing
/// UNC network paths, switches starting with `/`, and `..` traversal).
fn verified_local_path(path: &Path) -> Result<PathBuf, String> {
    let abs =
        std::path::absolute(path).map_err(|e| format!("cannot resolve {}: {e}", path.display()))?;
    let s = abs.to_string_lossy();
    local_absolute_dir(&s)
        .ok_or_else(|| format!("refused non-local or unsafe path: {}", abs.display()))
}

/// Opens a generated local `report.html` (or license file) in the system default
/// handler via `%SystemRoot%\explorer.exe` (no `cmd.exe`, no CWD search).
fn open_file_default(path: &Path) -> Result<(), String> {
    let abs = verified_local_path(path)?;
    if !abs.is_file() {
        return Err(format!("file not found: {}", abs.display()));
    }
    Command::new(system_explorer_exe())
        .arg(&abs)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot open {}: {e}", abs.display()))
}

fn open_in_explorer(dir: &Path) -> Result<(), String> {
    let abs = verified_local_path(dir)?;
    if !abs.exists() {
        std::fs::create_dir_all(&abs)
            .map_err(|e| format!("cannot create {}: {e}", abs.display()))?;
    }
    if !abs.is_dir() {
        return Err(format!("not a folder: {}", abs.display()));
    }
    Command::new(system_explorer_exe())
        .arg(&abs)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot open explorer for {}: {e}", abs.display()))
}

/// Launches the native Windows `egui` companion window (defaults to Dark theme
/// and adapts automatically to the monitor's native resolution).
pub fn run_gui() -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("VIrage — Companion Runner")
            .with_inner_size([1240.0, 780.0])
            .with_min_inner_size([720.0, 520.0])
            .with_icon(Arc::new(build_app_icon())),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "VIrage — Companion Runner",
        options,
        Box::new(|cc| Ok(Box::new(CompanionApp::new(cc)?))),
    )
    .map_err(|e| format!("GUI error: {e}"))
}

fn check_port_file(port: &str) -> Result<(), String> {
    let path = Path::new(port.trim());
    if path.is_file() {
        return Ok(());
    }
    let file = path
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or("Port executable");
    Err(format!(
        "{file} was not found. Use Browse to choose the port executable."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_rejects_a_missing_port_before_launch() {
        let exe = std::env::current_exe().unwrap();
        let dir = exe.parent().unwrap();
        assert!(check_port_file(exe.to_str().unwrap()).is_ok());
        assert!(check_port_file(dir.to_str().unwrap()).is_err());
        let err = check_port_file(dir.join("missing-port/larp.exe").to_str().unwrap()).unwrap_err();
        assert!(err.contains("larp.exe") && err.contains("Browse"));
    }

    #[test]
    fn windows_system_fonts_load_into_egui_context() {
        let ctx = egui::Context::default();
        install_system_fonts(&ctx, &system_root_dir())
            .expect("Windows system fonts must load cleanly");
        apply_theme(&ctx, true);
        apply_theme(&ctx, false);
    }

    #[test]
    fn procedural_app_icon_is_valid_rgba() {
        let icon = build_app_icon();
        assert_eq!(icon.width, 32);
        assert_eq!(icon.height, 32);
        assert_eq!(icon.rgba.len(), 32 * 32 * 4);
        assert!(icon.rgba.as_chunks::<4>().0.iter().any(|px| px[3] > 200));
    }

    #[test]
    fn adaptive_window_size_fits_every_common_resolution() {
        for (w, h) in [
            (1024.0, 576.0),
            (1280.0, 720.0),
            (1366.0, 768.0),
            (1920.0, 1080.0),
            (2560.0, 1440.0),
            (3840.0, 2160.0),
        ] {
            let size = compute_adaptive_window_size(Vec2::new(w, h));
            assert!(size.x >= 720.0 && size.y >= 520.0, "{w}x{h} -> {size:?}");
            assert!(size.x <= (w - 48.0).max(720.0), "{w}x{h} -> {size:?}");
            assert!(size.y <= (h - 84.0).max(520.0), "{w}x{h} -> {size:?}");
        }
    }

    #[test]
    fn external_url_allowlist_blocks_untrusted_or_malformed_links() {
        assert_eq!(validate_external_https_url(URL_FLUXER), Ok(URL_FLUXER));
        assert_eq!(
            validate_external_https_url(URL_VIRAGE_REPO),
            Ok(URL_VIRAGE_REPO)
        );
        assert_eq!(
            validate_external_https_url(URL_SCRIPTHOOK_VI),
            Ok("https://hexm.net/")
        );
        assert!(validate_external_https_url("http://fluxer.fixafail.dev/").is_err());
        assert!(validate_external_https_url("https://example.com/").is_err());
        assert!(validate_external_https_url("file:///C:/Windows/win.ini").is_err());
        assert!(validate_external_https_url("https://fluxer.fixafail.dev/ & calc").is_err());
    }

    #[test]
    fn csv_escape_handles_rfc4180_and_all_owasp_formula_prefixes() {
        assert_eq!(csv_escape("142.5 FPS"), "142.5 FPS");
        assert_eq!(csv_escape("-3.5"), "-3.5");
        assert_eq!(csv_escape("a, b"), "\"a, b\"");
        assert_eq!(csv_escape("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_escape("=CMD|' /C calc'!A0"), "'=CMD|' /C calc'!A0");
        assert_eq!(csv_escape("+12.4 (+10.3%)"), "'+12.4 (+10.3%)");
        assert_eq!(csv_escape("-3.2 (-2.1%)"), "'-3.2 (-2.1%)");
        assert_eq!(csv_escape("@SUM(A1:A2)"), "'@SUM(A1:A2)");
        assert_eq!(
            csv_escape("\t=HYPERLINK(\"x\")"),
            "\"'\t=HYPERLINK(\"\"x\"\")\""
        );
        assert!(csv_escape("\r=1+1").starts_with("\"'"));
    }

    #[test]
    fn metric_delta_flags_zero_baseline_regressions() {
        let (txt_reg, tone_reg) = format_metric_delta(Some(0.0), Some(12.0), 1, false);
        assert_eq!(txt_reg, "+12.0");
        assert!(matches!(tone_reg, Tone::Danger));

        let (txt_zero, tone_zero) = format_metric_delta(Some(0.0), Some(0.0), 1, false);
        assert_eq!(txt_zero, "0");
        assert!(matches!(tone_zero, Tone::Neutral));
    }

    #[test]
    fn results_root_per_profile_uses_queued_profile_not_active() {
        let cfg = GuiConfig {
            profiles: vec![
                PortProfile {
                    name: "Port A".to_owned(),
                    mods_dir: r"D:\Ports\A\mods".to_owned(),
                    ..PortProfile::default()
                },
                PortProfile {
                    name: "Port B".to_owned(),
                    mods_dir: r"D:\Ports\B\mods".to_owned(),
                    ..PortProfile::default()
                },
            ],
            selected_profile: 1,
            ..GuiConfig::default()
        };
        let root_a = cfg.effective_results_root_for(Some(&cfg.profiles[0]));
        assert_eq!(root_a, PathBuf::from(r"D:\Ports\A\mods\VIrage\results"));
    }
}
