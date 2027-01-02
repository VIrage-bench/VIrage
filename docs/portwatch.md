# PortWatch reports

In VIrage-App update the mod and tracks, select **PortWatch Series X** or **PortWatch Series S**, then start the benchmark. Set the graphics **in the port** first. VIrage only reads them. Turn motion blur and frame generation off. Any upscaler is allowed. Set the render and output sizes and both ray-traced shadow levels below. The game can report native scaling even with an active port upscaler.

| Board and preset key | Base reported by the game | Render | Output | RT directional shadows | RT local shadows |
|---|---|---|---|---|---|
| `portwatch-series-x` | Series X | 2560×1440 | 3840×2160 | Low | Low |
| `portwatch-series-s` | Series S | 1280×720 | 1920×1080 | Low | Low |
| `portwatch-short-series-x` | Series X | 2560×1440 | 3840×2160 | Low | Low |
| `portwatch-short-series-s` | Series S | 1280×720 | 1920×1080 | Low | Low |

A wrong or unknown level for either shadow setting prevents a validated seal. Check both values in `settings.start.advanced.rtDirectionalShadows` and `settings.start.advanced.rtLocalShadows`. The same values must hold through the end of the run.

**Series X recordings made with VIrage 1.0.1 to 1.1.1.** Those versions asked for Ultra RT shadows on Series X. The console uses Low, so the preset now does too. The two are not comparable: record again with both settings at Low. An older recording still passes file verification, against the rule it was made with.

**Coroq 1.6.0.** Leave `COROQ_RT_SUN_ABOVE_LOW` and `COROQ_RT_LOCAL_SHADOWS_ABOVE_RETAIL` unset. They let Coroq go above Low, and such a run can pass file verification and still miss the seal.

The two full presets select the shipped `virage-reference` track. Each of its seven passes runs twice in one session, first a prewarm and then one measurement. Allow about 27 minutes for all seven passes including prewarm on VODKA Continued 1.1.3. Timing varies by system. Keep the entire folder for verification. Upload **all JSON files**, preserving each pass folder so repeated filenames stay separate. Do not mix sessions.

## Short runs

The two `portwatch-short-…` presets have the same picture rules and fly only the reference's downtown pass (`tracks/portwatch-short.toml`), one prewarm and one measurement. That is two flights of 60 s, about 4 minutes with loading. In VIrage-App choose PortWatch, then **Short** under Length.

- Give short runs their own boards. The flight is the one of pass 2 of the reference, but there it comes later in a longer session, and its route and track hashes differ. Never mix or compare the two.
- A short run says nothing about fast driving, where ports differ most in streaming. The full reference stays the complete test.
- The series folder holds one pass, `pass_01_vice-city-downtown-1-day-night`. The last-pass exception below does not apply: exit code 21 means that the run is not valid.
- VIrage 1.1.1 and older do not know these presets: they log a warning and ignore them, so the run gets no PortWatch seal.

## Launchers

Follow the [headless setup](launcher.md). Give the game a **fresh** absolute local directory for every session. For another preset change only `VIRAGE_PRESET` in this example.

```ini
VIRAGE_AUTO=1
VIRAGE_EXIT=1
VIRAGE_SERIES_DIR=D:\Results\pw-x-001
VIRAGE_PRESET=portwatch-series-x
VIRAGE_ROUTE=tracks/virage-reference.toml
VIRAGE_RUNS=1
VIRAGE_WARMUP_RUNS=1
```

The preset takes precedence over conflicting route, environment and run-count overrides. Check the original folder with `VIrage-App.exe verify D:\Results\pw-x-001`. This checks the files present, including CSV and route data. A JSON-only upload cannot repeat all those checks. Check board eligibility separately.

## Import per pass

Expect `pass_01_…` through `pass_07_…` (only `pass_01_…` for a short run), each with `prewarm.json`, `run_01.json` and `series_summary.json`. Read the measured `run_01.json`. Never score the prewarm.

