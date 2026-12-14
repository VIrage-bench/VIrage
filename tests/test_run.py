"""Whole runs of record.py against a fake port: no game, no ScriptHook."""

import json
import subprocess
import sys
import time
from pathlib import Path
from types import SimpleNamespace

import pytest

from virage import record

FAKE_PORT = Path(__file__).with_name("fake_port.py")


class FakeMonitor:
    """Background load as the test wants it, instead of the PC's own."""

    process = None
    overloaded = False
    interrupt = False

    def __init__(self, log_file, errors):
        pass

    def wait_for_idle(self, args):
        pass

    def sample(self, phase, args, *exclude):
        if self.interrupt:
            raise KeyboardInterrupt
        time.sleep(0.02)
        return {"qpc_ns": time.perf_counter_ns(), "overloaded": self.overloaded}


@pytest.fixture
def launch(tmp_path, monkeypatch, write_track):
    """Run record.py's command line; returns its exit code and run.json."""
    files = {
        name: tmp_path / name
        for name in (
            "port/victory.exe",
            "game/game.exe",
            "tools/shvi/shvi_core.dll",
            "tools/shvi/virage.dll",
            "tools/shvi/virage_loader.dll",
            "tools/shvi/plugins/hello_engine.asi",
            "tools/shvi/natives/1794606036.json",
            "tools/shvi/scenarios/benchmark_flyover.asi",
            "tools/shvi/revision.txt",
            "title/7952987A/settings.ini",
            "title/7952987A/saves/slot/save.dat",
            "title/7952987A/saves/u/p/SettingsProfileSettings~1",
        )
    }
    for path in files.values():
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("revision\npatch\n", encoding="utf-8")
    port = files["port/victory.exe"].resolve()
    real_popen = subprocess.Popen
    games = []
    environments = []
    commands = []

    def popen(command, **options):
        commands.append(command)
        environments.append(options.get("env") or {})
        games.append(real_popen([sys.executable, FAKE_PORT, *command[1:]], **options))
        return games[-1]

    def start(mode, *extra, executable=None):
        monkeypatch.setenv("FAKE_PORT_MODE", mode)
        arguments = {
            "--executable": executable or port,
            "--game": files["game/game.exe"],
            "--tools": tmp_path / "tools",
            "--runs": tmp_path / "runs",
            "--track": write_track(),
        }
        line = [str(part) for pair in arguments.items() for part in pair]
        monkeypatch.setattr(sys, "argv", ["record.py", *line, *extra])
        code = record.main()
        [report] = sorted((tmp_path / "runs").glob("*/run.json"))
        assert all(game.poll() is not None for game in games), "the game was left running"
        return code, json.loads(report.read_text(encoding="utf-8"))

    start.environments = environments
    start.commands = commands
    monkeypatch.setattr(record, "LoadMonitor", FakeMonitor)
    monkeypatch.setattr(record.subprocess, "Popen", popen)
    return start


def speed_up_timeouts(monkeypatch, factor):
    clock = SimpleNamespace(
        monotonic=lambda: time.monotonic() * factor,
        perf_counter_ns=time.perf_counter_ns,
        sleep=time.sleep,
    )
    monkeypatch.setattr(record, "time", clock)


def test_complete_run(launch):
    code, report = launch("complete")
    assert (code, report["status"]) == (0, "complete"), report.get("reason")
    assert [entry["status"] for entry in report["passes"]] == ["complete", "complete"]
    assert report["summary"]["fps_mean"] == pytest.approx(100)
    assert report["summary"]["fps_mean_of_passes"] == pytest.approx(100)
    assert len(report["track"]["sha256"]) == 64


def test_title_settings_without_the_save(launch, tmp_path):
    code, report = launch("complete", "--title-settings", str(tmp_path / "title/7952987A"))
    assert (code, report["status"]) == (0, "complete"), report.get("reason")
    assert len(report["title_settings_sha256"]) == 64
    [environment] = launch.environments
    title = Path(environment["VICTORY_DATA_DIR"]) / "7952987A"
    # The settings come along, never the game save next to them.
    assert (title / "settings.ini").is_file()
    assert (title / "saves/u/p/SettingsProfileSettings~1").is_file()
    assert not (title / "saves/slot").exists()


