// track edges in the app, on temporary stores. no network: the builds get a fake Http
use std::sync::atomic::{AtomicUsize, Ordering};

use lsm_kv::config::Config;
use racedata::ibt::IbtFile;
use racedata::ibt::test_file::{START_DATE, full_session};
use tempfile::TempDir;
use track_edges::Kerb;

use super::*;

fn new_stores() -> (TempDir, Arc<StoreEdges>) {
    let dir: TempDir = TempDir::new().unwrap();
    let main: Store = Store::open(&dir.path().join("store"), Config::default()).unwrap();
    let cache: Store = Store::open(&dir.path().join("tile-cache"), Config::default()).unwrap();
    let stores: StoreEdges = StoreEdges {
        main: Arc::new(main),
        cache: Arc::new(cache),
    };
    (dir, Arc::new(stores))
}

fn bytes(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 7 % 251) as u8).collect()
}

fn chunk_keys(store: &Store, prefix: &[u8]) -> usize {
    store.scan(prefix, &after_prefix(prefix)).unwrap().len()
}

// the synthetic .ibt session (Spa, one complete lap), started `days_later` days after START_DATE
fn import_session(store: &Store, days_later: i64) -> (u32, u32) {
    let mut file: Vec<u8> = full_session(false, &[], 0..0);
    let start: i64 = START_DATE + days_later * 86_400;
    file[112..120].copy_from_slice(&start.to_le_bytes());
    let summary = racedata::import::import_file(store, &IbtFile::parse(file).unwrap()).unwrap();
    (summary.session_id, summary.driver_id)
}

fn sim_key(session: u32, driver: u32, lap: u16) -> LapKey {
    LapKey {
        source: Source::Sim,
        session,
        driver,
        lap,
    }
}

fn f1_key(lap: u16) -> LapKey {
    LapKey {
        source: Source::F1,
        session: 9135,
        driver: 1,
        lap,
    }
}

fn point(lat: f64, lon: f64) -> LatLon {
    LatLon { lat, lon }
}

fn hand_made_edges(track_id: u32, status: Status) -> TrackEdges {
    TrackEdges {
        format_version: FORMAT_VERSION,
        iracing_track_id: track_id,
        config_label: "Grand Prix".to_string(),
        built_at: 1_700_000_000,
        status,
        centerline: vec![point(50.0, 6.0), point(50.001, 6.0), point(50.001, 6.001)],
        left: vec![
            point(50.0, 5.9999),
            point(50.001, 5.9999),
            point(50.0011, 6.001),
        ],
        right: vec![
            point(50.0, 6.0001),
            point(50.001, 6.0001),
            point(50.0009, 6.001),
        ],
        left_ok: vec![true; 3],
        right_ok: vec![true, false, true],
        kerbs: vec![Kerb {
            side: Side::Right,
            points: vec![point(50.0, 6.0002), point(50.0005, 6.0002)],
            width_m: 1.5,
        }],
        source: "wal".to_string(),
        credit: "Service public de Wallonie".to_string(),
        median_width_m: 11.0,
    }
}

// ---- values over several chunks ----

#[test]
fn a_value_comes_back_whatever_its_size() {
    let (_dir, stores) = new_stores();
    for (i, len) in [0, 1, MAX_VALUE_LEN - HEADER_LEN, MAX_VALUE_LEN, 200_000]
        .into_iter()
        .enumerate()
    {
        let prefix: Vec<u8> = vec![0x05, i as u8];
        put_chunked(&stores.main, &prefix, &bytes(len)).unwrap();
        assert_eq!(
            get_chunked(&stores.main, &prefix).unwrap(),
            Some(bytes(len)),
            "{len} bytes"
        );
    }
    // 200,000 bytes + the header: 4 chunks
    assert_eq!(chunk_keys(&stores.main, &[0x05, 4]), 4);
}

#[test]
fn nothing_stored_reads_as_none() {
    let (_dir, stores) = new_stores();
    assert_eq!(get_chunked(&stores.main, &[0x05, 1]).unwrap(), None);
}

