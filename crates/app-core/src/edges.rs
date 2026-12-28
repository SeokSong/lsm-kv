// track edges in the app (md/TRACK_EDGES.md): the real track drawn on the map, measured by the
// track-edges crate from OpenStreetMap and free aerial imagery.
//
//   after an .ibt import, or when the map shows a track without edges:
//     EdgeBuilds::ensure(track)  ->  a thread runs track_edges::build with your 3 fastest laps
//                                ->  edges stored in the main store, tiles + OSM in the cache
//   the map asks for_comparison(...)  ->  the edges in the map's meters, or how far the build is
//
// what lsm-kv gives track-edges:
//   StoreEdges   its EdgesStore: edges in the main store (0x08), tiles and OSM answers in a
//                separate cache store (it can be thrown away, a rebuild downloads again)
//   UreqHttp     its Http: one ureq agent, one User-Agent naming the app. track-edges keeps each
//                site's limits (4 requests at a time, backoff on 429 / 503, everything cached)
use std::collections::BTreeMap;
use std::error::Error as StdError;
use std::io::Read;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use lsm_kv::store::{KeyValue, Store};
use lsm_kv::wal::MAX_VALUE_LEN;
use racedata::compare::points::to_xy;
use racedata::compare::{LapKey, Source};
use racedata::import::metadata::{LapMeta, SessionMeta};
use racedata::keys::TRACK_EDGES;
use racedata::read::{LapData, list_sessions, read_lap, read_session};
use serde::Serialize;
use track_edges::{
    EdgesStore, FORMAT_VERSION, Http, HttpError, LatLon, OSM_CREDIT, Options, Progress, Request,
    Side, Stage, Status, StoreError, TrackEdges,
};

use crate::AppError;

// every request names the app and where it comes from (OSM's and the imagery sites' rules ask
// for that). no person's name or email
pub const USER_AGENT: &str = concat!(
    "lsm-kv/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/SeokSong/lsm-kv)"
);

// how many of your laps a build gets, fastest first (track-edges: the first is the guide, the
// edges must hold all of them)
pub const BUILD_LAPS: usize = 3;

// track-edges refuses a first lap shorter than this
const MIN_LAP_POINTS: usize = 50;

// the cache store's namespaces
const TILE: u8 = 0x01;
const OSM: u8 = 0x02;

// ---- values bigger than one store value ----
//
// a store value is at most MAX_VALUE_LEN. a bigger one is split over keys prefix | 0, 1, 2...
// chunk 0 starts with the whole value's length and CRC-32, so a value left half written (a
// crash between two puts, or a shorter value written over a longer one) reads as missing, not
// as garbage. a shorter value deletes the chunks it doesn't use anymore

const HEADER_LEN: usize = 8;
const MAX_CHUNKS: usize = 256;

// the smallest key past every key starting with prefix
fn after_prefix(prefix: &[u8]) -> Vec<u8> {
    let mut end: Vec<u8> = prefix.to_vec();
    while let Some(last) = end.pop() {
        if last < 0xFF {
            end.push(last + 1);
            return end;
        }
    }
    // every byte 0xFF: no key prefixes here start like that (namespaces are small)
    vec![0xFF; prefix.len() + 1]
}

fn store_error(error: lsm_kv::store::StoreError) -> StoreError {
    format!("the database: {error:?}").into()
}

pub(crate) fn put_chunked(store: &Store, prefix: &[u8], bytes: &[u8]) -> Result<(), StoreError> {
    let mut all: Vec<u8> = Vec::with_capacity(HEADER_LEN + bytes.len());
    all.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    all.extend_from_slice(&crc32fast::hash(bytes).to_be_bytes());
    all.extend_from_slice(bytes);
    let pieces: Vec<&[u8]> = all.chunks(MAX_VALUE_LEN).collect();
    if pieces.len() > MAX_CHUNKS {
        return Err(format!("{} bytes is too big to store", bytes.len()).into());
    }
    for (i, piece) in pieces.iter().enumerate() {
        let mut key: Vec<u8> = prefix.to_vec();
        key.push(i as u8);
        store.put(key, piece.to_vec()).map_err(store_error)?;
    }
    // the chunks of a longer value written here before
    let stale: Vec<KeyValue> = store
        .scan(prefix, &after_prefix(prefix))
        .map_err(store_error)?;
    for kv in stale {
        if kv.key.len() == prefix.len() + 1 && usize::from(kv.key[prefix.len()]) >= pieces.len() {
            store.delete(kv.key).map_err(store_error)?;
        }
    }
    Ok(())
}

