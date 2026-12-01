# Install and use VIrage

## Install from a checkout

Install uv on Windows x64. For Victory, also install Git and Visual Studio 2022 Build Tools with **Desktop development with C++**, the x64 compiler and Windows SDK. CMake can come with Build Tools or be available on PATH.

~~~powershell
uv sync --locked
uv run --locked python record.py --help
~~~

Prepare ScriptHook for Victory.

~~~powershell
uv run --locked python prepare_tools.py
~~~

uv selects Python 3.12 from `.python-version`. The runner uses the Python standard library. Preparation fetches and verifies the pinned ScriptHook VI commit and builds the runtime and plugins under `local/tools/`. It reuses an equivalent build. Use `--cmake` to select an executable explicitly.

## Launch an executable

~~~powershell
uv run --locked python record.py --executable 'D:\Kelvaroq\kelvaroq.exe' `
    --arg='D:\Jeu\jeu.exe' --warmup 10 --seconds 60
~~~

Direct mode runs from the executable directory unless you set `--cwd`. Pass arguments one at a time through `--arg=VALUE`. The process must stay alive during capture. Without `--warmup`, press Enter in the terminal when ready to start the countdown.

Direct mode records background load and provides an output directory for external collectors. To use built-in FPS and frametime analysis, pass `--external-frames` and write one row per presentation to the path in `BENCHMARK_FRAME_FILE`, with the CSV header `qpc_ticks,qpc_hz,swap_chain`.

## Record with Victory

Provide a Victory executable with `VICTORY_LOAD_DLLS` support, the supported title’s Xbox 1.0.2.1 files and optionally a local `<title-id>/saves` directory. Keep local inputs under `local/` and captures under `runs/`. Git ignores both directories.

~~~powershell
uv run --locked python record.py --launcher victory --executable 'D:\Victory\victory.exe' --game 'D:\Game\game_scarlett_master.exe' --save "$env:LOCALAPPDATA\victory\data\7952987A\saves"
~~~

For manual capture, load into the game and press Enter in the terminal. The capture starts three seconds after confirmation once the plugin is active. The default is 60 seconds. Use `--seconds` to change it or `--warmup` to start automatically after the first ready tick. The runner stops the Victory process it launched.

Set Victory options through its environment, `--arg=VALUE` or `--victory-arg=VALUE`. Use `--title-arg=VALUE` for title arguments and `--cache` for the derived-data cache. With `--save`, the runner copies and hashes the snapshot and routes Victory to it through `VICTORY_DATA_DIR`. Without it, Victory uses its usual data. The `--victory` shorthand remains supported.

The runner waits for two background-load samples below the limits. A breach during capture marks the run `contaminated`. Defaults are 15% total CPU and 20% for the busiest GPU engine outside Victory. Adjust them with `--max-background-cpu` and `--max-background-gpu`.

See the [scenario guide](scenarios.md) and [results guide](results.md).
