<h1 align="center">VIrage</h1>
<p align="center"><img src="assets/brand/virage-wordmark.png" alt="VIrage" width="520"></p>
<p align="center"><strong>Reproducible in-game benchmarks with extensible measurement probes.</strong></p>
<p align="center">Performance results are easy to share. Comparing them is harder when the scene, route, settings or background load change between runs.</p>
<p align="center">Built around a recent, widely known retail game, VIrage replays the same tests under recorded conditions, keeps the raw results and lets teams add their own measurements. It gives people and AI tools a shared format for running more tests, spotting regressions and comparing results.</p>

## Quick start

Install [uv](https://docs.astral.sh/uv/) and run these commands from the repository root on Windows x64.

~~~powershell
uv sync --locked
uv run --locked python prepare_tools.py
uv run --locked python record.py --track atlantic --executable 'D:\Victory\victory.exe' `
    --game 'D:\Game\game_scarlett_master.exe' --save 'D:\Saves\7952987A\saves'
~~~

The Atlantic track runs a five-minute low-altitude flyover from a known
starting area. Use a compatible local save or prepare the same starting
state in the game. Results go in `runs/`. See the [installation guide](docs/usage.md)
for build prerequisites and [scenario guide](docs/scenarios.md#solo-player-flyover)
for track options.

## Documentation

- [Install and run](docs/usage.md)
- [Write a metric collector](docs/collectors.md)
- [In-game scenarios](docs/scenarios.md)
- [Read and compare runs](docs/results.md)
- [Develop and troubleshoot](docs/development.md)
