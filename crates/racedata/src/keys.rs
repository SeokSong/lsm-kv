// keys for sim data, big endian so byte order = numeric order (DESIGN.md section 6)
pub const SIM_TELEMETRY: u8 = 0x05;
pub const SIM_POSITION: u8 = 0x06;
pub const SIM_SESSION: u8 = 0x07;

pub fn chunk_key(
    namespace: u8,
    session: u32,
    driver: u32,
    lap: u16,
    sector: u8,
    chunk: u16,
) -> Vec<u8> {
    let mut key: Vec<u8> = Vec::with_capacity(14);
    key.push(namespace);
    key.extend_from_slice(&session.to_be_bytes());
    key.extend_from_slice(&driver.to_be_bytes());
    key.extend_from_slice(&lap.to_be_bytes());
    key.push(sector);
    key.extend_from_slice(&chunk.to_be_bytes());
    key
}

pub fn session_key(session: u32, driver: u32) -> Vec<u8> {
    let mut key: Vec<u8> = Vec::with_capacity(9);
    key.push(SIM_SESSION);
    key.extend_from_slice(&session.to_be_bytes());
    key.extend_from_slice(&driver.to_be_bytes());
    key
}

// [start, end) of every key of one lap: the range the app scans (SCAN.md)
pub fn lap_range(namespace: u8, session: u32, driver: u32, lap: u16) -> (Vec<u8>, Vec<u8>) {
    let start: Vec<u8> = chunk_key(namespace, session, driver, lap, 0, 0);
    let end: Vec<u8> = match lap.checked_add(1) {
        Some(next_lap) => chunk_key(namespace, session, driver, next_lap, 0, 0),
        None => {
            // lap 65535 has no next lap: one byte past its largest possible key is bigger than
            // every key of this lap and smaller than anything after it. only a scan bound, never stored
            let mut end: Vec<u8> = chunk_key(namespace, session, driver, lap, u8::MAX, u16::MAX);
            end.push(0x00);
            end
        }
    };

    (start, end)
}

#[cfg(test)]
mod tests;
