// the map: the track's surface between its real edges (md/TRACK_EDGES.md) with its kerbs, or a
// grey band along the target's line until they're built. the target's line solid blue, the
// comparison's dashed red, a dot for each car. zoomed to the range.
// the cars are HTML dots over the SVG, not SVG circles: macOS's WebKit (the app's web view) left
// moving circles behind in the scaled SVG (a second dot, slivers along the path). the dots are
// placed from the SVG's own meters -> pixels transform after every render
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import { bounds, indexAt, viewBox, type Range } from "../analysis";
import { buildText, linePoints, surfacePath } from "../edges";
import type { Comparison, EdgesView, MapLine } from "../types";

// the band's width, m (without edges)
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
  // the track's edges, or how far their build is. null: not asked yet
  edges: EdgesView | null;
}

export function MapView({ comparison, range, targetAt, comparisonAt, edges }: Props) {
  const target = comparison.target.map;
  const other = comparison.comparison.map;
  const svg = useRef<SVGSVGElement>(null);
  // a group inside the SVG: its getCTM includes the viewBox (meters -> pixels) in every engine
  const frame = useRef<SVGGElement>(null);
  const targetDot = useRef<HTMLDivElement>(null);
  const otherDot = useRef<HTMLDivElement>(null);
  // bumped when the map's size changes: the transform changes with it
  const [resized, setResized] = useState(0);
  useEffect(() => {
    const element = svg.current;
    if (!element) return;
    const observer = new ResizeObserver(() => setResized((n) => n + 1));
    observer.observe(element);
    return () => observer.disconnect();
  }, [target != null]);
  const lines = useMemo(
    () => ({ target: target && points(target), other: other && points(other) }),
    [target, other],
  );
  const track = edges?.edges ?? null;
  const surface = useMemo(
    () =>
      track && {
        area: surfacePath(track.left, track.right),
        kerbs: track.kerbs.map((kerb) => ({ ...kerb, line: linePoints(kerb.points) })),
      },
    [track],
  );
  const step = comparison.step_m;
  const box = target ? bounds(target.x, target.y, range, step, 40) : null;

  // each dot to its car's point, in pixels from the SVG's top left
  useLayoutEffect(() => {
    const matrix = frame.current?.getCTM();
    if (!matrix) return;
    const place = (dot: HTMLDivElement | null, line: MapLine | null, at: number) => {
      if (!dot || !line) return;
      const i = indexAt(at, step, line.x.length);
      const [x, y] = [line.x[i], -line.y[i]];
      const left = matrix.a * x + matrix.c * y + matrix.e;
      const top = matrix.b * x + matrix.d * y + matrix.f;
      dot.style.transform = `translate(${left}px, ${top}px)`;
    };
    place(targetDot.current, target, targetAt);
    place(otherDot.current, other, comparisonAt);
  });

  const note = track ? null : buildText(edges?.build ?? null);

  if (!target || !lines.target || !box) return <div className="map empty-map muted">No map for this lap</div>;

  return (
    <div className="map">
      <svg ref={svg} viewBox={viewBox(box)} preserveAspectRatio="xMidYMid meet" data-resized={resized}>
        <g ref={frame}>
          {surface ? (
            <>
              <path d={surface.area} className="surface" fillRule="evenodd" />
              {surface.kerbs.map((kerb, i) => (
                <polyline key={i} points={kerb.line} className="kerb" strokeWidth={kerb.width_m} />
              ))}
            </>
          ) : (
            <polyline points={lines.target} className="band" strokeWidth={TRACK_WIDTH} />
          )}
          {lines.other && <polyline points={lines.other} className="line comparison-line" />}
          <polyline points={lines.target} className="line target-line" />
        </g>
      </svg>
      {other && <div ref={otherDot} className="car comparison-car" />}
      <div ref={targetDot} className="car target-car" />
      <div className="map-notes muted">
        {other?.fit && (
          <div>F1 line fitted onto the sim line ({other.fit.rms_m.toFixed(1)} m rms), approximate</div>
        )}
        {note && <div>{note}</div>}
        {track && (
          <div className="credit">
            {track.measured ? "" : "Default 12 m width (no free aerial images here) · "}
            {track.credit}
          </div>
        )}
      </div>
    </div>
  );
}