#[test]
fn a_shorter_value_deletes_the_chunks_it_no_longer_needs() {
    let (_dir, stores) = new_stores();
    let prefix: &[u8] = &[0x05, 1];
    put_chunked(&stores.main, prefix, &bytes(200_000)).unwrap();
    put_chunked(&stores.main, prefix, &bytes(10)).unwrap();

    assert_eq!(chunk_keys(&stores.main, prefix), 1);
    assert_eq!(get_chunked(&stores.main, prefix).unwrap(), Some(bytes(10)));
}

#[test]
fn a_half_written_value_reads_as_none() {
    // a crash between two chunk puts: chunk 0 of the new value, the rest of the old one
    let (_dir, stores) = new_stores();
    let prefix: &[u8] = &[0x05, 1];
    put_chunked(&stores.main, prefix, &bytes(150_000)).unwrap();
    let mut other: Vec<u8> = bytes(150_000);
    other[100_000] ^= 0xFF;
    let new_first: Vec<u8> = {
        let scratch: TempDir = TempDir::new().unwrap();
        let store: Store = Store::open(scratch.path(), Config::default()).unwrap();
        put_chunked(&store, prefix, &other).unwrap();
        store.scan(prefix, &after_prefix(prefix)).unwrap()[0]
            .value
            .clone()
    };
    let mut key: Vec<u8> = prefix.to_vec();
    key.push(0);
    stores.main.put(key, new_first).unwrap();
    assert_eq!(get_chunked(&stores.main, prefix).unwrap(), None);

    // a missing middle chunk
    let mut key: Vec<u8> = prefix.to_vec();
    key.push(1);
    stores.main.delete(key).unwrap();
    assert_eq!(get_chunked(&stores.main, prefix).unwrap(), None);
}

// ---- keys ----

#[test]
fn a_tile_key_is_16_bytes_with_its_chunk() {
    let prefix: Vec<u8> = tile_prefix("wal", 19, 0x01_02_03, 0x0A_0B_0C).unwrap();
    assert_eq!(
        prefix,
        vec![
            TILE, b'w', b'a', b'l', 0, 0, 0, 0, 19, 0x01, 0x02, 0x03, 0x0A, 0x0B, 0x0C
        ]
    );
    // + the chunk byte: the store's longest key
    assert_eq!(prefix.len() + 1, 16);
}

#[test]
fn tile_keys_keep_to_track_edges_limits() {
    assert!(tile_prefix("basemap", 24, (1 << 24) - 1, 0).is_ok());
    assert!(tile_prefix("toolong8", 19, 0, 0).is_err());
    assert!(tile_prefix("wal", 25, 0, 0).is_err());
    assert!(tile_prefix("wal", 24, 1 << 24, 0).is_err());
    assert!(tile_prefix("wal", 24, 0, 1 << 24).is_err());
}

#[test]
fn tiles_go_to_the_cache_and_edges_to_the_main_store() {
    let (_dir, stores) = new_stores();
    stores.put_tile("wal", 19, 5, 6, &bytes(70_000)).unwrap();
    stores.put_osm(523, b"<osm/>").unwrap();
    let edges: TrackEdges = hand_made_edges(523, Status::Measured);
    stores.put_edges(&edges).unwrap();

    assert_eq!(
        stores.get_tile("wal", 19, 5, 6).unwrap(),
        Some(bytes(70_000))
    );
    assert_eq!(stores.get_tile("wal", 19, 5, 7).unwrap(), None);
    assert_eq!(stores.get_osm(523).unwrap(), Some(b"<osm/>".to_vec()));
    assert_eq!(stores.get_edges(523).unwrap(), Some(edges));
    assert_eq!(stores.get_edges(524).unwrap(), None);
    // nothing of the cache in the main store, no edges in the cache
    assert_eq!(chunk_keys(&stores.main, &[TILE]), 0);
    assert_eq!(chunk_keys(&stores.main, &[OSM]), 0);
    assert_eq!(chunk_keys(&stores.cache, &[TRACK_EDGES]), 0);
}

