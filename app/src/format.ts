// how numbers show on screen. no React here, so it's all tested (format.test.ts)
import type { DownloadState, LapRow } from "./types";

// 106.168 -> "1:46.168". none -> "-"
export function lapTime(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds)) return "-";
  // whole milliseconds first, so 59.9996 is 1:00.000 and not 0:60.000
  const ms = Math.round(seconds * 1000);
  const minutes = Math.floor(ms / 60000);
  const rest = ((ms % 60000) / 1000).toFixed(3).padStart(6, "0");
  return `${minutes}:${rest}`;
}

// a time difference: "+0.422", "-0.008", "0.000" (never "-0.000")
export function delta(seconds: number, digits = 3): string {
  const rounded = Number(seconds.toFixed(digits));
  if (rounded === 0) return (0).toFixed(digits);
  return `${rounded > 0 ? "+" : ""}${rounded.toFixed(digits)}`;
}

// red: the target was slower there, blue: faster, grey: the same (to the ms)
export function deltaClass(seconds: number): "slower" | "faster" | "even" {
  if (seconds >= 0.0005) return "slower";
  if (seconds <= -0.0005) return "faster";
  return "even";
}

// 3900 -> "1h 05m", 600 -> "10m", 42 -> "42s"
export function drivingTime(seconds: number): string {
  const whole = Math.floor(seconds);
  if (whole < 60) return `${whole}s`;
  const hours = Math.floor(whole / 3600);
  const minutes = Math.floor((whole % 3600) / 60);
  if (hours === 0) return `${minutes}m`;
  return `${hours}h ${String(minutes).padStart(2, "0")}m`;
}

// "today", "yesterday", "5 days ago", "1 month ago", "2 years ago"
export function ago(unix: number, nowUnix: number = Date.now() / 1000): string {
  const days = Math.floor((nowUnix - unix) / 86400);
  if (days < 1) return "today";
  if (days === 1) return "yesterday";
  if (days < 30) return `${days} days ago`;
  if (days < 365) {
    const months = Math.floor(days / 30);
    return months === 1 ? "1 month ago" : `${months} months ago`;
  }
  const years = Math.floor(days / 365);
  return years === 1 ? "1 year ago" : `${years} years ago`;
}

// unix seconds -> "2026-11-16 14:51", in the computer's time zone
export function dateTime(unix: number): string {
  const d = new Date(unix * 1000);
  const two = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${two(d.getHours())}:${two(d.getMinutes())}`;
}

// 1_234_567 -> "1.2 MB"
export function bytes(n: number): string {
  if (n < 1000) return `${n} B`;
  if (n < 1_000_000) return `${(n / 1000).toFixed(1)} kB`;
  if (n < 1_000_000_000) return `${(n / 1_000_000).toFixed(1)} MB`;
  return `${(n / 1_000_000_000).toFixed(1)} GB`;
}

export function downloadText(d: DownloadState): string {
  switch (d.state) {
    case "downloading":
      return `downloading ${d.done} / ${d.of}`;
    case "importing":
      return "loading into the database";
    case "done":
      return `ready, ${d.laps} laps`;
    case "failed":
      return `failed: ${d.message}`;
  }
}

// the laps worth comparing: finished, timed, not through the pits
export function cleanLaps(laps: LapRow[]): LapRow[] {
  return laps.filter((l) => l.complete && !l.pit_lap && l.lap_time != null);
}

// what a failed command threw, as a sentence
export function errorText(error: unknown): string {
  if (typeof error === "object" && error !== null && "message" in error) {
    return String((error as { message: unknown }).message);
  }
  return String(error);
}

// an outline (meters east / north) as an SVG path in a size x size box, north up, the shape
// kept (not stretched) and centered
export function outlinePath(points: [number, number][], size: number, pad = 2): string {
  if (points.length < 2) return "";
  const xs = points.map((p) => p[0]);
  const ys = points.map((p) => p[1]);
  const [minX, maxX] = [Math.min(...xs), Math.max(...xs)];
  const [minY, maxY] = [Math.min(...ys), Math.max(...ys)];
  const span = Math.max(maxX - minX, maxY - minY) || 1;
  const scale = (size - 2 * pad) / span;
  const offX = pad + (size - 2 * pad - (maxX - minX) * scale) / 2;
  const offY = pad + (size - 2 * pad - (maxY - minY) * scale) / 2;
  const round = (n: number) => Math.round(n * 10) / 10;
  return points
    .map(([x, y], i) => {
      const sx = round(offX + (x - minX) * scale);
      // SVG's y goes down: north up means flipping it
      const sy = round(offY + (maxY - y) * scale);
      return `${i === 0 ? "M" : "L"}${sx} ${sy}`;
    })
    .join(" ")
    .concat(" Z");
}
