// under the map, at the cursor: the steering wheel, throttle and brake (a bar per lap), the gear
// and RPM
import { steeringText } from "../analysis";
import type { Comparison } from "../types";

function value(channels: Record<string, number[]>, name: string, i: number): number | null {
  return channels[name]?.[i] ?? null;
}

function Bars({ label, target, comparison, color }: { label: string; target: number | null; comparison: number | null; color: string }) {
  const bar = (v: number | null, kind: string) => (
    <div className="bar">
      <div className={`fill ${kind}`} style={{ height: `${Math.round((v ?? 0) * 100)}%`, background: kind === "target" ? color : undefined }} />
    </div>
  );
  return (
    <div className="pedal">
      <div className="bars">
        {bar(target, "target")}
        {bar(comparison, "comparison")}
      </div>
      <div className="muted small">{label}</div>
    </div>
  );
}

// the target's index and the comparison's (they differ during playback)
export function Inputs({ comparison, at, otherAt }: { comparison: Comparison; at: number; otherAt: number }) {
  const t = comparison.target.channels;
  const c = comparison.comparison.channels;
  const steering = value(t, "steering", at);
  const rpm = (r: number | null) => (r == null ? "-" : Math.round(r).toLocaleString("en-US"));
  const gear = (g: number | null) => (g == null ? "-" : g === 0 ? "N" : g < 0 ? "R" : String(g));
  return (
    <div className="inputs">
      <div className="wheel">
        <svg viewBox="-50 -50 100 100" width={76} height={76}>
          <g transform={`rotate(${steering == null ? 0 : (-steering * 180) / Math.PI})`}>
            <circle r={40} fill="none" stroke="#e6e8eb" strokeWidth={8} />
            <line x1={-40} y1={0} x2={40} y2={0} stroke="#e6e8eb" strokeWidth={8} />
            <line x1={0} y1={0} x2={0} y2={40} stroke="#e6e8eb" strokeWidth={8} />
            <rect x={-4} y={-48} width={8} height={12} fill="#3b82f6" />
          </g>
        </svg>
        <div className="small">{steering == null ? "-" : steeringText(steering)}</div>
      </div>
      <Bars label="Throttle" target={value(t, "throttle", at)} comparison={value(c, "throttle", otherAt)} color="#3b82f6" />
      <Bars label="Brake" target={value(t, "brake", at)} comparison={value(c, "brake", otherAt)} color="#3b82f6" />
      <div className="gears">
        <span className="target-text">{gear(value(t, "gear", at))}</span>
        <span className="comparison-text">{gear(value(c, "gear", otherAt))}</span>
        <div className="muted small">Gear</div>
        <div className="rpm small">
          <span className="target-text">{rpm(value(t, "rpm", at))}</span>
          <span className="comparison-text">{rpm(value(c, "rpm", otherAt))}</span>
        </div>
      </div>
    </div>
  );
}
