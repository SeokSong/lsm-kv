// written by Claude from md/IMPORT.md "Cutting a lap into chunks": the code in cut.rs has to pass these
use super::*;
use crate::track::{SectorLines, SectorSource};

// Spa's official F1 lines: sector 2 starts at 0.3231, sector 3 at 0.7244
fn spa() -> SectorLines {
    SectorLines {
        lines: vec![0.3231, 0.7244],
        source: SectorSource::F1,
    }
}

// (sector, chunk, row count) of every piece, the shape most tests check
fn shape(pieces: &[Piece]) -> Vec<(u8, u16, usize)> {
    pieces
        .iter()
        .map(|piece| (piece.sector, piece.chunk, piece.rows.len()))
        .collect()
}

#[test]
fn no_rows_no_pieces() {
    let pct: Vec<f64> = vec![0.1, 0.2];
    assert_eq!(cut_lap(&[], &pct, &spa(), 512), vec![]);
}

#[test]
fn a_long_sector_is_cut_at_max_rows() {
    // 1,300 rows, all in sector 1
    let pct: Vec<f64> = (0..1300).map(|row| row as f64 * 0.0002).collect();
    let rows: Vec<usize> = (0..1300).collect();

    let pieces: Vec<Piece> = cut_lap(&rows, &pct, &spa(), 512);

    assert_eq!(shape(&pieces), vec![(1, 0, 512), (1, 1, 512), (1, 2, 276)]);
    assert_eq!(pieces[1].rows[0], 512);
    assert_eq!(*pieces[2].rows.last().unwrap(), 1299);
}

#[test]
fn a_whole_lap_crosses_both_lines_and_chunks_restart_at_zero() {
    // 1,000 rows from 0.0 to 0.999: rows 0-323 in sector 1, 324-724 in 2, 725-999 in 3
    let pct: Vec<f64> = (0..1000).map(|row| row as f64 / 1000.0).collect();
    let rows: Vec<usize> = (0..1000).collect();

    let pieces: Vec<Piece> = cut_lap(&rows, &pct, &spa(), 300);

    assert_eq!(
        shape(&pieces),
        vec![
            (1, 0, 300),
            (1, 1, 24),
            (2, 0, 300),
            (2, 1, 101),
            (3, 0, 275),
        ]
    );
    // every row exactly once, in order
    let all: Vec<usize> = pieces.iter().flat_map(|piece| piece.rows.clone()).collect();
    assert_eq!(all, rows);
}

#[test]
fn a_row_exactly_on_a_line_starts_the_next_sector() {
    // a line belongs to the sector it starts (track.rs sector_of)
    let pct: Vec<f64> = vec![0.3229, 0.3230, 0.3231, 0.3232];
    let rows: Vec<usize> = vec![0, 1, 2, 3];

    let pieces: Vec<Piece> = cut_lap(&rows, &pct, &spa(), 512);

    assert_eq!(pieces[0].rows, vec![0, 1]);
    assert_eq!(pieces[1].sector, 2);
    assert_eq!(pieces[1].rows, vec![2, 3]);
}

#[test]
fn a_wobble_back_across_a_line_stays_in_the_later_sector() {
    // iRacing's lap fraction steps back a little (split_laps allows up to 0.005). row 2 is
    // back below the line: it must stay in sector 2, or the keys would go 2, 1, 2 and the
    // bulk load would refuse them as out of order
    let pct: Vec<f64> = vec![0.3200, 0.3232, 0.3230, 0.3233, 0.3300];
    let rows: Vec<usize> = vec![0, 1, 2, 3, 4];

    let pieces: Vec<Piece> = cut_lap(&rows, &pct, &spa(), 512);

    assert_eq!(shape(&pieces), vec![(1, 0, 1), (2, 0, 4)]);
    assert_eq!(pieces[1].rows, vec![1, 2, 3, 4]);
}

#[test]
fn a_gap_in_the_rows_starts_a_new_chunk_in_the_same_sector() {
    // rows 13-39 were dropped (off track, a tow): the chunk can't span the gap
    let pct: Vec<f64> = (0..50).map(|row| row as f64 * 0.001).collect();
    let rows: Vec<usize> = vec![10, 11, 12, 40, 41];

    let pieces: Vec<Piece> = cut_lap(&rows, &pct, &spa(), 512);

    assert_eq!(shape(&pieces), vec![(1, 0, 3), (1, 1, 2)]);
    assert_eq!(pieces[1].rows, vec![40, 41]);
}

#[test]
fn a_lap_that_starts_mid_lap_starts_in_that_sector() {
    // an incomplete lap after a reset can start anywhere: here in sector 3, chunk 0
    let pct: Vec<f64> = vec![0.80, 0.81, 0.82];
    let rows: Vec<usize> = vec![0, 1, 2];

    let pieces: Vec<Piece> = cut_lap(&rows, &pct, &spa(), 512);

    assert_eq!(shape(&pieces), vec![(3, 0, 3)]);
}

#[test]
fn a_full_chunk_and_a_line_at_the_same_row() {
    // max 3 rows: the first 3 fill chunk 0. the 4th row is both past max_rows and past the
    // line: one cut, and the new piece is sector 2 chunk 0 (not sector 1 chunk 1)
    let pct: Vec<f64> = vec![0.31, 0.315, 0.32, 0.33, 0.34];
    let rows: Vec<usize> = vec![0, 1, 2, 3, 4];

    let pieces: Vec<Piece> = cut_lap(&rows, &pct, &spa(), 3);

    assert_eq!(shape(&pieces), vec![(1, 0, 3), (2, 0, 2)]);
}

#[test]
fn rows_index_into_the_whole_file_column() {
    // pct is the column for every row of the file, rows are this lap's row numbers in it
    let mut pct: Vec<f64> = vec![0.99; 100];
    pct[50] = 0.10;
    pct[51] = 0.40;
    pct[52] = 0.80;

    let pieces: Vec<Piece> = cut_lap(&[50, 51, 52], &pct, &spa(), 512);

    assert_eq!(shape(&pieces), vec![(1, 0, 1), (2, 0, 1), (3, 0, 1)]);
    assert_eq!(pieces[2].rows, vec![52]);
}

#[test]
fn iracing_lines_on_a_non_f1_track_work_the_same() {
    // 4 sectors: iRacing's own split points
    let lines: SectorLines = SectorLines {
        lines: vec![0.25, 0.5, 0.75],
        source: SectorSource::IRacing,
    };
    let pct: Vec<f64> = vec![0.1, 0.3, 0.6, 0.9];

    let pieces: Vec<Piece> = cut_lap(&[0, 1, 2, 3], &pct, &lines, 512);

    assert_eq!(
        shape(&pieces),
        vec![(1, 0, 1), (2, 0, 1), (3, 0, 1), (4, 0, 1)]
    );
}
