"""Run a local benchmark and record raw frame data, load and external metrics."""
import argparse
from collections import Counter
import csv
import ctypes
from datetime import datetime, timezone
import hashlib
import json
import math
import os
from pathlib import Path
import queue
import re
import shutil
import subprocess
import threading
import time
import tomllib
from uuid import uuid4

ROOT = Path(__file__).resolve().parent
TRACKS = ROOT / "tracks"


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def tree_digest(root):
    entries = [(path.relative_to(root).as_posix(), digest(path))
               for path in sorted(root.rglob("*")) if path.is_file()]
    if not entries:
        raise ValueError(f"Empty save snapshot: {root}")
    return hashlib.sha256(json.dumps(entries).encode("utf-8")).hexdigest()


def save_report(path, report):
    temporary = path.with_suffix(".tmp")
    temporary.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    temporary.replace(path)


def check_file(path):
    resolved = path.resolve(strict=True)
    if not resolved.is_file():
        raise ValueError(f"Expected a file: {resolved}")
    return resolved


def terminate(process):
    if process and process.poll() is None:
        process.terminate()
        process.wait(timeout=10)


def summarize_intervals(intervals):
    if not intervals:
        return None
    chain = max(intervals, key=lambda key: len(intervals[key]))
    samples = sorted(intervals[chain])

    def percentile(fraction):
        return samples[math.ceil(fraction * len(samples)) - 1]

    return {
        "swap_chain": chain, "samples": len(samples),
        "fps_mean": 1000 * len(samples) / sum(samples),
        "frametime_p50_ms": percentile(0.50), "frametime_p95_ms": percentile(0.95),
        "frametime_p99_ms": percentile(0.99),
    }


def capture_summary(raw_path, output, start, end, phases=()):
    if not raw_path.is_file():
        return None
    intervals = {}
    phase_intervals = {name: {} for name, _, _ in phases}
    previous = {}
    with raw_path.open(encoding="ascii", newline="") as data, output.open("w", newline="", encoding="ascii") as result:
        writer = csv.writer(result)
        columns = ("elapsed_seconds", "qpc_ticks", "qpc_hz", "swap_chain", "frametime_ms")
        writer.writerow(columns + (("phase",) if phases else ()))
        for row in csv.DictReader(data):
            try:
                ticks, frequency = int(row["qpc_ticks"]), int(row["qpc_hz"])
                chain = row["swap_chain"]
                if frequency <= 0 or not chain:
                    continue
            except (KeyError, ValueError, TypeError):
                continue
            timestamp = ticks * 1_000_000_000 // frequency
            if not start <= timestamp < end:
                continue
            phase = next((name for name, begin, finish in phases if begin <= timestamp < finish), None)
            last_ticks, last_phase = previous.get(chain, (ticks, None))
            previous[chain] = (ticks, phase)
            interval = (ticks - last_ticks) * 1000 / frequency if ticks > last_ticks else None
            row = ((timestamp - start) / 1e9, ticks, frequency, chain, interval)
            writer.writerow(row + ((phase,) if phases else ()))
            if interval is not None:
                intervals.setdefault(chain, []).append(interval)
                if phase and phase == last_phase:
                    phase_intervals[phase].setdefault(chain, []).append(interval)
    summary = summarize_intervals(intervals)
    if summary and phases:
        summary["phases"] = {name: summarize_intervals(values) for name, values in phase_intervals.items()}
    return summary


