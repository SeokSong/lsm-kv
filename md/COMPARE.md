# Lap comparison

**Status:** Done in PR #32 (Dec 16): `crates/racedata/src/compare.rs` + `compare/`, checked against the Python prototype by a golden test. What the app's comparison screen draws (Tauri, PR #33-#34). PR #34: sim vs F1, the F1 lap moves to where its line really is on the sim's; the turn radius follows the lap's sample spacing.

## Purpose

- Put two laps on one distance grid so they can be compared point by point: the time delta, every channel, the map, and VRS's extras (segments, line distance, turn radius)
- The Rust port of the Python prototype's math (`prototype/align.py`, the math in `prototype/app.py`), so the app needs no Python
- Numbers only: the wording of pop-ups ("brakes 15 m later") stays in the UI

```rust
let target = LapInput::sim(&session, read_lap(&store, session_id, driver_id, 2)?);
let comparison = LapInput::f1(&entry, read_f1_lap(&store, 9135, 1, 21)?);
let result: Comparison = compare(&target, &comparison)?;   // serde::Serialize, straight to the app
```

## The UI it's for

The layout follows Virtual Racing School's telemetry viewer (decided Dec 16): a Target lap (blue) and a Comparison lap (red), a bar of segments on top with the time won or lost in each, a map zoomed to the picked segment, the inputs, and a scrolling column of charts on distance.

## Decisions

| Decision | Choice | Why |
|---|---|---|
| Where | `racedata::compare` | The app's backend already depends on racedata |
| Input | `LapData` from the store (`read_lap`, `read_f1_lap`), wrapped in `LapInput` with its key, label, track length, sectors, segments | No files between the store and the math. The JSON export stays for the prototype and the golden test |
| Grid | Every 1 m (`STEP_M`) from 0 to the target's track length | 60 Hz at 300 km/h is ~1.4 m per sample |
| Two tracks' lengths | Both laps on the target's length, by lap fraction | An F1 lap's real 7004 m Spa on iRacing's 6929 m: the same lap fraction is the same point |
| Sim vs F1 along the track | After the map fit, the F1 lap moves to where its line really is on the sim's (below) | OpenF1's lap fraction comes from speed x time: 8-35 m off along Spa, so braking points, traces and segment cuts were in the wrong places |
| Delta sign | target - comparison (VRS): above 0 the target is behind | The prototype had it the other way (B - A). VRS colors: above 0 red, below 0 blue |
| Same lap | Refused (`SameLap`), every other pair is fine | Comparing two of your own laps is a main use |
| Numbers | Plain `Vec<f64>`, `interp` / `step_at` written by hand | No array crate for a few numpy calls |

## How a lap goes on the grid

| Step | What |
|---|---|
| Distance | `lap_dist_pct` x the target's track length |
| Forward only | Keep only rows past the furthest point so far. A stopped car's position jitters back and forth. Stretches of 0.5 s+ become `Event`s (where, how long, rows dropped): stops, spins |
| Stretch | Carry the first / last two samples' speed on to exactly 0 m and the track length. Time counts from 0 at 0 m (not from iRacing's timing line, ~0.5 m earlier) |
| Channels | Straight lines between samples (`interp`). Gear and DRS hold their last value (`step_at`: no gear 3.4). F1 also holds the brake: OpenF1's brake is on / off |
| Sim position | lat / lon on the grid like any channel |
| F1 position | OpenF1 samples x / y at other moments than the car data: their distance comes from the car data's time -> distance, then forward-only rows go on the grid |

## What `compare` returns

| Field | What |
|---|---|
| `grid`, `track_length_m`, `step_m` | The distance axis, m |
| `target`, `comparison` | Each lap: key, label, source, lap time, time and every channel per grid point, map line, turn radius, events, sample distances (F1 dots), braking points |
| `delta` | target - comparison, s, per grid point |
| `full_track`, `segments` | The top bar: each segment's start / end (m), time on both laps, difference |
| `line_distance` | The comparison's line left (> 0) or right (< 0) of the target's, m. `None` when there's no shared map frame |
| `corners` | The target's corners: the slowest point within 150 m either side, 25 km/h+ slower than the fastest around it, m |

