// screen 2: the sessions of one track + car. click a row to compare from it, or delete one
// (asked first)
import { useEffect, useState } from "react";

import { api } from "../api";
import { TrackOutline } from "../components/TrackOutline";
import { bytes, dateTime, drivingTime, errorText, lapTime } from "../format";
import type { SessionRow, TrackCar } from "../types";

interface Props {
  track: TrackCar;
  onCompare: (session: SessionRow | null) => void;
  // after a delete: home's counts changed
  onChanged: () => void;
  onMessage: (text: string) => void;
}

export function Sessions({ track, onCompare, onChanged, onMessage }: Props) {
  const [rows, setRows] = useState<SessionRow[] | null>(null);
  const [confirming, setConfirming] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);

  const load = () =>
    api
      .sessions(track.track_id, track.car)
      .then(setRows)
      .catch((e) => onMessage(errorText(e)));

  useEffect(() => {
    load();
  }, [track.track_id, track.car]);

  const remove = async (row: SessionRow) => {
    setBusy(true);
    try {
      const freed = await api.deleteSim(row.session_id, row.driver_id);
      onMessage(`Deleted the session of ${dateTime(row.started)}, ${bytes(freed.bytes)} freed`);
      setConfirming(null);
      await load();
      onChanged();
    } catch (e) {
      onMessage(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div>
      <div className="header">
        <TrackOutline points={track.outline} size={72} />
        <div>
          <div className="title big">{track.track_name}</div>
          <div className="sub">{track.car}</div>
        </div>
        <div className="spacer" />
        <button className="primary" onClick={() => onCompare(null)}>
          Compare laps
        </button>
      </div>
      {rows === null ? (
        <p className="muted">Loading…</p>
      ) : rows.length === 0 ? (
        <p className="muted">No sessions left here.</p>
      ) : (
        <table className="list">
          <thead>
            <tr>
              <th>Started</th>
              <th className="num">Laps</th>
              <th className="num">Fastest lap</th>
              <th className="num">Driving time</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr key={row.session_id} className="clickable" onClick={() => confirming !== row.session_id && onCompare(row)}>
                <td>{dateTime(row.started)}</td>
                <td className="num">{row.laps}</td>
                <td className="num mono">{lapTime(row.fastest)}</td>
                <td className="num">{drivingTime(row.driving_time_s)}</td>
                {/* the delete buttons are in the row: their clicks don't open it */}
                <td className="actions" onClick={(e) => e.stopPropagation()}>
                  {confirming === row.session_id ? (
                    <>
                      <span className="warn">Delete this session? This can't be undone.</span>
                      <button className="danger" disabled={busy} onClick={() => remove(row)}>
                        Delete
                      </button>
                      <button disabled={busy} onClick={() => setConfirming(null)}>
                        Cancel
                      </button>
                    </>
                  ) : (
                    <>
                      <button className="icon" title="Delete" onClick={() => setConfirming(row.session_id)}>
                        🗑
                      </button>
                    </>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}