#[test]
fn edges_built_another_way_are_not_current() {
    let (_dir, stores) = new_stores();
    let mut edges: TrackEdges = hand_made_edges(523, Status::Measured);
    edges.format_version = FORMAT_VERSION + 1;
    stores.put_edges(&edges).unwrap();
    assert_eq!(current(&stores, 523).unwrap(), None);
}

#[test]
fn edges_that_dont_decode_count_as_none() {
    let (_dir, stores) = new_stores();
    put_chunked(&stores.main, &edges_prefix(523), b"not edges").unwrap();
    assert_eq!(stores.get_edges(523).unwrap(), None);
}

// ---- downloads ----

#[test]
fn http_statuses_map_onto_track_edges_errors() {
    assert_eq!(status_error(404, None), HttpError::NotFound);
    assert_eq!(status_error(410, None), HttpError::NotFound);
    assert_eq!(
        status_error(429, Some(" 30 ")),
        HttpError::RateLimited {
            retry_after: Some(30)
        }
    );
    // a date instead of seconds: track-edges picks its own wait
    assert_eq!(
        status_error(503, Some("Wed, 21 Oct 2026 07:28:00 GMT")),
        HttpError::RateLimited { retry_after: None }
    );
    assert_eq!(status_error(500, None), HttpError::Other("HTTP 500".into()));
}

#[test]
fn the_user_agent_names_the_app_and_nobody() {
    assert!(USER_AGENT.starts_with("lsm-kv/"));
    assert!(USER_AGENT.contains("https://github.com/SeokSong/lsm-kv"));
    assert!(!USER_AGENT.contains('@'));
}

// ---- what a build gets ----

#[test]
fn a_build_gets_the_fastest_complete_laps_with_lat_lon() {
    let (_dir, stores) = new_stores();
    // 4 sessions of the synthetic file: one complete lap each
    let mut sessions: Vec<(u32, u32)> = Vec::new();
    for days in 0..4 {
        sessions.push(import_session(&stores.main, days));
    }
    let track_id: u32 = read_session(&stores.main, sessions[0].0, sessions[0].1)
        .unwrap()
        .track_id;

    let request: Request = build_request(&stores.main, track_id).unwrap().unwrap();

    assert_eq!(request.iracing_track_id, track_id);
    assert_eq!(request.config_label, "Grand Prix");
    assert_eq!(request.laps.len(), BUILD_LAPS);
    let lap: LapData = read_lap(&stores.main, sessions[0].0, sessions[0].1, 1).unwrap();
    let lat: &Vec<f64> = &lap
        .position
        .iter()
        .find(|s| s.name == "lat")
        .unwrap()
        .values;
    assert_eq!(request.laps[0].len(), lat.len());
    assert!(request.laps[0].len() >= MIN_LAP_POINTS);
    assert_eq!(request.laps[0][0].lat, lat[0]);
}

#[test]
fn a_track_never_driven_gets_no_build() {
    let (_dir, stores) = new_stores();
    assert!(build_request(&stores.main, 523).unwrap().is_none());
}

// ---- builds ----

// a circle of radius r m around (lat0, lon0), n points
fn circle(lat0: f64, lon0: f64, r: f64, n: usize) -> Vec<LatLon> {
    let north: f64 = 1.0 / 111_320.0;
    let east: f64 = north / lat0.to_radians().cos();
    (0..n)
        .map(|i| {
            let a: f64 = i as f64 / n as f64 * std::f64::consts::TAU;
            point(lat0 + r * a.sin() * north, lon0 + r * a.cos() * east)
        })
        .collect()
}

// Overpass's answer: one closed raceway way along the circle
fn osm_xml(points: &[LatLon]) -> Vec<u8> {
    let mut xml: String =
        String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<osm version=\"0.6\">\n");
    for (i, p) in points.iter().enumerate() {
        xml += &format!(
            " <node id=\"{}\" lat=\"{:.7}\" lon=\"{:.7}\"/>\n",
            i + 1,
            p.lat,
            p.lon
        );
    }
    xml += " <way id=\"1\">";
    for i in (0..points.len()).chain([0]) {
        xml += &format!("<nd ref=\"{}\"/>", i + 1);
    }
    xml += "<tag k=\"highway\" v=\"raceway\"/></way>\n</osm>\n";
    xml.into_bytes()
}

