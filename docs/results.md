# Read and compare results

Each run writes to a separate directory under `runs/`.

| File | Contents |
| --- | --- |
| `run.json` | Executable identity, save hash when provided, QPC window, selected track and hash when supplied, status and summary |
| `frames.csv` | Presentation intervals within the capture, with phase where applicable |
| `presents.csv` | Raw timestamps of presentation calls observed since launch |
| `flight-actor.csv` | Position, height above ground, camera distance and route error |
| `metrics/*.jsonl` | Raw [external collector](collectors.md) samples |
| `load.jsonl` | Background CPU/GPU usage and top processes |
| `victory.log` and `shvi/shvi.log` | Launch and plugin logs |

Frametimes are intervals between DXGI Present or Present1 entries on the swap chain with the most measured intervals. Identifying generated frames and determining when a frame reaches the screen require separate validation. Existing partial files remain available after failures.

Compare `complete` runs with the same scene, settings and equivalent initial state. `contaminated` indicates excessive background load. Use `failed` and `cancelled` reports for diagnostics. Filter per-sample data using the half-open QPC interval defined in `run.json`.

See [development and troubleshooting](development.md#diagnose-a-flyover-freeze).