class LoadMonitor:
    def __init__(self, log_file, errors):
        self.process = subprocess.Popen(
            ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
             (ROOT / "sample-load.ps1").read_text(encoding="utf-8")],
            stdout=subprocess.PIPE, stderr=errors, encoding="utf-8", errors="replace",
            creationflags=subprocess.CREATE_NO_WINDOW,
        )
        self.rows = queue.Queue()
        self.log_file = log_file
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        with self.process.stdout as output:
            for row in output:
                self.rows.put((time.perf_counter_ns(), row))
        self.rows.put(None)

    def sample(self, phase, args, *exclude):
        excluded = {os.getpid(), self.process.pid, *exclude}
        try:
            received = self.rows.get(timeout=12)
        except queue.Empty as error:
            raise RuntimeError("Windows load counters stopped responding") from error
        if received is None:
            raise RuntimeError("Windows load counters unavailable; see load.stderr.log")
        timestamp, line = received
        data = json.loads(line)
        processes = [row for row in data["cpu"] if row["IDProcess"] not in excluded]
        cpu = sum(row["PercentProcessorTime"] for row in processes) / (os.cpu_count() or 1)
        engines = Counter()
        gpu_processes = Counter()
        invalid_gpu_counters = 0
        for row in data["gpu"]:
            match = re.fullmatch(r"pid_(\d+)_(.+)", row["Name"])
            if match and int(match[1]) not in excluded:
                pid, engine = match.groups()
                value = row["UtilizationPercentage"]
                if not 0 <= value <= 100:
                    invalid_gpu_counters += 1
                    continue
                engines[engine] += value
                gpu_processes[pid] = max(gpu_processes[pid], value)
        gpu = max(engines.values(), default=0)
        overloaded = cpu > args.max_background_cpu or gpu > args.max_background_gpu
        entry = {
            "qpc_ns": timestamp, "phase": phase, "overloaded": overloaded,
            "background_cpu_percent": cpu, "background_gpu_busiest_engine_percent": gpu,
            "invalid_gpu_counters": invalid_gpu_counters,
            "top_cpu": sorted(processes, key=lambda row: row["PercentProcessorTime"], reverse=True)[:5],
            "top_gpu": gpu_processes.most_common(5),
        }
        self.log_file.write(json.dumps(entry) + "\n")
        self.log_file.flush()
        return entry

    def wait_for_idle(self, args):
        deadline = time.monotonic() + args.idle_timeout
        quiet = 0
        while time.monotonic() < deadline:
            entry = self.sample("preflight", args)
            quiet = 0 if entry["overloaded"] else quiet + 1
            if quiet >= 2:
                return
        raise RuntimeError("Background CPU/GPU load stayed above limits; see load.jsonl")


def wait_for_ready(game, hook_log, args, monitor):
    deadline = time.monotonic() + args.startup_timeout
    warmup_until = None
    confirmation = threading.Event()
    if args.warmup is None:
        def wait_for_enter():
            try:
                input("Get the scene ready, then press Enter here. Capture starts after 3 seconds.\n")
                confirmation.set()
            except EOFError:
                pass

        threading.Thread(target=wait_for_enter, daemon=True).start()

    while time.monotonic() < deadline:
        if game.poll() is not None:
            raise RuntimeError(f"Target exited before capture ({game.returncode})")
        ready = hook_log is None or (
            hook_log.is_file()
            and "hello_engine: running on " in hook_log.read_text(encoding="utf-8", errors="replace")
        )
        if ready and warmup_until is None:
            if args.warmup is not None:
                warmup_until = time.monotonic() + args.warmup
            elif confirmation.is_set():
                warmup_until = time.monotonic() + 3
        if warmup_until is not None and time.monotonic() >= warmup_until:
            return
        monitor.sample("startup", args, game.pid)
    raise RuntimeError("Target not ready before the startup timeout")


DEFAULT_FLIGHT_START = (-2290.88, -5558.72, 9.0)
DEFAULT_FLIGHT_END = (-2269.64, -5518.97, 9.0)
FLIGHT_WEATHER = {"sunny": 0x614A1F91, "overcast": 0xBB898D2D, "fog": 0xD61BDE01}
FLYOVER_EVENTS = (
    ("anchor", "player"), ("setup", "teleport"), ("phase", "warmup"), ("phase", "flight"),
    ("checkpoint", "quarter"), ("checkpoint", "half"), ("checkpoint", "three_quarters"),
    ("finish", "flyover"),
)
LIGHTING_EVENTS = (
    ("anchor", "player"), ("phase", "warmup"), ("phase", "daylight"),
    ("phase", "night"), ("finish", "lighting"),
)


def event_time(event):
    ticks, frequency = event["qpc_ticks"], event["qpc_hz"]
    if not isinstance(ticks, int) or not isinstance(frequency, int) or ticks <= 0 or frequency <= 0:
        raise RuntimeError("Invalid scenario timestamp")
    return ticks * 1_000_000_000 // frequency


