// screen 3: two laps to compare. Target (blue) and Comparison (red), each Me (your sessions at
// this track + car) or F1 (drivers in the database at this circuit). an F1 driver not in the
// database yet downloads from OpenF1 below, in the background, while you pick your own lap
import { useEffect, useRef, useState } from "react";

import { api } from "../api";
import { SegmentBar } from "../components/SegmentBar";
import { cleanLaps, dateTime, delta, deltaClass, downloadText, errorText, lapTime } from "../format";
import type {
  Comparison,
  Download,
  F1Driver,
  F1Session,
  F1Stored,
  LapKey,
  LapRow,
  SessionRow,
  Source,
  TrackCar,
} from "../types";

// one side's picks so far
interface Pick {
  source: Source;
  session: number | null;
  driver: number | null;
  lap: LapRow | null;
}

const nothing = (source: Source): Pick => ({ source, session: null, driver: null, lap: null });

const keyOf = (p: Pick): LapKey | null =>
  p.session != null && p.driver != null && p.lap != null
    ? { source: p.source, session: p.session, driver: p.driver, lap: p.lap.number }
    : null;

interface Props {
  track: TrackCar;
  // the session the user came from: the Target starts on its fastest lap
  from: SessionRow | null;
  onMessage: (text: string) => void;
}

export function LapPicker({ track, from, onMessage }: Props) {
  const [sessions, setSessions] = useState<SessionRow[]>([]);
  const [circuit, setCircuit] = useState<number | null>(null);
  const [stored, setStored] = useState<F1Stored[]>([]);
  const [target, setTarget] = useState<Pick>(
    from ? { source: "sim", session: from.session_id, driver: from.driver_id, lap: null } : nothing("sim"),
  );
  const [comparison, setComparison] = useState<Pick>(nothing("f1"));
  const [result, setResult] = useState<Comparison | null>(null);
  const [comparing, setComparing] = useState(false);

  const loadStored = (c: number | null) => {
    if (c == null) return setStored([]);
    api.f1Stored(c).then(setStored).catch((e) => onMessage(errorText(e)));
  };

  useEffect(() => {
    api.sessions(track.track_id, track.car).then(setSessions).catch((e) => onMessage(errorText(e)));
    api.circuitForTrack(track.track_id).then((c) => {
      setCircuit(c);
      loadStored(c);
    });
  }, [track.track_id, track.car]);

  const swap = () => {
    setTarget(comparison);
    setComparison(target);
    setResult(null);
  };

  const targetKey = keyOf(target);
  const comparisonKey = keyOf(comparison);

  const compare = async () => {
    if (!targetKey || !comparisonKey) return;
    setComparing(true);
    try {
      setResult(await api.compare(targetKey, comparisonKey));
    } catch (e) {
      onMessage(errorText(e));
    } finally {
      setComparing(false);
    }
  };

  return (
    <div className="picker">
      <div className="sides">
        <Side
          title="Target"
          color="target"
          pick={target}
          onPick={(p) => {
            setTarget(p);
            setResult(null);
          }}
          sessions={sessions}
          stored={stored}
          pickFastest={from != null}
          onMessage={onMessage}
        />
        <div className="middle">
          <button onClick={swap} title="Swap laps">
            ⇄<br />
            SWAP
          </button>
        </div>
        <Side
          title="Comparison"
          color="comparison"
          pick={comparison}
          onPick={(p) => {
            setComparison(p);
            setResult(null);
          }}
          sessions={sessions}
          stored={stored}
          pickFastest={false}
          onMessage={onMessage}
        />
      </div>

      <div className="compare-row">
        <button className="primary" disabled={!targetKey || !comparisonKey || comparing} onClick={compare}>
          {comparing ? "Comparing…" : "Compare"}
        </button>
        {result && <ResultSummary result={result} targetTime={target.lap?.lap_time} comparisonTime={comparison.lap?.lap_time} />}
      </div>
      {result && <SegmentBar full={result.full_track} segments={result.segments} />}

      <F1Fetch circuit={circuit} trackName={track.track_name} stored={stored} onLoaded={() => loadStored(circuit)} />
    </div>
  );
}