pub(crate) fn get_chunked(store: &Store, prefix: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
    let parts: Vec<KeyValue> = store
        .scan(prefix, &after_prefix(prefix))
        .map_err(store_error)?;
    let mut all: Vec<u8> = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        // a gap in the chunk numbers: half written
        if part.key.len() != prefix.len() + 1 || usize::from(part.key[prefix.len()]) != i {
            return Ok(None);
        }
        all.extend_from_slice(&part.value);
    }
    if all.len() < HEADER_LEN {
        return Ok(None);
    }
    let len: usize = u32::from_be_bytes(all[0..4].try_into().unwrap()) as usize;
    let crc: u32 = u32::from_be_bytes(all[4..8].try_into().unwrap());
    // chunks past the value's length: left by a longer value, a crash before they were deleted
    let Some(bytes) = all.get(HEADER_LEN..HEADER_LEN + len) else {
        return Ok(None);
    };
    Ok((crc32fast::hash(bytes) == crc).then(|| bytes.to_vec()))
}

// ---- keys ----

// main store: | 0x08 | iRacing track id 4 | (chunk)
fn edges_prefix(track_id: u32) -> Vec<u8> {
    let mut key: Vec<u8> = vec![TRACK_EDGES];
    key.extend_from_slice(&track_id.to_be_bytes());
    key
}

// cache store: | 0x01 | source 7, zero padded | z | x 3 | y 3 | (chunk)  = 16 bytes with the
// chunk. big endian, so a scan runs in tile order. track-edges promises a source of at most 7
// ASCII characters and z <= 24 (x, y < 2^24)
pub(crate) fn tile_prefix(source: &str, z: u8, x: u32, y: u32) -> Result<Vec<u8>, StoreError> {
    if source.len() > 7 || !source.is_ascii() {
        return Err(format!("tile source {source:?}: at most 7 ASCII characters").into());
    }
    if z > 24 || x >= 1 << 24 || y >= 1 << 24 {
        return Err(format!("tile {z}/{x}/{y}: zoom 24 at most").into());
    }
    let mut key: Vec<u8> = vec![TILE];
    let mut name: [u8; 7] = [0; 7];
    name[..source.len()].copy_from_slice(source.as_bytes());
    key.extend_from_slice(&name);
    key.push(z);
    key.extend_from_slice(&x.to_be_bytes()[1..]);
    key.extend_from_slice(&y.to_be_bytes()[1..]);
    Ok(key)
}

// cache store: | 0x02 | iRacing track id 4 | (chunk)
fn osm_prefix(track_id: u32) -> Vec<u8> {
    let mut key: Vec<u8> = vec![OSM];
    key.extend_from_slice(&track_id.to_be_bytes());
    key
}

// ---- the store track-edges writes to ----

pub struct StoreEdges {
    pub main: Arc<Store>,
    pub cache: Arc<Store>,
}

impl EdgesStore for StoreEdges {
    // stored edges that don't decode (a newer format, damage) count as none: built again
    fn get_edges(&self, iracing_track_id: u32) -> Result<Option<TrackEdges>, StoreError> {
        Ok(get_chunked(&self.main, &edges_prefix(iracing_track_id))?
            .and_then(|bytes| TrackEdges::from_bytes(&bytes).ok()))
    }

    fn put_edges(&self, edges: &TrackEdges) -> Result<(), StoreError> {
        put_chunked(
            &self.main,
            &edges_prefix(edges.iracing_track_id),
            &edges.to_bytes(),
        )
    }

    fn get_tile(&self, source: &str, z: u8, x: u32, y: u32) -> Result<Option<Vec<u8>>, StoreError> {
        get_chunked(&self.cache, &tile_prefix(source, z, x, y)?)
    }