### Segments

- VRS splits a lap into its own groups: T = corners (`T1-2`, `T3-6`), straights named after where they are. Not iRacing's or F1's sectors
- Per track in `tracks/tracks.toml` (`segments = [{ name, start }]`, lap fractions, the first at 0). Each runs to the next one's start, the last to the line
- Spa: a DRAFT from the corners in a W13 lap (12 segments, S0 to T18-19), to be checked against the official turn numbers
- A track without segments: the key sectors, named S1, S2, S3
- Each segment's time is the time at its end minus at its start, on the grid. The segments add up to the full lap

### The map, line distance, turn radius

| Laps | Map frame | Line distance |
|---|---|---|
| Sim vs sim | Meters east / north of the first sim lap's start (lat / lon, flat earth) | Yes |
| F1 vs F1 | OpenF1's x / y x 0.1 (they're about decimeters: Verstappen's Spa lap measures ~69,400 units for 7004 m) | Yes |
| Sim vs F1 | The F1 line is fitted onto the sim line (below), then both are in the sim's frame | Yes, approximate. The fitted line's `fit` says how it was moved and how well it fits |

### Sim vs F1: the fit (`compare/fit.rs`)

iRacing gives lat / lon, OpenF1 its own x / y. The same physical track, so one turn + shift lays one onto the other (no scaling: both are meters already):

1. Pair the points by grid index (the same lap fraction) and solve for the best turn + shift (least squares, closed form in 2D). Flipped too, if that fits better
2. Rounds of: pair each F1 point with the nearest point on the sim line within 150 m along the track (between its points, wrapping around the start / finish), fit again on the 80 % of pairs that agree best. Until a round improves by less than 1 mm (50 at most)

- Why rounds: lap fractions disagree by ~18 m along the track (OpenF1's comes from speed x time), so pairing by index alone leaves the line turned a little
- Why 80 %: where the cars really drove different lines, a fit on every point would pull the whole line over and hide the difference. Tested: a 2 m difference over 120 m stays 2 m
- W13 lap 2 vs Verstappen's pole lap: turned 2.3 degrees, lines 1.9 m apart (rms), scale left free would be 0.999. Line distance at the corners 1-7 m (La Source 4.6 m right of the W13's line, the Bus Stop 7.1 m left)
- Approximate: good enough to draw both on one map and see who took which line. Not survey accurate
- The fit also gives `along`: for each F1 point, where its nearest point is along the sim line, m (not wrapped: below 0 before the start, past the length after the end)

### Sim vs F1: moving the F1 lap (`Aligned::moved`)

Measured on Spa (W13 lap 2 vs Verstappen's pole lap): at the same grid meter the F1 car sat 8-35 m further down the road than it really was, varying round the lap. Lap fractions agree on average, not point by point.

1. `along` from the fit, smoothed (`smoothed_along`): only its difference from the lap's own grid, averaged over 100 m each side (`ALONG_SMOOTH_M`). OpenF1's own distance is right over a few meters and drifts over hundreds; the nearest point is the other way round (the F1 line is straight pieces ~20 m long, a few meters to the side)
2. Rows that go backwards along it are dropped (like forward-only)
3. Time, every channel and the map line go back on the grid by it. Gear, DRS and F1 brake hold
4. Before the F1 lap's first point (its timing line is past iRacing's) time and position go on at the pace / direction of the first 40 m (`EXTEND_OVER_M`), then time counts from 0 at 0 m again. Past the end the same. Channels hold their first / last value
5. Only when the fit is good: rms <= 5 m (`MOVE_MAX_RMS_M`). Spa fits at 1.9 m. A poor fit (another track, a made-up lap) leaves the lap on its lap fraction

| Spa, W13 lap 2 vs Verstappen lap 21 | Before | After |
|---|---|---|
| F1 car vs the same meter on the sim line | 8-35 m ahead | within ~6 m, 2 m at 0 m |
| Verstappen's time on the sim line | 106.081 s | 106.185 s (official 106.168) |
| His pace at 0 m vs his speed | - | 255 vs 238 km/h (the 7004 / 6929 m stretch) |
| La Source: his braking point / line distance | 251 m / 4.6 m R | 276 m / 4.6 m L |

