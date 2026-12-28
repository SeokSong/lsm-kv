// written by Claude: the analysis screen's math on a small made-up comparison
import { describe, expect, it } from "vitest";

import {
  bounds,
  chartSpecs,
  cursorValues,
  distanceAtTime,
  indexAt,
  nextSegment,
  segmentRange,
  sideText,
  steeringText,
  timeAtDistance,
  viewBox,
} from "./analysis";
import type { Comparison, ComparedLap } from "./types";

const lap = (channels: Record<string, number[]>, extra: Partial<ComparedLap> = {}): ComparedLap => ({
  key: { source: "sim", session: 1, driver: 2, lap: 3 },
  label: "lap",
  source: "sim",
  lap_time: 4,
  time: [0, 1, 2, 3, 4],
  channels,
  map: null,
  turn_radius: [null, 50, 40, null, null],
  ...extra,
});

const segment = (name: string, start_m: number, end_m: number) => ({ name, start_m, end_m, target: 1, comparison: 1, difference: 0 });

// 5 points, 10 m apart
const comparison = (over: Partial<Comparison> = {}): Comparison => ({
  track_length_m: 40,
  step_m: 10,
  grid: [0, 10, 20, 30, 40],
  delta: [0, 0.1, 0.2, -0.1, 0],
  target: lap({ speed: [10, 20, 30, 40, 50], throttle: [1, 0.5, 0, 0, 1], brake: [0, 0, 1, 0, 0], gear: [3, 3, 2, 2, 3], steering: [0, Math.PI / 18, 0, 0, 0], rpm: [9000, 10000, 8000, 7000, 11000] }),
  comparison: lap({ speed: [10, 10, 10, 10, 10], throttle: [1, 1, 1, 1, 1], brake: [0, 0, 0, 0, 0], gear: [3, 3, 3, 3, 3], rpm: [9500, 9500, 9500, 9500, 9500] }, { source: "f1" }),
  full_track: segment("full", 0, 40),
  segments: [segment("S0", 0, 10), segment("T1", 10, 25), segment("S1", 25, 40)],
  line_distance: [0, 0.64, -1.2, 0, 0],
  corners: [],
  map_origin: null,
  ...over,
});

describe("the grid", () => {
  it("finds the nearest point, inside the lap", () => {
    expect(indexAt(14, 10, 5)).toBe(1);
    expect(indexAt(16, 10, 5)).toBe(2);
    expect(indexAt(-5, 10, 5)).toBe(0);
    expect(indexAt(999, 10, 5)).toBe(4);
  });
});

describe("segments", () => {
  it("are a range of meters, or the whole lap", () => {
    expect(segmentRange(comparison(), "T1")).toEqual([10, 25]);
    expect(segmentRange(comparison(), null)).toEqual([0, 40]);
    expect(segmentRange(comparison(), "gone")).toEqual([0, 40]);
  });
  it("step forward and back, FULL TRACK before the first", () => {
    const c = comparison();
    expect(nextSegment(c, null, 1)).toBe("S0");
    expect(nextSegment(c, "S0", 1)).toBe("T1");
    expect(nextSegment(c, "S1", 1)).toBe("S1");
    expect(nextSegment(c, "T1", -1)).toBe("S0");
    expect(nextSegment(c, "S0", -1)).toBe(null);
  });
});

describe("the map", () => {
  const x = [0, 10, 20, 30, 40];
  const y = [0, 5, -5, 50, 0];
  it("frames the part of the line in the range, padded", () => {
    expect(bounds(x, y, [10, 20], 10, 2)).toEqual({ minX: 8, minY: -7, maxX: 22, maxY: 7 });
    expect(bounds(x, y, [0, 40], 10, 0)).toEqual({ minX: 0, minY: -5, maxX: 40, maxY: 50 });
  });
  it("is north up", () => {
    // the top of the view is -maxY: the map draws (x, -y)
    expect(viewBox({ minX: 8, minY: -7, maxX: 22, maxY: 7 })).toBe("8 -7 14 14");
  });
});

describe("text", () => {
  it("steering: degrees, left or right", () => {
    expect(steeringText(Math.PI / 18)).toBe("10° L");
    expect(steeringText(-0.2)).toBe("11° R");
    expect(steeringText(0.001)).toBe("0°");
  });
  it("line distance: meters, left or right", () => {
    expect(sideText(0.641)).toBe("0.64 m L");
    expect(sideText(-1.2)).toBe("1.20 m R");
    expect(sideText(-0.001)).toBe("0.00 m");
  });
});

describe("playback", () => {
  const time = [0, 1, 3, 4, 4.5];
  it("finds where a lap was at a time, between grid points", () => {
    expect(distanceAtTime(time, 10, 0)).toBe(0);
    expect(distanceAtTime(time, 10, 1)).toBe(10);
    expect(distanceAtTime(time, 10, 2)).toBe(15);
    expect(distanceAtTime(time, 10, 4.25)).toBe(35);
    expect(distanceAtTime(time, 10, 99)).toBe(40);
  });
  it("and the time at a distance, the other way round", () => {
    expect(timeAtDistance(time, 10, 15)).toBe(2);
    expect(timeAtDistance(time, 10, 0)).toBe(0);
    expect(timeAtDistance(time, 10, 400)).toBe(4.5);
    for (const t of [0.5, 2.2, 3.9]) {
      expect(timeAtDistance(time, 10, distanceAtTime(time, 10, t))).toBeCloseTo(t, 9);
    }
  });
});

describe("the charts", () => {
  it("come in the picked order, in km/h, % and degrees", () => {
    const specs = chartSpecs(comparison());
    expect(specs.map((s) => s.key)).toEqual(["speed", "throttle", "brake", "gear", "rpm", "steering", "radius", "line"]);
    const speed = specs[0];
    expect(speed.target[1]).toBe(72);
    expect(speed.comparison?.[1]).toBe(36);
    expect(specs.find((s) => s.key === "throttle")?.target[1]).toBe(50);
    expect(specs.find((s) => s.key === "steering")?.target[1]).toBeCloseTo(10, 9);
    expect(specs.find((s) => s.key === "gear")?.stepped).toBe(true);
  });
  it("RPM as it is, the difference at the cursor", () => {
    const rpm = chartSpecs(comparison()).find((s) => s.key === "rpm")!;
    expect(rpm.target).toEqual([9000, 10000, 8000, 7000, 11000]);
    expect(cursorValues(rpm, 1)).toEqual({ big: 500, target: 10000, comparison: 9500 });
  });
  it("no RPM chart when neither lap has it", () => {
    const c = comparison();
    delete c.target.channels.rpm;
    delete c.comparison.channels.rpm;
    expect(chartSpecs(c).some((s) => s.key === "rpm")).toBe(false);
  });
  it("steering against an F1 lap has one line, no line distance without a map", () => {
    const specs = chartSpecs(comparison({ line_distance: null }));
    expect(specs.some((s) => s.key === "line")).toBe(false);
    expect(specs.find((s) => s.key === "steering")?.comparison).toBeNull();
  });
  it("the value at the cursor is the difference, or the one line", () => {
    const specs = chartSpecs(comparison());
    const speed = specs[0];
    const line = specs.find((s) => s.key === "line")!;
    expect(cursorValues(speed, 2)).toEqual({ big: 108 - 36, target: 108, comparison: 36 });
    expect(cursorValues(line, 2)).toEqual({ big: -1.2, target: -1.2, comparison: null });
    const radius = chartSpecs(comparison()).find((s) => s.key === "radius")!;
    expect(cursorValues(radius, 0)).toEqual({ big: null, target: null, comparison: null });
  });
});
