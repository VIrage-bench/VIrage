# Troubleshooting

Each section starts from what you see: the reason printed by `record.py`
(also in `run.json` → `reason`) or what the game shows on screen. The exit
codes and `failure.code` values are listed in [Failure codes](failures.md).

## Logs to send with a bug report

- **VIrage-App**: `VIrage-App.log` next to `VIrage-App.exe`, and a copy in
  each series folder. When a port exits with an error, the App's log shows the
  command it ran, the exit code and the port's last error lines (all of them in
  `port-stderr-<step>.log` in the series folder).
- **The VIrage DLL**: `mods\VIrage\VIrage.log` in the port's mods folder.
- **`virage.exe`**: the run folder (`runs\<id>`), with `run.json`.

## "VIrage-App: the port exited with code 2"

The port printed its usage and stopped: it didn't get the command line it
expects. Ports started directly (`larp.exe`, `vodka.exe`,
`vodka-continued.exe` and other `vodka-*` builds, `victory.exe`, the
Coroq and Kelvaroq engines, and `tequila.exe`) need the game: set the game folder in the App, and
the App starts them as `run <game exe> --execute`. With a port launcher
(`larp-launcher.exe`, `vodka-launcher.exe`), the App starts it as is.

## The App says why a test stopped

When a port does not start, ends with an error or closes without a result, the
App shows the reason in plain words on the Test page and in the test's card. The
exit code and the port's last lines stay in the log. "The port closed without a
result" often means the chosen `.exe` is a launcher that starts the game and
closes itself: choose the port's own `.exe`.

## "The game's settings do not match the preset"

The DLL reads the game's settings before the first flight and compares them with
the preset you chose. The message names each setting that differs, in the game
and in the App. The test goes on, but its result is not rated. Stop it, correct
the settings in the port, and start again.

## "VIrage is installed twice" and "Other mods found"

Before a test the App looks into the port's folders for mods. It only reads file
names, and compares files of the same size with the installed VIrage.

- **Installed twice** (#211): for example one copy in `mods` and one in
  `plugins`. Remove the copy the message names. If both are loaded anyway, the
  second one steps aside and the App tells you. Copies of 1.1.2 and older do not
  know this and get in each other's way.
- **Other mods**: they can change the result or stop the test. For a fair
  comparison, take them out of the folder first. VIrage moves nothing itself.

The App warns, but never blocks the start.

## The port needs an environment variable

Enter it in the build's setup under **Environment variables**, as `NAME=value`,
several separated by a space, a value with spaces in double quotes. Only the
started port gets them. The log shows the names, never the values. Names that
start with `VIRAGE_`, `BENCHFLIGHT_` or `BENCHMARK_` are refused, because the App
sets those itself.

## "Victory could not write a game save"

**What you see.** The run stops with
`Victory could not write a game save; the game's save-failed screen blocks the run`,
and the game shows **Sauvegarde automatique impossible** (*Autosave failed*).

**Since 0.7 this should not happen.** `virage.dll` makes every save the game
asks for complete at once without writing anything (`victory.log` shows
`save writes ... disabled`), so the port never writes a save during a run and
needs no fix for it. If you still see this screen, check that `victory.log`
has that line: the DLL changes nothing on another build than 1.0.2.1.

**Before 0.7**, the game autosaved into the run's data folder. Ports write a
save to a `v<N>.new` folder and rename it, and Windows refuses the rename while
another program (an editor open on the repository, an indexer, a sync client)
has one of its files open. With an older VIrage, pass `--runs` a folder outside
the repository and outside synced folders.

## A benchmark starts every time I launch the game

**What you see.** You start the game normally, and a flight begins about 10 s
after the world is live.

**Why.** The headless `VIrage.asi` of 1.0.0 starts a run whenever a port loads
it. Installed by VIrage-App, it even flies in your own save, with the story and
the autosave still running.

**Fix.** Install 1.0.1 or later with VIrage-App: the mod then only runs when the
app, `virage.exe` or a launcher asks for it. With 1.0.0, click **Uninstall Mod**
in the app after your benchmark, or delete `VIrage.asi` from the port's `mods`
folder.

## The benchmark does not start, and `VIrage.log` says `standby`

The headless DLL was loaded, but nothing asked it for a run. Start the benchmark
from VIrage-App or `virage.exe`, or set `VIRAGE_AUTO=1` and `VIRAGE_EXIT=1` in
the game's environment (see [Launcher contract](launcher.md#start-a-run)).

## LMB hangs when it is started without its launcher

Seen on LMB 0.8.1: `larp.exe` waits until NVIDIA's shader heap size is set, which
LMB's own launcher does. Set it once, then start the benchmark again:

```powershell
larp.exe nv-profile --mb 2048 --heap-only
```

## The game stays on its title screen

`record.py` sends no key: `virage.dll` keeps the startup screens from being
created. Check that `victory.log` shows `virage: startup screens, script
fade-outs, saves, save writes and HUD disabled`. The DLL changes nothing on another build
than 1.0.2.1: the game then stays on its first screen. It must also be in the
game before its first screen: the runner loads it right after starting the
port, and a port that reads a DLL list (`VICTORY_LOAD_DLLS`, `KELVAROQ_LOAD_DLLS`
or `--load-dlls-env`) loads it even earlier. With a very fast port and
`--no-inject`, give the port the DLL list.

## The game stops presenting frames ("No frames presented for 12 s")

See [Diagnose a flyover freeze](development.md#diagnose-a-flyover-freeze).


## Native profile fails at launch

Check that the selected .exe is the built program. Remove run, play and --execute from
the extra arguments. Check the read-only game folder for the selected mode and choose
a separate mods directory. The profile does not build the executable or change global
environment variables. A complete flight and clean exit on each port still need validation.

## "Different port .exe files"

Every run records the SHA-256 of the port's `.exe`. The report and the result's
page show its first characters.

- **One series, different files**: the port was updated between two runs, so the
  average mixes two builds. Fly the series again.
- **One name, different files**: two results carry the same port name but were
  measured with different files. Check that you compare what you meant to.

The same `.exe` is not proof of the same build: some ports keep their code in
DLLs.

## NVIDIA shader heap (#200)

A build that was never started has no value in the NVIDIA driver profile yet. The
driver then uses its own default of 512 MiB, while most ports ask for 2048 MiB.

The Test page of VIrage-App shows the value for every selected build. For a start
script (`.bat`, `.cmd`) it reads the one port program the script names. If the value
is missing or below 2048 MiB, **Set up driver…** asks the port for its own setup
command (`nv-profile`), shows it, and runs it after you confirm. Windows asks for
administrator rights. Afterwards the App reads the value again and only reports
success if the driver has it. You can also copy the command and run it yourself.

VIrage writes no driver setting itself, and nothing happens without the click.
Ports that share a driver profile share the value. Do not compare runs from before
and after the change.

`VIrage-App check-heap <program.exe or start script>` prints the value and its state.
The DLL records both at the start of a run, from the program that hosts the game:

- `nvidia_shader_heap_bytes`: the value in bytes, or null
- `nvidia_shader_heap_state`: `set`, `not_set` (the driver default applies) or
  `unavailable` (no NVIDIA driver, or not readable). Runs of older builds have no state.

The report marks runs with no value or less than 1024 MiB. VODKA reads one bit of the
value (`0x40000000`) instead of a size, so 1024 MiB is right there. The per-program heap is
separate from the disk shader cache.

Idea credit to Meridian. Reading uses NVIDIA NVAPI DRS.
