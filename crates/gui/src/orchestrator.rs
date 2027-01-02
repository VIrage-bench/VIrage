// SPDX-License-Identifier: GPL-3.0-or-later
//! Multi-process series orchestration: builds exact `VIRAGE_*` launch
//! plans for `SameSession`, `RestartAfterPrewarm`, and `FreshProcessPerRun`
//! (ROADMAP F2 / F2b / F3) and executes them on a cancellable background thread.

#![cfg_attr(not(windows), allow(dead_code))]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use virage_model::config::local_absolute_dir;
use virage_model::notices::{Kind, Notice};

use virage_model::shader_heap::HeapState;

use crate::app_state::{LaunchMode, PortProfile, RunMode, RunSettings, sanitize_label};
use crate::exit_help;

pub fn heap_state(path: &Path) -> HeapState {
    #[cfg(windows)]
    {
        virage_sys::shader_heap::shader_heap_state(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        HeapState::Unavailable
    }
}

/// The program whose driver profile counts for a build: the selected `.exe`,
/// or the one port program a start script names. `None` if a script names
/// none or several.
pub fn heap_program(path: &Path) -> Option<PathBuf> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    if !matches!(ext.as_str(), "bat" | "cmd") {
        return Some(path.to_owned());
    }
    if std::fs::metadata(path).ok()?.len() > 256 * 1024 {
        return None;
    }
    let script = std::fs::read(path).ok()?;
    let mut programs = virage_model::shader_heap::script_programs(
        &String::from_utf8_lossy(&script),
        path.parent()?,
    );
    programs.retain(|p| is_title_runner(p) && p.is_file());
    match programs.as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    }
}

/// One port process invocation inside a benchmark series.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchStep {
    pub label: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub working_dir: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    /// What the log says before the launch, such as other mods of the port.
    pub notes: Vec<String>,
}

/// Splits an extra-arguments string into argv tokens with simple double-quote
/// support (no shell interpolation).
pub fn split_args(cmdline: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut token_started = false;
    for ch in cmdline.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                token_started = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if token_started {
                    out.push(std::mem::take(&mut cur));
                    token_started = false;
                }
            }
            c => {
                cur.push(c);
                token_started = true;
            }
        }
    }
    if in_quotes {
        return Err("unclosed double quote in extra arguments".to_owned());
    }
    if token_started {
        out.push(cur);
    }
    Ok(out)
}

/// The profile's own environment variables: `NAME=value`, separated by spaces,
/// with double quotes around a value that has spaces. VIrage's own variables
/// are refused: the App sets them for every start.
pub fn parse_env(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut out: Vec<(String, String)> = Vec::new();
    for token in split_args(text).map_err(|_| "unclosed double quote in the environment variables".to_owned())? {
        let Some((name, value)) = token.split_once('=') else {
            return Err(format!("environment variable `{token}`: write it as NAME=value"));
        };
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
        if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) || !name.chars().all(plain) {
            return Err(format!("environment variable `{name}`: a name has only letters, digits and _"));
        }
        let upper = name.to_ascii_uppercase();
        if ["VIRAGE_", "BENCHFLIGHT_", "BENCHMARK_"].iter().any(|p| upper.starts_with(p)) {
            return Err(format!("environment variable `{name}`: VIrage-App sets this one itself"));
        }
        // Windows does not tell upper from lower case in these names.
        if out.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
            return Err(format!("environment variable `{name}` is set twice"));
        }
        out.push((name.to_owned(), value.to_owned()));
    }
    Ok(out)
}

/// Ports started as `<port> run <title exe> --execute`, like `virage.exe`
/// starts them (`virage/record.py`, `build_port_command`). Their launchers
/// (`larp-launcher.exe`, `vodka-launcher.exe`, `Coroq.exe`) are started as is.
pub fn is_title_runner(program: &Path) -> bool {
    // The name after the last `/` or `\`, so a Windows path is read the same
    // on every host (`Path::file_stem` does not split at `\` on Linux).
    let text = program.to_string_lossy();
    let name = text
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let stem = name.strip_suffix(".exe").unwrap_or(&name);
    matches!(
        stem,
        "larp" | "minixs" | "vodka" | "victory" | "coroq-engine" | "kelvaroq-engine" | "legend-fac" | "tequila"
    ) || ["larp-", "larp_", "minixs-", "minixs_", "vodka-"]
        .iter()
        .any(|p| stem.starts_with(p) && !stem.contains("launcher"))
}

/// Whether `path` names an existing `.exe` file: the App shows "Ready" only
/// then, not for a folder or any other file.
pub fn is_port_exe(path: &str) -> bool {
    let path = Path::new(path.trim());
    path.is_file()
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
}

