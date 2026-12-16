"""writes the golden file the Rust port is checked against (crates/racedata/src/compare/tests.rs).

run by scripts/golden-compare.sh, which first writes the inputs: two laps from the committed test
data (the synthetic .ibt session's lap 1, Verstappen's saved OpenF1 lap 21) as export JSON in
prototype/data/golden/. this runs the prototype's own math on them and saves a sample of every
result to crates/racedata/testdata/compare/golden.json.

  usage: .venv/bin/python golden.py <inputs dir> <golden.json>
"""
import json
import sys

from align import align, delta
from app import braking_points, corners
from lap import load

# time and delta: every 10th grid point. channels and positions: every 100th (keeps the file small)
STRIDE = 10
CHANNEL_STRIDE = 100


def floats(values, stride=1) -> list[float]:
    return [float(v) for v in values[::stride]]


def summary(aligned) -> dict:
    return {
        "grid_len": len(aligned.grid),
        "lap_time": aligned.lap_time,
        "time": floats(aligned.time, STRIDE),
        "channels": {name: floats(v, CHANNEL_STRIDE) for name, v in aligned.channels.items()},
        "position": {name: floats(v, CHANNEL_STRIDE) for name, v in aligned.position.items()},
        "sample_rows": floats(aligned.sample_rows),
        "events": [x for e in aligned.events for x in (e.distance, e.seconds, float(e.rows))],
    }


def main(inputs: str, out: str) -> None:
    sim = load(f"{inputs}/sim.json")
    f1 = load(f"{inputs}/f1.json")
    a = align(sim)
    b_own = align(f1)
    b = align(f1, length=sim.track_length_m)
    brake = b.channels["brake"]
    golden = {
        "note": "made by scripts/golden-compare.sh from prototype/align.py and app.py. do not edit",
        "stride": STRIDE,
        "channel_stride": CHANNEL_STRIDE,
        "sim": summary(a),
        "f1_own": summary(b_own),
        "f1_on_sim": summary(b),
        # the prototype's sign: B - A
        "delta": floats(delta(a, b), STRIDE),
        "corners": floats(corners(b.channels["speed"], b.grid, 0.0, sim.track_length_m)),
        "braking": floats(braking_points(brake, 0, len(brake) - 1)),
    }
    with open(out, "w") as f:
        json.dump(golden, f)
        f.write("\n")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
