// the analysis screen's math, no React (analysis.test.ts). everything is on the comparison's
// grid: one point per `step_m` meters, index i at i * step_m
import type { Comparison, ComparedLap } from "./types";

// [from, to] meters
export type Range = [number, number];

export function clamp(n: number, low: number, high: number): number {
  return Math.min(Math.max(n, low), high);
}

// the grid point nearest a distance
export function indexAt(meters: number, step: number, points: number): number {
  return clamp(Math.round(meters / step), 0, points - 1);
}

// the whole lap, or one segment of the bar
export function segmentRange(c: Comparison, segment: string | null): Range {
  const found = segment == null ? undefined : c.segments.find((s) => s.name === segment);
  return found ? [found.start_m, found.end_m] : [0, c.track_length_m];
}

// the segment before / after the picked one (FULL TRACK counts as before the first)
export function nextSegment(c: Comparison, segment: string | null, by: 1 | -1): string | null {
  const names = c.segments.map((s) => s.name);
  const at = segment == null ? -1 : names.indexOf(segment);
  const next = at + by;
  if (next < 0) return null;
  return names[Math.min(next, names.length - 1)];
}

export interface Box {
  minX: number;
  minY: number;
  maxX: number;
  maxY: number;
}

// the box around a line between two distances, `pad` meters around it
export function bounds(x: number[], y: number[], range: Range, step: number, pad: number): Box {
  const from = indexAt(range[0], step, x.length);
  const to = indexAt(range[1], step, x.length);
  let box: Box = { minX: Infinity, minY: Infinity, maxX: -Infinity, maxY: -Infinity };
  for (let i = from; i <= to; i++) {
    box = {
      minX: Math.min(box.minX, x[i]),
      minY: Math.min(box.minY, y[i]),
      maxX: Math.max(box.maxX, x[i]),
      maxY: Math.max(box.maxY, y[i]),
    };
  }
  return { minX: box.minX - pad, minY: box.minY - pad, maxX: box.maxX + pad, maxY: box.maxY + pad };
}

// an SVG viewBox for a box, north up: the map draws (x, -y)
export function viewBox(b: Box): string {
  return `${b.minX} ${-b.maxY} ${b.maxX - b.minX} ${b.maxY - b.minY}`;
}

// iRacing's steering: radians, + is left. "7° L", "12° R", "0°"
export function steeringText(radians: number): string {
  const degrees = Math.round((radians * 180) / Math.PI);
  if (degrees === 0) return "0°";
  return `${Math.abs(degrees)}° ${degrees > 0 ? "L" : "R"}`;
}

// line distance: m, + is left of the comparison's line. "0.64 m L"
export function sideText(meters: number): string {
  const rounded = Number(meters.toFixed(2));
  if (rounded === 0) return "0.00 m";
  return `${Math.abs(rounded).toFixed(2)} m ${rounded > 0 ? "L" : "R"}`;
}

// where a lap was `seconds` into it: m. `time` goes up along the grid
export function distanceAtTime(time: number[], step: number, seconds: number): number {
  if (seconds <= time[0]) return 0;
  const last = time.length - 1;
  if (seconds >= time[last]) return last * step;
  // the first point at or past `seconds`
  let low = 0;
  let high = last;
  while (low < high) {
    const mid = (low + high) >> 1;
    if (time[mid] < seconds) low = mid + 1;
    else high = mid;
  }
  const before = time[low - 1];
  const share = (seconds - before) / (time[low] - before);
  return (low - 1 + share) * step;
}

// how long a lap took to get to a distance: s
export function timeAtDistance(time: number[], step: number, meters: number): number {
  const at = clamp(meters / step, 0, time.length - 1);
  const below = Math.floor(at);
  const above = Math.min(below + 1, time.length - 1);
  return time[below] + (time[above] - time[below]) * (at - below);
}

export type Values = (number | null)[];

// one chart: what it's called, its lines, how its values read
export interface ChartSpec {
  key: string;
  title: string;
  unit: string;
  target: Values;
  // null: one line only (line distance), or the comparison doesn't have it
  comparison: Values | null;
  digits: number;
  // steps, not slopes (gear)
  stepped?: boolean;
  // dashed lines across the chart at these values
  marks?: number[];
  // what the value at the cursor says, when it isn't a plain number
  text?: (value: number) => string;
}

function scaled(values: number[] | undefined, by: number): Values | null {
  return values ? values.map((v) => (v == null ? null : v * by)) : null;
}

// the charts, VRS's order: speed, time, line distance, turn radius, throttle, brake, gear,
// steering. a chart only one lap has (steering vs an F1 lap) has its one line
export function chartSpecs(c: Comparison): ChartSpec[] {
  const ch = (lap: ComparedLap, name: string) => lap.channels[name];
  const specs: ChartSpec[] = [
    {
      key: "speed",
      title: "Speed",
      unit: "km/h",
      target: scaled(ch(c.target, "speed"), 3.6) ?? [],
      comparison: scaled(ch(c.comparison, "speed"), 3.6),
      digits: 1,
    },
    {
      key: "throttle",
      title: "Throttle",
      unit: "%",
      target: scaled(ch(c.target, "throttle"), 100) ?? [],
      comparison: scaled(ch(c.comparison, "throttle"), 100),
      digits: 0,
    },
    {
      key: "brake",
      title: "Brake",
      unit: "%",
      target: scaled(ch(c.target, "brake"), 100) ?? [],
      comparison: scaled(ch(c.comparison, "brake"), 100),
      digits: 0,
    },
    {
      key: "gear",
      title: "Gear",
      unit: "",
      target: ch(c.target, "gear") ?? [],
      comparison: ch(c.comparison, "gear") ?? null,
      digits: 0,
      stepped: true,
    },
  ];
  if (ch(c.target, "rpm") ?? ch(c.comparison, "rpm")) {
    specs.push({
      key: "rpm",
      title: "RPM",
      unit: "",
      target: ch(c.target, "rpm") ?? [],
      comparison: ch(c.comparison, "rpm") ?? null,
      digits: 0,
    });
  }
  const steering = ch(c.target, "steering") ?? ch(c.comparison, "steering");
  if (steering) {
    specs.push({
      key: "steering",
      title: "Steering",
      unit: "°",
      target: scaled(ch(c.target, "steering"), 180 / Math.PI) ?? [],
      comparison: scaled(ch(c.comparison, "steering"), 180 / Math.PI),
      digits: 0,
    });
  }
  specs.push({
    key: "radius",
    title: "Turn radius",
    unit: "m",
    target: c.target.turn_radius,
    comparison: c.comparison.turn_radius,
    digits: 0,
  });
  if (c.line_distance) {
    specs.push({
      key: "line",
      title: "Line distance",
      unit: "m",
      target: c.line_distance,
      comparison: null,
      digits: 2,
      marks: [-1, -0.5, 0.5, 1],
      text: sideText,
    });
  }
  return specs;
}

// the value a chart shows at the cursor: the difference for a two-line chart, else the line
export function cursorValues(spec: ChartSpec, i: number): { big: number | null; target: number | null; comparison: number | null } {
  const target = spec.target[i] ?? null;
  const comparison = spec.comparison ? (spec.comparison[i] ?? null) : null;
  if (spec.comparison == null) return { big: target, target, comparison: null };
  const big = target != null && comparison != null ? target - comparison : null;
  return { big, target, comparison };
}
