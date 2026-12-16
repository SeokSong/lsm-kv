// screens 3 and 4 together: the two picks live here, shared by the lap picker and the analysis.
// once both sides have a lap the comparison loads by itself and the analysis opens; changing a
// lap there (its lap panel, VRS's LAPS) loads the new pair in place.
// Back from the analysis is the app's: it makes this screen anew, so the picks start over
import { useEffect, useRef, useState } from "react";

import { api } from "../api";
import { errorText } from "../format";
import type { Comparison, SessionRow, TrackCar } from "../types";
import { Analysis } from "./Analysis";
import { keyOf, LapPicker, nothing, type Pick, Sides, useLapData } from "./LapPicker";

interface Props {
  track: TrackCar;
  // the session the user came from: the Target starts on its fastest lap
  from: SessionRow | null;
  onMessage: (text: string) => void;
  // the analysis opened (the app's crumb and Back)
  onAnalysis: () => void;
}

// a comparison on the analysis screen, with the picks' official lap times for its title
interface Opened {
  result: Comparison;
  targetTime: number | null;
  comparisonTime: number | null;
}

export function Compare({ track, from, onMessage, onAnalysis }: Props) {
  const data = useLapData(track, onMessage);
  const [target, setTarget] = useState<Pick>(
    from ? { source: "sim", session: from.session_id, driver: from.driver_id, lap: null } : nothing("sim"),
  );
  const [comparison, setComparison] = useState<Pick>(nothing("f1"));
  const [opened, setOpened] = useState<Opened | null>(null);
  const [comparing, setComparing] = useState(false);
  // the analysis screen's lap panel
  const [panel, setPanel] = useState(false);

  const targetKey = keyOf(target);
  const comparisonKey = keyOf(comparison);

  // the same lap on both sides (on the way to another pick): nothing to compare, said in place.
  // both laps picked: compare them, again whenever the pair changes. a pair picked while the
  // last one is still loading wins
  const same = targetKey != null && comparisonKey != null && JSON.stringify(targetKey) === JSON.stringify(comparisonKey);
  const pair = targetKey && comparisonKey && !same ? JSON.stringify([targetKey, comparisonKey]) : null;
  const latest = useRef<string | null>(null);
  useEffect(() => {
    latest.current = pair;
    // nothing to compare now: a load still running is no longer wanted
    if (!pair || !targetKey || !comparisonKey) return setComparing(false);
    setComparing(true);
    api
      .compare(targetKey, comparisonKey)
      .then((result) => {
        if (latest.current !== pair) return;
        setOpened({ result, targetTime: target.lap?.lap_time ?? null, comparisonTime: comparison.lap?.lap_time ?? null });
        setPanel(false);
        onAnalysis();
      })
      .catch((e) => latest.current === pair && onMessage(errorText(e)))
      .finally(() => latest.current === pair && setComparing(false));
  }, [pair]);

  const sides = (pickFastest: boolean) => (
    <Sides
      data={data}
      target={target}
      comparison={comparison}
      onTarget={setTarget}
      onComparison={setComparison}
      pickFastest={pickFastest}
      onMessage={onMessage}
    />
  );

  if (!opened) {
    return (
      <LapPicker track={track} data={data} sides={sides(from != null)} comparing={comparing} ready={pair != null} same={same} />
    );
  }
  return (
    <Analysis
      // a new pair starts the screen over: no segment picked, the cursor at 0 m
      key={JSON.stringify(opened.result.target.key) + JSON.stringify(opened.result.comparison.key)}
      comparison={opened.result}
      targetTime={opened.targetTime}
      comparisonTime={opened.comparisonTime}
      lapPanel={
        panel ? (
          <div className="lap-panel">
            {sides(false)}
            <div className="compare-row muted">
              {comparing
                ? "Loading the comparison…"
                : same
                  ? "Both sides are the same lap: pick a different one."
                  : pair
                    ? ""
                    : "Pick a lap on each side to compare them."}
            </div>
          </div>
        ) : null
      }
      onLaps={() => setPanel(!panel)}
    />
  );
}
