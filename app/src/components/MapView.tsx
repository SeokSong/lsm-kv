// the map: a grey band for the track (along the target's line, until real edges), the target's
// line solid blue, the comparison's dashed red, a dot for each car. zoomed to the range
import { useMemo } from "react";

import { bounds, indexAt, viewBox, type Range } from "../analysis";
import type { Comparison, MapLine } from "../types";

// the band's width, m
const TRACK_WIDTH = 12;

function points(line: MapLine): string {
  // north up: y flipped
  return line.x.map((x, i) => `${x.toFixed(1)},${(-line.y[i]).toFixed(1)}`).join(" ");
}

interface Props {
  comparison: Comparison;
  range: Range;
  // where each car is, m
  targetAt: number;
  comparisonAt: number;
}

export function MapView({ comparison, range, targetAt, comparisonAt }: Props) {
  const target = comparison.target.map;
  const other = comparison.comparison.map;
  const lines = useMemo(
    () => ({ target: target && points(target), other: other && points(other) }),
    [target, other],
  );
  if (!target || !lines.target) return <div className="map empty-map muted">No map for this lap</div>;

  const step = comparison.step_m;
  const box = bounds(target.x, target.y, range, step, 40);
  const size = Math.max(box.maxX - box.minX, box.maxY - box.minY);
  const dot = size / 70;
  const car = (line: MapLine, at: number, color: string) => {
    const i = indexAt(at, step, line.x.length);
    return <circle cx={line.x[i]} cy={-line.y[i]} r={dot} fill={color} stroke="#15171b" strokeWidth={dot / 3} />;
  };

  return (
    <div className="map">
      <svg viewBox={viewBox(box)} preserveAspectRatio="xMidYMid meet">
        <polyline points={lines.target} className="band" strokeWidth={TRACK_WIDTH} />
        {lines.other && <polyline points={lines.other} className="line comparison-line" />}
        <polyline points={lines.target} className="line target-line" />
        {other && car(other, comparisonAt, "#e5484d")}
        {car(target, targetAt, "#3b82f6")}
      </svg>
      {other?.fit && (
        <div className="map-note muted">
          F1 line fitted onto the sim line ({other.fit.rms_m.toFixed(1)} m rms), approximate
        </div>
      )}
    </div>
  );
}
