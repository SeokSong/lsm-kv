// test helper (Claude): writes a synthetic .ibt with any channels, so tests know every value.
// used by the ibt tests and the import tests. same layout as a real file (file.rs, md/IBT.md):
// header, disk sub header, channel headers (144 bytes each), session info, then the rows, with
// each row's channels packed in the order given
use std::ops::Range;

use super::VarType;

// session start of every test file, the session id of an import
pub(crate) const START_DATE: i64 = 1_794_869_519;

// the own car is CarIdx 1, "Me: The Driver", id 4242. "Somebody Else" must never be read
pub(crate) const SESSION_INFO: &str = "---
WeekendInfo:
 TrackName: spa 2024 up
 TrackID: 523
 TrackLength: 6.9293 km
 TrackDisplayName: Circuit de Spa-Francorchamps
 TrackConfigName: Grand Prix
DriverInfo:
 DriverCarIdx: 1
 DriverUserID: 4242
 Drivers:
 - CarIdx: 0
   UserName: Somebody Else
   UserID: 999
   CarScreenName: Ford Mustang GT3
   CarID: 185
 - CarIdx: 1
   UserName: Me: The Driver
   UserID: 4242
   CarScreenName: Mercedes-AMG W13 E Performance
   CarID: 172
SplitTimeInfo:
 Sectors:
 - SectorNum: 0
   SectorStartPct: 0.000000
 - SectorNum: 1
   SectorStartPct: 0.313076
 - SectorNum: 2
   SectorStartPct: 0.522864
 - SectorNum: 3
   SectorStartPct: 0.723114
...
";

// one channel: a value per row, written as var_type (ints and bools are cast from the f64)
pub(crate) struct TestChannel {
    pub name: &'static str,
    pub var_type: VarType,
    pub values: Vec<f64>,
}

impl TestChannel {
    pub(crate) fn new(name: &'static str, var_type: VarType, values: Vec<f64>) -> TestChannel {
        TestChannel {
            name,
            var_type,
            values,
        }
    }
}

fn code(var_type: VarType) -> i32 {
    match var_type {
        VarType::Char => 0,
        VarType::Bool => 1,
        VarType::Int => 2,
        VarType::Bitfield => 3,
        VarType::Float => 4,
        VarType::Double => 5,
    }
}

// every channel needs the same number of values: that's the row count
pub(crate) fn ibt_bytes(channels: &[TestChannel], session_info: &str) -> Vec<u8> {
    let rows: usize = channels.first().map_or(0, |channel| channel.values.len());
    assert!(
        channels.iter().all(|channel| channel.values.len() == rows),
        "every test channel needs the same number of rows"
    );

    let mut offsets: Vec<i32> = Vec::new();
    let mut row_len: i32 = 0;
    for channel in channels {
        offsets.push(row_len);
        row_len += channel.var_type.width() as i32;
    }
    let var_offset: i32 = 144;
    let info_offset: i32 = var_offset + 144 * channels.len() as i32;
    let info: &[u8] = session_info.as_bytes();
    let first_row: i32 = info_offset + info.len() as i32;

    let mut out: Vec<u8> = vec![0; first_row as usize];
    let mut put = |at: usize, bytes: &[u8]| out[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, &2i32.to_le_bytes());
    put(8, &60i32.to_le_bytes());
    put(16, &(info.len() as i32).to_le_bytes());
    put(20, &info_offset.to_le_bytes());
    put(24, &(channels.len() as i32).to_le_bytes());
    put(28, &var_offset.to_le_bytes());
    put(32, &1i32.to_le_bytes());
    put(36, &row_len.to_le_bytes());
    put(52, &first_row.to_le_bytes());
    put(112, &START_DATE.to_le_bytes());
    put(140, &(rows as i32).to_le_bytes());
    for (i, channel) in channels.iter().enumerate() {
        let at: usize = var_offset as usize + i * 144;
        put(at, &code(channel.var_type).to_le_bytes());
        put(at + 4, &offsets[i].to_le_bytes());
        put(at + 8, &1i32.to_le_bytes());
        put(at + 16, channel.name.as_bytes());
    }
    put(info_offset as usize, info);

    for row in 0..rows {
        for channel in channels {
            let value: f64 = channel.values[row];
            match channel.var_type {
                VarType::Char | VarType::Bool => out.push(value as u8),
                VarType::Int | VarType::Bitfield => {
                    out.extend_from_slice(&(value as i32).to_le_bytes())
                }
                VarType::Float => out.extend_from_slice(&(value as f32).to_le_bytes()),
                VarType::Double => out.extend_from_slice(&value.to_le_bytes()),
            }
        }
    }
    out
}