def wait_for_scenario(game, run, args, monitor, report):
    expected_events = FLYOVER_EVENTS if args.scenario == "flyover" else LIGHTING_EVENTS
    event_file = run / "scenario.jsonl"
    frame_file = run / "presents.csv"
    scenario = report["scenario"]
    events = scenario["events"]
    samples = []
    frame_bytes = 0
    last_frame_change = time.monotonic()
    deadline = time.monotonic() + args.startup_timeout
    while time.monotonic() < deadline:
        if game.poll() is not None:
            raise RuntimeError(f"Victory exited during {args.scenario} ({game.returncode})")
        if event_file.is_file():
            lines = event_file.read_text(encoding="utf-8").rpartition("\n")[0].splitlines()
            for line in lines[len(events):]:
                event = json.loads(line)
                kind, name = event["event"], event["name"]
                timestamp = event_time(event)
                if kind == "error":
                    events.append(event)
                    raise RuntimeError(f"ScriptHook {args.scenario} failed: {name}")
                expected = ("setup", "teleport") if (kind, name) == ("setup", "spawn") else (kind, name)
                if len(events) >= len(expected_events) or expected != expected_events[len(events)]:
                    raise RuntimeError(f"Unexpected {args.scenario} event: {kind}/{name}")
                if events and timestamp <= event_time(events[-1]):
                    raise RuntimeError(f"Out-of-order {args.scenario} timestamp")
                events.append(event)
                print(f"{args.scenario.capitalize()}: {kind} {name}", flush=True)
                if kind == "anchor" and args.anchor is not None:
                    if math.dist(args.anchor, event["position"]) > args.anchor_radius:
                        raise RuntimeError(f"Save loaded at {event['position']}; expected within "
                                           f"{args.anchor_radius:g} m of {args.anchor}")
                if name in {"daylight", "flight"}:
                    report.update(status="recording", capture_start_qpc_ns=timestamp)
                    if args.flight_input:
                        lag = (time.perf_counter_ns() - timestamp) / 1e9
                        with (run / "flight-input.txt").open("a", encoding="ascii") as keys:
                            for offset, key, hold in args.flight_input:
                                remaining = hold + min(0, offset - lag)
                                if remaining > 0:
                                    keys.write(f"{key} {remaining:.3f} {max(0, offset - lag):.3f}\n")
                    last_frame_change = time.monotonic()
                    deadline = last_frame_change + args.seconds + 12
                if kind == "finish":
                    report["capture_end_qpc_ns"] = timestamp
            save_report(run / "run.json", report)
        if "capture_end_qpc_ns" in report:
            start = report["capture_start_qpc_ns"]
            end = report["capture_end_qpc_ns"]
            windows = scenario_windows(scenario, end)
            expected_seconds = args.seconds / len(windows)
            if any(abs((finish - begin) / 1e9 - expected_seconds) > 1 for _, begin, finish in windows):
                raise RuntimeError(f"{args.scenario} phase duration outside the 1 s tolerance")
            return any(entry["overloaded"] and start <= entry["qpc_ns"] < end for entry in samples)
        phase = "capture" if "capture_start_qpc_ns" in report else "startup"
        if phase == "capture":
            try:
                current_bytes = frame_file.stat().st_size
            except FileNotFoundError:
                current_bytes = 0
            now = time.monotonic()
            if current_bytes != frame_bytes:
                frame_bytes = current_bytes
                last_frame_change = now
            elif now - last_frame_change >= 12:
                if args.flight_trace:
                    report["hang_dump"] = write_hang_dump(game.pid, run / "flight-hang.dmp")
                raise RuntimeError(f"No frames presented for 12 s during {args.scenario}")
        samples.append(monitor.sample(phase, args, game.pid))
    raise RuntimeError(f"{args.scenario.capitalize()} timed out; see scenario.jsonl and shvi/shvi.log")


def write_hang_dump(pid, path):
    import msvcrt
    from ctypes import wintypes

    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    dbghelp = ctypes.WinDLL("Dbghelp", use_last_error=True)
    kernel.OpenProcess.argtypes = (wintypes.DWORD, wintypes.BOOL, wintypes.DWORD)
    kernel.OpenProcess.restype = wintypes.HANDLE
    kernel.CloseHandle.argtypes = (wintypes.HANDLE,)
    dump = dbghelp.MiniDumpWriteDump
    dump.argtypes = (wintypes.HANDLE, wintypes.DWORD, wintypes.HANDLE, wintypes.DWORD,
                     ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p)
    dump.restype = wintypes.BOOL
    process = kernel.OpenProcess(0x0450, False, pid)  # QUERY_INFORMATION | VM_READ | DUP_HANDLE
    if not process:
        return {"error": ctypes.get_last_error()}
    try:
        with path.open("wb") as file:
            flags = 0x1004  # MiniDumpWithThreadInfo | MiniDumpWithHandleData
            succeeded = dump(process, pid, msvcrt.get_osfhandle(file.fileno()), flags, None, None, None)
            error = ctypes.get_last_error()
    finally:
        kernel.CloseHandle(process)
    return {"file": path.name} if succeeded else {"error": error}


def scenario_windows(scenario, end):
    starts = [(event["name"], event_time(event)) for event in scenario["events"]
              if event["event"] in {"phase", "checkpoint"} and event["name"] != "warmup"]
    if scenario["id"].startswith("flyover-"):
        starts = [(f"flight_{index}", time) for index, (_, time) in enumerate(starts, 1)]
    return [(name, start, next_start) for (name, start), next_start in
            zip(starts, [start for _, start in starts[1:]] + [end])]