/// The title executable in `game_dir`: the one `MicrosoftGame.Config` names,
/// else the only `.exe` in the folder.
pub fn find_title_exe(game_dir: &Path) -> Option<PathBuf> {
    if let Ok(config) = std::fs::read_to_string(game_dir.join("MicrosoftGame.Config"))
        && let Some(name) = config
            .split("<Executable ")
            .nth(1)
            .and_then(|rest| rest.split("Name=\"").nth(1))
            .and_then(|n| n.split('"').next())
            .map(str::trim)
            .filter(|n| !n.is_empty() && !n.contains(['/', '\\']) && !n.contains(".."))
        && game_dir.join(name).is_file()
    {
        return Some(game_dir.join(name));
    }
    let mut exes = std::fs::read_dir(game_dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")));
    let first = exes.next()?;
    exes.next().is_none().then_some(first)
}

/// The port's arguments: the profile's extra arguments, with
/// `run <title exe> --execute` in front for ports that need the title
/// (unless the extra arguments already start with `run` or `play`).
pub fn port_args(profile: &PortProfile, program: &Path) -> Result<Vec<String>, String> {
    let extra = split_args(&profile.extra_args)?;
    if profile.launch_mode!=LaunchMode::Port {
        if matches!(extra.first().map(String::as_str), Some("run" | "play")) || extra.iter().any(|a|a=="--execute"){
            return Err("Remove launcher arguments from the native profile.".into());
        }
        if profile.launch_mode.game_var().is_some() && !Path::new(profile.game_dir.trim()).is_dir() {
            return Err("Choose an existing read-only game folder for this native profile.".into());
        }
        return Ok(extra);
    }
    if !is_title_runner(program)
        || matches!(extra.first().map(String::as_str), Some("run" | "play"))
    {
        return Ok(extra);
    }
    let game_dir = profile.game_dir.trim();
    if game_dir.is_empty() {
        return Err(format!(
            "{} needs the game: set the game folder (it starts `run <game exe> --execute`)",
            program
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        ));
    }
    let title = find_title_exe(Path::new(game_dir)).ok_or_else(|| {
        format!(
            "no game executable found in {game_dir}: put `run <game exe> --execute` in the extra arguments"
        )
    })?;
    let mut args = vec![
        "run".to_owned(),
        title.to_string_lossy().into_owned(),
        "--execute".to_owned(),
    ];
    args.extend(extra);
    Ok(args)
}

/// Builds the ordered list of port launches for `profile` + `settings`,
/// writing all runs into `series_dir`.
///
/// Every generated `env` list is guaranteed to match `Config::apply_env`
/// without warnings.
pub fn build_launch_plan(
    profile: &PortProfile,
    settings: &RunSettings,
    series_dir: &Path,
) -> Result<Vec<LaunchStep>, String> {
    let mut effective = settings.clone();
    effective.apply_preset();
    let settings = &effective;
    // Without a label of its own a profile goes by its name, so every run says
    // which port (build) it was made with.
    let named = PortProfile { label: profile.name.clone(), ..profile.clone() };
    let profile = if sanitize_label(&profile.label).is_empty() { &named } else { profile };

    if profile.port_exe.trim().is_empty() {
        return Err("port executable path is empty".to_owned());
    }
    if !(1..=100).contains(&settings.measured_runs) {
        return Err("measured_runs must be between 1 and 100".to_owned());
    }
    if series_dir.as_os_str().is_empty() || series_dir.to_string_lossy().trim().is_empty() {
        return Err("series output folder is empty".to_owned());
    }
    let route_trimmed = settings.route.trim();
    if route_trimmed.is_empty() || route_trimmed.contains(['\r', '\n']) {
        return Err("route path is empty or contains invalid line breaks".to_owned());
    }
    {
        let mut probe = virage_model::config::Config::default();
        if !probe.apply("route", route_trimmed) {
            return Err(format!(
                "invalid route path '{route_trimmed}': must be a relative path under mods/ without `..`"
            ));
        }
    }
    let series_str = series_dir.to_string_lossy();
    if local_absolute_dir(&series_str).is_none() {
        return Err(
            "series output folder must be a local drive absolute path (e.g. D:\\Results\\s1) without `..` or network paths"
                .to_owned(),
        );
    }
    let program = PathBuf::from(profile.port_exe.trim());
    let extra = port_args(profile, &program)?;
    let own_env = parse_env(&profile.extra_env)?;
    if let Some(key) = profile.launch_mode.game_var()
        && own_env.iter().any(|(n, _)| n.eq_ignore_ascii_case(key))
    {
        return Err(format!("environment variable `{key}`: the launch mode sets it from the game folder"));
    }
    let working_dir = program
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf);

    let effective_label = match (
        sanitize_label(&profile.label),
        sanitize_label(&settings.label),
    ) {
        (p, s) if p.is_empty() => s,
        (p, s) if s.is_empty() => p,
        (p, s) if p == s => p,
        (p, s) => sanitize_label(&format!("{p}-{s}")),
    };

    let pause_s = if settings.between_runs_pause_s.is_finite() {
        settings.between_runs_pause_s.clamp(0.0, 600.0)
    } else {
        5.0
    };
    let max_stream_ms = if settings.max_streaming_pause_ms.is_finite() {
        settings.max_streaming_pause_ms.clamp(0.0, 60_000.0)
    } else {
        2000.0
    };

    let base_env = |runs: u32, warmup: u32, first_index: u32| -> Vec<(String, String)> {
        let mut env = vec![
            ("VIRAGE_AUTO".to_owned(), "1".to_owned()),
            ("VIRAGE_EXIT".to_owned(), "1".to_owned()),
            ("VIRAGE_ROUTE".to_owned(), settings.route.trim().to_owned()),
            ("VIRAGE_PRESET".to_owned(), settings.preset.key().to_owned()),
            (
                "VIRAGE_OVERLAY".to_owned(),
                settings.overlay.key().to_owned(),
            ),
            (
                "VIRAGE_SNAPSHOTS".to_owned(),
                if settings.proof_screenshots {
                    "true"
                } else {
                    "false"
                }
                .to_owned(),
            ),
            (
                "VIRAGE_STRICT_SYS_PAUSE".to_owned(),
                if settings.strict_sys_pause {
                    "true"
                } else {
                    "false"
                }
                .to_owned(),
            ),
            (
                "VIRAGE_MAX_STREAMING_PAUSE_MS".to_owned(),
                format!("{max_stream_ms:.1}"),
            ),
            (
                "VIRAGE_BETWEEN_RUNS_PAUSE_S".to_owned(),
                format!("{pause_s:.1}"),
            ),
            (
                "VIRAGE_SERIES_DIR".to_owned(),
                series_dir.to_string_lossy().into_owned(),
            ),
            (
                "VIRAGE_SERIES_RUNS".to_owned(),
                settings.measured_runs.to_string(),
            ),
            ("VIRAGE_RUNS".to_owned(), runs.to_string()),
            ("VIRAGE_WARMUP_RUNS".to_owned(), warmup.to_string()),
            ("VIRAGE_RUN_INDEX".to_owned(), first_index.to_string()),
        ];
        if !effective_label.is_empty() {
            env.push(("VIRAGE_LABEL".to_owned(), effective_label.clone()));
        }
        if profile.launch_mode!=LaunchMode::Port {
            env.push(("VIRAGE_NATIVE_MODE".into(), profile.launch_mode.key().into()));
            if let Some(key)=profile.launch_mode.game_var() {
                env.push((key.into(),profile.game_dir.trim().into()));
            }
        }
        env.extend(own_env.iter().cloned());
        env
    };

    let mk = |label: String, runs: u32, warmup: u32, first_index: u32| LaunchStep {
        label,
        program: program.clone(),
        args: extra.clone(),
        working_dir: working_dir.clone(),
        env: base_env(runs, warmup, first_index),
        notes: Vec::new(),
    };

    let n = settings.measured_runs;
    let mut steps = Vec::new();
    match settings.run_mode {
        RunMode::SameSession => {
            let w = u32::from(settings.prewarm_first);
            let title = if settings.prewarm_first {
                format!("Same session: prewarm + {n} measured run(s)")
            } else {
                format!("Same session: {n} measured run(s)")
            };
            steps.push(mk(title, n, w, 1));
        }
        RunMode::RestartAfterPrewarm => {
            if settings.prewarm_first {
                steps.push(mk(
                    "Prewarm process (not measured, warms cache)".to_owned(),
                    0,
                    1,
                    1,
                ));
            }
            steps.push(mk(
                format!("Measured session: {n} run(s) after restart"),
                n,
                0,
                1,
            ));
        }
        RunMode::FreshProcessPerRun => {
            if settings.prewarm_first {
                steps.push(mk(
                    "Prewarm process (not measured, warms cache)".to_owned(),
                    0,
                    1,
                    1,
                ));
            }
            for idx in 1..=n {
                steps.push(mk(
                    format!("Fresh process: measured run {idx} / {n}"),
                    1,
                    0,
                    idx,
                ));
            }
        }
    }
    Ok(steps)
}

