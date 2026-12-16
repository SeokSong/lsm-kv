// one chart of the analysis screen, VRS style: a label column (name, unit, the value at the
// cursor, both laps' values) and a uPlot chart. every chart shows one cursor, the screen's: a
// chart reports where the mouse is, the screen tells every chart where to draw it
import { memo, useEffect, useRef } from "react";
import uPlot from "uplot";
import "uplot/dist/uPlot.min.css";

import { cursorValues, type ChartSpec, type Range } from "../analysis";

const TARGET = "#3b82f6";
const COMPARISON = "#e5484d";
const MUTED = "#8a919c";
const LINE = "#2f343c";

interface Props {
  spec: ChartSpec;
  grid: number[];
  range: Range;
  cursor: number;
  // the mouse moved the cursor (grid index)
  onCursor: (index: number) => void;
}

function format(spec: ChartSpec, value: number | null): string {
  if (value == null) return "-";
  return spec.text ? spec.text(value) : value.toFixed(spec.digits);
}

export function Chart({ spec, grid, range, cursor, onCursor }: Props) {
  const values = cursorValues(spec, cursor);
  return (
    <div className="chart">
      <div className="chart-label">
        <div className="chart-name">
          {spec.title.toUpperCase()}
          {spec.unit && <span className="muted"> /{spec.unit.toUpperCase()}/</span>}
        </div>
        <div className="chart-big">{format(spec, values.big)}</div>
        <div className="chart-laps">
          <span className="target-text">{format(spec, values.target)}</span>
          {spec.comparison && <span className="comparison-text">{format(spec, values.comparison)}</span>}
        </div>
      </div>
      <Plot spec={spec} grid={grid} range={range} cursor={cursor} onCursor={onCursor} />
    </div>
  );
}

// the uPlot part: made once per chart, then only told about the range and the cursor
const Plot = memo(function Plot({ spec, grid, range, cursor, onCursor }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const plot = useRef<uPlot | null>(null);
  const report = useRef(onCursor);
  report.current = onCursor;
  // set by us (playback, a segment click, a zoom): don't report it back
  const moving = useRef(false);
  const at = useRef(cursor);
  at.current = cursor;

  // draws the cursor line at a grid index, without reporting it
  const quietly = (change: () => void) => {
    moving.current = true;
    try {
      change();
    } finally {
      moving.current = false;
    }
  };
  const place = (u: uPlot, i: number) => quietly(() => u.setCursor({ left: u.valToPos(grid[i], "x"), top: 10 }, false));

  useEffect(() => {
    const element = box.current!;
    const series: uPlot.Series[] = [
      {},
      { stroke: TARGET, width: 1.5, paths: spec.stepped ? uPlot.paths.stepped!({ align: 1 }) : undefined },
    ];
    const data: uPlot.AlignedData = [grid, spec.target as (number | null)[]];
    if (spec.comparison) {
      series.push({
        stroke: COMPARISON,
        width: 1.5,
        dash: [5, 4],
        paths: spec.stepped ? uPlot.paths.stepped!({ align: 1 }) : undefined,
      });
      data.push(spec.comparison as (number | null)[]);
    }
    for (const mark of spec.marks ?? []) {
      series.push({ stroke: Math.abs(mark) >= 1 ? "#c0262d" : "#e3b341", width: 1, dash: [3, 3] });
      data.push(grid.map(() => mark));
    }
    const options: uPlot.Options = {
      width: element.clientWidth,
      height: 130,
      legend: { show: false },
      scales: {
        x: { time: false, min: range[0], max: range[1] },
        y: {},
      },
      axes: [
        { stroke: MUTED, grid: { stroke: LINE, width: 1 }, ticks: { stroke: LINE }, size: 24 },
        { stroke: MUTED, grid: { stroke: LINE, width: 1 }, ticks: { stroke: LINE }, size: 44 },
      ],
      series,
      cursor: {
        drag: { x: false, y: false },
        points: { show: false },
        y: false,
      },
      hooks: {
        setCursor: [
          (u) => {
            if (moving.current) return;
            if (u.cursor.idx != null) report.current(u.cursor.idx);
            // the mouse left: the line stays where it was, like VRS
            else requestAnimationFrame(() => plot.current && place(plot.current, at.current));
          },
        ],
      },
    };
    const made = new uPlot(options, data, element);
    plot.current = made;
    place(made, at.current);
    const resize = new ResizeObserver(() => made.setSize({ width: element.clientWidth, height: 130 }));
    resize.observe(element);
    return () => {
      resize.disconnect();
      made.destroy();
      plot.current = null;
    };
    // a new chart only when its data changes
  }, [spec, grid]);

  useEffect(() => {
    const u = plot.current;
    if (!u) return;
    // the zoom moves the line under a still mouse: uPlot calls it a cursor move, it isn't one
    quietly(() => u.setScale("x", { min: range[0], max: range[1] }));
    place(u, at.current);
  }, [range]);

  // the cursor moved somewhere else (another chart, playback, a segment click): draw it here too
  useEffect(() => {
    const u = plot.current;
    if (!u || u.cursor.idx === cursor) return;
    place(u, cursor);
  }, [cursor, grid]);

  return <div className="plot" ref={box} />;
});
