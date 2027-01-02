# Read and compare results

## Two levels of results

A benchmark writes two kinds of documents, each with its own validator:

| Level | Written by | File | Holds |
| --- | --- | --- | --- |
| Launch | The runner (`record.py`) | `runs/<id>/run.json` | One game launch: status and `failure`, executable and DLL hashes, track and its `sha256`, background load, and `passes` with each pass's QPC window and figures, taken from its run document. `schema` 3 since v1.0 (2 was the v0.7 runner's own frame capture) |
| Run | The in-game VIrage DLL | `run_NN.json` (+ `.csv`, `.txt`) in a series folder | One measured run: frame statistics recomputable from its CSV, the game settings and their seal, telemetry, frame generation, the verifier's checks, `collectors`, and `integrity` hashes. Schema: [`docs/schema/run.v1.schema.json`](schema/run.v1.schema.json), checked by `VIrage-App verify` |

A launcher that starts the game with the DLL alone (no runner) gets only the
run level, plus `series_summary.json` and `report.html` for the series. Read
the run documents, not the HTML: every figure the report shows is in them.
Exit codes are one table for both levels: [Failure codes](failures.md).

Both levels follow the same compatibility rule: adding an optional member
keeps the version; renaming, removing or changing the meaning of one raises
it (`schema` / `schema_version`).

## Runner launches

Each run (one game launch, all the passes of a track) writes to a separate
directory under `runs/`.

| File | Contents |
| --- | --- |
| `run.json` | Executable and `virage.dll` hashes, title-settings hash, track and hash, status, overall summary, and `passes`: each pass's settings, run document, QPC window, status and summary |
| `virage/` | The VIrage DLL's series: per pass (`pass_NN_<name>/` when the track has several), the [run document](#two-levels-of-results) `run_01.json`, its frame times `run_01.csv`, `report.html`, and `series_summary.json`; also the DLL's log `VIrage.log` |
| `diagnostics.etl` | Windows Performance Recorder trace when the run uses `--wpr` |
| `metrics/*.jsonl` | Raw [external collector](collectors.md) samples |
| `load.jsonl` | Background CPU/GPU usage (numbers only, no process names); `game_pids`: the game's processes, left out of it |
| `victory.log` | The port's log |
| `virage/VIrage.log` | The VIrage DLL's log, next to its series |
| `virage-loaded.txt` | Written by `virage.dll` as soon as it is in the game, and how it got there |

Since v1.0 the runner measures nothing itself: the VIrage DLL flies every pass
and writes its run document, and `run.json` takes each pass's window and
figures from it. Frame times are native engine frames, one per frame the game
renders (`camManager::CommitRenderedFrame`), generated frames excluded; the
presents counted from DXGI's event log are reported next to them. Captures of
v0.7 timed DXGI Present calls instead: do not compare the two.

Only frames inside a pass's measured window count. Frames while loading,
warming up or moving between passes are left out. `summary` covers all passes
together (`frames`, `duration_s`, `fps_mean`). Once every pass has a run
document, `fps_mean_of_passes` gives their mean FPS, with each pass counting the
same whatever its length. Each `passes[].summary` copies the pass's own figures
from its run document (`avg_fps`, lows, percentiles, hitches), and
`passes[].document` names that document.
A run's status is `complete` only when every pass is. A failed run keeps the
results of the passes that finished before the failure. Compare runs only when
their `track.sha256` matches.

Compare `complete` runs with the same scene, settings and equivalent initial state. `contaminated` indicates excessive background load, or too few load samples to tell: `passes[].load_samples` counts the `usable` samples of the pass and the `unclear` ones, which were above the limits while a process the port had just started still counted in them. A pass with more unclear than usable samples is `contaminated`, and `reason` says so. Use `failed` and `cancelled` reports for diagnostics. Filter per-sample data using each pass's half-open QPC interval
`[capture_start_qpc_ns, capture_end_qpc_ns)` in `run.json` `passes`.

Exclude runs with `diagnostic: true` from performance comparisons.

## DXGI Present pacing

The optional `dxgi_present_pacing` field covers the entire measured window.
It uses DXGI Present starts on the unique busiest swap chain in the
frame-generation check's `(start, end]` window. For N Presents, `interval_ticks`
contains N + 1 gaps in order, in QPC ticks at `run.qpc_hz`. The first gap
runs from the window start to the first Present, followed by the gaps
between successive Presents and the gap from the last Present to the window
end. The first gap is positive. The final gap is zero if a Present lands
exactly at the end.