// the official lap times (as the lap lists show them), then the difference over the grid
function ResultSummary({
  result,
  targetTime,
  comparisonTime,
}: {
  result: Comparison;
  targetTime: number | null | undefined;
  comparisonTime: number | null | undefined;
}) {
  const fit = result.comparison.map?.fit ?? result.target.map?.fit;
  const difference =
    targetTime != null && comparisonTime != null ? targetTime - comparisonTime : result.full_track.difference;
  return (
    <div className="summary">
      <span className="target-text">{lapTime(targetTime ?? result.target.lap_time)}</span>
      {" vs "}
      <span className="comparison-text">{lapTime(comparisonTime ?? result.comparison.lap_time)}</span>
      {" = "}
      <span className={deltaClass(difference)}>{delta(difference)}s</span>
      {fit && (
        <span className="muted">
          {" "}
          · F1 line fitted onto the sim line ({fit.rms_m.toFixed(1)} m rms), approximate
        </span>
      )}
    </div>
  );
}

interface SideProps {
  title: string;
  color: "target" | "comparison";
  pick: Pick;
  onPick: (p: Pick) => void;
  sessions: SessionRow[];
  stored: F1Stored[];
  // pick the session's fastest lap once its laps arrive (coming from a session's Compare)
  pickFastest: boolean;
  onMessage: (text: string) => void;
}

function Side({ title, color, pick, onPick, sessions, stored, pickFastest, onMessage }: SideProps) {
  const [laps, setLaps] = useState<LapRow[] | null>(null);
  const autoPicked = useRef(!pickFastest);

  useEffect(() => {
    setLaps(null);
    if (pick.session == null || pick.driver == null) return;
    const load = pick.source === "sim" ? api.simLaps : api.f1Laps;
    load(pick.session, pick.driver)
      .then((all) => {
        const clean = cleanLaps(all);
        setLaps(clean);
        if (!autoPicked.current && pick.lap == null && clean.length > 0) {
          autoPicked.current = true;
          const fastest = clean.reduce((a, b) => ((b.lap_time ?? Infinity) < (a.lap_time ?? Infinity) ? b : a));
          onPick({ ...pick, lap: fastest });
        }
      })
      .catch((e) => onMessage(errorText(e)));
  }, [pick.source, pick.session, pick.driver]);

  const fastest = laps?.reduce<number | null>((best, l) => (best == null || l.lap_time! < best ? l.lap_time : best), null);

  return (
    <div className={`side ${color}`}>
      <div className="side-title">
        {title} <span className="mono">{pick.lap ? lapTime(pick.lap.lap_time) : ""}</span>
      </div>

      <div className="toggle">
        {(["sim", "f1"] as Source[]).map((s) => (
          <button key={s} className={pick.source === s ? "on" : ""} onClick={() => pick.source !== s && onPick(nothing(s))}>
            {s === "sim" ? "Me" : "F1"}
          </button>
        ))}
      </div>

      <label className="step">{pick.source === "sim" ? "Session" : "Driver"}</label>
      {pick.source === "sim" && (
        <select
          value={pick.session ?? ""}
          onChange={(e) => {
            const s = sessions.find((s) => s.session_id === Number(e.target.value));
            if (s) onPick({ source: "sim", session: s.session_id, driver: s.driver_id, lap: null });
          }}
        >
          <option value="" disabled>
            Pick a session…
          </option>
          {sessions.map((s) => (
            <option key={s.session_id} value={s.session_id}>
              {dateTime(s.started)} · {s.laps} laps · best {lapTime(s.fastest)}
            </option>
          ))}
        </select>
      )}
      {pick.source === "f1" &&
        (stored.length === 0 ? (
          <div className="muted">No F1 drivers here yet: get one from OpenF1 below.</div>
        ) : (
          <select
            value={pick.session != null ? `${pick.session} ${pick.driver}` : ""}
            onChange={(e) => {
              const [session, driver] = e.target.value.split(" ").map(Number);
              onPick({ source: "f1", session, driver, lap: null });
            }}
          >
            <option value="" disabled>
              Pick a driver…
            </option>
            {stored.map((d) => (
              <option key={`${d.session_key} ${d.driver_number}`} value={`${d.session_key} ${d.driver_number}`}>
                {d.acronym} {d.full_name} · {d.year} {d.session_name}
                {d.team ? ` · ${d.team}` : ""}
              </option>
            ))}
          </select>
        ))}

      {pick.session != null && (
        <>
          <label className="step">Lap</label>
          {laps === null ? (
            <div className="muted">Loading…</div>
          ) : laps.length === 0 ? (
            <div className="muted">No clean laps in this one.</div>
          ) : (
            <select
              value={pick.lap?.number ?? ""}
              onChange={(e) => {
                const lap = laps.find((l) => l.number === Number(e.target.value));
                if (lap) onPick({ ...pick, lap });
              }}
            >
              <option value="" disabled>
                Pick a lap…
              </option>
              {laps.map((l) => (
                <option key={l.number} value={l.number}>
                  Lap {l.number} · {lapTime(l.lap_time)}
                  {l.lap_time === fastest ? " · fastest" : ""}
                </option>
              ))}
            </select>
          )}
        </>
      )}
    </div>
  );
}