/// `VIrage-App.log` next to the App, and in the series folder.
fn log_file_paths(series_dir: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        paths.push(dir.join("VIrage-App.log"));
    }
    paths.push(series_dir.join("VIrage-App.log"));
    paths
}

/// Keep path boundaries visible to the log redactor. Without quotes it
/// treats the port, the verb and the title as a single path with spaces.
fn command_text(program: &Path, args: &[String]) -> String {
    let mut line = format!("  \"{}\"", program.display());
    for arg in args {
        line.push(' ');
        if arg.is_empty() || arg.contains(char::is_whitespace) || virage_model::privacy::has_absolute_path(arg) {
            line.push('"');
            line.push_str(arg);
            line.push('"');
        } else {
            line.push_str(arg);
        }
    }
    line
}

/// Appends one timestamped line to each log file; a file that can't be
/// written is skipped (the log stays on screen).
fn append_log_line(paths: &[PathBuf], line: &str) {
    use std::io::Write as _;
    let unix_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    let stamp = virage_model::report::utc_iso8601_ms(unix_ms);
    for path in paths {
        if path.parent().is_some_and(Path::is_dir)
            && let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
        {
            // No user name or other path in a file meant for bug reports.
            let _ = writeln!(f, "[{stamp}] {}", virage_model::privacy::redact_paths(line));
        }
    }
}

/// Rewrites `path` with every local path redacted: the port's stderr lands in
/// the series folder, which a user may share.
fn redact_file(path: &Path) {
    if let Ok(text) = std::fs::read_to_string(path)
        && let std::borrow::Cow::Owned(clean) = virage_model::privacy::redact_paths(&text)
    {
        let _ = std::fs::write(path, clean);
    }
}

/// The last `n` non-empty lines the port wrote to stderr, without colour codes.
fn stderr_tail(path: &Path, n: usize) -> Vec<String> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<String> = text
        .lines()
        .map(strip_ansi)
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty())
        .collect();
    let start = lines.len().saturating_sub(n);
    lines.drain(..start);
    lines
}

fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for d in chars.by_ref() {
                if d.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Inspect only the just-finished series and its track passes. The DLL records
/// capture status separately from verification. Only its log says why a PNG
/// was skipped, so don't assume the game lost focus.
fn screenshot_warning(series_dir: &Path) -> Option<String> {
    let passes = std::fs::read_dir(series_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_name().to_string_lossy().starts_with("pass_")
                && e.file_type().is_ok_and(|t| t.is_dir())
        })
        .map(|e| e.path());
    let mut requested = 0;
    let mut incomplete = 0;
    for dir in std::iter::once(series_dir.to_owned()).chain(passes) {
        for (name, doc) in virage_model::folder::run_documents(&dir).0 {
            if name == "prewarm.json"
                || doc["is_warmup_run"] == true
                || doc["snapshots"]["enabled"] != true
            {
                continue;
            }
            match doc["snapshots"]["status"].as_str() {
                Some("ok") => {}
                Some("partial" | "unavailable") => incomplete += 1,
                _ => continue,
            }
            requested += 1;
        }
    }
    (incomplete > 0).then(|| {
        format!("Missing screenshots ({incomplete}/{requested} runs affected). Check VIrage.log for details.")
    })
}

/// Live snapshot of an executing or finished multi-step run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecutionSnapshot {
    pub running: bool,
    pub finished_ok: Option<bool>,
    pub cancelled: bool,
    pub current_step: usize,
    pub total_steps: usize,
    pub series_dir: PathBuf,
    pub screenshot_warning: Option<String>,
    /// Why the series stopped, in plain words.
    pub failure: Option<String>,
    /// What the DLL reported while the game ran (settings that do not match).
    pub notices: Vec<Notice>,
    pub log: Vec<String>,
}

/// Handle to an active background series runner.
pub struct SeriesRunner {
    cancel: Arc<AtomicBool>,
    state: Arc<Mutex<ExecutionSnapshot>>,
    join: Option<thread::JoinHandle<()>>,
}

impl SeriesRunner {
    /// Starts executing `steps` sequentially on a background thread.
    pub fn start(steps: Vec<LaunchStep>, series_dir: PathBuf, pause_between_s: f64) -> Self {
        let total = steps.len();
        let cancel = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(ExecutionSnapshot {
            running: true,
            finished_ok: None,
            cancelled: false,
            current_step: 0,
            total_steps: total,
            series_dir: series_dir.clone(),
            screenshot_warning: None,
            failure: None,
            notices: Vec::new(),
            log: vec![format!(
                "Starting {total} step(s) into {}",
                series_dir.display()
            )],
        }));

        let cancel_bg = Arc::clone(&cancel);
        let state_bg = Arc::clone(&state);
        let safe_pause_s = if pause_between_s.is_finite() {
            pause_between_s.clamp(0.0, 600.0)
        } else {
            0.0
        };
        let pause = Duration::from_secs_f64(safe_pause_s);

