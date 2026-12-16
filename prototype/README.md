# Lap comparison prototype

A Python prototype of the v1 comparison screen (md/PRODUCT.md): two laps on one distance axis. A lap is an iRacing lap or a real F1 lap (OpenF1). Throwaway: the lap math gets ported to Rust, the screen gets built in Tauri + uPlot.

Runs on the Mac, not in Docker (it opens a window).

## Setup (once)

    python3 -m venv prototype/.venv
    prototype/.venv/bin/pip install -r prototype/requirements.txt

## Get laps

Import, then export laps from the store (in Docker, from the repo root):

    docker compose run --rm -T dev cargo run -p racedata --example export -- <store>
    docker compose run --rm -T dev cargo run -p racedata --example export -- <store> sim <session id> <lap>
    docker compose run --rm -T dev cargo run -p racedata --example export -- <store> f1 <session key> <driver number> <lap>

The first lists the sim sessions and F1 drivers in the store, with their complete laps. The files land in prototype/data/ (git ignored) as `sim-<session>-lap<n>.json` and `f1-<session>-<driver>-lap<n>.json`. Files exported before the common header (format 1) are refused: export them again.

## Run

    cd prototype
    .venv/bin/python app.py data/sim-<session>-lap<a>.json data/f1-<session>-<driver>-lap<b>.json

- Lap A is "me". The delta is B - A: above 0, A is ahead
- Any two laps: your own laps against each other, a friend's, F1 vs sim, F1 vs F1. The only pair refused is a lap against itself (same source, session, driver and lap number)
- Move the mouse over the charts or the map: one cursor across everything
- Each chart and the map has one short label at its top left. Hover the ⓘ next to it for what its lines mean
- Tabs at the top: Full lap, S1, S2, S3. A sector tab shows only that sector: the charts, and the map (with the corner speeds A / B, each car's braking points ▲ (hover or click one: where, how fast, how much earlier or later the other car brakes), distance ticks, the start and end lines). The delta restarts at 0 at the sector start (the lap total stays, faint)
- Play (bottom left, or space): a race from the start of the tab. Both cars leave together and each moves at its own recorded pace, so they separate where one is faster: two cursors on the charts, both cars on the map, each inputs widget at its own car. 0.5x by default, 0.25x to 2x. Pause keeps the race, Stop ends it (back to the mouse)
- The chart column scrolls (mouse wheel): every chart is tall enough to read, its y numbers carry the unit. Drag on a chart to pan, Ctrl + wheel to zoom the distance axis (every chart follows)
- Shaded bands: a car stopped or went back there (dropped from the distance charts, still on the map)
- Throttle and brake: solid = your pedal, dashed = what the car got (ABS, auto blip)
- F1 laps (OpenF1):
  - Both laps go on lap A's track length: the same lap fraction is the same point (real Spa 7004 m on iRacing's 6929 m)
  - Speed, RPM, throttle: dots at the real samples (~4 a second), the lines between them are assumed
  - Brake: on / off. At the top while on, at the bottom when released, changing only at a real sample
  - Throttle is engine power used (power %), not the pedal
  - Only what a source has: no F1 steering line; the inputs widget shows "no data" for the wheel and the clutch
  - The map draws the sim lap's line only. The F1 car is placed on it by lap fraction (also during play). Two F1 laps: lap A's own x / y line, B placed on it
- `--step 0.5`: a finer grid (default 1 m)
- `--screenshot out.png --tab 2 --race 30`: render to a file instead of opening a window (`--cursor 3000` for a mouse position instead)

## Files

| File | What |
|---|---|
| lap.py | loads an exported lap (format 1: sim or F1) |
| align.py | the math: distance grid, forward-only rows, stops, delta |
| app.py | the screen (pyqtgraph) |
| test_align.py | tests for the math: `.venv/bin/python -m pytest -q` |
| test_lap.py | tests for loading |
| test_braking.py | tests for the braking point pop-ups |
| golden.py | runs this math on two test laps for the Rust port's golden test: `scripts/golden-compare.sh` (md/COMPARE.md) |
