// the track's edges on the map (md/TRACK_EDGES.md): SVG paths from the edges' points and the
// note shown while they're built. the map's y is flipped (north up), like MapView's lines
import type { BuildState, EdgesView, MapPoint } from "./types";

function point([x, y]: MapPoint): string {
  return `${x.toFixed(1)},${(-y).toFixed(1)}`;
}

// a closed line: back to the first point
export function ringPath(points: MapPoint[]): string {
  if (points.length === 0) return "";
  return `M${points.map(point).join(" L")} Z`;
}

// the track's surface: the area between the two edges. both rings in one path, filled
// evenodd, so the infield inside the inner edge stays empty
export function surfacePath(left: MapPoint[], right: MapPoint[]): string {
  return [ringPath(left), ringPath(right)].filter((ring) => ring !== "").join(" ");
}

// an open line (a kerb), for a polyline's points
export function linePoints(points: MapPoint[]): string {
  return points.map(point).join(" ");
}

const STAGES: Record<string, string> = {
  osm: "the map data",
  imagery: "aerial images",
  measuring: "measuring",
  done: "saving",
};

// under the map while the edges aren't there. null: nothing to say
export function buildText(build: BuildState | null): string | null {
  if (build == null || build.state === "done") return null;
  if (build.state === "failed") return `No track edges: ${build.message}`;
  const stage = STAGES[build.stage] ?? build.stage;
  const count = build.total > 0 ? ` ${build.done} of ${build.total}` : "";
  return `Building the track edges: ${stage}${count}`;
}

// ask again in a second: a build is running and its edges aren't there yet
export function stillBuilding(view: EdgesView | null): boolean {
  return view != null && view.edges == null && view.build?.state === "building";
}