        let join = thread::spawn(move || {
            // The log also goes to `VIrage-App.log` next to the App and in the
            // series folder, so a user can send it with a bug report (#164).
            let log_files = log_file_paths(&series_dir);
            let push_log = |msg: String| {
                append_log_line(&log_files, &msg);
                if let Ok(mut s) = state_bg.lock() {
                    s.log.push(msg);
                }
            };
            let set_failure = |why: String| {
                push_log(format!("  {why}"));
                if let Ok(mut s) = state_bg.lock() {
                    s.failure = Some(why);
                }
            };
            // New notices of the DLL go to the log and the Test page at once.
            let take_notices = || {
                for n in exit_help::read_notices(&series_dir) {
                    let new = state_bg.lock().is_ok_and(|mut s| {
                        let new = !s.notices.contains(&n);
                        if new {
                            s.notices.push(n.clone());
                        }
                        new
                    });
                    if new && n.kind != Kind::SetupFailed {
                        push_log(format!("  WARNING: {}", n.text));
                    }
                }
            };
            append_log_line(
                &log_files,
                &format!(
                    "==================== series {} ====================",
                    series_dir.display()
                ),
            );

            if let Err(e) = std::fs::create_dir_all(&series_dir) {
                push_log(format!("ERROR: cannot create series folder: {e}"));
                if let Ok(mut s) = state_bg.lock() {
                    s.running = false;
                    s.finished_ok = Some(false);
                }
                return;
            }

            let mut all_ok = true;
            for (idx, step) in steps.iter().enumerate() {
                if cancel_bg.load(Ordering::Relaxed) {
                    push_log("Cancelled before next step.".to_owned());
                    all_ok = false;
                    break;
                }
                if let Ok(mut s) = state_bg.lock() {
                    s.current_step = idx + 1;
                }
                push_log(format!("[{}/{total}] {}", idx + 1, step.label));

                let stderr_path = series_dir.join(format!("port-stderr-{}.log", idx + 1));
                let stderr = std::fs::File::create(&stderr_path)
                    .map(Stdio::from)
                    .unwrap_or_else(|_| Stdio::null());
                push_log(command_text(&step.program, &step.args));
                for note in &step.notes {
                    push_log(format!("  WARNING: {note}"));
                }
                // Names only: a value may be a path or something private.
                let own: Vec<&str> = step.env.iter().map(|(k, _)| k.as_str()).filter(|k| !k.starts_with("VIRAGE_")).collect();
                if !own.is_empty() {
                    push_log(format!("  environment: {}", own.join(", ")));
                }
                // Only a step that was asked for runs owes a result: that many
                // measured runs, or a prewarm run when it measures nothing.
                let var = |name: &str| step.env.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
                let runs = var("VIRAGE_RUNS").and_then(|v| v.parse::<usize>().ok());
                let prewarm_only = runs == Some(0);
                let owed = if var("VIRAGE_AUTO") == Some("1") { runs.unwrap_or(1).max(1) } else { 0 };
                let documents_before = exit_help::document_count(&series_dir, prewarm_only);
                let mut cmd = Command::new(&step.program);
                cmd.args(&step.args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(stderr);
                if let Some(wd) = &step.working_dir {
                    cmd.current_dir(wd);
                }
                // Strip any inherited `VIRAGE_*` or legacy `BENCHFLIGHT_*`
                // overrides from the parent shell so only this step's explicit
                // launch plan applies.
                for suffix in [
                    "NATIVE_MODE",
                    "AUTO",
                    "AUTO_DELAY",
                    "EXIT",
                    "ROUTE",
                    "OUTPUT",
                    "LABEL",
                    "TIME",
                    "WEATHER",
                    "DOF",
                    "RUNS",
                    "WARMUP_RUNS",
                    "BETWEEN_RUNS_PAUSE_S",
                    "PRESET",
                    "OVERLAY",
                    "SNAPSHOTS",
                    "STRICT_SYS_PAUSE",
                    "MAX_STREAMING_PAUSE_MS",
                    "IMAGE_WAIT",
                    "SERIES_DIR",
                    "SERIES_RUNS",
                    "RUN_INDEX",
                ] {
                    cmd.env_remove(format!("VIRAGE_{suffix}"));
                    cmd.env_remove(format!("BENCHFLIGHT_{suffix}"));
                }
                if step.env.iter().any(|(k,_)|k=="VIRAGE_NATIVE_MODE"){
                    cmd.env_remove("LARP_GAME_DIR").env_remove("CLANCY_GAME_DIR");
                    if let Some(parent)=step.program.parent().filter(|p|p.is_absolute()) {cmd.current_dir(parent);}
                }
                for (k, v) in &step.env {
                    cmd.env(k, v);
                }

                #[cfg(windows)]
                let mut job = virage_sys::ProcessJob::kill_on_close();
                let mut child = match cmd.spawn() {
                    Ok(c) => c,
                    Err(e) => {
                        push_log(format!(
                            "ERROR: failed to launch {}: {e}",
                            step.program.display()
                        ));
                        set_failure(exit_help::explain_spawn(&e).to_owned());
                        all_ok = false;
                        break;
                    }
                };
                #[cfg(windows)]
                if let Some(ref j) = job {
                    use std::os::windows::io::AsRawHandle as _;
                    let _ = j.assign_raw_process(child.as_raw_handle());
                }
                push_log(format!("  spawned PID {}", child.id()));

                let mut last_look = Instant::now();
                let exit_status = loop {
                    if last_look.elapsed() >= Duration::from_secs(1) {
                        last_look = Instant::now();
                        take_notices();
                    }
                    if cancel_bg.load(Ordering::Relaxed) {
                        let _ = child.kill();
                        #[cfg(windows)]
                        let _ = job.take();
                        let _ = child.wait();
                        push_log("  process terminated by user cancel.".to_owned());
                        break None;
                    }
                    match child.try_wait() {
                        Ok(Some(status)) => break Some(status),
                        Ok(None) => thread::sleep(Duration::from_millis(100)),
                        Err(e) => {
                            push_log(format!("  wait error: {e}"));
                            break None;
                        }
                    }
                };

                redact_file(&stderr_path);
                take_notices();
                let written = exit_help::document_count(&series_dir, prewarm_only).saturating_sub(documents_before);
                match exit_status {
                    Some(st) if st.success() && written < owed => {
                        push_log(format!(
                            "  FAILED: the port ended (exit code 0) with {written} of {owed} results; stopping series."
                        ));
                        set_failure(exit_help::explain_missing(written, owed, &series_dir));
                        for line in stderr_tail(&stderr_path, 8) {
                            push_log(format!("    port: {line}"));
                        }
                        all_ok = false;
                        break;
                    }
                    Some(st) if st.success() => {
                        push_log("  completed (exit code 0).".to_owned());
                    }
                    Some(st) => {
                        let preset = step.env.iter().find(|(key, _)| key == "VIRAGE_PRESET")
                            .and_then(|(_, value)| virage_model::settings::Preset::parse(value))
                            .filter(|p| p.is_portwatch());
                        if let Some(preset) = preset.filter(|_| st.code() == Some(21)) {
                            push_log(if preset.is_portwatch_short() {
                                "  PortWatch: the run is not valid (21). The report in the pass folder says why.".into()
                            } else {
                                "  PortWatch: a pass failed (21). Check each pass folder. If only pass 7 failed, the first six can still qualify.".into()
                            });
                        }
                        let code = st
                            .code()
                            .map_or_else(|| "unknown".to_owned(), |c| c.to_string());
                        push_log(format!(
                            "  FAILED: the port exited with code {code}; stopping series."
                        ));
                        set_failure(exit_help::explain_exit(st.code(), &series_dir));
                        for line in stderr_tail(&stderr_path, 8) {
                            push_log(format!("    port: {line}"));
                        }
                        all_ok = false;
                        break;
                    }
                    None => {
                        all_ok = false;
                        break;
                    }
                }

                if idx + 1 < total && !pause.is_zero() {
                    push_log(format!(
                        "  settling {:.1}s before next process...",
                        pause.as_secs_f64()
                    ));
                    let mut waited = Duration::ZERO;
                    while waited < pause && !cancel_bg.load(Ordering::Relaxed) {
                        let chunk = Duration::from_millis(100).min(pause - waited);
                        thread::sleep(chunk);
                        waited += chunk;
                    }
                }
            }

            let cancelled = cancel_bg.load(Ordering::Relaxed);
            let capture_requested = steps.iter().any(|step| {
                step.env.iter().any(|(key, value)| key == "VIRAGE_SNAPSHOTS" && value == "true")
            });
            let warning = if capture_requested && !cancelled {
                screenshot_warning(&series_dir)
            } else {
                None
            };
            if let Some(message) = &warning {
                push_log(message.clone());
            }
            if let Ok(mut s) = state_bg.lock() {
                s.screenshot_warning = warning;
                s.running = false;
                s.cancelled = cancelled;
                s.finished_ok = Some(all_ok && !cancelled);
                let last = if cancelled {
                    "Series cancelled.".to_owned()
                } else if all_ok {
                    "Series finished successfully.".to_owned()
                } else {
                    "Series stopped with errors.".to_owned()
                };
                append_log_line(&log_files, &last);
                s.log.push(last);
            }
        });

        Self {
            cancel,
            state,
            join: Some(join),
        }
    }

