// what the Tauri commands send back: the Rust structs of crates/app-core, as JSON (snake_case)

export type Source = "sim" | "f1";

// one lap anywhere: an iRacing session + driver, or an OpenF1 session + car number
export interface LapKey {
  source: Source;
  session: number;
  driver: number;
  lap: number;
}

// home: one track + car
export interface TrackCar {
  track_id: number;
  track_name: string;
  car: string;
  sessions: number;
  laps: number;
  driving_time_s: number;
  // unix seconds
  last_driven: number;
  // meters east / north
  outline: [number, number][];
}

export interface SessionRow {
  session_id: number;
  driver_id: number;
  started: number;
  laps: number;
  fastest: number | null;
  driving_time_s: number;
}

export interface LapRow {
  number: number;
  lap_time: number | null;
  complete: boolean;
  pit_lap: boolean;
  sector_times: number[] | null;
}

// an F1 driver already in the store
export interface F1Stored {
  session_key: number;
  session_name: string;
  year: number;
  circuit_key: number;
  circuit_name: string;
  driver_number: number;
  full_name: string;
  acronym: string;
  team: string | null;
  laps: number;
}

export interface Imported {
  session_id: number;
  driver_id: number;
  track_name: string;
  car: string;
  laps: number;
  // its edges are built next, on their own (EdgeBuilds)
  track_id: number;
}

export interface Deleted {
  files: number;
  bytes: number;
}

// from OpenF1 (the network)
export interface F1Session {
  session_key: number;
  session_name: string;
  year: number;
  date_start: string;
  circuit_name: string;
}

export interface F1Driver {
  driver_number: number;
  full_name: string;
  acronym: string;
  team: string | null;
}

export type DownloadState =
  | { state: "downloading"; done: number; of: number }
  | { state: "importing" }
  | { state: "done"; laps: number }
  | { state: "failed"; message: string };

export type Download = { session_key: number; driver_number: number } & DownloadState;

export interface SegmentTime {
  name: string;
  start_m: number;
  end_m: number;
  target: number;
  comparison: number;
  // target - comparison: above 0 the target was slower
  difference: number;
}

export interface MapLine {
  frame: "lat_lon" | "open_f1";
  x: number[];
  y: number[];
  fit: { rotation_deg: number; rms_m: number } | null;
}

// one lap of a comparison: a value per grid point
export interface ComparedLap {
  key: LapKey;
  label: string;
  source: Source;
  lap_time: number;
  // s into the lap
  time: number[];
  // speed m/s, throttle / brake 0..1, gear, steering rad (sim only), rpm, ...
  channels: Record<string, number[]>;
  map: MapLine | null;
  // m, null on straights (over 500 m)
  turn_radius: (number | null)[];
}

export interface Comparison {
  track_length_m: number;
  step_m: number;
  // m, one per point
  grid: number[];
  // target - comparison, s
  delta: number[];
  target: ComparedLap;
  comparison: ComparedLap;
  full_track: SegmentTime;
  segments: SegmentTime[];
  line_distance: number[] | null;
  corners: number[];
  // [lat, lon] of the map's (0, 0): the first sim lap's first point. null: two F1 laps
  map_origin: [number, number] | null;
}

// ---- track edges (crates/app-core/src/edges.rs) ----

export type BuildState =
  | { state: "building"; stage: "osm" | "imagery" | "measuring" | "done"; done: number; total: number }
  | { state: "done"; measured: boolean }
  | { state: "failed"; message: string };

export type Build = { track_id: number } & BuildState;

// [east, north] m from the map's origin, like MapLine's x / y
export type MapPoint = [number, number];

export interface MapKerb {
  // left of the track, in the driving direction
  left: boolean;
  points: MapPoint[];
  width_m: number;
}

// closed lines: the last point joins the first
export interface MapEdges {
  left: MapPoint[];
  right: MapPoint[];
  kerbs: MapKerb[];
  // from imagery. false: no free imagery there, a default 12 m band
  measured: boolean;
  credit: string;
}

// the edges, or how far their build is
export interface EdgesView {
  edges: MapEdges | null;
  build: BuildState | null;
}