// answers Overpass with osm (None: 404 everywhere), and no imagery anywhere
struct FakeHttp {
    osm: Option<Vec<u8>>,
    requests: AtomicUsize,
}

impl Http for FakeHttp {
    fn get(&self, _url: &str) -> Result<Vec<u8>, HttpError> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        Err(HttpError::NotFound)
    }

    fn post_form(&self, _url: &str, _form: &str) -> Result<Vec<u8>, HttpError> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        self.osm.clone().ok_or(HttpError::NotFound)
    }
}

fn fast() -> Options {
    Options {
        backoff: Duration::from_millis(1),
        ..Options::default()
    }
}

// Lusail: no free orthophoto covers it, so a build needs only the OSM answer and gives the
// default 12 m band (track-edges' own test does the same)
const LUSAIL: (f64, f64) = (25.49, 51.454);

fn lusail_request(track_id: u32) -> Request {
    Request {
        iracing_track_id: track_id,
        config_label: String::new(),
        laps: vec![circle(LUSAIL.0, LUSAIL.1, 500.0, 2_000)],
    }
}

#[test]
fn a_build_stores_the_edges_and_says_done() {
    let (_dir, stores) = new_stores();
    let http: Arc<FakeHttp> = Arc::new(FakeHttp {
        osm: Some(osm_xml(&circle(LUSAIL.0, LUSAIL.1, 500.0, 360))),
        requests: AtomicUsize::new(0),
    });
    let builds: EdgeBuilds = EdgeBuilds::new(stores.clone(), http.clone(), fast());

    builds.start(lusail_request(7)).unwrap().join().unwrap();

    assert_eq!(builds.state(7), Some(BuildState::Done { measured: false }));
    let edges: TrackEdges = current(&stores, 7).unwrap().unwrap();
    assert_eq!(edges.status, Status::Default);
    // the OSM answer is cached: a second build asks nobody
    let asked: usize = http.requests.load(Ordering::SeqCst);
    assert_eq!(
        stores.get_osm(7).unwrap(),
        Some(osm_xml(&circle(LUSAIL.0, LUSAIL.1, 500.0, 360)))
    );
    builds.start(lusail_request(7)).unwrap().join().unwrap();
    assert_eq!(http.requests.load(Ordering::SeqCst), asked);
}

#[test]
fn a_failed_build_stores_nothing_and_isnt_started_again_by_itself() {
    let (_dir, stores) = new_stores();
    let (session, driver) = import_session(&stores.main, 0);
    let track_id: u32 = read_session(&stores.main, session, driver)
        .unwrap()
        .track_id;
    let http: Arc<FakeHttp> = Arc::new(FakeHttp {
        osm: None,
        requests: AtomicUsize::new(0),
    });
    let builds: EdgeBuilds = EdgeBuilds::new(stores.clone(), http.clone(), fast());

    builds.ensure(track_id).unwrap().unwrap().join().unwrap();

    let Some(BuildState::Failed { message }) = builds.state(track_id) else {
        panic!("{:?}", builds.state(track_id));
    };
    assert!(message.starts_with("track edges: OSM"), "{message}");
    assert_eq!(current(&stores, track_id).unwrap(), None);
    // not again this run
    assert!(builds.ensure(track_id).unwrap().is_none());
    assert_eq!(builds.list().len(), 1);
}

#[test]
fn a_track_with_edges_gets_no_build() {
    let (_dir, stores) = new_stores();
    let (session, driver) = import_session(&stores.main, 0);
    let track_id: u32 = read_session(&stores.main, session, driver)
        .unwrap()
        .track_id;
    stores
        .put_edges(&hand_made_edges(track_id, Status::Measured))
        .unwrap();
    let http: Arc<FakeHttp> = Arc::new(FakeHttp {
        osm: None,
        requests: AtomicUsize::new(0),
    });
    let builds: EdgeBuilds = EdgeBuilds::new(stores, http.clone(), fast());

    assert!(builds.ensure(track_id).unwrap().is_none());
    assert_eq!(http.requests.load(Ordering::SeqCst), 0);
}