    pub fn request_cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    #[cfg(any(windows, test))]
    pub fn is_running(&self) -> bool {
        self.state
            .lock()
            .map(|s| s.running)
            .unwrap_or_else(|e| e.into_inner().running)
    }

    pub fn snapshot(&self) -> ExecutionSnapshot {
        self.state
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|e| e.into_inner().clone())
    }

    #[cfg(test)]
    pub fn join_for_test(mut self) -> ExecutionSnapshot {
        if let Some(h) = self.join.take() {
            let _ = h.join();
        }
        self.snapshot()
    }
}

impl Drop for SeriesRunner {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(h) = self.join.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use virage_model::config::{Config, OverlayMode, RunKind};
    use virage_model::settings::Preset;

    #[test]
    fn native_modes_are_explicit_and_scoped_to_one_plan() {
        // The game directory must exist on this host. The planned series path
        // is a Windows path even on Linux CI and is never opened by this test.
        let game_dir = std::env::temp_dir();
        let series_dir = Path::new(r"D:\Results\native");
        for mode in [LaunchMode::Hustler, LaunchMode::Clancy, LaunchMode::NativeLocal] {
            let mut profile = PortProfile {
                port_exe: "tequila.exe".into(),
                game_dir: game_dir.display().to_string(),
                launch_mode: mode,
                ..Default::default()
            };
            assert_eq!(PortProfile::from_json(&profile.to_json()).launch_mode, mode);
            let steps = build_launch_plan(&profile, &RunSettings::default(), series_dir).unwrap();
            assert!(!steps.is_empty());
            for step in steps {
                assert!(step.args.is_empty());
                assert!(step.env.contains(&("VIRAGE_NATIVE_MODE".into(), mode.key().into())));
                for key in ["CLANCY_GAME_DIR", "LARP_GAME_DIR"] {
                    assert_eq!(
                        step.env.contains(&(key.into(), profile.game_dir.clone())),
                        Some(key) == mode.game_var()
                    );
                }
            }
            profile.extra_args = "run title.exe --execute".into();
            assert!(port_args(&profile, Path::new("tequila.exe")).is_err());
            profile.game_dir.clear();
            profile.extra_args.clear();
            assert_eq!(
                port_args(&profile, Path::new("tequila.exe")).is_ok(),
                mode == LaunchMode::NativeLocal
            );
        }
    }

