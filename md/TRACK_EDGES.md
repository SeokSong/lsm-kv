# Track edges

The map draws the real track: its surface between the left and right edge, and the kerbs. The edges come from the [track-edges](https://github.com/SeokSong/track-edges) crate (v0.1.0, a git dependency), which measures them from OpenStreetMap and free aerial imagery with no person in the loop. lsm-kv gives it your laps, an HTTP client and a place to store things. Code: `crates/app-core/src/edges.rs`.

**Status:** in the app since PR #41 (Dec 28, the track-edges crate v0.1.0). Not run against the live sites yet.

## When a build runs

```
.ibt import  ->  EdgeBuilds::ensure(track)  ->  a thread: track_edges::build_with(your 3 fastest laps)
                                              ->  edges saved in the main store (0x08)
the map      ->  map_edges(...)             ->  the edges in the map's meters, or how far the build is
```

- Automatically after an `.ibt` import (picked Dec 28), and when the map shows a track that has none yet (tracks imported before this)
- One build per track at a time. A failed build isn't tried again until the app restarts
- Edges from an older `track_edges::FORMAT_VERSION` count as missing: they're rebuilt
- The laps: your 3 fastest complete laps on that track id (iRacing has one id per layout), across sessions, not through the pits, at least 50 points with lat / lon. The fastest guides the build, the edges must hold all of them

## On the map

| State | What the map shows |
|---|---|
| No build yet / building | The grey 12 m band, and "Building the track edges: aerial images 12 of 40" under the map. The UI asks again every second |
| Done, measured | The surface between the edges (filled evenodd, so the infield stays empty), kerbs as red dashes at their width, the credit line |
| Done, default | No free imagery at that track: track-edges' default 12 m band, said in the credit line |
| Failed | The grey band and "No track edges: why" |
| Two F1 laps | Nothing: the map is in OpenF1's frame, not lat / lon |

- The map's frame is meters east / north of `Comparison::map_origin` (the first sim lap's first point). app-core moves the edges onto it with the same `to_xy` as the laps
- "© OpenStreetMap contributors" and the imagery's credit are always shown with the edges (ODbL and the imagery sites' terms)

## Storage

Two stores:

| Store | Key | Value |
|---|---|---|
| Main (`store/`) | `\| 0x08 \| iRacing track id 4 \| chunk 1 \|` | The edges, track-edges' own encoding |
| Cache (`tile-cache/`) | `\| 0x01 \| source 7, zero padded \| z \| x 3 \| y 3 \| chunk 1 \|` = 16 bytes | An imagery tile as the server sent it |
| Cache | `\| 0x02 \| iRacing track id 4 \| chunk 1 \|` | The OSM answer for the track |

- The cache is only a cache: delete `tile-cache/` and the next build downloads again. It's a separate store so it can be thrown away without touching your laps
- A value bigger than one store value (64 KiB) is split over chunks 0, 1, 2... Chunk 0 starts with the value's length and CRC-32: a value left half written by a crash reads as missing, never as garbage. A shorter value written over a longer one deletes the chunks it no longer uses
- Tile keys are big endian, so a scan runs in tile order. track-edges promises a source name of at most 7 ASCII characters and zoom <= 24

## Downloads, and the sites' rules

- Every request goes through `UreqHttp`, one agent with one User-Agent: `lsm-kv/<version> (+https://github.com/SeokSong/lsm-kv)`. No person's name or email
- track-edges keeps each site's limits: at most 4 requests at a time, back off on 429 / 503 (`Retry-After` is passed on), everything cached in the store, so a rebuild downloads nothing it already has
- Free sources only

## Tests

`crates/app-core/src/edges/tests.rs` (21): chunked values (round trip, a half-written value, stale chunks), the tile key's limits, the lap picking, a whole build offline with a fake HTTP client (a circle of OSM XML, no imagery: Done, not measured), a failed build, the map's frame. `app/src/edges.test.ts`: the SVG paths and the build notes.

## Decisions

| Decision | Why |
|---|---|
| Built after import, not on a button | Picked Dec 28: the map just gets better on its own |
| Tiles and OSM in a separate cache store | Thrown away freely, never mixed with laps |
| Polled, not pushed | Like the OpenF1 downloads: a list behind a lock, the UI asks |
| The 12 m band stays until edges exist | The map works the moment a lap is imported |
