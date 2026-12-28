// screen 4, the analysis (md-notes/vrs-ui-reference.md): the segment bar on top, the map with
// the inputs under it on the left, the charts on the right, playback at the bottom.
// one cursor for all of it, a grid index. a picked segment zooms the map and the charts to it
//
// playback: a clock in the target's seconds. both cars start the range together and each goes
// at its own pace, so the gap shows on the map
import { type ReactNode, useCallback, useEffect, useMemo, useRef, useState } from "react";

import {
  chartSpecs,
  distanceAtTime,
  indexAt,
  nextSegment,
  segmentRange,
  timeAtDistance,
  type Range,
} from "../analysis";
import { api } from "../api";
import { Chart } from "../components/Chart";
import { Inputs } from "../components/Inputs";
import { MapView } from "../components/MapView";
import { SegmentBar } from "../components/SegmentBar";
import { stillBuilding } from "../edges";
import { delta, deltaClass, lapTime } from "../format";
import type { Comparison, EdgesView } from "../types";

const SPEEDS = [0.25, 0.5, 1, 2, 4];
// how often to ask again while the track's edges are built, ms
const EDGES_POLL = 1000;

// the track's edges for the comparison's map. asks again every second while they're built
function useEdges(c: Comparison): EdgesView | null {
  const [view, setView] = useState<EdgesView | null>(null);
  useEffect(() => {
    setView(null);
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const ask = async () => {
      try {
        const next = await api.mapEdges(c.target.key, c.comparison.key, c.map_origin);
        if (stopped) return;
        setView(next);
        if (stillBuilding(next)) timer = setTimeout(ask, EDGES_POLL);
      } catch {
        // no edges: the map keeps its band
      }
    };
    ask();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [c]);
  return view;
}

interface Props {
  comparison: Comparison;
  // the official lap times (the picker's), for the title
  targetTime: number | null;
  comparisonTime: number | null;
  // the lap panel (the two sides), shown over the screen while open. null: closed
  lapPanel: ReactNode;
  // LAPS, or a click on the laps in the title: open / close the lap panel
  onLaps: () => void;
}

export function Analysis({ comparison: c, targetTime, comparisonTime, lapPanel, onLaps }: Props) {
  const [segment, setSegment] = useState<string | null>(null);
  const [cursor, setCursor] = useState(0);
  // where the comparison's car is, m. the cursor's distance unless playing
  const [otherAt, setOtherAt] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [speed, setSpeed] = useState(1);
  // the playback clock: the target's seconds into the lap
  const [clock, setClock] = useState(0);

  const edges = useEdges(c);
  const specs = useMemo(() => chartSpecs(c), [c]);
  const range: Range = useMemo(() => segmentRange(c, segment), [c, segment]);
  const step = c.step_m;
  const points = c.grid.length;
  const tTime = c.target.time;
  const cTime = c.comparison.time;
  const start = timeAtDistance(tTime, step, range[0]);
  const end = timeAtDistance(tTime, step, range[1]);
  const otherStart = timeAtDistance(cTime, step, range[0]);

  // the cursor at a distance, both cars there
  const moveTo = useCallback(
    (meters: number) => {
      const i = indexAt(meters, step, points);
      setCursor(i);
      setOtherAt(i * step);
      setClock(timeAtDistance(tTime, step, i * step));
    },
    [step, points, tTime],
  );

  const onCursor = useCallback(
    (i: number) => {
      setCursor(i);
      setOtherAt(i * step);
      setClock(timeAtDistance(tTime, step, i * step));
    },
    [step, tTime],
  );

  // the clock moved: each car where it was at that time
  const toClock = useCallback(
    (t: number) => {
      setClock(t);
      setCursor(indexAt(distanceAtTime(tTime, step, t), step, points));
      setOtherAt(distanceAtTime(cTime, step, otherStart + (t - start)));
    },
    [tTime, cTime, step, points, start, otherStart],
  );

  const pick = (name: string | null) => {
    setPlaying(false);
    setSegment(name);
    moveTo(segmentRange(c, name)[0]);
  };

  // playback: the clock goes on every frame until the range's end
  const last = useRef<number | null>(null);
  const clockRef = useRef(clock);
  clockRef.current = clock;
  useEffect(() => {
    if (!playing) return;
    last.current = null;
    let frame = requestAnimationFrame(function tick(now) {
      const dt = last.current == null ? 0 : (now - last.current) / 1000;
      last.current = now;
      const t = clockRef.current + dt * speed;
      if (t >= end) {
        toClock(end);
        setPlaying(false);
        return;
      }
      toClock(t);
      frame = requestAnimationFrame(tick);
    });
    return () => cancelAnimationFrame(frame);
  }, [playing, speed, end, toClock]);

  const play = () => {
    // from the start again once at the end
    if (clock >= end - 0.01 || clock < start) toClock(start);
    setPlaying(!playing);
  };

  const otherIndex = indexAt(otherAt, step, points);
  const difference = targetTime != null && comparisonTime != null ? targetTime - comparisonTime : c.full_track.difference;

  return (
    <div className="analysis">
      <div className="analysis-head">
        <SegmentBar full={c.full_track} segments={c.segments} picked={segment} onPick={pick} />
        <div className="head-buttons">
          <button onClick={() => pick(nextSegment(c, segment, -1))} title="Previous segment">
            ‹
          </button>
          <button className={lapPanel ? "primary" : "laps"} onClick={onLaps} title="Switch laps">
            LAPS
          </button>
          <button onClick={() => pick(nextSegment(c, segment, 1))} title="Next segment">
            ›
          </button>
        </div>
      </div>
      <div className="analysis-title">
        <span className="switch" onClick={onLaps} title="Switch laps">
          <span className="target-text">
            {c.target.label} {lapTime(targetTime ?? c.target.lap_time)}
          </span>
          <span className="muted"> vs </span>
          <span className="comparison-text">
            {c.comparison.label} {lapTime(comparisonTime ?? c.comparison.lap_time)}
          </span>
          <span className="muted"> ▾</span>
        </span>
        <span className="muted"> = </span>
        <span className={deltaClass(difference)}>{delta(difference)}s</span>
        <span className="muted">
          {" "}
          · {segment ?? "full track"}, {Math.round(range[0])}-{Math.round(range[1])} m · cursor {Math.round(cursor * step)} m
        </span>
        {/* drops down from the title, over the map and charts */}
        {lapPanel}
      </div>

      <div className="analysis-body">
        <div className="analysis-left">
          <MapView comparison={c} range={range} targetAt={cursor * step} comparisonAt={otherAt} edges={edges} />
          <Inputs comparison={c} at={cursor} otherAt={otherIndex} />
        </div>
        <div className="analysis-charts">
          {specs.map((spec) => (
            <Chart key={spec.key} spec={spec} grid={c.grid} range={range} cursor={cursor} onCursor={onCursor} />
          ))}
        </div>
      </div>

      <div className="playback">
        <button className="play" onClick={play}>
          {playing ? "❚❚" : "▶"}
        </button>
        <select value={speed} onChange={(e) => setSpeed(Number(e.target.value))}>
          {SPEEDS.map((s) => (
            <option key={s} value={s}>
              {s}x
            </option>
          ))}
        </select>
        <input
          type="range"
          min={start}
          max={end}
          step={0.01}
          value={Math.min(Math.max(clock, start), end)}
          onChange={(e) => {
            setPlaying(false);
            toClock(Number(e.target.value));
          }}
        />
        <span className="mono clock">
          {lapTime(clock)} <span className="muted">/ {lapTime(end)}</span>
        </span>
      </div>
    </div>
  );
}
