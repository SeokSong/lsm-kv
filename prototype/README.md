# Lap comparison prototype

A Python prototype of the v1 comparison screen (md/PRODUCT.md): two laps on one distance axis. Throwaway: the lap math gets ported to Rust, the screen gets built in Tauri + uPlot.

Runs on the Mac, not in Docker (it opens a window).

## Setup (once)

    python3 -m venv prototype/.venv
    prototype/.venv/bin/pip install -r prototype/requirements.txt

## Get laps

Import, then export laps from the store (in Docker, from the repo root):

    docker compose run --rm -T dev cargo run -p racedata --example export -- crates/racedata/data/store
    docker compose run --rm -T dev cargo run -p racedata --example export -- crates/racedata/data/store <session id> <lap>

They land in prototype/data/ (git ignored).

## Run

    cd prototype
    .venv/bin/python app.py data/<session>-lap<a>.json data/<session>-lap<b>.json

- Lap A is "me". The delta is B - A: above 0, A is ahead
- Move the mouse over the charts or the map: one cursor across everything
- Drag on a chart to pan, scroll to zoom (every chart follows)
- Shaded bands: a car stopped or went back there (dropped from the distance charts, still on the map)
- Throttle and brake: solid = your pedal, dashed = what the car got (ABS, auto blip)
- `--step 0.5`: a finer grid (default 1 m)
- `--screenshot out.png --cursor 1500`: render to a file instead of opening a window

## Files

| File | What |
|---|---|
| lap.py | loads an exported lap |
| align.py | the math: distance grid, forward-only rows, stops, delta |
| app.py | the screen (pyqtgraph) |
| test_align.py | tests for the math: `.venv/bin/python -m pytest -q` |
