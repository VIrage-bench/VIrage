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

## Checks without the game

~~~powershell
uv sync --locked
uv run --locked python -m py_compile record.py prepare_tools.py
uv run --locked python record.py --help
git diff --check
~~~

After changing a plugin or probe, use `uv run --locked python prepare_tools.py` to rebuild without launching the game. See [build prerequisites](usage.md#install-from-a-checkout).

For collection changes, check the raw format, timestamps and whether partial data remains readable after an interruption. Changes to the in-game measurement path require a reference run under the [project constitution](../.specify/memory/constitution.md). [Spec Kit](https://github.com/github/spec-kit) manages project specifications.

## Diagnose a flyover freeze

`--flight-trace` writes calls to `flight-native.csv`. A `move_returned` marker means control returned, including after an exception caught by ScriptHook. Check `shvi/shvi.log` and `victory.log` for the actual result.

After twelve seconds without a presentation, the runner attempts to save thread stacks and synchronization handles to `flight-hang.dmp` before stopping the game. Open the dump in WinDbg and use `~* kn`. If retained, Victory’s PDB is in its build folder.
