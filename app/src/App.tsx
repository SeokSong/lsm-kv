// the window: a top bar (back, where you are, import), then one screen at a time
//   home -> a track + car's sessions -> the lap picker -> the analysis
import { open } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";

import { api } from "./api";
import { errorText } from "./format";
import { Home } from "./screens/Home";
import { Compare } from "./screens/Compare";
import { Sessions } from "./screens/Sessions";
import type { SessionRow, TrackCar } from "./types";

type View =
  | { screen: "home" }
  | { screen: "sessions"; track: TrackCar }
  // the lap picker, then the analysis (analysis: it's open). round: a new one starts the picks over
  | { screen: "picker"; track: TrackCar; from: SessionRow | null; analysis: boolean; round: number };

export function App() {
  const [view, setView] = useState<View>({ screen: "home" });
  const [home, setHome] = useState<TrackCar[] | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [importing, setImporting] = useState(false);

  const loadHome = () =>
    api
      .home()
      .then(setHome)
      .catch((e) => setMessage(errorText(e)));

  useEffect(() => {
    loadHome();
  }, []);

  const importFiles = async () => {
    const picked = await open({
      multiple: true,
      filters: [{ name: "iRacing telemetry", extensions: ["ibt"] }],
    });
    if (!picked) return;
    setImporting(true);
    const lines: string[] = [];
    for (const path of picked) {
      const name = path.split(/[\\/]/).pop();
      try {
        const done = await api.importIbt(path);
        lines.push(`Imported ${done.track_name}, ${done.car}: ${done.laps} laps (its track edges build next)`);
      } catch (e) {
        lines.push(`${name}: ${errorText(e)}`);
      }
    }
    setImporting(false);
    setMessage(lines.join("\n"));
    loadHome();
  };

  const back = () => {
    // from the analysis: the picker again, the laps back to how they start
    if (view.screen === "picker" && view.analysis) setView({ ...view, analysis: false, round: view.round + 1 });
    else if (view.screen === "picker") setView({ screen: "sessions", track: view.track });
    else setView({ screen: "home" });
  };

  return (
    <div className="app">
      <div className="topbar">
        {view.screen !== "home" && (
          <button className="back" onClick={back}>
            ‹ Back
          </button>
        )}
        <span className="brand" onClick={() => setView({ screen: "home" })}>
          LSM-KV
        </span>
        {view.screen !== "home" && (
          <span className="crumb">
            {view.track.track_name} · {view.track.car}
            {view.screen === "picker" ? (view.analysis ? " · analysis" : " · laps") : ""}
          </span>
        )}
        <div className="spacer" />
        <button className="primary" disabled={importing} onClick={importFiles}>
          {importing ? "Importing…" : "Import .ibt"}
        </button>
      </div>

      {message && (
        <div className="message" onClick={() => setMessage(null)}>
          {message}
          <span className="close">×</span>
        </div>
      )}

      <div className="content">
        {view.screen === "home" &&
          (home === null ? (
            <p className="muted">Loading…</p>
          ) : (
            <Home rows={home} onOpen={(track) => setView({ screen: "sessions", track })} />
          ))}
        {view.screen === "sessions" && (
          <Sessions
            track={view.track}
            onCompare={(from) => setView({ screen: "picker", track: view.track, from, analysis: false, round: 0 })}
            onChanged={loadHome}
            onMessage={setMessage}
          />
        )}
        {view.screen === "picker" && (
          <Compare
            key={view.round}
            track={view.track}
            from={view.from}
            onMessage={setMessage}
            onAnalysis={() => setView((v) => (v.screen === "picker" ? { ...v, analysis: true } : v))}
          />
        )}
      </div>
    </div>
  );
}