// ---- on the map ----

#[test]
fn edges_go_on_the_maps_meters() {
    let edges: TrackEdges = hand_made_edges(523, Status::Measured);
    // the map counts from the first left point
    let map: MapEdges = on_map(&edges, [50.0, 5.9999]);

    assert_eq!(map.left[0], [0.0, 0.0]);
    assert_eq!(map.left.len(), 3);
    assert_eq!(map.right.len(), 3);
    // 0.0002 degrees of longitude east at 50 N: about 14.3 m
    assert!((map.right[0][0] - 14.3).abs() < 0.1, "{:?}", map.right[0]);
    // 0.001 degrees of latitude north: about 111 m
    assert!((map.left[1][1] - 111.2).abs() < 0.5, "{:?}", map.left[1]);
    assert_eq!(map.kerbs.len(), 1);
    assert!(!map.kerbs[0].left);
    assert!(map.measured);
    assert_eq!(
        map.credit,
        format!("{OSM_CREDIT} · Service public de Wallonie")
    );
}

#[test]
fn default_edges_say_so_and_still_credit_osm() {
    let mut edges: TrackEdges = hand_made_edges(523, Status::Default);
    edges.credit = String::new();
    let map: MapEdges = on_map(&edges, [50.0, 6.0]);
    assert!(!map.measured);
    assert_eq!(map.credit, OSM_CREDIT);
}

#[test]
fn a_comparison_gets_its_tracks_edges_on_its_frame() {
    let (_dir, stores) = new_stores();
    let (session, driver) = import_session(&stores.main, 0);
    let track_id: u32 = read_session(&stores.main, session, driver)
        .unwrap()
        .track_id;
    let edges: TrackEdges = hand_made_edges(track_id, Status::Measured);
    stores.put_edges(&edges).unwrap();
    let http: Arc<FakeHttp> = Arc::new(FakeHttp {
        osm: None,
        requests: AtomicUsize::new(0),
    });
    let builds: EdgeBuilds = EdgeBuilds::new(stores, http, fast());

    // F1 target, sim comparison: the sim lap's track
    let view: EdgesView = for_comparison(
        &builds,
        &f1_key(21),
        &sim_key(session, driver, 1),
        Some([50.0, 5.9999]),
    )
    .unwrap();

    assert_eq!(view.edges, Some(on_map(&edges, [50.0, 5.9999])));
    assert_eq!(view.build, None);
}

#[test]
fn a_comparison_on_a_track_without_edges_starts_its_build() {
    let (_dir, stores) = new_stores();
    let (session, driver) = import_session(&stores.main, 0);
    let track_id: u32 = read_session(&stores.main, session, driver)
        .unwrap()
        .track_id;
    let http: Arc<FakeHttp> = Arc::new(FakeHttp {
        osm: None,
        requests: AtomicUsize::new(0),
    });
    let builds: EdgeBuilds = EdgeBuilds::new(stores, http, fast());

    let view: EdgesView = for_comparison(
        &builds,
        &sim_key(session, driver, 1),
        &f1_key(21),
        Some([50.0, 6.0]),
    )
    .unwrap();

    assert_eq!(view.edges, None);
    assert!(view.build.is_some());
    assert_eq!(builds.list()[0].track_id, track_id);
}

#[test]
fn two_f1_laps_get_no_edges() {
    let (_dir, stores) = new_stores();
    let http: Arc<FakeHttp> = Arc::new(FakeHttp {
        osm: None,
        requests: AtomicUsize::new(0),
    });
    let builds: EdgeBuilds = EdgeBuilds::new(stores, http, fast());

    let view: EdgesView = for_comparison(&builds, &f1_key(21), &f1_key(22), None).unwrap();

    assert_eq!(
        view,
        EdgesView {
            edges: None,
            build: None
        }
    );
    assert!(builds.list().is_empty());
}