    #[test]
    fn a_profile_can_set_its_own_variables_but_none_of_virage() {
        assert_eq!(parse_env("  ").unwrap(), []);
        assert_eq!(
            parse_env(r#"LEONIDA_NATIVE=1 "CACHE_DIR=D:\My Cache" EMPTY= A=b=c"#).unwrap(),
            [("LEONIDA_NATIVE", "1"), ("CACHE_DIR", r"D:\My Cache"), ("EMPTY", ""), ("A", "b=c")]
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
        );
        for bad in ["NATIVE", "=1", "1A=2", "A-B=1", "virage_auto=0", "BENCHMARK_RUN_DIR=x", "A=1 a=2", "A=\"x"] {
            assert!(parse_env(bad).is_err(), "{bad}");
        }
        let mut p = PortProfile { extra_env: "LEONIDA_NATIVE=1".into(), ..sample_profile() };
        assert_eq!(PortProfile::from_json(&p.to_json()), p);
        let steps = build_launch_plan(&p, &RunSettings::default(), Path::new(r"D:\Results\env")).unwrap();
        assert!(steps.iter().all(|s| s.env.contains(&("LEONIDA_NATIVE".into(), "1".into()))));
        p.extra_env = "clancy_game_dir=D:\\x".into();
        p.launch_mode = LaunchMode::Clancy;
        p.game_dir = std::env::temp_dir().display().to_string();
        p.extra_args.clear();
        assert!(build_launch_plan(&p, &RunSettings::default(), Path::new(r"D:\Results\env")).unwrap_err().contains("launch mode"));
    }

    /// Runs `script` with cmd as a port that owes a result.
    #[cfg(windows)]
    fn fake_port(name: &str, script: &str) -> (PathBuf, ExecutionSnapshot) {
        fake_port_with(name, script, "1")
    }

    #[cfg(windows)]
    fn fake_port_with(name: &str, script: &str, runs: &str) -> (PathBuf, ExecutionSnapshot) {
        let dir = std::env::temp_dir().join(format!("virage-fake-port-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bat = dir.join("port.cmd");
        std::fs::write(&bat, format!("@echo off\r\n{script}\r\n")).unwrap();
        let step = LaunchStep {
            label: name.into(),
            program: "cmd.exe".into(),
            args: vec!["/c".into(), bat.display().to_string()],
            working_dir: Some(dir.clone()),
            env: vec![("VIRAGE_AUTO".into(), "1".into()), ("VIRAGE_RUNS".into(), runs.into()), ("PORT_SECRET".into(), "hunter2".into())],
            notes: vec!["Other mods found: x.asi".into()],
        };
        let snap = SeriesRunner::start(vec![step], dir.clone(), 0.0).join_for_test();
        (dir, snap)
    }

    #[cfg(windows)]
    #[test]
    fn a_port_that_closes_without_a_result_is_a_failure() {
        let (dir, snap) = fake_port("silent", "exit /b 0");
        assert_eq!(snap.finished_ok, Some(false), "{:?}", snap.log);
        assert_eq!(snap.failure.as_deref(), Some(exit_help::NO_RESULT));
        let log = snap.log.join("\n");
        assert!(log.contains("  WARNING: Other mods found: x.asi"));
        assert!(log.contains("environment: PORT_SECRET") && !log.contains("hunter2"), "{log}");
        std::fs::remove_dir_all(&dir).unwrap();

        let (dir, snap) = fake_port("result", "echo {\"valid\":true}> run_01.json");
        assert_eq!((snap.finished_ok, snap.failure), (Some(true), None), "{:?}", snap.log);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The game was closed by hand: VIrage was there, so neither the .exe nor
    /// the mods folder is to blame, and a prewarm run is no result.
    #[cfg(windows)]
    #[test]
    fn a_game_closed_early_is_not_a_finished_test() {
        for (name, script, text) in [
            ("loaded", "echo {\"event\":\"settings_mismatch\",\"text\":\"x\"}> virage-notices.jsonl", "before the first run was finished"),
            ("prewarm", "echo {\"valid\":true,\"is_warmup_run\":true}> prewarm.json", "before the first run was finished"),
            ("part", "echo {\"valid\":true}> run_01.json", "1 of 2 runs"),
        ] {
            let runs = if name == "part" { "2" } else { "1" };
            let (dir, snap) = fake_port_with(name, &format!("{script}\r\nexit /b 0"), runs);
            assert_eq!(snap.finished_ok, Some(false), "{name}: {:?}", snap.log);
            assert!(snap.failure.as_deref().unwrap().contains(text), "{name}: {:?}", snap.failure);
            std::fs::remove_dir_all(&dir).unwrap();
        }
        // A step that only prewarms owes exactly that.
        let (dir, snap) = fake_port_with("only-prewarm", "echo {\"is_warmup_run\":true}> prewarm.json", "0");
        assert_eq!(snap.finished_ok, Some(true), "{:?}", snap.log);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn notices_of_the_dll_reach_the_app() {
        let file = virage_model::notices::FILE;
        let (dir, snap) = fake_port(
            "notices",
            &format!(
                "echo {{\"event\":\"settings_mismatch\",\"text\":\"output 4K\"}}>> {file}\r\necho {{\"event\":\"setup_failed\",\"text\":\"hooked by another tool\"}}>> {file}\r\nexit /b 22"
            ),
        );
        assert_eq!(snap.finished_ok, Some(false));
        assert_eq!(snap.notices.len(), 2, "{:?}", snap.notices);
        assert!(snap.failure.unwrap().starts_with("Another mod"));
        assert!(snap.log.iter().any(|l| l == "  WARNING: output 4K"), "{:?}", snap.log);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn sample_profile() -> PortProfile {
        PortProfile {
            name: "Legend".into(),
            port_exe: r"D:\Ports\Legend\Legend.exe".into(),
            mods_dir: r"D:\Ports\Legend\mods".into(),
            game_dir: r"D:\Games\RO".into(),
            extra_args: r#"--mode "benchmark fast" --no-intro"#.into(),
            label: "legend".into(),
            ..PortProfile::default()
        }
    }

    fn apply_step_env(step: &LaunchStep) -> Config {
        let map: HashMap<String, String> = step.env.iter().cloned().collect();
        let mut cfg = Config::default();
        let mut warnings = Vec::new();
        cfg.apply_env(|k| map.get(k).cloned(), &mut warnings);
        assert!(
            warnings.is_empty(),
            "step `{}` produced warnings: {warnings:?}",
            step.label
        );
        cfg
    }

    #[test]
    fn portwatch_overrides_stale_profile_and_launches_exactly_once() {
        for preset in Preset::ALL.into_iter().filter(|p| p.is_portwatch()) {
            let settings = RunSettings {
                preset, measured_runs: 8, prewarm_first: false,
                run_mode: RunMode::FreshProcessPerRun, ..RunSettings::default()
            };
            let steps = build_launch_plan(&sample_profile(), &settings, Path::new(r"D:\BenchResults\pw")).unwrap();
            assert_eq!(steps.len(), 1);
            let config = apply_step_env(&steps[0]);
            assert_eq!(config.preset, preset);
            assert!(config.proof_screenshots);
            assert_eq!(config.route, Path::new(preset.portwatch_track().unwrap().path));
            assert_eq!((config.warmup_runs, config.measured_runs), (Some(1), 1));
            let gui = RunSettings::from_json(&settings.to_json());
            assert_eq!(gui.run_mode, RunMode::SameSession);
            assert_eq!(gui.to_config().route, config.route);
            assert_eq!(gui.measured_runs, 1);
            assert!(gui.prewarm_first);
        }
    }

    #[test]
    fn split_args_handles_quotes_and_rejects_unclosed() {
        assert_eq!(
            split_args(r#"--a "two words" --b=3"#).unwrap(),
            vec!["--a", "two words", "--b=3"]
        );
        assert!(split_args(r#"--a "unclosed"#).is_err());
    }

    #[test]
    fn all_three_run_modes_match_benchflight_config_apply_env_contract() {
        let profile = sample_profile();
        let series_dir = Path::new(r"D:\BenchResults\series_01");

        // 1. SameSession: 1 process with Prewarm + 3 measured runs + combined sanitized label + pause/streaming controls
        let s_same = RunSettings {
            measured_runs: 3,
            prewarm_first: true,
            preset: Preset::Standard1080,
            overlay: OverlayMode::BetweenRuns,
            proof_screenshots: true,
            strict_sys_pause: true,
            max_streaming_pause_ms: 1250.0,
            between_runs_pause_s: 7.5,
            label: "driver 572.16".into(),
            run_mode: RunMode::SameSession,
            ..RunSettings::default()
        };
        let steps = build_launch_plan(&profile, &s_same, series_dir).unwrap();
        assert_eq!(steps.len(), 1);
        assert!(
            steps[0].env.iter().all(|(k, _)| k.starts_with("VIRAGE_")),
            "launch plan must emit VIRAGE_* variables: {:?}",
            steps[0].env
        );
        assert_eq!(
            steps[0].args,
            vec!["--mode", "benchmark fast", "--no-intro"]
        );
        let c0 = apply_step_env(&steps[0]);
        assert!(c0.auto_start && c0.exit_after_run && c0.proof_screenshots && c0.strict_sys_pause);
        assert_eq!(c0.max_streaming_pause_ms, 1250.0);
        assert_eq!(c0.between_runs_pause_s, 7.5);
        assert_eq!(c0.label, "legend-driver-572.16");
        assert_eq!(c0.preset, Preset::Standard1080);
        assert_eq!(c0.overlay, OverlayMode::BetweenRuns);
        assert_eq!(c0.series_runs, Some(3));
        assert_eq!(
            c0.run_plan(),
            vec![
                RunKind::Prewarm,
                RunKind::Measured(1),
                RunKind::Measured(2),
                RunKind::Measured(3),
            ]
        );

        // UNC, device, relative, and drive-colon paths must be refused.
        for bad_dir in [
            Path::new(r"\\attacker\share\s1"),
            Path::new(r"\\?\UNC\attacker\share"),
            Path::new(r"D:\a:b\s1"),
            Path::new(r"D:\Bench\..\escape"),
            Path::new("relative/series"),
        ] {
            assert!(
                build_launch_plan(&profile, &s_same, bad_dir).is_err(),
                "must reject unsafe series_dir: {}",
                bad_dir.display()
            );
        }

        // 2. RestartAfterPrewarm: Step 1 prewarm-only, Step 2 measured 1..=3
        let s_restart = RunSettings {
            run_mode: RunMode::RestartAfterPrewarm,
            ..s_same.clone()
        };
        let steps = build_launch_plan(&profile, &s_restart, series_dir).unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!(apply_step_env(&steps[0]).run_plan(), vec![RunKind::Prewarm]);
        assert_eq!(
            apply_step_env(&steps[1]).run_plan(),
            vec![
                RunKind::Measured(1),
                RunKind::Measured(2),
                RunKind::Measured(3)
            ]
        );

        // 3. FreshProcessPerRun: Step 0 prewarm-only + 3 isolated single-run processes
        let s_fresh = RunSettings {
            run_mode: RunMode::FreshProcessPerRun,
            ..s_same
        };
        let steps = build_launch_plan(&profile, &s_fresh, series_dir).unwrap();
        assert_eq!(steps.len(), 4);
        assert_eq!(apply_step_env(&steps[0]).run_plan(), vec![RunKind::Prewarm]);
        for i in 1..=3u32 {
            let ci = apply_step_env(&steps[i as usize]);
            assert_eq!(ci.series_runs, Some(3));
            assert_eq!(ci.run_plan(), vec![RunKind::Measured(i)]);
        }
    }

    #[test]
    fn series_runner_executes_multi_step_plan_and_stops_on_failure() {
        let dir = std::env::temp_dir().join(format!("bf-gui-orch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        #[cfg(windows)]
        let (prog, ok_args, fail_args) = (
            PathBuf::from("cmd"),
            vec!["/C".to_owned(), "exit".to_owned(), "0".to_owned()],
            vec!["/C".to_owned(), "exit".to_owned(), "2".to_owned()],
        );
        #[cfg(not(windows))]
        let (prog, ok_args, fail_args) = (
            PathBuf::from("sh"),
            vec!["-c".to_owned(), "exit 0".to_owned()],
            vec!["-c".to_owned(), "exit 2".to_owned()],
        );

        let steps = vec![
            LaunchStep {
                label: "step 1".into(),
                program: prog.clone(),
                args: ok_args.clone(),
                working_dir: None,
                env: vec![], notes: vec![],
            },
            LaunchStep {
                label: "step 2".into(),
                program: prog.clone(),
                args: ok_args.clone(),
                working_dir: None,
                env: vec![], notes: vec![],
            },
        ];
        let snap = SeriesRunner::start(steps, dir.clone(), 0.0).join_for_test();
        assert_eq!(snap.finished_ok, Some(true), "{:?}", snap.log);
        assert_eq!(snap.current_step, 2);
        assert!(!snap.running && !snap.cancelled);
        assert!(snap.screenshot_warning.is_none());

        // Missing screenshots must not turn a successful exit into a failure.
        std::fs::write(dir.join("run_01.json"), r#"{"snapshots":{"enabled":true,"status":"unavailable"}}"#).unwrap();
        let capture = LaunchStep {
            label: "screenshot test".into(),
            program: prog.clone(),
            args: ok_args,
            working_dir: None,
            env: vec![("VIRAGE_SNAPSHOTS".into(), "true".into())], notes: vec![],
        };
        let captured = SeriesRunner::start(vec![capture], dir.clone(), 0.0).join_for_test();
        assert_eq!(captured.finished_ok, Some(true));
        let warning = captured.screenshot_warning.unwrap();
        assert!(warning.contains("1/1") && captured.log.contains(&warning));

        // Non-zero exit halts the remaining steps cleanly.
        let fail_steps = vec![
            LaunchStep {
                label: "failing step".into(),
                program: prog.clone(),
                args: fail_args,
                working_dir: None,
                env: vec![], notes: vec![],
            },
            LaunchStep {
                label: "never reached".into(),
                program: prog,
                args: vec![],
                working_dir: None,
                env: vec![], notes: vec![],
            },
        ];
        let snap2 = SeriesRunner::start(fail_steps, dir.clone(), 0.0).join_for_test();
        assert_eq!(snap2.finished_ok, Some(false));
        assert_eq!(snap2.current_step, 1);
        assert!(snap2.screenshot_warning.is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_run_carries_the_profile_name_when_the_profile_has_no_label() {
        let label_of = |name: &str, label: &str, run_label: &str| {
            let mut profile = sample_profile();
            profile.name = name.into();
            profile.label = label.into();
            let settings = RunSettings { label: run_label.into(), ..RunSettings::default() };
            let plan = build_launch_plan(&profile, &settings, Path::new(r"D:\Results\s1")).unwrap();
            plan[0].env.iter().find(|(k, _)| k == "VIRAGE_LABEL").map(|(_, v)| v.clone())
        };
        assert_eq!(label_of("LMB 0.9", "", "").as_deref(), Some("LMB-0.9"));
        assert_eq!(label_of("LMB 0.9", "", "dx12").as_deref(), Some("LMB-0.9-dx12"));
        assert_eq!(label_of("LMB 0.9", "lmb-test", "").as_deref(), Some("lmb-test"));
        assert_eq!(label_of("", "", ""), None);
    }

    #[test]
    fn build_launch_plan_rejects_empty_absolute_and_escaping_routes() {
        let profile = sample_profile();
        let series = Path::new(r"D:\BenchResults\s1");
        for bad_route in [
            "",
            "   ",
            r"C:\abs\route.flight",
            r"\\srv\share\r.flight",
            r"..\escape.flight",
        ] {
            let settings = RunSettings {
                route: bad_route.into(),
                ..RunSettings::default()
            };
            assert!(
                build_launch_plan(&profile, &settings, series).is_err(),
                "expected invalid route '{bad_route}' to be rejected"
            );
        }
    }

    fn temp_game_dir(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("virage-gui-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (f, body) in files {
            std::fs::write(dir.join(f), body).unwrap();
        }
        dir
    }

    #[test]
    fn screenshot_warning_counts_only_affected_measurements_in_this_track() {
        let missing = r#"{"snapshots":{"enabled":true,"status":"unavailable"}}"#;
        let dir = temp_game_dir("track-capture", &[("prewarm.json", missing)]);
        let pass = dir.join("pass_01_city");
        let next = dir.join("pass_02_road");
        let unrelated = dir.join("older_series");
        for folder in [&pass, &next, &unrelated] {
            std::fs::create_dir(folder).unwrap();
        }
        let write = |dir: &Path, file: &str, body: &str| std::fs::write(dir.join(file), body).unwrap();
        write(&unrelated, "run_01.json", missing);
        write(&pass, "prewarm.json", missing);
        write(&pass, "run_01.json", r#"{"snapshots":{"enabled":true,"status":"ok"}}"#);
        write(&pass, "run_02.json", r#"{"snapshots":{"enabled":false,"status":"disabled"}}"#);
        write(&pass, "run_03.json", r#"{"is_warmup_run":true,"snapshots":{"enabled":true,"status":"partial"}}"#);
        write(&pass, "run_04.json", "{}");
        assert_eq!(screenshot_warning(&dir), None);
        write(&next, "run_01.json", missing);
        write(&next, "run_02.json", r#"{"snapshots":{"enabled":true,"status":"partial"}}"#);
        assert!(screenshot_warning(&dir).unwrap().contains("2/3"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn title_runner_ports_get_run_title_execute() {
        let dir = temp_game_dir(
            "cfg",
            &[
                (
                    "MicrosoftGame.Config",
                    r#"<Game><ExecutableList><Executable Name="title.exe" Id="Game"/></ExecutableList></Game>"#,
                ),
                ("title.exe", ""),
                ("other.exe", ""),
            ],
        );
        let profile = PortProfile {
            port_exe: r"D:\LMB\bin\larp.exe".into(),
            game_dir: dir.to_string_lossy().into_owned(),
            extra_args: "--console series-s".into(),
            ..PortProfile::default()
        };
        let args = port_args(&profile, Path::new(&profile.port_exe)).unwrap();
        for name in ["Tequila.exe", "vodka-continued.exe", "VODKA-ZNVER5.EXE"] {
            assert_eq!(port_args(&profile, Path::new(name)).unwrap(), args, "{name}");
        }
        assert_eq!(args[0], "run");
        assert_eq!(PathBuf::from(&args[1]), dir.join("title.exe"));
        assert_eq!(&args[2..], ["--execute", "--console", "series-s"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn single_exe_is_the_title_without_config() {
        let dir = temp_game_dir("single", &[("only.exe", ""), ("a.dll", "")]);
        assert_eq!(find_title_exe(&dir), Some(dir.join("only.exe")));
        let two = temp_game_dir("two", &[("a.exe", ""), ("b.exe", "")]);
        assert_eq!(find_title_exe(&two), None);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&two);
    }

    #[test]
    fn port_names_are_read_the_same_on_every_host() {
        assert!(is_title_runner(Path::new(r"D:\LMB\bin\larp.exe")));
        assert!(is_title_runner(Path::new("/opt/legend/Legend-FAC.exe")));
        assert!(!is_title_runner(Path::new(r"D:\LMB\larp-launcher.exe")));
    }

    #[test]
    fn vodka_variants_require_a_game_but_launchers_do_not() {
        for name in [r"D:\Ports\Vodka-Continued.exe", "/opt/ports/vodka-znver5.exe"] {
            let path = Path::new(name);
            assert!(is_title_runner(path));
            assert!(port_args(&PortProfile::default(), path).unwrap_err().contains("game folder"));
        }
        for name in ["vodka-launcher.exe", "Vodka-Continued-Launcher.EXE", "vodkautils.exe"] {
            assert!(!is_title_runner(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn shared_log_keeps_the_port_and_verb_but_no_local_directories() {
        let line = command_text(
            Path::new(r"C:\Users\Tester\Port build\vodka-continued.exe"),
            &["run".into(), r"D:\Game Files\game_scarlett_master.exe".into(), "--execute".into()],
        );
        assert_eq!(
            virage_model::privacy::redact_paths(&line),
            r#"  "<path>\vodka-continued.exe" run "<path>\game_scarlett_master.exe" --execute"#
        );
    }

    #[test]
    fn a_start_script_stands_for_the_one_port_program_it_names() {
        let dir = temp_game_dir("heap_program", &[("larp.exe", ""), ("tequila.exe", "")]);
        let bat = dir.join("start.bat");
        std::fs::write(&bat, "set \"ROOT=%~dp0\"\n\"%ROOT%larp.exe\" run title.exe\n").unwrap();
        assert_eq!(heap_program(&bat), Some(dir.join("larp.exe")));
        std::fs::write(&bat, "larp.exe\ntequila.exe\n").unwrap();
        assert_eq!(heap_program(&bat), None);
        std::fs::write(&bat, "missing-larp.exe\nnotepad.exe\n").unwrap();
        assert_eq!(heap_program(&bat), None);
        assert_eq!(heap_program(&dir.join("larp.exe")), Some(dir.join("larp.exe")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_an_existing_exe_is_a_port_exe() {
        let dir = temp_game_dir("exe-check", &[("port.exe", ""), ("notes.txt", "")]);
        assert!(is_port_exe(&dir.join("port.exe").to_string_lossy()));
        assert!(!is_port_exe(&dir.to_string_lossy()));
        assert!(!is_port_exe(&dir.join("notes.txt").to_string_lossy()));
        assert!(!is_port_exe(""));
    }

    #[test]
    fn launchers_and_explicit_commands_are_left_alone() {
        let launcher = PortProfile {
            port_exe: r"D:\LMB\larp-launcher.exe".into(),
            extra_args: "--fast".into(),
            ..PortProfile::default()
        };
        assert_eq!(
            port_args(&launcher, Path::new(&launcher.port_exe)).unwrap(),
            ["--fast"]
        );
        let explicit = PortProfile {
            port_exe: r"D:\LMB\bin\larp.exe".into(),
            extra_args: r#"play "D:\G\t.exe" --res 1080"#.into(),
            ..PortProfile::default()
        };
        assert_eq!(
            port_args(&explicit, Path::new(&explicit.port_exe)).unwrap()[0],
            "play"
        );
        let no_game = PortProfile {
            port_exe: r"D:\VODKA\vodka.exe".into(),
            ..PortProfile::default()
        };
        assert!(
            port_args(&no_game, Path::new(&no_game.port_exe))
                .unwrap_err()
                .contains("game folder")
        );
    }

    #[test]
    fn stderr_tail_strips_colour_and_keeps_last_lines() {
        let dir = temp_game_dir(
            "stderr",
            &[("e.log", "one\n\u{1b}[31mERROR\u{1b}[0m two\n\nthree\n")],
        );
        assert_eq!(stderr_tail(&dir.join("e.log"), 2), ["ERROR two", "three"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
