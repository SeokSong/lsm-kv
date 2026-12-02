// every channel the import stores, read once for the whole file. a piece (cut.rs) picks its
// rows out of these to build one telemetry chunk and one position chunk (md/IMPORT.md "Channels")
use crate::chunk::{
    ALT, BRAKE, BRAKE_CAR, CLUTCH, CLUTCH_CAR, Chunk, ChunkError, Column, ColumnData, ColumnType,
    DRS, GEAR, LAP_DIST, LAP_DIST_PCT, LAT, LON, RPM, SPEED, STEERING, THROTTLE, THROTTLE_CAR,
    TIME,
};
use crate::ibt::{IbtError, IbtFile};
use crate::import::cut::Piece;

// values exactly as the file has them (clutch NOT flipped yet, that happens when building a chunk)
pub struct Columns {
    pub time: Vec<f64>,         // SessionTime, seconds
    pub lap_dist: Vec<f64>,     // LapDist
    pub lap_dist_pct: Vec<f64>, // LapDistPct
    pub speed: Vec<f64>,        // Speed
    pub throttle: Vec<f64>,     // ThrottleRaw (the driver's pedal)
    pub brake: Vec<f64>,        // BrakeRaw
    pub clutch: Vec<f64>,       // ClutchRaw (1 = released in the file)
    pub throttle_car: Vec<f64>, // Throttle (what the car got)
    pub brake_car: Vec<f64>,    // Brake
    pub clutch_car: Vec<f64>,   // Clutch
    pub steering: Vec<f64>,     // SteeringWheelAngle
    pub gear: Vec<i32>,         // Gear
    pub rpm: Vec<f64>,          // RPM
    pub drs: Option<Vec<i32>>,  // DRS_Status, None if the file doesn't have it
    pub lat: Vec<f64>,          // Lat
    pub lon: Vec<f64>,          // Lon
    pub alt: Vec<f64>,          // Alt
}

impl Columns {
    // tested in step 9 (needs the synthetic .ibt from step 8)
    pub fn read(file: &IbtFile) -> Result<Columns, IbtError> {
        // copy this from LapChannels::read in ibt/laps.rs
        let need = |name: &'static str| IbtError::MissingChannel(name);
        Ok(Columns {
            time: file.column_f64("SessionTime").ok_or(need("SessionTime"))?,
            lap_dist: file.column_f64("LapDist").ok_or(need("LapDist"))?,
            lap_dist_pct: file.column_f64("LapDistPct").ok_or(need("LapDistPct"))?,
            speed: file.column_f64("Speed").ok_or(need("Speed"))?,
            throttle: file.column_f64("ThrottleRaw").ok_or(need("ThrottleRaw"))?,
            brake: file.column_f64("BrakeRaw").ok_or(need("BrakeRaw"))?,
            clutch: file.column_f64("ClutchRaw").ok_or(need("ClutchRaw"))?,
            throttle_car: file.column_f64("Throttle").ok_or(need("Throttle"))?,
            brake_car: file.column_f64("Brake").ok_or(need("Brake"))?,
            clutch_car: file.column_f64("Clutch").ok_or(need("Clutch"))?,
            steering: file
                .column_f64("SteeringWheelAngle")
                .ok_or(need("SteeringWheelAngle"))?,

            gear: file.column_i32("Gear").ok_or(need("Gear"))?,
            rpm: file.column_f64("RPM").ok_or(need("RPM"))?,

            lat: file.column_f64("Lat").ok_or(need("Lat"))?,
            lon: file.column_f64("Lon").ok_or(need("Lon"))?,
            alt: file.column_f64("Alt").ok_or(need("Alt"))?,

            drs: file.column_i32("DRS_Status"),
        })
    }
}

// seconds -> microseconds, ROUNDED, not cut off
fn to_us(seconds: f64) -> u64 {
    (seconds * 1e6).round() as u64
}

// returns (start_us, the TIME column). both chunks of a piece use this, so their times match
fn time_column(columns: &Columns, piece: &Piece) -> (u64, Column) {
    let start_us = to_us(columns.time[piece.rows[0]]);

    let offsets: Vec<u32> = piece
        .rows
        .iter()
        .map(|&row| (to_us(columns.time[row]) - start_us) as u32)
        .collect();
    (
        start_us,
        Column {
            id: TIME,
            data: ColumnData::U32(offsets),
        },
    )
}

