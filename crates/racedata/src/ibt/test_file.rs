// test helper (Claude): writes a synthetic .ibt with any channels, so tests know every value.
// used by the ibt tests and the import tests. same layout as a real file (file.rs, md/IBT.md):
// header, disk sub header, channel headers (144 bytes each), session info, then the rows, with
// each row's channels packed in the order given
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
