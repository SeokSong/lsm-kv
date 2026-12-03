"""loads one lap exported by `cargo run -p racedata --example export` (md/READ.md)."""
import json
from dataclasses import dataclass

import numpy as np


@dataclass
class Lap:
    label: str  # "<car>, lap 2" for legends
    number: int
    complete: bool
    lap_time: float | None  # iRacing's lap time, s
    key_sector_lines: list[float]  # lap fractions where sector 2, 3, ... start
    key_sector_times: list[float] | None
    track_length_m: float
    time: np.ndarray  # s since the lap's start (the line crossing)
    channels: dict[str, np.ndarray]  # "speed", "throttle", ... (md/CHUNK.md names, stored units)
    position: dict[str, np.ndarray]  # "lat", "lon", "alt"


def load(path: str) -> Lap:
    with open(path) as f:
        data = json.load(f)
    session, lap = data["session"], data["lap"]
    return Lap(
        label=f"{session['car']}, lap {lap['number']}",
        number=lap["number"],
        complete=lap["complete"],
        lap_time=lap.get("lap_time"),
        key_sector_lines=session["key_sector_lines"],
        key_sector_times=lap.get("key_sector_times"),
        track_length_m=session["track_length_m"],
        time=np.asarray(data["time"], dtype=float),
        channels={name: np.asarray(v, dtype=float) for name, v in data["channels"].items()},
        position={name: np.asarray(v, dtype=float) for name, v in data["position"].items()},
    )