- Line distance: sideways only, from the target's direction at that point (cross product). The along-track gap is left out
- Turn radius: the circle through the points `window` behind, here, and `window` ahead. `None` near the ends and over 500 m (a straight)
    - window: 10 m (`TURN_WINDOW_M`), or two sample gaps where the lap's samples are further apart
    - Where samples are far apart the line is first averaged over one sample gap. An OpenF1 lap is measured ~4 times a second, ~20 m apart at speed: on the grid it's straight pieces with joints, and a 10 m window read "straight" on a piece and a hairpin at each joint (a comb on the chart). iRacing's ~1 m gaps change almost nothing
    - Spa: La Source 18 m (F1) / 19 m (W13). Pouhon on the F1 lap ~105-125 m instead of jumping between 40 m and none

## Try it

```
cargo run -p racedata --example compare -- <store dir> sim <session> <driver> <lap> f1 <session key> <driver> <lap>
```

Prints the lap times, the segment bar, the map fit, and each corner of the target: both speeds, line distance, turn radius, both braking points. The store needs both laps (import the F1 driver into a copy of the sim store). A 10th word writes the whole comparison as JSON there too (what the app gets), for a closer look in Python.

## Errors

| `CompareError` | When |
|---|---|
| `SameLap` | The target and the comparison are the same lap |
| `TooFewRows` | Fewer than 2 rows move forward |
| `DifferentGrids` | A delta between laps on different grids (a bug: `compare` puts both on one) |
| `MissingChannel(name)` | No `lap_dist_pct` (every import writes it) |

## Tests

- 104 tests in `compare/`, written by Claude, plus 2 for the track table's segments
    - grid (17): forward-only rows and events, the grid, `interp` and `step_at` against numpy's behavior
    - align (31): prototype/test_align.py ported: the stretch, time from 0 m, interpolated vs held channels, F1 brake held, F1 x / y from their own moments (forward-only rows too), samples. Moved: 10 m on moves 10 m, gear holds, time runs on before the first point, position goes on straight, samples and events move, backward points dropped. Smoothing keeps a steady offset and a slow drift, averages out wobble
    - points (14): delta sign, to_xy, corners, braking points, nearest (test_braking.py)
    - line (15): left / right on known shapes, circles have their radius, straights have none, the window is in meters. A circle measured every 20 m has its radius (and comes out jagged without its samples), the window widens, close samples barely change it
    - segments (5): track segments vs key sectors, each to the next, target - comparison, segments add up to the lap
    - fit (7): a turned / shifted / flipped / slid line goes back on (and `along` says 15 m further on), a real 2 m line difference survives the fit, `along` isn't wrapped and is in meters
    - compare (17): same lap refused, the target's length, segments, map frames (F1 fitted onto sim either way round), JSON for the app, real imports (the synthetic .ibt session, Verstappen's pole lap: 106.17 s, La Source's ~25 m radius, a poor fit doesn't move it). On a lopsided loop an F1 lap 10 m off moves back (map and channels, no delta), as target too, and nothing moves without a slide
- Golden test: `scripts/golden-compare.sh` runs the prototype on the same two laps and writes `testdata/compare/golden.json` (time, every channel, positions, samples, events, delta, corners, braking points). The Rust port matches within 1e-9. Rerun the script when `prototype/align.py` changes
- Checked that the tests can fail: `scripts/mutation-check.sh` with 33 broken lines across the module, 32 caught. The other (`<` to `<=` in `grid_for`) changes nothing: the last step is always below the length

## Open questions

- Spa's segments are a draft: check them against the official turn numbers. Red Bull Ring has none yet (key sectors for now)
- The fit could also answer TRACKS.md's question (are the measured F1 sector lines off?): read the official lines off the fitted F1 line on the iRacing track
- VRS's aggregate laps (perfect, optimal, average): after the demo
- Fuel, air and track temperature (VRS's property table): not imported yet

## See also

[READ.md](READ.md) · [PRODUCT.md](PRODUCT.md) · [TRACKS.md](TRACKS.md) · [OPENF1.md](OPENF1.md) · [prototype/README.md](../prototype/README.md)