def test_run_without_a_save_starts_directly(launch, monkeypatch):
    monkeypatch.setenv("VICTORY_KEYS_FILE", "left over from another session")
    code, report = launch("complete")
    assert (code, report["status"]) == (0, "complete"), report.get("reason")
    assert report["save_mode"] == "direct"
    assert len(report["boot_dll_sha256"]) == 64
    [environment] = launch.environments
    run = Path(environment["BENCHMARK_RUN_DIR"])
    # The boot DLL is loaded before ScriptHook, into an empty data folder of the run's own.
    dlls = environment["VICTORY_LOAD_DLLS"].split(";")
    assert [Path(dll).name for dll in dlls] == ["virage.dll", "shvi_core.dll"]
    assert environment["VICTORY_DATA_DIR"] == environment["KELVAROQ_DATA_DIR"] == str(run / "data")
    assert environment["BENCHMARK_CAMERA_ONLY"] == "1"
    # No input of any kind reaches the game.
    assert environment["VICTORY_KEYS"] == environment["KELVAROQ_KEYS"] == ""
    assert "VICTORY_KEYS_FILE" not in environment and "KELVAROQ_KEYS_FILE" not in environment


def test_background_load_contaminates_the_run(launch, monkeypatch):
    monkeypatch.setattr(FakeMonitor, "overloaded", True)
    code, report = launch("loaded")
    assert (code, report["status"]) == (3, "contaminated"), report.get("reason")


@pytest.mark.parametrize(
    ("mode", "number", "name"),
    [
        ("scenario_error", 10, "scenario_error"),
        ("crash", 13, "game_exited"),
        ("save_failed", 15, "save_failed"),
        ("skipped_event", 17, "scenario_mismatch"),
        ("no_frames", 18, "frame_data"),
    ],
)
def test_failed_run(launch, mode, number, name):
    code, report = launch(mode)
    assert (code, report["status"]) == (number, "failed"), report.get("reason")
    assert report["failure"]["code"] == name
    if mode == "scenario_error":
        assert report["failure"]["event"] == "camera_not_on_route"
    if mode == "crash":
        # What finished before the crash stays usable.
        assert report["failure"]["game_exit_code"] == 7
        assert report["failure"]["pass"] == 2
        assert [entry["status"] for entry in report["passes"]] == ["complete", "failed"]
        assert report["passes"][0]["summary"]["fps_mean"] == pytest.approx(100)


def test_frozen_game(launch, monkeypatch):
    speed_up_timeouts(monkeypatch, 10)
    code, report = launch("stall")
    assert (code, report["failure"]["code"]) == (14, "frames_stalled"), report["reason"]


def test_game_that_never_starts_the_flight(launch):
    code, report = launch("silent", "--startup-timeout", "1")
    assert (code, report["failure"]["code"]) == (11, "startup_timeout"), report["reason"]


def test_interrupted_by_the_operator(launch, monkeypatch):
    monkeypatch.setattr(FakeMonitor, "interrupt", True)
    code, report = launch("silent")
    assert (code, report["status"]) == (4, "cancelled")


def test_default_port_settings(launch):
    code, report = launch("complete")
    assert code == 0, report.get("reason")
    [environment] = launch.environments
    assert environment["VICTORY_LOAD_DLLS"] == environment["KELVAROQ_LOAD_DLLS"]
    assert environment["VICTORY_DATA_DIR"] == environment["KELVAROQ_DATA_DIR"]
    assert report["launch"]["load_dlls_env"] == ["VICTORY_LOAD_DLLS", "KELVAROQ_LOAD_DLLS"]
    assert report["launch"]["env_prefix"] == ["VICTORY_", "KELVAROQ_"]
    assert "BENCHMARK_BOOT_FALLBACK" not in environment


def test_other_port_variables(launch):
    code, report = launch("complete", "--load-dlls-env", "OTHER_DLLS", "--env-prefix", "OTHER_")
    assert code == 0, report.get("reason")
    [environment] = launch.environments
    dlls = environment["OTHER_DLLS"].split(";")
    assert [Path(dll).name for dll in dlls] == ["virage.dll", "shvi_core.dll"]
    assert "VICTORY_LOAD_DLLS" not in environment and "KELVAROQ_LOAD_DLLS" not in environment
    assert environment["OTHER_DATA_DIR"] == environment["VICTORY_DATA_DIR"]
    assert "KELVAROQ_DATA_DIR" not in environment


@pytest.mark.parametrize(("mode", "number"), [("complete", 0), ("crash", 13)])
def test_mods_dir_holds_the_loader_for_the_run_only(launch, tmp_path, monkeypatch, mode, number):
    mods = tmp_path / "mods"
    mods.mkdir()
    (mods / "trainer.dll").write_text("theirs", encoding="utf-8")
    monkeypatch.setenv("FAKE_MODS_DIR_CHECK", str(mods / "virage_loader.dll"))
    code, report = launch(mode, "--mods-dir", str(mods))
    assert code == number, report.get("reason")
    [environment] = launch.environments
    assert environment["BENCHMARK_BOOT_FALLBACK"] == "1"
    assert report["launch"]["mods_dir"] == {
        "path": str(mods.resolve()),
        "present": ["trainer.dll"],
        "added": ["virage_loader.dll"],
    }
    assert sorted(path.name for path in mods.iterdir()) == ["trainer.dll"]
    assert (mods / "trainer.dll").read_text(encoding="utf-8") == "theirs"


