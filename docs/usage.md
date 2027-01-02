# Install and use VIrage

## Install a release

Download `virage-v<version>-win-x64.zip` from the
[releases page](https://github.com/VIrage-bench/VIrage/releases) and unpack it.
It needs no Python, Git or Build Tools. Run `virage.exe` with the options this
guide gives for `record.py`:

~~~powershell
.\virage.exe --track virage-reference --executable 'D:\Victory\victory.exe' `
    --game 'D:\Game\game_scarlett_master.exe'
~~~

Keep the folder together: `virage.exe` uses the `tools` and `tracks` folders next
to it. Results go in `runs\` in the current folder. The executables are not
signed, so Windows or an antivirus may warn about them. Compare the zip's
`Get-FileHash` value with `SHA256SUMS` from the release page.

## Install the Python package

`uvx virage-bench` runs VIrage from [PyPI](https://pypi.org/project/virage-bench/)
without installing it; `uv tool install virage-bench` or `pip install virage-bench`
installs the `virage` command. The options are the same as for `record.py`. The
package has the built tools and the tracks, and only exists for Windows x64.

## Install from a checkout

Install the [prerequisites](../README.md#prerequisites) first: Git, uv, Rust and Visual Studio 2022 Build Tools with **Desktop development with C++** (the MSVC linker and Windows SDK Rust uses), all available through winget.

~~~powershell
uv sync --locked
uv run --locked python record.py --help
~~~

Build `virage.dll` (Rust, `crates/asi`) and `VIrage-App.exe`:

~~~powershell
uv run --locked python prepare_tools.py
~~~

uv selects Python 3.12 from `.python-version`. The runner uses the Python standard library. Preparation builds `virage.dll` with `cargo` into `local/tools/`; cargo rebuilds only what changed. Nothing else is built or downloaded: VIrage uses no ScriptHook and no C++ since 0.7.

## Record with Victory

Pass the port executable as `--executable` and the main game executable as `--game`. VIrage uses the latter’s parent directory for the game files. Both paths are required. Use a [port](../README.md#which-ports-work) and the supported title’s Xbox 1.0.2.1 files. Keep local inputs under `local/` and captures under `runs/`. Git ignores both directories.

~~~powershell
uv run --locked python record.py --track virage-reference --executable 'D:\Victory\victory.exe' `
    --game 'D:\Game\game_scarlett_master.exe'
~~~

A track file supplies the route and measurement conditions. `virage-reference`
is the common baseline (the camera flies alone over six zones); `atlantic` and
`atlantic-day-night` fly a single longer route. See [track configuration](scenarios.md).

## How long a run takes

`virage-reference` takes about 14 minutes from launch to the report: about
80 s to load, then for each zone about 20 s to get there and warm up before
its measured flight. Four zones fly 51 to 60 s each, the walk through Jason's
house 46 s and the road at 150 km/h (206 s) then 220 km/h (140 s): about 10½ minutes measured. A first
launch that still prepares shaders, a slow disk or the wait for the PC to be
idle make it longer. `record.py` prints the expected duration of the chosen
track before it starts the game.

## What a run does

During a track, VIrage asks Windows to keep the display awake. This helps
avoid frame stalls when a long automated flight crosses the display idle
timeout. The request ends when the track finishes or is cancelled. It does
not change your power plan. If Windows refuses, VIrage logs a warning and
continues the flight. Start with the display on. Waking a sleeping display
mid-flight can still interrupt presentation.

1. The runner waits for the PC to be idle (`--max-background-cpu`, `--max-background-gpu`, `--idle-timeout`), creates the run folder in `runs/` and an empty data folder for the game inside it.
2. It starts the port with the game and loads `virage.dll`, the VIrage DLL, into it: into whichever process of the port runs the title's code, the started one or one it starts (a launcher's engine child, or an engine that starts itself again). A port that reads a DLL list (`VICTORY_LOAD_DLLS`, `KELVAROQ_LOAD_DLLS` or `--load-dlls-env`) loads the same file a little earlier; with `--mods-dir` the port loads it from its mods folder instead.
3. Once the game is in memory, `virage.dll` changes it there, never on disk, and only on build 1.0.2.1:
   - the startup screens (legal notices, profile, "press a key", setup) are never created, so no key is sent;
   - the game lists no save, so every run is a new game, even if the port provides a save, and every save it asks to write completes without writing, so no save is ever written;
   - the prologue scripts (opening cinematic, prison scene and its messages) never start, and script fade-outs are off;
   - the gameplay HUD (area names, status bars, radar) is not drawn.
