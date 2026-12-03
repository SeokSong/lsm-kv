use super::*;

#[test]
fn the_track_table_is_valid() {
    let tracks: Vec<Track> = tracks();
    assert!(!tracks.is_empty());
    for (i, track) in tracks.iter().enumerate() {
        assert!(!track.iracing_track_ids.is_empty(), "{}", track.name);
        // lines strictly increasing, inside the lap
        let mut previous: f64 = 0.0;
        for line in &track.f1_sector_lines {
            assert!(*line > previous && *line < 1.0, "{}: {line}", track.name);
            previous = *line;
        }
        // an iRacing track belongs to one entry only
        for other in &tracks[..i] {
            for id in &track.iracing_track_ids {
                assert!(!other.iracing_track_ids.contains(id), "track id {id} twice");
            }
        }
    }
}

#[test]
fn f1_tracks_use_the_official_lines() {
    let sectors: SectorLines = key_sectors(523, &[0.0, 0.313076, 0.522864, 0.723114]);
    assert_eq!(sectors.source, SectorSource::F1);
    assert_eq!(sectors.lines, vec![0.3231, 0.7244]);
    assert_eq!(sectors.sector_count(), 3);
}

#[test]
fn other_tracks_use_iracing_splits() {
    // Daytona road course: not in the table
    let sectors: SectorLines = key_sectors(192, &[0.0, 0.25, 0.6]);
    assert_eq!(sectors.source, SectorSource::IRacing);
    assert_eq!(sectors.lines, vec![0.25, 0.6]);
}

#[test]
fn sector_of_a_lap_fraction() {
    let sectors: SectorLines = key_sectors(523, &[]);
    assert_eq!(sectors.sector_of(0.0), 1);
    assert_eq!(sectors.sector_of(0.3230), 1);
    // a line belongs to the sector it starts
    assert_eq!(sectors.sector_of(0.3231), 2);
    assert_eq!(sectors.sector_of(0.7243), 2);
    assert_eq!(sectors.sector_of(0.9999), 3);
}

// ---------- OpenF1 (md/OPENF1.md): Claude's tests for step 1 ----------

#[test]
fn an_f1_track_is_found_by_its_openf1_circuit() {
    let spa: Track = by_openf1_circuit(7).unwrap();
    assert_eq!(spa.iracing_track_ids, vec![523]);
    let ring: Track = by_openf1_circuit(19).unwrap();
    assert_eq!(ring.iracing_track_ids, vec![403]);
    assert_eq!(by_openf1_circuit(999), None);
}

#[test]
fn f1_tracks_have_the_real_lap_length() {
    // the official circuit lengths: an OpenF1 lap's distance is scaled to this
    assert_eq!(by_openf1_circuit(7).unwrap().f1_lap_length_m, Some(7004.0));
    assert_eq!(by_openf1_circuit(19).unwrap().f1_lap_length_m, Some(4318.0));
}

#[test]
fn every_track_with_an_openf1_circuit_has_a_plausible_lap_length() {
    for track in tracks() {
        if track.openf1_circuit_key.is_some() {
            let length: f64 = track
                .f1_lap_length_m
                .unwrap_or_else(|| panic!("{}: no f1_lap_length_m", track.name));
            assert!(
                (3000.0..8000.0).contains(&length),
                "{}: {length}",
                track.name
            );
        }
    }
}
