// written by Claude: the track edges' SVG paths and build notes
import { describe, expect, it } from "vitest";

import { buildText, linePoints, ringPath, stillBuilding, surfacePath } from "./edges";
import type { EdgesView, MapEdges } from "./types";

const square = (half: number): [number, number][] => [
  [-half, -half],
  [half, -half],
  [half, half],
  [-half, half],
];

describe("ringPath", () => {
  it("is closed, north up (y flipped)", () => {
    expect(ringPath([[0, 0], [10, 5], [2.25, -3]])).toBe("M0.0,0.0 L10.0,-5.0 L2.3,3.0 Z");
  });
  it("is empty with no points", () => {
    expect(ringPath([])).toBe("");
  });
});

describe("surfacePath", () => {
  it("has both edges as rings, for an evenodd fill", () => {
    const path = surfacePath(square(20), square(10));
    expect(path.match(/M/g)).toHaveLength(2);
    expect(path.match(/Z/g)).toHaveLength(2);
    expect(path.startsWith("M-20.0,20.0")).toBe(true);
    expect(path).toContain(" M-10.0,10.0");
  });
  it("skips an empty edge", () => {
    expect(surfacePath([], square(1))).toBe(ringPath(square(1)));
    expect(surfacePath([], [])).toBe("");
  });
});

describe("linePoints", () => {
  it("is an open line", () => {
    expect(linePoints([[1, 2], [3, 4]])).toBe("1.0,-2.0 3.0,-4.0");
  });
});

describe("buildText", () => {
  it("says the stage and how far", () => {
    expect(buildText({ state: "building", stage: "imagery", done: 12, total: 40 })).toBe(
      "Building the track edges: aerial images 12 of 40",
    );
    expect(buildText({ state: "building", stage: "osm", done: 0, total: 0 })).toBe(
      "Building the track edges: the map data",
    );
  });
  it("says why a build failed", () => {
    expect(buildText({ state: "failed", message: "OpenStreetMap is busy" })).toBe(
      "No track edges: OpenStreetMap is busy",
    );
  });
  it("says nothing when done or without a build", () => {
    expect(buildText({ state: "done", measured: true })).toBeNull();
    expect(buildText(null)).toBeNull();
  });
});

describe("stillBuilding", () => {
  const edges: MapEdges = { left: square(20), right: square(10), kerbs: [], measured: true, credit: "© OpenStreetMap contributors" };
  const building: EdgesView = { edges: null, build: { state: "building", stage: "osm", done: 0, total: 0 } };
  it("asks again while a build runs", () => {
    expect(stillBuilding(building)).toBe(true);
  });
  it("stops once the edges are there, a build failed, or there's none", () => {
    expect(stillBuilding({ ...building, edges })).toBe(false);
    expect(stillBuilding({ edges: null, build: { state: "failed", message: "x" } })).toBe(false);
    expect(stillBuilding({ edges: null, build: null })).toBe(false);
    expect(stillBuilding(null)).toBe(false);
  });
});
