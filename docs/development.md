# Develop VIrage

| File | Responsibility |
| --- | --- |
| [record.py](../record.py) | CLI, launch, supervision, load monitoring and reports |
| [sample-load.ps1](../sample-load.ps1) | Windows CPU and GPU load sampling |
| [prepare_tools.py](../prepare_tools.py) | Fetch, verify and build the pinned ScriptHook VI revision |
| [tracks/](../tracks/) | Built-in routes, timing and starting conditions |
| [plugins/](../plugins/) | C++ scenarios and shared functions |
| [present-probe.inc](../present-probe.inc) | Capture DXGI presentation calls |
| [Specification](../specs/001-reproducible-benchmark/spec.md) | Scope and acceptance criteria in the Spec Kit source |

## VS Code

Run `uv sync --locked` and install the workspace’s recommended Python,
Ruff and Even Better TOML extensions. Verify that VS Code uses the `.venv` interpreter. Saving a
Python file applies Ruff formatting and safe lint fixes. Ruff reads the
project rules from `pyproject.toml` and prefers the version from the environment.
Even Better TOML formats TOML files on save, including files in `tracks/`.

## Checks without the game

~~~powershell
uv sync --locked
uv run --locked ruff check
uv run --locked ruff format --check
uv run --locked python -m py_compile record.py prepare_tools.py track_config.py path_tool.py
uv run --locked python record.py --help
git diff --check
~~~

Ruff is installed with the development dependencies. To fix lint issues
that Ruff can fix safely and then format the Python code, run:

~~~powershell
uv run --locked ruff check --fix
uv run --locked ruff format
~~~

After changing a plugin or probe, use `uv run --locked python prepare_tools.py` to rebuild without launching the game. See [build prerequisites](usage.md#install-from-a-checkout).

For collection changes, check the raw format, timestamps and whether partial data remains readable after an interruption. Changes to the in-game measurement path require a reference run under the [project constitution](../.specify/memory/constitution.md). [Spec Kit](https://github.com/github/spec-kit) manages project specifications.

## Diagnose a flyover freeze

Open a Windows terminal as administrator and append `--wpr` to the usual
`record.py` command. VIrage starts Windows Performance Recorder before the
game launches and saves CPU, disk, file and handle activity to
`diagnostics.etl` in the run directory, including after a freeze. Open the
trace in Windows Performance Analyzer. Runs marked `diagnostic: true` in
`run.json` are for troubleshooting.

Set `trace = true` in the relevant track pass to write calls to `p<pass>-flight-native.csv`. A `move_returned` marker means control returned, including after an exception caught by ScriptHook. Check `shvi/shvi.log` and `victory.log` for the actual result.

After twelve seconds without a presentation, the runner attempts to save thread stacks and synchronization handles to `flight-hang.dmp`. If the process is still alive two seconds later, it captures `flight-hang-followup.dmp` so you can see which threads remain blocked. Open both dumps in WinDbg and use `~* kn` to compare thread stacks. If retained, Victory’s PDB is in its build folder.
