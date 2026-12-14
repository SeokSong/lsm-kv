"""the lap math: puts a lap on a distance grid so two laps can be compared point by point.

decisions: md-notes/lap-compare-decisions.md. throwaway: this gets ported to Rust for the app.

  lap fraction x track length = distance (m). two laps go on lap A's length (an F1 lap's real
  7004 m Spa on iRacing's 6929 m): the same lap fraction is the same point on the x axis
  -> keep only rows that move forward (a stopped car's position jitters back and forth)
  -> stretch to exactly 0 m and the track length, from the samples
  -> every STEP_M meters: time and every channel (linear, step for gear / DRS)
  delta = time_B - time_A at the same distance: positive when A (me) is ahead
"""
from dataclasses import dataclass

import numpy as np

from lap import Lap

# grid spacing. 60 Hz at 300 km/h is ~1.4 m per sample
STEP_M = 1.0
# dropped stretches shorter than this aren't worth a marker (one jittery sample while slow)
MIN_EVENT_S = 0.5
# whole-number channels: hold the last value instead of interpolating (no gear 3.4)
STEP_CHANNELS = {"gear", "drs"}
# F1 adds the brake: OpenF1's brake is on / off, so it holds until the next sample (no ramps)
F1_STEP_CHANNELS = STEP_CHANNELS | {"brake"}

EARTH_RADIUS_M = 6_371_000.0


@dataclass
class Event:
    """a stretch where the car didn't move forward: stopped, spun, went backwards."""

    distance: float  # m, where it happened (the furthest point reached before it)
    seconds: float  # time from the last row before it to the first row past it
    rows: int  # rows dropped


@dataclass
class Aligned:
    grid: np.ndarray  # distance, m: 0, STEP_M, 2 x STEP_M, ..., track length
    time: np.ndarray  # s since the lap passed 0 m, at each grid point
    channels: dict[str, np.ndarray]  # every channel at each grid point
    # at each grid point, for the map: sim lat, lon. F1 x, y (OpenF1's units). {} when there's none
    position: dict[str, np.ndarray]
    events: list[Event]
    # the real samples, for drawing them as dots: row indexes into the lap's arrays (forward-only
    # rows) and their distance, m
    sample_rows: np.ndarray
    sample_distance: np.ndarray

    @property
    def lap_time(self) -> float:
        """time from 0 m to the track length. differs from iRacing's lap time by a few ms:
        iRacing's timing line is ~0.5 m before the point where the lap fraction wraps"""
        return float(self.time[-1])

    def index_at(self, distance: float) -> int:
        """the grid point closest to a distance"""
        return int(np.clip(round(distance / (self.grid[1] - self.grid[0])), 0, len(self.grid) - 1))


def forward_only(
    distance: np.ndarray, time: np.ndarray, min_event_s: float = MIN_EVENT_S
) -> tuple[np.ndarray, list[Event]]:
    """indexes of the rows past the furthest point so far, and the stretches that weren't."""
    keep: list[int] = []
    events: list[Event] = []
    furthest = -np.inf
    dropped = 0
    for row, here in enumerate(distance):
        if here > furthest:
            if dropped and keep:
                seconds = float(time[row] - time[keep[-1]])
                if seconds >= min_event_s:
                    events.append(Event(float(furthest), seconds, dropped))
            keep.append(row)
            furthest = here
            dropped = 0
        else:
            dropped += 1
    if dropped and keep:
        # stopped and never moved on before the lap's rows end
        seconds = float(time[-1] - time[keep[-1]])
        if seconds >= min_event_s:
            events.append(Event(float(furthest), seconds, dropped))
    return np.asarray(keep, dtype=int), events


def grid_for(track_length_m: float, step_m: float = STEP_M) -> np.ndarray:
    grid = np.arange(0.0, track_length_m, step_m)
    if grid[-1] < track_length_m:
        grid = np.append(grid, track_length_m)
    return grid


def align(
    lap: Lap, step_m: float = STEP_M, min_event_s: float = MIN_EVENT_S, length: float | None = None
) -> Aligned:
    """length: the track length to put the lap on (lap A's, when comparing). default: its own"""
    length = lap.track_length_m if length is None else length
    step_channels = F1_STEP_CHANNELS if lap.is_f1 else STEP_CHANNELS
    all_distance = lap.channels["lap_dist_pct"] * length
    keep, events = forward_only(all_distance, lap.time, min_event_s)
    distance = all_distance[keep]
    time = lap.time[keep]
    if len(distance) < 2:
        raise ValueError(f"{lap.label}: fewer than 2 rows that move forward")

    # stretch to 0 m and the track length: carry the speed of the first / last two samples on.
    # less than one sample (~1 m) each side, so the channels just hold their nearest value
    start = 1 if distance[0] > 0.0 else 0
    end = 1 if distance[-1] < length else 0
    if start:
        slope = (time[1] - time[0]) / (distance[1] - distance[0])
        distance = np.concatenate([[0.0], distance])
        time = np.concatenate([[time[0] - distance[1] * slope], time])
    if end:
        slope = (time[-1] - time[-2]) / (distance[-1] - distance[-2])
        time = np.concatenate([time, [time[-1] + (length - distance[-1]) * slope]])
        distance = np.concatenate([distance, [length]])
    lap_time = time  # s since the lap's start, for F1 position rows below
    time = time - time[0]  # 0 s at 0 m

    def padded(values: np.ndarray) -> np.ndarray:
        values = values[keep]
        if start:
            values = np.concatenate([[values[0]], values])
        if end:
            values = np.concatenate([values, [values[-1]]])
        return values

    grid = grid_for(length, step_m)

    def on_grid(name: str, values: np.ndarray) -> np.ndarray:
        values = padded(values)
        if name in step_channels:
            # the last row at or before each grid point
            at = np.searchsorted(distance, grid, side="right") - 1
            return values[np.clip(at, 0, len(values) - 1)]
        return np.interp(grid, distance, values)

    if lap.has_map:
        # sim: lat / lon come from the same rows as the channels
        position = {name: on_grid(name, lap.position[name]) for name in ("lat", "lon")}
    elif {"x", "y"} <= lap.position.keys() and len(lap.position_time) >= 2:
        # F1: x / y rows at their own moments. their distance comes from the car data's
        # time -> distance, then forward-only rows go on the grid like any channel
        row_distance = np.interp(lap.position_time, lap_time, distance)
        rows, _ = forward_only(row_distance, lap.position_time)
        position = {name: np.interp(grid, row_distance[rows], lap.position[name][rows]) for name in ("x", "y")}
    else:
        position = {}

    return Aligned(
        grid=grid,
        time=np.interp(grid, distance, time),
        channels={name: on_grid(name, values) for name, values in lap.channels.items()},
        position=position,
        events=events,
        sample_rows=keep,
        sample_distance=all_distance[keep],
    )


def delta(a: Aligned, b: Aligned) -> np.ndarray:
    """time_B - time_A at every grid point: positive when A is ahead (got there sooner)."""
    if len(a.grid) != len(b.grid) or not np.allclose(a.grid, b.grid):
        raise ValueError("the laps are on different grids (different tracks or steps)")
    return b.time - a.time


def to_xy(lat: np.ndarray, lon: np.ndarray, lat0: float, lon0: float) -> tuple[np.ndarray, np.ndarray]:
    """degrees to meters east / north of (lat0, lon0). flat earth: fine over a few km"""
    x = np.radians(lon - lon0) * np.cos(np.radians(lat0)) * EARTH_RADIUS_M
    y = np.radians(lat - lat0) * EARTH_RADIUS_M
    return x, y