    fn put_tile(
        &self,
        source: &str,
        z: u8,
        x: u32,
        y: u32,
        bytes: &[u8],
    ) -> Result<(), StoreError> {
        put_chunked(&self.cache, &tile_prefix(source, z, x, y)?, bytes)
    }

    fn get_osm(&self, iracing_track_id: u32) -> Result<Option<Vec<u8>>, StoreError> {
        get_chunked(&self.cache, &osm_prefix(iracing_track_id))
    }

    fn put_osm(&self, iracing_track_id: u32, xml: &[u8]) -> Result<(), StoreError> {
        put_chunked(&self.cache, &osm_prefix(iracing_track_id), xml)
    }
}

// the track's edges if they're there and built the current way (a FORMAT_VERSION bump means
// build again)
pub fn current(store: &StoreEdges, track_id: u32) -> Result<Option<TrackEdges>, AppError> {
    Ok(store
        .get_edges(track_id)
        .map_err(|error| AppError::new(error.to_string()))?
        .filter(|edges| edges.format_version == FORMAT_VERSION))
}

// ---- downloads ----

pub struct UreqHttp {
    agent: ureq::Agent,
}

impl UreqHttp {
    pub fn new() -> UreqHttp {
        UreqHttp {
            agent: ureq::AgentBuilder::new()
                .user_agent(USER_AGENT)
                .timeout_connect(Duration::from_secs(20))
                .timeout(Duration::from_secs(120))
                .build(),
        }
    }
}

impl Default for UreqHttp {
    fn default() -> UreqHttp {
        UreqHttp::new()
    }
}

// an HTTP error status as track-edges wants it: 404 isn't tried again, 429 / 503 wait
pub fn status_error(code: u16, retry_after: Option<&str>) -> HttpError {
    match code {
        404 | 410 => HttpError::NotFound,
        429 | 503 => HttpError::RateLimited {
            retry_after: retry_after.and_then(|text| text.trim().parse().ok()),
        },
        _ => HttpError::Other(format!("HTTP {code}")),
    }
}

fn http_error(error: ureq::Error) -> HttpError {
    match error {
        ureq::Error::Status(code, response) => status_error(code, response.header("Retry-After")),
        ureq::Error::Transport(transport) => HttpError::Other(transport.to_string()),
    }
}

// the body as bytes. 64 MiB at most: no tile or OSM answer comes near
fn body(response: ureq::Response) -> Result<Vec<u8>, HttpError> {
    let mut bytes: Vec<u8> = Vec::new();
    response
        .into_reader()
        .take(64 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|error| HttpError::Other(error.to_string()))?;
    Ok(bytes)
}

impl Http for UreqHttp {
    fn get(&self, url: &str) -> Result<Vec<u8>, HttpError> {
        body(self.agent.get(url).call().map_err(http_error)?)
    }

    fn post_form(&self, url: &str, form: &str) -> Result<Vec<u8>, HttpError> {
        body(
            self.agent
                .post(url)
                .set("Content-Type", "application/x-www-form-urlencoded")
                .send_string(form)
                .map_err(http_error)?,
        )
    }
}

// ---- what a build gets ----

// your BUILD_LAPS fastest complete laps at the track, over every session, fastest first. None:
// no lap good enough (no complete lap, or no lat / lon)
pub fn build_request(store: &Store, track_id: u32) -> Result<Option<Request>, AppError> {
    let sessions: Vec<SessionMeta> = list_sessions(store)?
        .into_iter()
        .filter(|session| session.track_id == track_id)
        .collect();
    let Some(config_label) = sessions.first().map(|s| s.track_config.clone()) else {
        return Ok(None);
    };
    let mut laps: Vec<(f64, &SessionMeta, &LapMeta)> = sessions
        .iter()
        .flat_map(|session| session.laps.iter().map(move |lap| (session, lap)))
        .filter(|(_, lap)| lap.complete && !lap.pit_lap)
        .filter_map(|(session, lap)| Some((lap.lap_time?, session, lap)))
        .collect();
    laps.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut points: Vec<Vec<LatLon>> = Vec::new();
    for (_, session, lap) in laps {
        if points.len() == BUILD_LAPS {
            break;
        }
        let data: LapData = read_lap(store, session.session_id, session.driver_id, lap.number)?;
        let channel = |name: &str| {
            data.position
                .iter()
                .find(|s| s.name == name)
                .map(|s| s.values.clone())
        };
        let (Some(lat), Some(lon)) = (channel("lat"), channel("lon")) else {
            continue;
        };
        if lat.len() < MIN_LAP_POINTS {
            continue;
        }
        points.push(
            lat.iter()
                .zip(&lon)
                .map(|(&lat, &lon)| LatLon { lat, lon })
                .collect(),
        );
    }
    if points.is_empty() {
        return Ok(None);
    }
    Ok(Some(Request {
        iracing_track_id: track_id,
        config_label,
        laps: points,
    }))
}

