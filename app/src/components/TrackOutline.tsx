// a track's shape, small: the thumbnail on home and the sessions header
import { outlinePath } from "../format";

export function TrackOutline({ points, size = 56 }: { points: [number, number][]; size?: number }) {
  const path = outlinePath(points, size, 4);
  return (
    <svg className="outline" width={size} height={size} viewBox={`0 0 ${size} ${size}`}>
      {path ? <path d={path} /> : <text x={size / 2} y={size / 2}>?</text>}
    </svg>
  );
}