The verifier checks the gap count and that the ticks sum to
`run.capture_end_qpc_ticks - run.capture_start_qpc_ticks`. It recomputes p99,
the worst gap and counts strictly above 50 and 100 ms using all gaps.
For example, if Presents stop halfway through a 60-second run, the final
30 seconds count as one gap above both thresholds.

Generated presents are included. These are call times. They cannot establish
when a picture reached the screen and do not enter the native score. Missing
ETW access, loss, timeout, an ambiguous chain or no Presents leave this
section absent. Reports without this field remain valid.

## Time windows and large integers

Every capture window is given in QueryPerformanceCounter nanoseconds
(`*_qpc_ns`), converted from ticks with 128-bit integer arithmetic and
rounded down. Two rules, one for each kind of data:

| Data | Window | Why |
| --- | --- | --- |
| Frames (the DLL's `run_NN.json`, ETW presents) | `(start, end]` | A frame belongs to the interval it ends: the frame presented at `start` closes the warm-up, the one at `end` is the last measured |
| Samples (load, collectors in `metrics/*.jsonl`) | `[start, end)` | A sample taken at `start` describes the measured window, one taken at `end` the next one |

So a frame and a sample stamped with the same QPC on a boundary land on
opposite sides. Filter with the window of the pass the data belongs to;
never span two passes.

The `*_qpc_ns` and `*_qpc_ticks` values are JSON integers and are never
written as floats. They exceed 2^53, the largest integer a JavaScript
`Number` holds exactly: read them as `BigInt` (or with a JSON reader that
keeps 64-bit integers) before subtracting them. Python, Rust and C# read
them exactly.

When a run fails, `failure.code` and the process exit code say why
([Failure codes](failures.md)); then look up its `reason` in
[Troubleshooting](troubleshooting.md).

## Possible FPS limit (#144)

At least five measured seconds and 120 engine frames are required. The mean must be
within 0.3% of a common cap. P95 and P99 can exceed the target frame time
by up to 10%. They must not be more than 1.2% faster than the target.
Otherwise, occasional stalls can pull a faster run down to the cap on average.
Consecutive frames may vary even under a real limiter.
These thresholds caught both 30 FPS examples reported in #205. Other caps,
driver limits and VSync still need confirmation on real runs.
The optional `suspected_fps_cap` field is in FPS. A flat engine cadence can also occur
without a limiter. Check VSync and the port and driver before interpreting a gap.
The report withholds performance verdicts when either side appears capped.
Older run files are evaluated at display time without changing them.

## Optional GPU readings (#201)

The Windows sampler queries [NVIDIA NVML](https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlDeviceQueries.html)
or [AMD ADL2](https://github.com/GPUOpen-LibrariesAndSDKs/display-library)
on its background thread during the measurement, once per elapsed second with no
backfill. It requires a unique name match to the selected DXGI adapter. **GPU sensors
and power limits** in the HTML lists means and peaks per measured run. Power is for
the board in watts, clocks are in MHz, temperature is in °C, and time is seconds
from measurement start. Averages use available samples only. Limits are read once.
All fields can be unavailable. Nothing changes the power limit.
Set VIRAGE_GPU_SENSORS=0 in the launching environment for an overhead control.
Compare repeated, alternating enabled and disabled runs on the same port before release.

The `gpu_sensors.source` field identifies `nvml` or `amd_adl`. Radeon
uses the installed System32 driver and its read-only PMLog query for edge
temperature, graphics and memory clocks, and board power. Multiple display
entries on one PCI device are allowed. Ambiguous devices, an unavailable
driver or no supported channels leave the sensor block null. Unsupported
channels and Radeon power limits stay null. Intel telemetry remains unavailable.
The original GPU sensor proposal came from Meridian (#201).

## Share one verified series (#203)

In Results choose one series or open its detail view and select Export ZIP.
From the command line use VIrage-App export-zip with a single series folder.
For a multi-pass track select one pass folder. Omit --out for a preview.
With --out a new file is required. Add --screenshots to include the verified PNGs.

The app checks the source, stages only run JSON, matching CSV, the recorded flight
file when present, the summary and optional referenced images. It strips labels, free-form notes, host executable names and account or PC fields, replaces series IDs and absolute paths without querying the local user, rebuilds checksums,
the prewarm link, summary and HTML, then checks the archive again. The copy
has different hashes from the original. It does not certify the identity of
the sender. Review custom port manifests, route names and screenshot pixels before sending. The app cannot detect arbitrary personal text in these.
No old HTML, logs, saves, memory dumps or game executables are copied.
A failed check stops the export. Clear identifiers in private labels at source
when necessary. Verification accepts a flat ZIP with at most 512 entries and
512 MiB of expanded data. Use VIrage-App verify with its file name.
