// every Tauri command (src-tauri/src/main.rs), typed. a failed one throws { message }
import { invoke } from "@tauri-apps/api/core";

import type {
  Comparison,
  Deleted,
  Build,
  Download,
  EdgesView,
  F1Driver,
  F1Session,
  F1Stored,
  Imported,
  LapKey,
  LapRow,
  SessionRow,
  TrackCar,
} from "./types";

export const api = {
  home: () => invoke<TrackCar[]>("home"),
  sessions: (trackId: number, car: string) => invoke<SessionRow[]>("sessions", { trackId, car }),
  simLaps: (session: number, driver: number) => invoke<LapRow[]>("sim_laps", { session, driver }),
  f1Laps: (session: number, driver: number) => invoke<LapRow[]>("f1_laps", { session, driver }),
  circuitForTrack: (trackId: number) => invoke<number | null>("circuit_for_track", { trackId }),
  f1Stored: (circuit: number | null) => invoke<F1Stored[]>("f1_stored", { circuit }),
  // these two ask OpenF1
  f1Sessions: (circuit: number) => invoke<F1Session[]>("f1_sessions", { circuit }),
  f1Drivers: (session: number) => invoke<F1Driver[]>("f1_drivers", { session }),
  startDownload: (session: number, driver: number) =>
    invoke<Download[]>("start_download", { session, driver }),
  downloads: () => invoke<Download[]>("downloads"),
  compare: (target: LapKey, comparison: LapKey) =>
    invoke<Comparison>("compare", { target, comparison }),
  // starts the track's edge build if it has none yet
  mapEdges: (target: LapKey, comparison: LapKey, origin: [number, number] | null) =>
    invoke<EdgesView>("map_edges", { target, comparison, origin }),
  edgeBuilds: () => invoke<Build[]>("edge_builds"),
  importIbt: (path: string) => invoke<Imported>("import_ibt", { path }),
  deleteSim: (session: number, driver: number) =>
    invoke<Deleted>("delete_sim", { session, driver }),
};