4. `virage.dll` then reads the track and flies it: for each pass, the scripted camera is shown on the route, the world streaming around it. It writes a run document per pass into `virage/` in the run folder, then ends the game with the run's [exit code](failures.md#one-table-for-every-launcher).
5. The runner samples the background load meanwhile, then writes `run.json` from the run documents. See the [results guide](results.md).

Set port options through its environment, `--arg=VALUE` or `--victory-arg=VALUE`. Use `--title-arg=VALUE` for title arguments and `--cache` for the derived-data cache.

## All options

| Option | Default | Use |
| --- | --- | --- |
| `--track NAME_OR_PATH` | required | A built-in track (`virage-reference`, `atlantic`, …) or a TOML file. See the [scenario guide](scenarios.md). |
| `--executable PATH` (`--victory`) | required | The port that runs the game. |
| `--game PATH` | required | The game's `game_scarlett_master.exe`; its folder holds the game files. |
| `--title-settings PATH` | none | A `<data>/<title id>` folder whose game and profile settings the run starts with (`settings.ini`, `storage/settings`, profile settings). Saves next to them are never copied. |
| `--arg VALUE` (`--victory-arg`) | none | One argument for the port. Repeat it. |
| `--title-arg VALUE` | none | One argument for the game. Repeat it. |
| `--cache PATH` | the port's | The port's derived-data (shader) cache. |
| `--tools PATH` | `local/tools` | The built tools from `prepare_tools.py`. |
| `--runs PATH` | `runs` | Where run folders go. |
| `--load-dlls-env NAME` | `VICTORY_LOAD_DLLS`, `KELVAROQ_LOAD_DLLS` | The variable the port reads its DLL list from. Repeat it. See [Other ports](#other-ports). |
| `--env-prefix PREFIX` | `VICTORY_`, `KELVAROQ_` | The prefix of the port's data, cache and key settings. Repeat it. |
| `--mods-dir PATH` | none | A folder whose DLLs the port loads by itself. |
| `--no-inject` | off | Do not load `virage.dll` into the port from the runner; rely on the port's DLL list or `--mods-dir`. (`--inject`, from 0.6, is now the default and still accepted.) |
| `--inject-early` | off | Load `virage.dll` into the port as soon as the title is mapped, before its code runs. See [Vulkan ports](#vulkan-ports). |
| `--no-execute` | off | Start the port with `run <game>`, without `--execute`. |
| `--hook-timeout SECONDS` | 90 | Time allowed until `virage.dll` is in the game. Raise it for a port that prepares shaders before it loads the title. |
| `--startup-timeout SECONDS` | 300 | Time allowed to reach the first flight event. |
| `--idle-timeout SECONDS` | 30 | Time allowed for the PC to become idle before the launch. |
| `--max-background-cpu PERCENT` | 15 | Total CPU from other programs above which the run waits, or is marked `contaminated` if it happens during the capture. Windows' own `System`, `Memory Compression` and `dwm` processes count only before the launch. |
| `--max-background-gpu PERCENT` | 20 | The same for the busiest GPU engine outside the port, on the GPU the port renders on. |
| `--wpr` | off | Record a Windows diagnostic trace (administrator terminal). See [Diagnose a flyover freeze](development.md#diagnose-a-flyover-freeze). |

## Environment variables

| Variable | Use |
| --- | --- |
| `VIRAGE_*`, `BENCHMARK_*` (and legacy `BENCHFLIGHT_*`) | Set by the runner for each run (track, run folder, harness mode). Do not set them by hand; the runner drops any left in the shell. |


## Record with the Kelvaroq engine

`kelvaroq-engine.exe` takes the same command line as Victory. The runner also sets each `VICTORY_*` input under its `KELVAROQ_*` name, so pass the engine as `--executable` directly. `--title-settings` with the player's Kelvaroq data folder is optional: the runner then copies `settings.ini`, `storage/settings` and the profile settings into the run's data folder, never the game saves next to them.

~~~powershell
uv run --locked python record.py --track virage-reference `
    --executable 'C:\Program Files\Kelvaroq\native\kelvaroq-engine.exe' `
    --game 'D:\Game\game_scarlett_master.exe' `
    --title-settings "$env:LOCALAPPDATA\Kelvaroq\data\7952987A"
~~~

Kelvaroq's own launcher stops a run after about 30 s without a new event. That cuts the 172-second fast drive short, so run a complete `virage-reference` capture through `record.py`.

## Record with MiniXS

`MiniXS.exe` (larp) is recognised by its name: the runner sets its settings under `LARP_*` as well as `VICTORY_*`. It starts `MiniXS.exe run <game> --execute` by default, and `MiniXS.exe play <game>` when the first `--arg` is `play` or when a `play`-only flag such as `--res`, `--dlss` or `--fps` is passed. The separate log that `play` names on its console is copied into the run folder.

## Without ScriptHook

Since 0.6 `virage.dll` flies the route and captures the frames itself, and since 0.7 it is the only way: ScriptHook VI, the C++ plugins and `--scripthook` are gone. Every route is flown by the camera; tracks written for the former `actor`, `position` or `smooth` motions still load and are flown by the camera too.

## Other ports

The runner gives the port the DLL to load (`virage.dll`) in `VICTORY_LOAD_DLLS` and `KELVAROQ_LOAD_DLLS`, and its data, cache and key settings under the `VICTORY_` and `KELVAROQ_` prefixes. For another port, set what it reads:

| Option | Use |
| --- | --- |
| `--load-dlls-env NAME` | The variable the port reads its DLL list from. Repeat it for several. It replaces the two defaults. |
| `--env-prefix PREFIX` | The prefix of the port's settings, such as `OTHER_` for `OTHER_DATA_DIR`. Repeat it for several. It replaces the two defaults. |
| `--no-inject` | By default the runner loads `virage.dll` into every port itself, as well as giving it the DLL list: a port that reads the list loads the same file earlier. The runner waits until a thread runs the title's code, in the started process or any process it starts, directly or not, and loads the DLL into that process unless it already holds `virage.dll`. It keeps watching, so an engine that starts again in a new process gets the DLL there too. `run.json` lists where it went (`launch.inject_targets`). If injection fails, the run stops with `hook_not_loaded`. `--no-inject` leaves loading to the port alone. With `--mods-dir` the runner does not inject. |
| `--mods-dir PATH` | The folder whose DLLs the port loads by itself. The runner puts `virage.dll` there for the run, and removes it at the end, whatever the outcome. There, `virage.dll` patches the game from its own thread. |

With `--mods-dir`, the runner never touches the files already in the folder. It lists them in `run.json` (`launch.mods_dir.present`) and warns that other mods may change the measurement. It refuses to start if a `virage*.dll` file from an earlier run is still there: delete it with the port closed. A port that calls no function of the DLLs it loads gets the startup patches from a thread of `virage.dll`; if the port loads it after the game showed its first screens, they come too late, and the run cannot reach the world.

When `virage.dll` is not in the game 90 s after launch (`--hook-timeout`; it writes `virage-loaded.txt` in the run folder as soon as it loads), the run stops with failure `hook_not_loaded` (code 20).

For Darner, start it once by hand and let it build its shaders. Check that the mods folder exists. Then run the following command in PowerShell.

~~~powershell
$env:DARNER_MODS_DIR = "$env:LOCALAPPDATA\darner\mods"
$env:DARNER_DEPTH_OF_FIELD = 'off'
uv run --locked python record.py --track virage-reference `
    --executable 'D:\darner\native\darner.exe' `
    --game 'D:\Game\game_scarlett_master.exe' `
    --env-prefix DARNER_ `
    --mods-dir "$env:DARNER_MODS_DIR"
~~~

- Point the runner at `native\darner.exe`. The downloaded launcher builds that executable, starts it and exits.
- `DARNER_DEPTH_OF_FIELD` is only needed up to Darner v2026.12.27.01, which turns depth of field back on during a flight and can blur the picture.

For Clancy, start it once from its own launcher, and let it make the Native engine and prepare the shaders. Then use the DLL alone, as in the [launcher contract](launcher.md#start-a-run):

1. Empty Clancy's `mods` folder, next to `bin`. Clancy loads every `.dll` and `.asi` in it, and also those in `bin\mods` and `%LOCALAPPDATA%\clancy\mods`.
2. Copy `virage.dll` from the `tools` folder of the VIrage zip into `mods`, and the whole `tracks` folder next to it.
3. In `settings.ini` of Clancy's data folder (`7952987A\settings.ini`), set `motion_blur = off`, `rt_directional_shadows = low` and `rt_local_shadows = low`.
4. Close the launcher and run the following commands in PowerShell, with a new results folder each time.

~~~powershell
$clancy = 'D:\Clancy'
$env:CLANCY_GAME_DIR = 'D:\Game'
$env:CLANCY_DATA_DIR = 'D:\Clancy\data'
$env:CLANCY_CACHE_DIR = 'D:\Clancy\cache'
$env:CLANCY_HOME = $clancy
$env:CLANCY_DLSS_PATH = "$clancy\bin\dlss"
$env:CLANCY_RESOLUTION = '3840x2160'
$env:CLANCY_UPSCALER = 'dlss'
$env:CLANCY_UPSCALER_SCALE = 'quality'
$env:CLANCY_FRAME_GENERATION = 'off'
$env:CLANCY_FRAME_RATE = '1000'
$env:CLANCY_DEPTH_OF_FIELD = 'off'
$env:VIRAGE_AUTO = '1'
$env:VIRAGE_EXIT = '1'
$env:VIRAGE_PRESET = 'portwatch-series-x'
$env:VIRAGE_SERIES_DIR = 'D:\Results\clancy-001'
Start-Process "$clancy\bin\native\clancy-game.exe" -WorkingDirectory "$clancy\bin\native" -Wait
~~~

- This starts the Native engine, Clancy's default. It takes no arguments. For the other engine, start `bin\clancy.exe` with `run "D:\Game\game_scarlett_master.exe" --execute --console series-x`.
- `CLANCY_DEPTH_OF_FIELD` is needed with the Native engine of Clancy v3.1.18 and v3.1.19. Without it, Clancy turns depth of field back on during a flight, so the picture stays blurred or switches between sharp and blurred.
- The data and cache folders are the ones that the launcher uses. With another cache folder, every shader is built again.
- For the short run of about 4 minutes, use `portwatch-short-series-x` as the preset.
- Results are in the folder that `VIRAGE_SERIES_DIR` names, and VIrage's log is `mods\VIrage\VIrage.log`.

The runner waits for two background-load samples below the limits. A breach during capture marks the run `contaminated`. Defaults are 15% total CPU and 20% for the busiest GPU engine outside the game. The game is the started process and every process it starts, directly or not (`run.json` `launch.process_tree`), so an engine that a launcher starts, or that starts itself again, is not background load. When the game starts another process during the run that stays for more than a moment, the load counters restart without it. A sample above the limits that may still include it does not mark the run, but counts as unclear: a pass with more unclear than usable samples is `contaminated` too ([Results](results.md#runner-launches)). Each sample lists the processes left out (`game_pids` in `load.jsonl`). Once the port uses a GPU, only that GPU's engines count: on a laptop whose screen hangs off another GPU (NVIDIA Optimus, MSHybrid and similar), the compositor copying the game's frames to the display GPU is load the game itself causes. The port's GPU is the one its busiest 3D engine runs on, and it stays chosen through idle seconds and ties; another GPU replaces it only once the port loads it by at least 10%. Until then every GPU counts. `load.jsonl` records the choice as `render_adapter` and keeps the busiest engine on the other GPUs as `background_gpu_other_adapters_percent`. From the launch on, the CPU load leaves out three of Windows' own processes: `System` and `Memory Compression` mostly page, zero and compress memory for the game, and `dwm`, the desktop compositor, puts its frames on the screen. `load.jsonl` keeps them as `windows_system_cpu_percent`, `windows_memory_compression_cpu_percent` and `windows_dwm_cpu_percent` (`null` when Windows gives no value). `dwm` also draws every other window, so close videos and animated windows for a run. High memory compression means RAM is nearly full, which can slow the game down, so look at it before you compare runs. Adjust them with `--max-background-cpu` and `--max-background-gpu`. The run lasts as long as the process that runs the title, also when the started process ends before it ([Failure codes](failures.md#which-process-is-the-game)). At the end the runner ends the started process, then any process of the game still running. It leaves a program alone that the port only opened, such as a browser with its changelog, and lists it in `run.json` (`launch.left_running`): one with a visible window, outside the folder of `--executable`, that never ran the title, and whatever that program started. During the run its load is left out like the game's; close it before the next run, where it counts as background.

## Vulkan ports

VIrage hooks the title, never the graphics API, so routes, frame times and run documents are the same on a port that renders with Vulkan. Such a port may differ in how it starts:

~~~powershell
uv run --locked python record.py --track virage-reference `
    --executable 'D:\Port\port.exe' `
    --game 'D:\Game\game_scarlett_master.exe' `
    --no-execute --inject-early --hook-timeout 1800 --startup-timeout 1800
~~~

- `--no-execute`: for a port that takes `run <game>` alone.
- `--inject-early`: for a port that neither reads a DLL list nor has a mods folder. The runner loads `virage.dll` into the process that has the title mapped, and `virage.dll` applies the startup patches at the title's entry point.
- `--mods-dir` instead of `--inject-early`: for a port with its own mods folder, such as WingVIn. WingVIn only keeps memory for hooks for the DLLs it loads itself, so with `--inject-early` the run stops with "no free memory within 2 GB of the function".
- `--hook-timeout` and `--startup-timeout`: for a port that builds pipelines before or while the title loads.

The port's own settings come from the environment the runner is started in; it passes them on. Prepare the port's shaders before a run, or fly a warm-up run first: pipelines built during a pass cost frame time.

VIrage checks frame generation through DXGI present events. If a Vulkan driver presents without DXGI, `frame_generation.status` starts with `unavailable`. Regular presets require a successful check. [PortWatch](portwatch.md) allows an otherwise compliant run to receive a seal marked `(FG not verified)`. Review that result manually. Detected frame generation always prevents a validated seal.

Use `--wpr` from an administrator terminal to [capture a Windows diagnostic trace](development.md#diagnose-a-flyover-freeze).

See the [scenario guide](scenarios.md) and [results guide](results.md).

## Native executables in VIrage-App (experimental)

Choose a separate profile for the built executable and select its launch mode.
Select a mods folder that the native executable already reads. The App installs
VIrage there, but changing this path does not change the native loader's search path.
Hustler receives the game folder through LARP_GAME_DIR and Clancy through CLANCY_GAME_DIR.
Choose local assets only if the built executable finds its own assets. Leave the mode
on Standard for the ordinary launcher, even when both files have the same name.
Only the child receives the selected variable. The optional native_mode field records
the launch contract, never a game path. Mixed modes suppress a comparison verdict.