| Data | JSON fields |
|---|---|
| Board and pass | `config.preset`, `route.name`, `route.sha256`, track and part hashes in `notes` |
| Outcome | `valid`, `invalid_reason`, `settings.seal`, `settings.compliance.rated` and `.reasons`, `settings.prewarm` |
| Graphics | `settings.start.base_profile`, `settings.start.applied.{render,output,scaling_mode}`, corresponding `end` values and `settings.changed_during_run` |
| Port build | `port_settings.port`, `port_settings.version`, `integrity.port_binary_sha256` |
| Performance | `avg_fps`, `low_1pct_avg_fps`, `avg_ms`, `p50_ms`, `p95_ms`, `p99_ms`, `worst_ms`. Individual frame times are in the CSV |
| Hardware and upscaling | `system.cpu`, `system.gpus`, `port_settings.settings`, `upscalers` (loaded modules alone do not prove which is active) |

Use one board per preset. Filter by version within a board. Ports must publish `version` in [port.json](port-settings.md) for that filter. Leave missing versions unknown and use the binary hash to identify the build.

Reject mismatched builds or presets, substituted or duplicate passes, missing or invalid prewarms, a failed verifier, or measured runs without `valid=true` and `settings.compliance.rated=true`. Keep the reason. Reject `frame_generation.fg_detected=true`. If detection is unavailable, the PortWatch seal explicitly says `(FG not verified)`. Flag that result for manual review.

**Last-pass exception (full reference only)** — exit code 21 (`run_invalid`) can mean the final 220 km/h pass failed. Preserve the files. If only pass 7 failed, show it as failed and keep the first six qualifying results with their individual seals. Verify those folders separately. Never infer six successful passes from the exit code alone.

## Pictures

**HDR not tested.** Screenshot colours have not been verified with HDR enabled. Use SDR for colour comparisons for now.

Turn on the **port's** FPS overlay. Keep the game in front until the last pass finishes. VIrage skips a picture if the game is minimized or another window is in front during capture. Match the window to the output size when possible. Both builds request lossless PNGs after measurement at the start and midpoint of the same route, with the time and weather scheduled there. VIrage hides its own overlay. When pictures are on, VIrage makes the port's process DPI-aware at start-up, unless the port already set this itself. Otherwise Windows scaling makes the PNGs too small. If a 4K run is displayed in a 1080p window, the PNG keeps the original 1080p pixels. The report labels the game output and the actual PNG dimensions separately. Only compare image quality at matching capture sizes. Blank or unavailable images are skipped. There is no desktop fallback.

If a run reports missing pictures, the App shows a warning under the progress bar and logs how many runs were affected. Look in `mods\VIrage\VIrage.log` for the reason. A missing picture does not change the benchmark result.

In the first pass, look for **Send first** in the text or HTML report, or `snapshots.items[].send_first` in JSON. Send that one original PNG separately. The selection uses the smaller available picture within [Fluxer's free 25 MB file limit](https://fluxer.com/plutonium). Keep the others or link additional messages. If the first pass has no usable image, choose one from a later pass manually. Nothing uploads automatically.

Each item records the PNG size in bytes, width, height, render size when known, route time and SHA-256. For A/B inspection select matching pass folders in the App. **Actual pixels (1:1)** scrolls both sides together. The offline report embeds verified files up to 100 MB total. Keep the original run folders for additional images. Check the port overlay and sharpness on a real port.

## Offline import examples

From a clean checkout in PowerShell, generate a sample folder for each preset with the real writer, simulated frames and test hardware. The test refuses to overwrite an existing export.

```powershell
$env:VIRAGE_WRITE_PORTWATCH_SAMPLES = "1"
cargo test --locked -p virage-asi portwatch_offline_samples
Remove-Item Env:VIRAGE_WRITE_PORTWATCH_SAMPLES
```

Use `local/portwatch-samples/<preset key>`, for example `local/portwatch-samples/portwatch-series-x`. The first pass includes a synthetic colour pattern at the preset output size. These fixtures have a synthetic marker in `notes` and no real port or version. Keep them out of live boards.
