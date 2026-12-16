// VRS's top bar: the full track, then each segment, with target - comparison in it.
// red = the target was slower there, blue = faster, grey = even
import { delta, deltaClass } from "../format";
import type { SegmentTime } from "../types";

function Cell({ segment, full }: { segment: SegmentTime; full?: boolean }) {
  return (
    <div className={`segment ${deltaClass(segment.difference)}${full ? " full" : ""}`}>
      <div className="name">{full ? "FULL TRACK" : segment.name}</div>
      <div className="difference">{delta(segment.difference)}s</div>
    </div>
  );
}

export function SegmentBar({ full, segments }: { full: SegmentTime; segments: SegmentTime[] }) {
  return (
    <div className="segment-bar">
      <Cell segment={full} full />
      {segments.map((s) => (
        <Cell key={s.name} segment={s} />
      ))}
    </div>
  );
}
