use crate::track::SectorLines;

#[derive(Debug, PartialEq)]
pub struct Piece {
    pub sector: u8,
    pub chunk: u16,
    pub rows: Vec<usize>,
}

pub fn cut_lap(rows: &[usize], pct: &[f64], lines: &SectorLines, max_rows: usize) -> Vec<Piece> {
    let mut result: Vec<Piece> = Vec::new();
    let mut sector: u8 = 0;

    for &row in rows {
        sector = sector.max(lines.sector_of(pct[row]));
        let new_chunk: Option<u16> = match result.last() {
            None => Some(0),
            Some(last) => {
                let previous_row: usize = *last.rows.last().unwrap();
                if last.sector != sector {
                    Some(0)
                } else if last.rows.len() == max_rows || row != previous_row + 1 {
                    Some(last.chunk + 1)
                } else {
                    None
                }
            }
        };

        if let Some(chunk) = new_chunk {
            result.push(Piece {
                sector,
                chunk,
                rows: Vec::new(),
            });
        }
        result.last_mut().unwrap().rows.push(row);
    }
    result
}

#[cfg(test)]
mod tests;
