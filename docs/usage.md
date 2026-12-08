# Install and use VIrage

## Install from a checkout

Install the [prerequisites](../README.md#prerequisites) first: Git, uv and Visual Studio 2022 Build Tools with **Desktop development with C++** (x64 compiler, Windows SDK, CMake), all available through winget. CMake can also come from PATH.

~~~powershell
uv sync --locked
uv run --locked python record.py --help
~~~

Prepare ScriptHook for Victory.

~~~powershell
uv run --locked python prepare_tools.py
~~~

uv selects Python 3.12 from `.python-version`. The runner uses the Python standard library. Preparation fetches and verifies the pinned ScriptHook VI commit and builds the runtime and plugins under `local/tools/`. It reuses an equivalent build. Use `--cmake` to select an executable explicitly.

## Record with Victory

Pass the port executable as `--executable` and the main game executable as `--game`. VIrage uses the latter’s parent directory for the game files. Both paths are required. Use a Victory-compatible port with `VICTORY_LOAD_DLLS` support, the supported title’s Xbox 1.0.2.1 files and optionally a local `<title-id>/saves` directory. Keep local inputs under `local/` and captures under `runs/`. Git ignores both directories.

~~~powershell
uv run --locked python record.py --track virage-camera --executable 'D:\Victory\victory.exe' `
    --game 'D:\Game\game_scarlett_master.exe' --save 'D:\Saves\7952987A\saves'
~~~

A track file supplies the route and measurement conditions. `virage-camera`
is the common baseline (the camera flies alone); `virage-reference`, the same
zones in the deprecated actor mode, stays to reproduce older results; `atlantic` and
`atlantic-day-night` fly a single longer route. See [track configuration](scenarios.md).

## How long a run takes

`virage-reference` takes about 8 minutes from launch to the report: about
80 s to load, then for each of the five zones about 20 s to get there and warm
up and 51 to 60 s of measured flight (just under 5 minutes in all).
`virage-camera` takes about 11 minutes: its fifth zone, a 46-second walk through
Jason's house, replaces Emerald Spring, and a sixth adds almost 3 minutes of
road at 180 km/h. A first
launch that still prepares shaders, a slow disk or the wait for the PC to be
idle make it longer. `record.py` prints the expected duration of the chosen
track before it starts the game.

Set Victory options through its environment, `--arg=VALUE` or `--victory-arg=VALUE`. Use `--title-arg=VALUE` for title arguments and `--cache` for the derived-data cache. With `--save`, the runner copies and hashes the snapshot and routes Victory to it through `VICTORY_DATA_DIR`. Without it, Victory uses its usual data. The `--victory` shorthand remains supported.

The runner waits for two background-load samples below the limits. A breach during capture marks the run `contaminated`. Defaults are 15% total CPU and 20% for the busiest GPU engine outside Victory. Adjust them with `--max-background-cpu` and `--max-background-gpu`.

Use `--wpr` from an administrator terminal to [capture a Windows diagnostic trace](development.md#diagnose-a-flyover-freeze).

See the [scenario guide](scenarios.md) and [results guide](results.md).
