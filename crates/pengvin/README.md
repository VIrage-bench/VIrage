# VIrage for PengVIn

VIrage's benchmark as a native mod: the same routes, camera flight, frame
measurement, reports and verifier as `VIrage.asi`.

## Use

1. Turn the mod on and start the game (mod interface 1.6 or newer).
2. Load a save and stand in the world, not in a menu.
3. Press **Ctrl+F8** (the key can be changed in the settings). The route is
   flown and the player is put back. Press it again to cancel.

The mod's settings hold the route and the number of measured runs. With more
than one run, the route is flown once unmeasured first.

## Automatic runs

`pengvin run --benchmark-mod virage` starts the game, flies the route of the
mod's settings, closes the game and exits with VIrage's code: 0 when every
measured run is valid, 21 when one is not, 22 when the benchmark could not
start ([failures](../../docs/failures.md)). It needs a PengVIn version that has
the option.

As on Windows, such a run starts in a new game: no menus, no prologue, no HUD,
and no save is loaded or written.

PengVIn does this with three commands of the mod. It calls
`mod.virage.benchmark-run` before the game starts,
`mod.virage.benchmark-status` until the benchmark ended and then
`mod.virage.benchmark-results`, whose scores its launcher lists. In a running
game the first is refused.

## Files

All in the mod's data folder:

- `VIrage/results/`: one folder per series, with `report.html`
- `VIrage/VIrage.log`
- `VIrage.ini`: optional, the settings of [`VIrage.ini`](../../VIrage.ini).
  Route and number of runs come from the mod's settings; choose "From
  VIrage.ini" to fly the file's route.
- `routes/`, `tracks/`: optional, your own

## Cost

Both hooks are behind a gate that is closed until the key is pressed and
again after the flight. The log gives what they cost during each series.

## What is not measured here

The reports say so where it applies:

- Frame generation, before mod interface 1.12: older versions do not count the
  pictures sent to the screen, so no run can be sealed as a validated preset.
- The upscaler in use, GPU load and video memory.
- The overlay window, beeps and snapshots are not available. `auto_start` and
  `exit_after_run` have no effect; see [Automatic runs](#automatic-runs).

## The title's graphics settings

PengVIn changes two of the twelve places in the title's code that the settings
reader checks, to apply its own console profile and output size.
[`src/patches.rs`](src/patches.rs) holds exactly what it writes there. The
reader runs when each place holds the title's code or one of these changes,
and the run document says which. If a PengVIn version writes anything else,
the reader stays off and every run records its settings as unavailable.

## Build

```sh
cargo build --release --locked --manifest-path crates/pengvin/Cargo.toml
```

A mod folder holds `mod.toml` and `libvirage_pengvin.so`.
