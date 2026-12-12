<h1 align="center">VIrage</h1>
<p align="center"><img src="assets/brand/virage-wordmark.png" alt="VIrage" width="520"></p>
<p align="center">
  <img src="assets/bench/fast-road.gif" alt="The camera flies a highway into the city at 180 km/h" width="49%">
  <img src="assets/bench/jason-house.gif" alt="The camera walks through Jason's house" width="49%">
</p>
<p align="center"><sub>Two zones of the <a href="tracks/virage-reference.toml">VIrage reference</a>: a highway at 180 km/h and a walk through Jason's house, both replayed the same way on every run.</sub></p>
<p align="center"><strong>Reproducible in-game benchmarks with extensible measurement probes.</strong></p>
<p align="center">Performance results are easy to share. Comparing them is harder when the scene, route, settings or background load change between runs.</p>
<p align="center">Built around a recent, widely known retail game, VIrage replays the same tests under recorded conditions, keeps the raw results and lets teams add their own measurements. It gives people and AI tools a shared format for running more tests, spotting regressions and comparing results.</p>

## Prerequisites

Git, uv and the Build Tools are only needed to run VIrage from a checkout. A
[release](docs/usage.md#install-a-release) already contains the built tools.

| Requirement | Why | Install |
| --- | --- | --- |
| Windows 10/11 x64 | The port, the game and the load sampler are Windows-only | — |
| [Git](https://git-scm.com/) | `prepare_tools.py` fetches the pinned ScriptHook VI revision | `winget install --id Git.Git -e` |
| [uv](https://docs.astral.sh/uv/) | Installs Python 3.12 and the locked dependencies | `winget install --id astral-sh.uv -e` |
| Visual Studio 2022 Build Tools: **Desktop development with C++** (MSVC x64, Windows SDK, CMake) | Builds ScriptHook VI and the benchmark plugins | see below |
| A Victory build that supports `VICTORY_LOAD_DLLS` | Runs the game and loads ScriptHook | build it from the port's repository |
| The game's Xbox 1.0.2.1 files | `--game` points to `game_scarlett_master.exe` in that folder | your own copy |
| Optional: a reference save (`<title id>/saves`) | Every pass starts from the same state | your own save |

Install the tools in one go from a PowerShell window. Accept the UAC prompt
for the Build Tools, then open a new terminal so `git` and `uv` are on PATH.

~~~powershell
winget install --id Git.Git -e --source winget
winget install --id astral-sh.uv -e --source winget
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --source winget `
    --override "--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended --passive --wait"
~~~

Check the result:

~~~powershell
git --version
uv --version
& "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -products * `
    -requires Microsoft.VisualStudio.Workload.VCTools -property installationPath
~~~

The last command must print a Build Tools folder. If it prints nothing, open
Visual Studio Installer, modify Build Tools and tick **Desktop development with C++**.

The port must include our fix for game saves: without it, an editor or any
tool watching the repository can make the game's autosave fail during a run,
and the game then blocks on its save-failed screen. See
[Troubleshooting](docs/troubleshooting.md#victory-could-not-write-a-game-save).

## Quick start

With the [prerequisites](#prerequisites) installed, run these commands from the repository root.

~~~powershell
uv sync --locked
uv run --locked python prepare_tools.py
uv run --locked python record.py --track virage-reference --executable 'D:\Victory\victory.exe' `
    --game 'D:\Game\game_scarlett_master.exe' --save 'D:\Saves\7952987A\saves'
~~~

The VIrage reference flies over six zones in one game launch, each
starting at noon and ending at 22:00: four zones of about 300 m at 5 m/s, a
walk through Jason's house, then 8.6 km of road at 180 km/h. Each zone
starts with a teleport, so any save that loads into the open world works; use
the same save for every run you compare. A full run takes about 11 minutes,
about 7½ of them measured. Results go in `runs/`. See the [installation guide](docs/usage.md)
for launch options and the [scenario guide](docs/scenarios.md)
for track options.

## Benchmark with an agent

Copy this prompt into your coding agent:

~~~text
Use VIrage to measure performance reproducibly.

1. Clone https://github.com/VIrage-bench/VIrage.git and use the same VIrage
   revision throughout. Read AGENTS.md first, then docs/usage.md for setup,
   docs/scenarios.md for tracks, and docs/results.md for interpreting results.
2. Use the same track for every run. Start with --track virage-reference. Pass the
   same local reference save with --save. Check that every run.json
   contains matching save_sha256 and track.sha256 values before comparing.
3. For an A/B comparison, state the single variable under test. Keep the
   machine, resolution, graphics settings, frame-generation settings, and
   warm-up procedure fixed unless that setting is the variable under test.
4. Collect three complete runs per configuration. Exclude failed, cancelled,
   and contaminated runs from the comparison and report why each was excluded.
5. Report mean FPS and p95/p99 frame times for each run, the spread across
   repeats, and paths to run.json and frames.csv. Say when run-to-run
   variation makes the result inconclusive.
~~~

## Documentation

- [Install and run](docs/usage.md)
- [Write a metric collector](docs/collectors.md)
- [In-game scenarios](docs/scenarios.md)
- [Read and compare runs](docs/results.md)
- [Develop](docs/development.md)
- [Troubleshooting](docs/troubleshooting.md)