// one f32 column: the piece's rows of values, each `as f32`
fn f32_column(id: u16, values: &[f64], piece: &Piece) -> Column {
    let values: Vec<f32> = piece.rows.iter().map(|&row| values[row] as f32).collect();

    Column {
        id,
        data: ColumnData::F32(values),
    }
}

// like f32_column, but stores 1.0 - value (clutch: the file says 1 = released, we store 1 = pressed)
fn flipped_column(id: u16, values: &[f64], piece: &Piece) -> Column {
    let values: Vec<f32> = piece
        .rows
        .iter()
        .map(|&row| 1.0 - values[row] as f32)
        .collect();

    Column {
        id,
        data: ColumnData::F32(values),
    }
}

// the column types telemetry_chunk builds, without building one. the import sizes its pieces
// with chunk::max_rows(&telemetry_types(&columns)), so this list must match telemetry_chunk
// (a test compares the two)
pub fn telemetry_types(columns: &Columns) -> Vec<ColumnType> {
    let mut telemetry_types: Vec<ColumnType> = vec![
        ColumnType::U32, // time
        ColumnType::F32, // lap_dist
        ColumnType::F32, // lap_dist_pct
        ColumnType::F32, // speed
        ColumnType::F32, // throttle
        ColumnType::F32, // brake
        ColumnType::F32, // clutch (flipped_column is still f32)
        ColumnType::F32, // throttle_car
        ColumnType::F32, // brake_car
        ColumnType::F32, // clutch_car
        ColumnType::F32, // steering
        ColumnType::I8,  // gear
        ColumnType::F32, // rpm
    ];

    if columns.drs.is_some() {
        telemetry_types.push(ColumnType::U8); // drs
    }

    telemetry_types
}

pub fn telemetry_chunk(columns: &Columns, piece: &Piece) -> Result<Chunk, ChunkError> {
    let (start_us, time): (u64, Column) = time_column(columns, piece);

    let mut list: Vec<Column> = vec![
        time,
        f32_column(LAP_DIST, &columns.lap_dist, piece),
        f32_column(LAP_DIST_PCT, &columns.lap_dist_pct, piece),
        f32_column(SPEED, &columns.speed, piece),
        f32_column(THROTTLE, &columns.throttle, piece),
        f32_column(BRAKE, &columns.brake, piece),
        flipped_column(CLUTCH, &columns.clutch, piece),
        f32_column(THROTTLE_CAR, &columns.throttle_car, piece),
        f32_column(BRAKE_CAR, &columns.brake_car, piece),
        flipped_column(CLUTCH_CAR, &columns.clutch_car, piece),
        f32_column(STEERING, &columns.steering, piece),
        Column {
            id: GEAR,
            data: ColumnData::I8(
                piece
                    .rows
                    .iter()
                    .map(|&row| columns.gear[row] as i8)
                    .collect(),
            ),
        },
        f32_column(RPM, &columns.rpm, piece),
    ];

    // only cars that have DRS write the channel
    if let Some(drs) = &columns.drs {
        list.push(Column {
            id: DRS,
            data: ColumnData::U8(piece.rows.iter().map(|&row| drs[row] as u8).collect()),
        });
    }

    // the order of the columns doesn't matter, Chunk::new checks the types and lengths
    Chunk::new(start_us, list)
}

pub fn position_chunk(columns: &Columns, piece: &Piece) -> Result<Chunk, ChunkError> {
    // the same start and offsets as the telemetry chunk of this piece
    let (start_us, time): (u64, Column) = time_column(columns, piece);

    // lat and lon stay f64: f32 is ~0.5 m off at Spa (catalog.rs)
    let lat: Column = Column {
        id: LAT,
        data: ColumnData::F64(piece.rows.iter().map(|&row| columns.lat[row]).collect()),
    };
    let lon: Column = Column {
        id: LON,
        data: ColumnData::F64(piece.rows.iter().map(|&row| columns.lon[row]).collect()),
    };

    Chunk::new(
        start_us,
        vec![time, lat, lon, f32_column(ALT, &columns.alt, piece)],
    )
}

#[cfg(test)]
mod tests;