// ---- builds on their own thread ----

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum BuildState {
    // stage: "osm", "imagery" or "measuring". done of total in that stage
    Building {
        stage: &'static str,
        done: usize,
        total: usize,
    },
    // measured: from imagery. false: no free imagery there, a default 12 m band
    Done {
        measured: bool,
    },
    Failed {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Build {
    pub track_id: u32,
    #[serde(flatten)]
    pub state: BuildState,
}

type Jobs = Arc<Mutex<BTreeMap<u32, BuildState>>>;

// the builds of this run of the app, one per track at most. a failed build isn't started again
// by itself until the next run (no hammering the servers), its message stays on the map
#[derive(Clone)]
pub struct EdgeBuilds {
    jobs: Jobs,
    store: Arc<StoreEdges>,
    http: Arc<dyn Http>,
    options: Options,
}

fn jobs(jobs: &Mutex<BTreeMap<u32, BuildState>>) -> MutexGuard<'_, BTreeMap<u32, BuildState>> {
    // a build thread that panicked mid-update leaves a state that's still readable
    jobs.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn stage_name(stage: Stage) -> &'static str {
    match stage {
        Stage::Osm => "osm",
        Stage::Imagery => "imagery",
        Stage::Measuring | Stage::Done => "measuring",
    }
}

impl EdgeBuilds {
    pub fn new(store: Arc<StoreEdges>, http: Arc<dyn Http>, options: Options) -> EdgeBuilds {
        EdgeBuilds {
            jobs: Arc::default(),
            store,
            http,
            options,
        }
    }

    pub fn store(&self) -> &StoreEdges {
        &self.store
    }

    pub fn list(&self) -> Vec<Build> {
        jobs(&self.jobs)
            .iter()
            .map(|(track_id, state)| Build {
                track_id: *track_id,
                state: state.clone(),
            })
            .collect()
    }

    pub fn state(&self, track_id: u32) -> Option<BuildState> {
        jobs(&self.jobs).get(&track_id).cloned()
    }

    // starts a build for the track if it has no current edges and none ran this run. None:
    // nothing started (edges there, a build ran already, or no lap good enough)
    pub fn ensure(&self, track_id: u32) -> Result<Option<JoinHandle<()>>, AppError> {
        if jobs(&self.jobs).contains_key(&track_id) || current(&self.store, track_id)?.is_some() {
            return Ok(None);
        }
        match build_request(&self.store.main, track_id)? {
            Some(request) => Ok(self.start(request)),
            None => Ok(None),
        }
    }

    // builds on a new thread. None when this track's build is running already
    pub fn start(&self, request: Request) -> Option<JoinHandle<()>> {
        let track_id: u32 = request.iracing_track_id;
        {
            let mut map = jobs(&self.jobs);
            if matches!(map.get(&track_id), Some(BuildState::Building { .. })) {
                return None;
            }
            map.insert(
                track_id,
                BuildState::Building {
                    stage: "osm",
                    done: 0,
                    total: 0,
                },
            );
        }
        let builds: EdgeBuilds = self.clone();
        Some(std::thread::spawn(move || {
            let progress = |p: Progress| {
                jobs(&builds.jobs).insert(
                    track_id,
                    BuildState::Building {
                        stage: stage_name(p.stage),
                        done: p.done,
                        total: p.total,
                    },
                );
            };
            let state: BuildState = match track_edges::build_with(
                &request,
                builds.http.as_ref(),
                builds.store.as_ref(),
                &progress,
                &builds.options,
            ) {
                Ok(edges) => BuildState::Done {
                    measured: edges.status == Status::Measured,
                },
                Err(error) => BuildState::Failed {
                    message: format!("track edges: {error}"),
                },
            };
            jobs(&builds.jobs).insert(track_id, state);
        }))
    }
}

// ---- on the map ----

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MapKerb {
    // left of the track, looking in the driving direction
    pub left: bool,
    pub points: Vec<[f64; 2]>,
    pub width_m: f32,
}

// the edges in the map's meters (east, north of the map's origin), closed lines: the last point
// joins the first
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MapEdges {
    pub left: Vec<[f64; 2]>,
    pub right: Vec<[f64; 2]>,
    pub kerbs: Vec<MapKerb>,
    // from imagery. false: no free imagery there, a default 12 m band
    pub measured: bool,
    // shown with the map
    pub credit: String,
}

fn on_map_points(points: &[LatLon], origin: [f64; 2]) -> Vec<[f64; 2]> {
    let lat: Vec<f64> = points.iter().map(|p| p.lat).collect();
    let lon: Vec<f64> = points.iter().map(|p| p.lon).collect();
    let (x, y) = to_xy(&lat, &lon, origin[0], origin[1]);
    x.into_iter().zip(y).map(|(x, y)| [x, y]).collect()
}

// origin: the comparison's map_origin, [lat, lon]
pub fn on_map(edges: &TrackEdges, origin: [f64; 2]) -> MapEdges {
    let credit: String = if edges.credit.is_empty() {
        OSM_CREDIT.to_string()
    } else {
        format!("{OSM_CREDIT} · {}", edges.credit)
    };
    MapEdges {
        left: on_map_points(&edges.left, origin),
        right: on_map_points(&edges.right, origin),
        kerbs: edges
            .kerbs
            .iter()
            .map(|kerb| MapKerb {
                left: kerb.side == Side::Left,
                points: on_map_points(&kerb.points, origin),
                width_m: kerb.width_m,
            })
            .collect(),
        measured: edges.status == Status::Measured,
        credit,
    }
}

// what the map shows: the edges, or how far their build is
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EdgesView {
    pub edges: Option<MapEdges>,
    pub build: Option<BuildState>,
}

// the track of the comparison's first sim lap: the map's origin is on it
fn sim_track(store: &Store, target: &LapKey, comparison: &LapKey) -> Result<Option<u32>, AppError> {
    for key in [target, comparison] {
        if key.source == Source::Sim {
            return Ok(Some(read_session(store, key.session, key.driver)?.track_id));
        }
    }
    Ok(None)
}

// the map's edges for a comparison, on its frame (origin: Comparison::map_origin). starts a
// build when the track has none yet. two F1 laps: no edges, the map is in OpenF1's frame
pub fn for_comparison(
    builds: &EdgeBuilds,
    target: &LapKey,
    comparison: &LapKey,
    origin: Option<[f64; 2]>,
) -> Result<EdgesView, AppError> {
    let none: EdgesView = EdgesView {
        edges: None,
        build: None,
    };
    let (Some(origin), Some(track_id)) =
        (origin, sim_track(&builds.store.main, target, comparison)?)
    else {
        return Ok(none);
    };
    if let Some(edges) = current(&builds.store, track_id)? {
        return Ok(EdgesView {
            edges: Some(on_map(&edges, origin)),
            build: builds.state(track_id),
        });
    }
    builds.ensure(track_id)?;
    Ok(EdgesView {
        edges: None,
        build: builds.state(track_id),
    })
}

// the StoreError track-edges returns, for an AppError
impl From<Box<dyn StdError + Send + Sync>> for AppError {
    fn from(error: Box<dyn StdError + Send + Sync>) -> AppError {
        AppError::new(error.to_string())
    }
}

#[cfg(test)]
mod tests;