interface FetchProps {
  circuit: number | null;
  trackName: string;
  stored: F1Stored[];
  // a download finished: the drivers in the database changed
  onLoaded: () => void;
}

// OpenF1: the sessions at this track's circuit (2023 on), a session's drivers, and downloads
function F1Fetch({ circuit, trackName, stored, onLoaded }: FetchProps) {
  const [open, setOpen] = useState(false);
  const [sessions, setSessions] = useState<F1Session[] | null>(null);
  const [session, setSession] = useState<number | null>(null);
  const [drivers, setDrivers] = useState<F1Driver[] | null>(null);
  const [downloads, setDownloads] = useState<Download[]>([]);
  const [error, setError] = useState<string | null>(null);
  const finished = useRef(0);

  const running = downloads.some((d) => d.state === "downloading" || d.state === "importing");

  // while something downloads, ask how it's going every half second
  useEffect(() => {
    if (!running) return;
    const timer = setInterval(() => api.downloads().then(setDownloads), 500);
    return () => clearInterval(timer);
  }, [running]);

  useEffect(() => {
    const done = downloads.filter((d) => d.state === "done").length;
    if (done > finished.current) onLoaded();
    finished.current = done;
  }, [downloads]);

  if (circuit == null) {
    return <div className="fetch muted">No F1 data for {trackName}: it isn't an F1 circuit in the track table.</div>;
  }

  const findSessions = async () => {
    setOpen(true);
    setError(null);
    try {
      setSessions(await api.f1Sessions(circuit));
    } catch (e) {
      setError(errorText(e));
    }
  };

  const pickSession = async (key: number) => {
    setSession(key);
    setDrivers(null);
    setError(null);
    try {
      setDrivers(await api.f1Drivers(key));
    } catch (e) {
      setError(errorText(e));
    }
  };

  const start = async (driver: number) => {
    if (session == null) return;
    setDownloads(await api.startDownload(session, driver));
  };

  const inStore = (driver: number) => stored.some((s) => s.session_key === session && s.driver_number === driver);
  const downloadOf = (driver: number) => downloads.find((d) => d.session_key === session && d.driver_number === driver);

  return (
    <div className="fetch">
      <div className="fetch-head">
        <b>Get an F1 driver from OpenF1</b>
        <span className="muted"> · {trackName}</span>
        <div className="spacer" />
        <button onClick={findSessions}>{open ? "Refresh" : "Find sessions"}</button>
      </div>
      {error && <div className="error">{error}</div>}
      {open && sessions === null && !error && <div className="muted pad">Asking OpenF1…</div>}
      {open && sessions && (
        <div className="fetch-lists">
          <div className="choices">
            {sessions.length === 0 && <div className="muted pad">No sessions here from 2023 on.</div>}
            {sessions.map((s) => (
              <div key={s.session_key} className={`choice ${session === s.session_key ? "on" : ""}`} onClick={() => pickSession(s.session_key)}>
                <span>
                  {s.year} {s.session_name}
                </span>
                <span className="muted">{s.date_start.slice(0, 10)}</span>
              </div>
            ))}
          </div>
          <div className="choices">
            {session != null && drivers === null && !error && <div className="muted pad">Asking OpenF1…</div>}
            {drivers?.map((d) => {
              const download = downloadOf(d.driver_number);
              return (
                <div key={d.driver_number} className="choice">
                  <span>
                    <b>{d.acronym}</b> {d.full_name}
                  </span>
                  <span className="muted">{d.team ?? ""}</span>
                  {inStore(d.driver_number) ? (
                    <span className="muted">in the database</span>
                  ) : download && download.state !== "failed" ? (
                    <span className={download.state === "done" ? "ok" : "muted"}>{downloadText(download)}</span>
                  ) : (
                    <span>
                      {download && <span className="error">{downloadText(download)} </span>}
                      <button onClick={() => start(d.driver_number)}>Download</button>
                    </span>
                  )}
                </div>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}