def record(args):
    executable = check_file(args.executable)
    cwd = args.cwd.resolve(strict=True) if args.cwd is not None else None
    victory_mode = args.launcher == "victory"
    game_exe = check_file(args.game) if args.game else None
    hook = args.tools.resolve() / "shvi" if victory_mode else None
    build = {"executable_sha256": digest(executable)}
    if hook:
        for name in ("shvi_core.dll", "plugins/hello_engine.asi", "natives/1794606036.json", "revision.txt"):
            check_file(hook / name)
        hook_revision = (hook / "revision.txt").read_text(encoding="utf-8").splitlines()
        if len(hook_revision) != 2:
            raise ValueError("Refresh the ScriptHook runtime with prepare_tools.py")
        build.update(victory_sha256=build["executable_sha256"],
                     hook_revision=hook_revision[0], hook_patch=hook_revision[1])
    plugin = "aircraft" if args.flight_motion == "aircraft" else args.scenario
    scenario_plugin = check_file(hook / f"scenarios/benchmark_{plugin}.asi") if plugin else None
    save = args.save.resolve(strict=True) if args.save else None
    if save and (not save.is_dir() or save.name.lower() != "saves"):
        raise ValueError("--save must point to <Victory data>/<title id>/saves")
    output = args.runs.resolve()
    if args.flight_stationary:
        output = output / "diagnostics"
    for source in (path.parent for path in (game_exe, save) if path):
        if output.is_relative_to(source):
            raise ValueError("The runs directory must be outside the original game and title data folders")
    run = output / (datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ-") + uuid4().hex[:8])
    run.mkdir(parents=True)
    metrics_dir = run / "metrics"
    metrics_dir.mkdir()
    print(f"Run: {run}", flush=True)
    report = {
        "schema": 1, "id": run.name, "status": "starting", "requested_seconds": args.seconds,
        "build": build,
        "limits": {"background_cpu_percent": args.max_background_cpu,
                   "background_gpu_engine_percent": args.max_background_gpu},
        "frame_source": ("ScriptHook VI DXGI Present/Present1 entry, dominant swap chain" if hook
                         else "external Present CSV" if args.external_frames else None),
        "launch": {"launcher": args.launcher, "args": args.target_arg, "title_args": args.title_arg},
        "save_mode": "snapshot" if save else "launcher_default",
        "metrics": {"schema": 1, "directory": "metrics", "clock": "qpc_ns"},
    }
    if victory_mode:
        report["launch"]["victory_args"] = args.target_arg
    if args.flight_stationary:
        report["kind"] = "diagnostic"
    thread_context = hook / "thread_context.txt" if hook else None
    if thread_context and thread_context.is_file():
        report["build"]["hook_thread_context"] = thread_context.read_text(encoding="utf-8").strip()
    if victory_mode and "VICTORY_WINDOW_MAX" in os.environ:
        report["launch"]["window_max"] = os.environ["VICTORY_WINDOW_MAX"]
    if args.scenario:
        report["scenario"] = {"id": f"{args.scenario}-v1", "expected_anchor": args.anchor, "events": []}
        if args.track:
            report["scenario"]["track"] = {"name": args.track, "sha256": args.track_sha256}
        if args.anchor is not None:
            report["scenario"]["expected_anchor_radius_m"] = args.anchor_radius
        if args.scenario == "flyover":
            report["scenario"]["id"] = "aircraft-flyover-v1" if plugin == "aircraft" else "flyover-v4"
            points = [args.flight_start, *(args.flight_via or []), args.flight_end]
            length = sum(math.dist(a, b) for a, b in zip(points, points[1:]))
            report["scenario"]["route"] = {
                "start": args.flight_start, "end": args.flight_end,
                "hour": args.flight_hour, "step_ms": args.flight_step_ms, "motion": args.flight_motion,
                "target_speed_mps": length / args.seconds,
            }
            for setting in ("via", "hour_after_half", "weather", "weather_after_half", "stationary", "from_spawn"):
                value = getattr(args, f"flight_{setting}")
                if value is not None:
                    report["scenario"]["route"][setting] = value
            if args.flight_motion == "actor":
                report["scenario"]["id"] = "actor-flyover-v1"
                report["scenario"]["route"].update(altitude_agl_m=[3, 30],
                    route_tolerance_m=4, checkpoint_tolerance_m=2)
            if plugin == "aircraft":
                report["scenario"]["route"].update(vehicle="Buzzard", altitude_agl_m=[3, 30])
            if args.flight_stationary:
                for setting in ("start", "end", "via", "step_ms", "motion"):
                    report["scenario"]["route"].pop(setting, None)
                report["scenario"]["route"]["target_speed_mps"] = 0
            if args.flight_input:
                report["scenario"]["route"] = {"motion": "game_input", "keys": args.flight_input,
                                               "hour": args.flight_hour}
                if args.flight_input_reposition:
                    report["scenario"]["route"]["start"] = args.flight_start
    report_path = run / "run.json"
    raw_frames = run / "presents.csv"
    save_report(report_path, report)
    game = monitor = None
    try:
        environment = os.environ.copy()
        environment.pop("BENCHMARK_FRAME_FILE", None)
        environment.update(BENCHMARK_RUN_DIR=str(run), BENCHMARK_METRICS_DIR=str(metrics_dir))
        if save:
            original_hash = tree_digest(save)
            copy = run / "data" / save.parent.name / "saves"
            shutil.copytree(save, copy)
            if tree_digest(copy) != original_hash:
                raise RuntimeError("Save snapshot changed while being copied")
            report["save_sha256"] = original_hash
            environment["VICTORY_DATA_DIR"] = str(run / "data")
        if hook:
            shutil.copytree(hook, run / "shvi")
            environment.update(
                VICTORY_GAME_DIR=str(game_exe.parent),
                VICTORY_LOAD_DLLS=str(run / "shvi" / "shvi_core.dll"),
                BENCHMARK_SHVI_ROOT=str(run),
            )
        if report["frame_source"]:
            environment["BENCHMARK_FRAME_FILE"] = str(raw_frames)
        if args.scenario:
            (run / "shvi/plugins/hello_engine.asi").unlink()
            shutil.copy2(scenario_plugin, run / "shvi/plugins")
            environment["BENCHMARK_SCENARIO_SECONDS"] = str(args.seconds)
            environment["BENCHMARK_SCENARIO_STARTUP_TIMEOUT"] = str(args.startup_timeout)
            if args.scenario == "flyover":
                if plugin == "aircraft":
                    environment["SHVI_EXPERIMENTAL_VEHICLE"] = "1"
                environment.pop("BENCHMARK_FLIGHT_VIA", None)
                if args.flight_via:
                    environment["BENCHMARK_FLIGHT_VIA"] = ";".join(" ".join(map(str, point)) for point in args.flight_via)
                environment.update(BENCHMARK_FLIGHT_START=" ".join(map(str, args.flight_start)),
                                   BENCHMARK_FLIGHT_END=" ".join(map(str, args.flight_end)),
                                   BENCHMARK_FLIGHT_TRACE=str(int(bool(args.flight_trace))),
                                   BENCHMARK_FLIGHT_STATIONARY=str(int(bool(args.flight_stationary))),
                                   BENCHMARK_FLIGHT_FROM_SPAWN=str(int(bool(args.flight_from_spawn))),
                                   BENCHMARK_FLIGHT_INPUT=str(int(bool(args.flight_input))),
                                   BENCHMARK_FLIGHT_INPUT_REPOSITION=str(int(args.flight_input_reposition)),
                                   BENCHMARK_FLIGHT_SMOOTH=str(int(args.flight_motion in {"smooth", "actor"})),
                                   BENCHMARK_FLIGHT_ACTOR=str(int(args.flight_motion == "actor")),
                                   BENCHMARK_FLIGHT_HOUR=str(args.flight_hour),
                                   BENCHMARK_FLIGHT_HOUR_AFTER_HALF=str(
                                       args.flight_hour if args.flight_hour_after_half is None
                                       else args.flight_hour_after_half),
                                   BENCHMARK_FLIGHT_WEATHER=str(FLIGHT_WEATHER.get(args.flight_weather, 0)),
                                   BENCHMARK_FLIGHT_WEATHER_AFTER_HALF=str(
                                       FLIGHT_WEATHER.get(args.flight_weather_after_half, 0)),
                                   BENCHMARK_FLIGHT_STEP_MS=str(args.flight_step_ms))
            launch_keys = "10:Enter"
            if args.launch_enter_retry is not None:
                launch_keys += f",{args.launch_enter_retry}:Enter"
            environment.update(VICTORY_CONTROLS="keyboard", VICTORY_KEYS=launch_keys)
            for setting in ("VICTORY_KEYS_FROM", "VICTORY_KEYS_FILE", "VICTORY_INPUT_REPLAY"):
                environment.pop(setting, None)
            if args.flight_input:
                (run / "flight-input.txt").touch()
                environment["VICTORY_KEYS_FILE"] = str(run / "flight-input.txt")
            report["scenario"]["launch_input"] = environment["VICTORY_KEYS"]
        if args.cache:
            environment["VICTORY_CACHE_DIR"] = str(args.cache.resolve())
        with (run / "load.jsonl").open("w", encoding="utf-8") as load_log, \
                (run / "load.stderr.log").open("wb") as load_errors, \
                (run / "victory.log").open("wb") as game_log:
            monitor = LoadMonitor(load_log, load_errors)
            monitor.wait_for_idle(args)
            command = [executable, *args.target_arg]
            if victory_mode:
                command = [executable, "run", game_exe, "--execute", *args.target_arg]
                if args.title_arg:
                    command += ["--", *args.title_arg]
            game = subprocess.Popen(command, env=environment, cwd=cwd or (run if hook else executable.parent),
                                    stdout=game_log, stderr=subprocess.STDOUT)
            if args.scenario:
                disturbed = wait_for_scenario(game, run, args, monitor, report)
            else:
                wait_for_ready(game, run / "shvi" / "shvi.log" if hook else None, args, monitor)
                start = time.perf_counter_ns()
                end = start + args.seconds * 1_000_000_000
                report.update(status="recording", capture_start_qpc_ns=start, capture_end_qpc_ns=end)
                save_report(report_path, report)
                print(f"Recording {args.seconds} s", flush=True)
                disturbed = False
                while time.perf_counter_ns() < end:
                    entry = monitor.sample("capture", args, game.pid)
                    if entry["qpc_ns"] < end:
                        disturbed |= entry["overloaded"]
                    if game.poll() is not None:
                        raise RuntimeError(f"Target exited during capture ({game.returncode})")
            report["status"] = "contaminated" if disturbed else "complete"
    except KeyboardInterrupt:
        report.update(status="cancelled", reason="Interrupted by operator")
    except (ValueError, OSError, RuntimeError, subprocess.SubprocessError) as error:
        report.update(status="failed", reason=str(error))
    finally:
        for process in (game, monitor.process if monitor else None):
            try:
                terminate(process)
            except (OSError, subprocess.SubprocessError) as error:
                message = f"Cannot stop PID {process.pid}: {error}"
                report.setdefault("cleanup_errors", []).append(message)
                report.setdefault("reason", message)
                report["status"] = "failed"
        if "capture_start_qpc_ns" in report:
            end = report.setdefault("capture_end_qpc_ns", time.perf_counter_ns())
            if report["status"] in {"cancelled", "failed"}:
                end = min(end, time.perf_counter_ns())
                report["capture_end_qpc_ns"] = end
        if "capture_start_qpc_ns" in report and report["frame_source"]:
            try:
                phases = scenario_windows(report["scenario"], end) if args.scenario else ()
                report["summary"] = capture_summary(
                    raw_frames, run / "frames.csv", report["capture_start_qpc_ns"], end, phases
                )
                if report["status"] in {"complete", "contaminated"}:
                    if not report["summary"]:
                        report.update(status="failed", reason="The frame producer did not record frame intervals")
                    elif args.scenario and not all(report["summary"]["phases"].values()):
                        report.update(status="failed", reason="A scenario phase has no frame intervals")
            except (OSError, UnicodeError, csv.Error) as error:
                report.update(status="failed", reason=f"Cannot read frame data: {error}")
        report["finished_utc"] = datetime.now(timezone.utc).isoformat()
        save_report(report_path, report)
    print(f'{report["status"]}: {report_path}')
    if report.get("reason"):
        print(report["reason"])
    return 0 if report["status"] == "complete" else 1


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    target = parser.add_mutually_exclusive_group(required=True)
    target.add_argument("--executable", type=Path, help="Executable to start")
    target.add_argument("--victory", type=Path, help="Legacy shorthand for --executable with --launcher victory")
    parser.add_argument("--launcher", choices=("direct", "victory"), help="Launch adapter (default: direct)")
    parser.add_argument("--game", type=Path, help="Original title executable for the Victory adapter")
    parser.add_argument("--save", type=Path, help="Optional Victory reference snapshot")
    parser.add_argument("--cwd", type=Path, help="Working directory for a direct target")
    parser.add_argument("--external-frames", action="store_true", help="Expect direct target's Present CSV")
    parser.add_argument("--tools", type=Path, default=Path("local/tools"))
    parser.add_argument("--runs", type=Path, default=Path("runs"))
    parser.add_argument("--cache", type=Path, help="Override Victory's derived data directory")
    parser.add_argument("--arg", "--victory-arg", dest="target_arg", action="append", default=[],
                        help="Repeat with --arg=VALUE to pass arguments to the executable")
    parser.add_argument("--title-arg", action="append", default=[], help="Repeat with --title-arg=VALUE")
    parser.add_argument("--track", choices=sorted(path.stem for path in TRACKS.glob("*.toml")),
                        help="Load a built-in route and its benchmark defaults")
    parser.add_argument("--seconds", type=int)
    parser.add_argument("--scenario", choices=("lighting", "flyover"), help="Let ScriptHook pilot a benchmark scene")
    parser.add_argument("--anchor", type=float, nargs=3, metavar=("X", "Y", "Z"),
                        help="Expected player position after loading the reference save")
    parser.add_argument("--anchor-radius", type=float,
                        help="Maximum distance in metres from --anchor (default 2)")
    parser.add_argument("--flight-start", type=float, nargs=3, metavar=("X", "Y", "Z"))
    parser.add_argument("--flight-end", type=float, nargs=3, metavar=("X", "Y", "Z"))
    parser.add_argument("--flight-via", action="append", type=float, nargs=3, metavar=("X", "Y", "Z"),
                        help="Route waypoint. Repeat in route order. Actor mode uses constant route speed")
    parser.add_argument("--flight-motion", choices=("position", "smooth", "actor", "aircraft"),
                        help="Choose discrete positions, interpolated positions, validated solo flight, or a Buzzard")
    parser.add_argument("--flight-stationary", action="store_true", default=None,
                        help="Measure the loaded scene without moving or freezing the player")
    parser.add_argument("--flight-from-spawn", action="store_true", default=None,
                        help="Start the route at the loaded player position without a setup teleport")
    parser.add_argument("--flight-input", action="append", metavar="START-END:KEY",
                        help="Repeat to drive a timed W/A/S/D or I/J/K/L route through Victory inputs")
    parser.add_argument("--flight-trace", action="store_true", default=None,
                        help="Trace movement calls and save a thread minidump if presentation stalls")
    parser.add_argument("--flight-hour", type=int, help="In-game hour at departure (0 to 23, default 22)")
    parser.add_argument("--flight-hour-after-half", type=int, help="In-game hour at the midpoint (0 to 23)")
    parser.add_argument("--flight-weather", choices=FLIGHT_WEATHER, help="Weather at departure")
    parser.add_argument("--flight-weather-after-half", choices=FLIGHT_WEATHER, help="Weather at the midpoint")
    parser.add_argument("--flight-step-ms", type=int,
                        help="Update interval from 100 to 1000 ms (default 400 for position, 250 for smooth). "
                             "Use 0 in smooth mode to update on every game tick")
    parser.add_argument("--warmup", type=float, help="Seconds after ScriptHook readiness for unattended capture")
    parser.add_argument("--startup-timeout", type=int, default=300,
                        help="Seconds allowed for startup and scene readiness (default 300)")
    parser.add_argument("--launch-enter-retry", type=int,
                        help="Optional second Enter press during scenario startup, in seconds")
    parser.add_argument("--idle-timeout", type=int, default=30)
    parser.add_argument("--max-background-cpu", type=float, default=15)
    parser.add_argument("--max-background-gpu", type=float, default=20)
    args = parser.parse_args()
    args.track_sha256 = None
    if args.track:
        try:
            track_data = (TRACKS / f"{args.track}.toml").read_bytes()
            defaults = tomllib.loads(track_data.decode("utf-8"))
        except (OSError, ValueError) as error:
            parser.error(f"Cannot load track {args.track}: {error}")
        if args.scenario and args.scenario != defaults["scenario"]:
            parser.error("--track conflicts with the selected scenario")
        for key in ("scenario", "seconds", "anchor", "anchor_radius", "flight_motion", "flight_step_ms",
                    "flight_hour", "flight_start", "flight_via", "flight_end"):
            if getattr(args, key) is None and key in defaults:
                setattr(args, key, defaults[key])
        args.track_sha256 = hashlib.sha256(track_data).hexdigest()
        args.launcher = args.launcher or "victory"
    if args.victory is not None:
        if args.launcher == "direct":
            parser.error("--victory cannot use the direct launcher")
        args.executable, args.launcher = args.victory, "victory"
    args.launcher = args.launcher or "direct"
    if args.launcher == "victory":
        if args.game is None:
            parser.error("--launcher victory requires --game")
        if args.cwd is not None or args.external_frames:
            parser.error("--cwd and --external-frames are for direct targets")
    elif args.game or args.save or args.scenario or args.cache or args.title_arg:
        parser.error("--game, --save, --scenario, --cache and --title-arg require --launcher victory")
    if args.seconds is None:
        args.seconds = 30 if args.scenario == "flyover" else 60
    if args.scenario == "flyover":
        args.flight_input_reposition = bool(args.flight_input and args.flight_start is not None
                                            and not args.flight_from_spawn)
        if args.flight_input:
            if args.flight_stationary or args.seconds > 600:
                parser.error("--flight-input requires moving capture of at most 600 seconds")
            inputs = []
            for entry in args.flight_input:
                match = re.fullmatch(r"(\d+(?:\.\d+)?)-(\d+(?:\.\d+)?):([WASDIJKL])", entry.upper())
                if not match:
                    parser.error("--flight-input expects START-END:KEY")
                start, end = map(float, match.groups()[:2])
                if not (0 <= start < end <= args.seconds and end - start <= 60):
                    parser.error("Input must fit within the capture and last no more than 60 seconds")
                inputs.append((start, match[3], end - start))
            args.flight_input = sorted(inputs)
        if args.flight_from_spawn and args.anchor is None:
            parser.error("--flight-from-spawn requires --anchor")
        if args.flight_motion == "aircraft" and (
                args.flight_start is None or args.flight_end is None or args.anchor is None):
            parser.error("Aircraft flight requires --anchor, --flight-start and --flight-end")
        args.flight_start = args.flight_start or DEFAULT_FLIGHT_START
        args.flight_end = args.flight_end or DEFAULT_FLIGHT_END
        args.flight_hour = 22 if args.flight_hour is None else args.flight_hour
        args.flight_motion = args.flight_motion or "position"
        if args.flight_step_ms is None:
            args.flight_step_ms = {"smooth": 250, "actor": 500, "aircraft": 180}.get(args.flight_motion, 400)
        if args.flight_motion == "actor" and (args.flight_stationary or args.flight_input):
            parser.error("Actor flight requires automated movement along the configured route")
        if args.flight_motion == "aircraft" and (args.flight_stationary or args.flight_input or args.flight_from_spawn):
            parser.error("Aircraft flight requires a configured route and automated aircraft control")
        hours = (args.flight_hour, args.flight_hour_after_half)
        every_tick = args.flight_motion == "smooth" and args.flight_step_ms == 0
        if (any(hour is not None and not 0 <= hour <= 23 for hour in hours)
                or not (every_tick or 100 <= args.flight_step_ms <= 1000)):
            parser.error("Flight hour must be 0 to 23 and flight step 100 to 1000 ms (or 0 in smooth mode)")
        if len(args.flight_via or []) > 14:
            parser.error("Flyover accepts up to 14 points via --flight-via")
        points = [args.flight_start, *(args.flight_via or []), args.flight_end]
        if (not all(any(point) and all(map(math.isfinite, point)) for point in points)
                or not all(2 < math.dist(a, b) < math.inf for a, b in zip(points, points[1:]))):
            parser.error("Flyover requires finite world positions with consecutive points more than 2 m apart")
    elif any(value is not None for name, value in vars(args).items() if name.startswith("flight_")):
        parser.error("Flight options require --scenario flyover")
    if args.seconds < 1 or args.idle_timeout < 1 or args.startup_timeout < 1:
        parser.error("Duration and timeouts must be positive")
    if args.launch_enter_retry is not None and (
            not args.scenario or not 10 < args.launch_enter_retry < args.startup_timeout):
        parser.error("--launch-enter-retry requires a scenario and a delay from 11 s to before --startup-timeout")
    if args.warmup is not None and (not math.isfinite(args.warmup) or args.warmup < 0):
        parser.error("--warmup must be a finite non-negative duration")
    if args.scenario and not 8 <= args.seconds <= 3600:
        parser.error("Scenarios require 8 to 3600 seconds")
    if args.scenario and args.warmup is not None:
        parser.error("Scenarios have their own warm-up")
    if args.anchor is not None and (not args.scenario or not all(map(math.isfinite, args.anchor))):
        parser.error("--anchor requires a scenario and three finite coordinates")
    if args.anchor_radius is not None:
        if args.anchor is None or not 0 < args.anchor_radius < math.inf:
            parser.error("--anchor-radius requires --anchor and a finite positive radius")
    else:
        args.anchor_radius = 2
    if not all(0 <= value <= 100 for value in (args.max_background_cpu, args.max_background_gpu)):
        parser.error("Load limits must be percentages in [0, 100]")
    try:
        return record(args)
    except (ValueError, OSError) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    raise SystemExit(main())
