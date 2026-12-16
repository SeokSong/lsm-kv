// VRS's top bar: the full track, then each segment, with target - comparison in it.
// red = the target was slower there, blue = faster, grey = even. the picked one is filled
import { delta, deltaClass } from "../format";
import type { SegmentTime } from "../types";

interface CellProps {
  segment: SegmentTime;
  label: string;
  picked: boolean;
  onPick?: () => void;
}

function Cell({ segment, label, picked, onPick }: CellProps) {
  return (
    <div
      className={`segment ${deltaClass(segment.difference)}${picked ? " picked" : ""}${onPick ? " clickable" : ""}`}
      onClick={onPick}
    >
      <div className="name">{label}</div>
      <div className="difference">{delta(segment.difference)}s</div>
    </div>
  );
}

interface Props {
  full: SegmentTime;
  segments: SegmentTime[];
  // the picked segment's name, null: the full track
  picked?: string | null;
  onPick?: (segment: string | null) => void;
}

export function SegmentBar({ full, segments, picked = null, onPick }: Props) {
  return (
    <div className="segment-bar">
      <Cell segment={full} label="FULL TRACK" picked={onPick != null && picked == null} onPick={onPick && (() => onPick(null))} />
      {segments.map((s) => (
        <Cell key={s.name} segment={s} label={s.name} picked={picked === s.name} onPick={onPick && (() => onPick(s.name))} />
      ))}
    </div>
  );
}
