# In-game scenarios

These scenarios use the [Victory and ScriptHook adapter](usage.md#record-with-victory).

## Lighting

Victory sends Enter ten seconds after input initialization. ScriptHook waits for player and camera readiness, sets noon and warms up for eight seconds. By default the scenario measures 30 seconds at noon and 30 seconds at 22:00, including the night transition. It checks the clock, position and camera angle at phase boundaries.

~~~powershell
uv run --locked python record.py --launcher victory --executable 'D:\Victory\victory.exe' --game 'D:\Game\game_scarlett_master.exe' --save "$env:LOCALAPPDATA\victory\data\7952987A\saves" --scenario lighting
~~~

Use `--anchor X Y Z` to validate the loaded player position. By default it must be within two metres. The surrounding game world continues running. The report summarizes phases separately. Frametime intervals crossing a phase transition are excluded from per-phase statistics.

## Solo player flyover

`--flight-motion actor` launches the playable character into a low-altitude flight without a vehicle. The game loads the departure area and ScriptHook adjusts the target and speed of `TASK_FLY_TO_COORD` from the observed position. The scenario disables gravity and collision for the player during flight. It records roughly one sample per second in `flight-actor.csv` and checks that the player is out of vehicles, 3 to 30 m above ground and within 4 m of the route. Checkpoints require an error of no more than 2 m.

The built-in [Atlantic track](../tracks/atlantic.toml) follows Atlantic Avenue
from Washington Beach toward Ocean Beach for 300 seconds. Select it with
`--track atlantic`. It selects the Victory launcher unless you specify one.
Use a compatible local reference save or prepare the same starting state.
The track sets an anchor and rejects a run if the player starts outside its
tolerance.

~~~powershell
uv run --locked python record.py --track atlantic --executable 'D:\Victory\victory.exe' `
    --game 'D:\Game\game_scarlett_master.exe' --save 'D:\Saves\7952987A\saves'
~~~

Track files live under `tracks/`. They keep the route, timing, motion mode
and starting conditions with the runner. Explicit command-line settings
override the track defaults. Repeating `--flight-via` on the command line
replaces the full waypoint list. The run report records the selected track
name, its source file hash and the effective settings.

## Buzzard flyover

`--flight-motion aircraft` boards a Buzzard and controls its velocity. Choose a clear departure area near the save. Takeoff is outside capture. The scenario checks altitude, boarding and camera tracking. Measurements are in `shvi/shvi.log`.

~~~powershell
uv run --locked python record.py --launcher victory --executable 'D:\Victory\victory.exe' `
    --game 'D:\Game\game_scarlett_master.exe' --save 'D:\Saves\7952987A\saves' `
    --scenario flyover --flight-motion aircraft --seconds 300 `
    --anchor 2010.0856 1596.4576 25.2467 --anchor-radius 25 `
    --flight-start 1876 1611 8 --flight-via 1874 1549 15 `
    --flight-via 1871 1470 15 --flight-via 1872 1355 15 `
    --flight-via 1873 1250 15 --flight-end 1874 1125 15
~~~

## Movement and diagnostics

The default position mode starts near the Key Lento intersection, sets 22:00 and waits eight seconds. Its default 30-second path moves about 45 m at roughly Z = 9, with updates every 400 ms. Use `--launch-enter-retry` for a second startup Enter. Use `--flight-stationary` for a diagnostic stationary run under `runs/diagnostics`. Use `--flight-from-spawn` with `--anchor` to start from the loaded position.

`--flight-input START-END:KEY` repeats timed Victory inputs within the capture. Use W/A/S/D for movement and I/J/K/L for camera direction. The runner checks movement at each quarter and writes a position sample to `flight-path.csv` about once per second. An explicit `--flight-start` places the player before the input sequence.

~~~powershell
$keys = 'WAASDDWWSSAD'
$route = for ($start = 0; $start -lt 300; $start += 8) {
    '--flight-input'
    $end = [Math]::Min(300, $start + 8)
    $key = $keys[([int]($start / 8) % $keys.Length)]
    "$start-${end}:$key"
}
uv run --locked python record.py --launcher victory --executable 'D:\Victory\victory.exe' `
    --game 'D:\Game\game_scarlett_master.exe' `
    --save "$env:LOCALAPPDATA\victory\data\7952987A\saves" `
    --scenario flyover --seconds 300 --anchor -2352.7126 -5522.3672 7.0180 `
    --anchor-radius 15 --flight-start -2290.88 -5558.72 9 @route
~~~

The route coordinates use [the community map](https://api.github.com/repositories/1466270697) by fbritoferreira ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)).

~~~powershell
uv run --locked python record.py --launcher victory --executable 'D:\Victory\victory.exe' --game 'D:\Game\game_scarlett_master.exe' --save "$env:LOCALAPPDATA\victory\data\7952987A\saves" --scenario flyover
~~~

Set start and end with `--flight-start` and `--flight-end`. Repeat `--flight-via` in route order. Duration controls target speed. The solo actor follows a distance-based schedule. The position modes allocate equal time per leg. `smooth` interpolates turns and updates every 250 ms by default. Set `--flight-step-ms 0` for every-tick updates in smooth mode. `--anchor-radius` sets the allowed startup deviation.

Use `--flight-hour` and `--flight-hour-after-half` to control the clock. `--flight-weather` and `--flight-weather-after-half` accept `sunny`, `overcast` or `fog`. Position modes check the player and camera at 25%, 50%, 75% and 100%. The report includes observed game state and nearby population counts when available. A count of −1 means unavailable or truncated. The runner stops capture after twelve seconds without a frame. See [freeze diagnostics](development.md#diagnose-a-flyover-freeze).
