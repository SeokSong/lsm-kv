#!/usr/bin/env python3
# compares two ways to cut an OpenF1 lap into sectors, on real data:
#   official: by time, at the end of each official sector time (OpenF1 laps endpoint)
#   lines:    by lap fraction, at the track table's F1 sector lines (what sim laps use), the
#             lap fraction from speed x time scaled to the lap (the way the import computes it)
# prints, per lap, where the official boundary falls as a lap fraction, how far that is from
# the line in meters, and how many samples land in a different sector.
#
# usage: python3 -I scripts/openf1_cut_compare.py <session_key> <driver_number> <line2> <line3> [lap_m]
#        python3 -I scripts/openf1_cut_compare.py 9135 1 0.3231 0.7244 7004
# downloads are cached in crates/racedata/data/openf1/ (git ignored)
import bisect, json, os, statistics, sys, urllib.request
from datetime import datetime

CACHE = os.path.join(os.path.dirname(__file__), "..", "crates", "racedata", "data", "openf1")


def get(endpoint, **params):
    query = "&".join(f"{k}={v}" for k, v in params.items())
    path = os.path.join(CACHE, f"{endpoint}_{query.replace('&', '_').replace('=', '-')}.json")
    if not os.path.exists(path):
        os.makedirs(CACHE, exist_ok=True)
        with urllib.request.urlopen(f"https://api.openf1.org/v1/{endpoint}?{query}", timeout=120) as r:
            data = r.read()
        with open(path, "wb") as f:
            f.write(data)
    with open(path) as f:
        return json.load(f)


def ts(text):
    return datetime.fromisoformat(text).timestamp()


def main():
    session, driver = sys.argv[1], sys.argv[2]
    lines = [float(sys.argv[3]), float(sys.argv[4])]
    lap_m = float(sys.argv[5]) if len(sys.argv) > 5 else 7004.0
    laps = get("laps", session_key=session, driver_number=driver)
    car = get("car_data", session_key=session, driver_number=driver)
    times = [ts(row["date"]) for row in car]
    print(f"session {session} driver {driver}: {len(laps)} laps, {len(car)} car samples")
    print(f"{'lap':>3} {'time':>8} {'rows':>5} {'Hz':>5}   {'S2 at':>7} {'off m':>6} {'diff':>4}"
          f"   {'S3 at':>7} {'off m':>6} {'diff':>4}")

    offsets = [[], []]
    for lap in laps:
        d = [lap.get(f"duration_sector_{n}") for n in (1, 2, 3)]
        if not lap.get("date_start") or None in d or not lap.get("lap_duration"):
            continue
        start = ts(lap["date_start"])
        end = start + lap["lap_duration"]
        i0, i1 = bisect.bisect_left(times, start), bisect.bisect_left(times, end)
        rows = car[i0:i1]
        if len(rows) < 20:
            continue
        t = times[i0:i1]
        # distance from speed x time (trapezoid), scaled so the lap is exactly 1
        dist = [0.0]
        for k in range(1, len(rows)):
            v = (rows[k - 1]["speed"] + rows[k]["speed"]) / 2 / 3.6
            dist.append(dist[-1] + v * (t[k] - t[k - 1]))
        # the part before the first sample and after the last, at their speed
        head = rows[0]["speed"] / 3.6 * (t[0] - start)
        tail = rows[-1]["speed"] / 3.6 * (end - t[-1])
        total = head + dist[-1] + tail
        pct = [(head + x) / total for x in dist]

        # official: by time. lines: by lap fraction, running max
        bounds_t = [start + d[0], start + d[0] + d[1]]
        official = [1 + sum(tt >= b for b in bounds_t) for tt in t]
        by_line, high = [], 1
        for p in pct:
            high = max(high, 1 + sum(p >= line for line in lines))
            by_line.append(high)

        cells = []
        for n, (bt, line) in enumerate(zip(bounds_t, lines)):
            k = bisect.bisect_left(t, bt)
            if 0 < k < len(t):
                f = (bt - t[k - 1]) / (t[k] - t[k - 1])
                at = pct[k - 1] + f * (pct[k] - pct[k - 1])
            else:
                at = float("nan")
            off = (at - line) * lap_m
            if not lap.get("is_pit_out_lap"):
                offsets[n].append(off)
            moved = sum(1 for a, b in zip(official, by_line) if a != b and n + 2 in (a, b))
            cells.append(f"{at:7.4f} {off:+6.1f} {moved:4d}")
        flag = " pit out" if lap.get("is_pit_out_lap") else ""
        print(f"{lap['lap_number']:>3} {lap['lap_duration']:8.3f} {len(rows):5d} "
              f"{len(rows) / lap['lap_duration']:5.2f}   {cells[0]}   {cells[1]}{flag}")

    for n, name in enumerate(("S2", "S3")):
        if offsets[n]:
            print(f"\n{name}: official boundary vs the line, median {statistics.median(offsets[n]):+.1f} m,"
                  f" range {min(offsets[n]):+.1f} .. {max(offsets[n]):+.1f} m over {len(offsets[n])} laps")


if __name__ == "__main__":
    main()
