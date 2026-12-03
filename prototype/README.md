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
- Tabs at the top: Full lap, S1, S2, S3. A sector tab shows only that sector: the charts, and the map (with the corner speeds A / B, each car's braking points, distance ticks, the start and end lines). The delta restarts at 0 at the sector start (the lap total stays, faint)
- Play (bottom left, or space): a race from the start of the tab. Both cars leave together and each moves at its own recorded pace, so they separate where one is faster: two cursors on the charts, both cars on the map, each inputs widget at its own car. 0.5x by default, 0.25x to 2x. Pause keeps the race, Stop ends it (back to the mouse)
- Drag on a chart to pan, scroll to zoom (every chart follows)
- Shaded bands: a car stopped or went back there (dropped from the distance charts, still on the map)
- Throttle and brake: solid = your pedal, dashed = what the car got (ABS, auto blip)
- `--step 0.5`: a finer grid (default 1 m)
- `--screenshot out.png --tab 2 --race 30`: render to a file instead of opening a window (`--cursor 3000` for a mouse position instead)

## Files

| File | What |
|---|---|
| lap.py | loads an exported lap |
| align.py | the math: distance grid, forward-only rows, stops, delta |
| app.py | the screen (pyqtgraph) |
| test_align.py | tests for the math: `.venv/bin/python -m pytest -q` |