def test_mods_dir_left_over_loader_blocks_the_run(launch, tmp_path):
    mods = tmp_path / "mods"
    mods.mkdir()
    (mods / "virage_loader.dll").write_text("old", encoding="utf-8")
    with pytest.raises(SystemExit) as stopped:
        launch("complete", "--mods-dir", str(mods))
    assert stopped.value.code == 2
    assert (mods / "virage_loader.dll").read_text(encoding="utf-8") == "old"


def test_port_that_never_loads_the_hook(launch, monkeypatch):
    speed_up_timeouts(monkeypatch, 100)
    code, report = launch("no_hook")
    assert (code, report["failure"]["code"]) == (20, "hook_not_loaded"), report["reason"]


def test_unknown_track_is_a_usage_error():
    result = subprocess.run(
        [sys.executable, record.ROOT / "record.py", "--executable", "x", "--game", "x"]
        + ["--track", "no-such-track"],
        capture_output=True,
    )
    assert result.returncode == 2


def test_minixs_defaults_and_run_subcommand(launch, tmp_path, monkeypatch):
    minixs = (tmp_path / "port/MiniXS.exe").resolve()
    minixs.write_text("exe", encoding="utf-8")
    monkeypatch.setenv("LARP_INPUT_SCRIPT", "leftover.txt")
    monkeypatch.setenv("LARP_DATA_DIR", "leftover-data")
    code, report = launch("complete", executable=minixs)
    assert code == 0, report.get("reason")
    [command] = launch.commands
    [environment] = launch.environments
    assert command[:4] == [minixs, "run", (tmp_path / "game/game.exe").resolve(), "--execute"]
    assert report["launch"]["subcommand"] == "run"
    assert report["launch"]["load_dlls_env"] == ["LARP_LOAD_DLLS", "VICTORY_LOAD_DLLS"]
    assert report["launch"]["env_prefix"] == ["LARP_", "VICTORY_"]
    assert environment["LARP_LOAD_DLLS"] == environment["VICTORY_LOAD_DLLS"]
    assert environment["LARP_DATA_DIR"] == environment["VICTORY_DATA_DIR"]
    assert environment["LARP_CONTROLS"] == "keyboard"
    assert environment["LARP_KEYS"] == ""
    assert environment["LARP_NO_MODS"] == "1"
    assert "LARP_INPUT_SCRIPT" not in environment


def test_minixs_play_subcommand_and_log_capture(launch, tmp_path, monkeypatch):
    minixs = (tmp_path / "port/MiniXS.exe").resolve()
    minixs.write_text("exe", encoding="utf-8")
    external_log = tmp_path / "logs/minixs-play-20261214-120000.log"
    monkeypatch.setenv("FAKE_PORT_LOG_FILE", str(external_log))
    code, report = launch(
        "complete",
        "--arg=--res",
        "--arg=1080p",
        "--arg=--dlss",
        "--arg=quality",
        "--title-arg=-skipToIIS",
        executable=minixs,
    )
    assert code == 0, report.get("reason")
    [command] = launch.commands
    assert command == [
        minixs,
        "play",
        (tmp_path / "game/game.exe").resolve(),
        "--res",
        "1080p",
        "--dlss",
        "quality",
        "--",
        "-skipToIIS",
    ]
    assert report["launch"]["subcommand"] == "play"
    assert report["launch"]["port_log"] == external_log.name
    run_dir = Path(launch.environments[0]["BENCHMARK_RUN_DIR"])
    assert (run_dir / external_log.name).is_file()


def test_minixs_play_detects_save_failure_from_secondary_log(launch, tmp_path, monkeypatch):
    minixs = (tmp_path / "port/MiniXS.exe").resolve()
    minixs.write_text("exe", encoding="utf-8")
    external_log = tmp_path / "logs/minixs-play-20261214-120001.log"
    monkeypatch.setenv("FAKE_PORT_LOG_FILE", str(external_log))
    code, report = launch("save_failed_secondary", "--arg=play", executable=minixs)
    assert (code, report["failure"]["code"]) == (15, "save_failed"), report.get("reason")
