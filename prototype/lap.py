"""loads one lap exported by `cargo run -p racedata --example export` (racedata::json, format 1).

the same header for a sim lap and an F1 lap: source, label, track_name, track_length_m,
key_sector_lines, lap. then the arrays: time + channels, position_time + position.
"""
import json
from dataclasses import dataclass, field

import numpy as np

# the export's layout version this loader reads
FORMAT = 1


@dataclass
class Lap:
    label: str  # "<driver>, lap 2" for legends
    number: int
    complete: bool
    lap_time: float | None  # the source's lap time, s
    key_sector_lines: list[float]  # lap fractions where sector 2, 3, ... start
    key_sector_times: list[float] | None
    track_length_m: float  # sim: iRacing's length. F1: the track table's
    time: np.ndarray  # s since the lap's start (the line crossing)
    channels: dict[str, np.ndarray]  # "speed", "throttle", ... (md/CHUNK.md names, stored units)
    position: dict[str, np.ndarray]  # sim: "lat", "lon", "alt". F1: "x", "y", "z"
    source: str = "iracing"  # or "openf1"
    # s since the lap's start, one per position row. sim: the same as time. F1: its own moments
    position_time: np.ndarray = field(default_factory=lambda: np.zeros(0))
    # which lap this is: (source, session, driver, lap number). two files of one lap have the same
    key: tuple = ()

    @property
    def is_f1(self) -> bool:
        return self.source == "openf1"

    @property
    def has_map(self) -> bool:
        """lat / lon: a line the map can draw (sim laps)"""
        return "lat" in self.position and "lon" in self.position


def arrays(named: dict) -> dict[str, np.ndarray]:
    return {name: np.asarray(values, dtype=float) for name, values in named.items()}


def lap_key(data: dict) -> tuple:
    """(source, session, driver, lap number), from the stored metadata in the export's "meta" """
    meta, number = data.get("meta", {}), data["lap"]["number"]
    if data["source"] == "openf1":
        session = meta.get("session", {}).get("session_key")
        driver = meta.get("driver", {}).get("driver_number")
    else:
        session, driver = meta.get("session_id"), meta.get("driver_id")
    return (data["source"], session, driver, number)


def same_lap(a: Lap, b: Lap) -> bool:
    """the only pair the comparison refuses: a lap against itself"""
    return a.key == b.key


def parse(data: dict) -> Lap:
    if data.get("format") != FORMAT:
        raise ValueError(
            f"not an export of format {FORMAT} (got {data.get('format')}): export the lap again "
            "with `cargo run -p racedata --example export`"
        )
    lap = data["lap"]
    return Lap(
        label=data["label"],
        number=lap["number"],
        complete=lap["complete"],
        lap_time=lap.get("lap_time"),
        key_sector_lines=data["key_sector_lines"],
        key_sector_times=lap.get("key_sector_times"),
        track_length_m=data["track_length_m"],
        time=np.asarray(data["time"], dtype=float),
        channels=arrays(data["channels"]),
        position=arrays(data["position"]),
        source=data["source"],
        position_time=np.asarray(data["position_time"], dtype=float),
        key=lap_key(data),
    )


def load(path: str) -> Lap:
    with open(path) as f:
        return parse(json.load(f))
