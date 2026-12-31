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
- `auto_start`, `exit_after_run`, the overlay window, beeps and snapshots are
  not available.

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
