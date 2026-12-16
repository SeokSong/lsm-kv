// screen 1: one row per track + car you've driven, the newest first
import { TrackOutline } from "../components/TrackOutline";
import { ago, drivingTime } from "../format";
import type { TrackCar } from "../types";

export function Home({ rows, onOpen }: { rows: TrackCar[]; onOpen: (row: TrackCar) => void }) {
  if (rows.length === 0) {
    return (
      <div className="empty">
        <p>No sessions yet.</p>
        <p>Import an iRacing telemetry file (.ibt) to start.</p>
      </div>
    );
  }
  return (
    <table className="list">
      <thead>
        <tr>
          <th />
          <th>Track / car</th>
          <th>Last driven</th>
          <th className="num">Sessions</th>
          <th className="num">Laps</th>
          <th className="num">Driving time</th>
          <th />
        </tr>
      </thead>
      <tbody>
        {rows.map((row) => (
          <tr key={`${row.track_id} ${row.car}`} className="clickable" onClick={() => onOpen(row)}>
            <td className="thumb">
              <TrackOutline points={row.outline} />
            </td>
            <td>
              <div className="title">{row.track_name}</div>
              <div className="sub">{row.car}</div>
            </td>
            <td>{ago(row.last_driven)}</td>
            <td className="num">{row.sessions}</td>
            <td className="num">{row.laps}</td>
            <td className="num">{drivingTime(row.driving_time_s)}</td>
            <td className="open">›</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