// ---------- a whole session with every channel the import reads (md/IMPORT.md "Channels") ----------

// 60 Hz at constant speed, 30 s laps, starting at 0.9 of lap 0:
// lap 0 = the last 10% (incomplete), lap 1 = a full lap (complete), lap 2 = never finished
fn session_rows() -> Vec<(f64, i32, f64)> {
    let mut out: Vec<(f64, i32, f64)> = Vec::new();
    for row in 0.. {
        let time: f64 = 10.0 + row as f64 / 60.0;
        // 0.005 s ahead of a whole row: the line crossings fall between two rows (12.995 s,
        // 42.995 s), like on a real file, so a lap's first row is 0.005 s after its start
        let distance: f64 = 0.9 + (time - 10.0 + 0.005) / 30.0;
        let lap: i32 = distance.floor() as i32;
        if lap > 2 {
            break;
        }
        // through f32 like the file stores it, so the cut sees the same fraction
        out.push((time, lap, (distance - lap as f64) as f32 as f64));
    }
    out
}

// every channel of md/IMPORT.md "Channels". each a different function of the row, so a swapped
// column shows up. leave_out drops channels by name (missing channel tests), off_track rows
// are dropped by split_laps like a car off the track
pub(crate) fn full_session(drs: bool, leave_out: &[&str], off_track: Range<usize>) -> Vec<u8> {
    let rows: Vec<(f64, i32, f64)> = session_rows();
    let by_row =
        |value: &dyn Fn(usize) -> f64| -> Vec<f64> { (0..rows.len()).map(value).collect() };
    let mut channels: Vec<TestChannel> = vec![
        TestChannel::new("SessionTime", VarType::Double, by_row(&|r| rows[r].0)),
        TestChannel::new("Lap", VarType::Int, by_row(&|r| rows[r].1 as f64)),
        TestChannel::new("LapDistPct", VarType::Float, by_row(&|r| rows[r].2)),
        TestChannel::new(
            "IsOnTrack",
            VarType::Bool,
            by_row(&|r| !off_track.contains(&r) as u8 as f64),
        ),
        TestChannel::new("OnPitRoad", VarType::Bool, by_row(&|_| 0.0)),
        TestChannel::new("LapDist", VarType::Float, by_row(&|r| rows[r].2 * 6929.3)),
        TestChannel::new(
            "Speed",
            VarType::Float,
            by_row(&|r| 50.0 + (r % 100) as f64 * 0.5),
        ),
        TestChannel::new(
            "ThrottleRaw",
            VarType::Float,
            by_row(&|r| (r % 10) as f64 / 10.0),
        ),
        TestChannel::new(
            "Throttle",
            VarType::Float,
            by_row(&|r| (r % 10) as f64 / 20.0),
        ),
        TestChannel::new(
            "BrakeRaw",
            VarType::Float,
            by_row(&|r| (r % 7) as f64 / 7.0),
        ),
        TestChannel::new("Brake", VarType::Float, by_row(&|r| (r % 7) as f64 / 14.0)),
        // the file's clutch: 1 = released. pressed for a few rows every 50
        TestChannel::new(
            "ClutchRaw",
            VarType::Float,
            by_row(&|r| if r % 50 < 3 { 0.0 } else { 1.0 }),
        ),
        TestChannel::new(
            "Clutch",
            VarType::Float,
            by_row(&|r| if r % 50 < 5 { 0.25 } else { 1.0 }),
        ),
        TestChannel::new(
            "SteeringWheelAngle",
            VarType::Float,
            by_row(&|r| (r % 30) as f64 * 0.01 - 0.15),
        ),
        TestChannel::new("Gear", VarType::Int, by_row(&|r| (r % 8) as f64 - 1.0)),
        TestChannel::new(
            "RPM",
            VarType::Float,
            by_row(&|r| 6000.0 + (r % 1000) as f64),
        ),
        TestChannel::new(
            "Lat",
            VarType::Double,
            by_row(&|r| 50.437_123_456 + r as f64 * 1e-7),
        ),
        TestChannel::new(
            "Lon",
            VarType::Double,
            by_row(&|r| 5.971_987_654 + r as f64 * 1e-7),
        ),
        TestChannel::new("Alt", VarType::Float, by_row(&|r| 400.0 + (r % 10) as f64)),
    ];
    if drs {
        channels.push(TestChannel::new(
            "DRS_Status",
            VarType::Int,
            by_row(&|r| (r % 4) as f64),
        ));
    }
    channels.retain(|channel| !leave_out.contains(&channel.name));
    ibt_bytes(&channels, SESSION_INFO)
}
