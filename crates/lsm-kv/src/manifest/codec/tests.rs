use super::*;
use crate::manifest::{BOTTOM_LEVEL, LEVELS};

// 12-byte telemetry key from the design: namespace | session | car | lap | sector | seq
fn telemetry_key(lap: u16, sector: u8, seq: u16) -> Vec<u8> {
    let mut key: Vec<u8> = vec![0x01, 0x00, 0x2C, 0xFD, 0xDC, 0x00, 0x05];
    key.extend_from_slice(&lap.to_be_bytes());
    key.push(sector);
    key.extend_from_slice(&seq.to_be_bytes());
    key
}

// two flushed SSTables (files 2 and 4) and the active WAL segment (file 5)
fn sample_manifest() -> Manifest {
    Manifest {
        next_file_number: 6,
        last_seq: 300,
        wal_segments: vec![5],
        sstables: vec![
            SstMeta {
                file_number: 2,
                file_size: 33_000_000,
                min_seq: 1,
                max_seq: 150,
                level: 0,
                first_key: telemetry_key(1, 1, 1),
                last_key: telemetry_key(50, 3, 1),
            },
            SstMeta {
                file_number: 4,
                file_size: 31_000_000,
                min_seq: 151,
                max_seq: 300,
                level: 1,
                first_key: telemetry_key(51, 1, 1),
                last_key: telemetry_key(99, 3, 1),
            },
        ],
    }
}

#[test]
fn round_trip() {
    let manifest: Manifest = sample_manifest();

    let encoded: Vec<u8> = encode(&manifest).unwrap();

    assert_eq!(decode(&encoded).unwrap(), manifest);
}

#[test]
fn empty_manifest_round_trip() {
    let manifest: Manifest = Manifest::new();

    let encoded: Vec<u8> = encode(&manifest).unwrap();

    // nothing but the fixed fields
    assert_eq!(encoded.len(), MIN_LEN);
    assert_eq!(decode(&encoded).unwrap(), manifest);
}

#[test]
fn layout_byte_for_byte() {
    let manifest: Manifest = Manifest {
        next_file_number: 3,
        last_seq: 7,
        wal_segments: vec![2],
        sstables: vec![SstMeta {
            file_number: 1,
            file_size: 100,
            min_seq: 1,
            max_seq: 7,
            level: 3,
            first_key: vec![0x0A],
            last_key: vec![0x0B, 0x0C],
        }],
    };

    let encoded: Vec<u8> = encode(&manifest).unwrap();

    let mut expected: Vec<u8> = Vec::new();
    expected.extend_from_slice(&[0x4D, 0x4D, 0x53, 0x4C]); // magic "LSMM", little endian
    expected.extend_from_slice(&[0x02, 0x00]); // version 2
    expected.extend_from_slice(&3u64.to_le_bytes());
    expected.extend_from_slice(&7u64.to_le_bytes());
    expected.extend_from_slice(&1u32.to_le_bytes()); // 1 wal segment
    expected.extend_from_slice(&2u64.to_le_bytes());
    expected.extend_from_slice(&1u32.to_le_bytes()); // 1 sstable
    expected.extend_from_slice(&1u64.to_le_bytes());
    expected.extend_from_slice(&100u64.to_le_bytes());
    expected.extend_from_slice(&1u64.to_le_bytes());
    expected.extend_from_slice(&7u64.to_le_bytes());
    expected.push(3); // level
    expected.extend_from_slice(&[0x01, 0x0A]);
    expected.extend_from_slice(&[0x02, 0x0B, 0x0C]);
    let checksum: u32 = crc32fast::hash(&expected);
    expected.extend_from_slice(&checksum.to_le_bytes());

    assert_eq!(encoded, expected);
}

#[test]
fn bit_flip_fails_crc() {
    let encoded: Vec<u8> = encode(&sample_manifest()).unwrap();

    for index in [0, 10, encoded.len() / 2, encoded.len() - 1] {
        let mut flipped: Vec<u8> = encoded.clone();
        flipped[index] ^= 0x01;

        assert_eq!(
            decode(&flipped),
            Err(ManifestCorruption::Crc),
            "byte {index}"
        );
    }
}

#[test]
fn every_truncation_is_an_error_not_a_panic() {
    let encoded: Vec<u8> = encode(&sample_manifest()).unwrap();

    for cut in 0..encoded.len() {
        assert!(decode(&encoded[..cut]).is_err(), "cut at {cut} bytes");
    }
}

// rewrites the CRC so decode gets past it and reaches the check the test is aiming at
fn reseal_crc(bytes: &mut Vec<u8>) {
    let content_len: usize = bytes.len() - CRC_LEN;
    bytes.truncate(content_len);
    let checksum: u32 = crc32fast::hash(bytes);
    bytes.extend_from_slice(&checksum.to_le_bytes());
}

#[test]
fn bad_magic() {
    let mut encoded: Vec<u8> = encode(&sample_manifest()).unwrap();
    encoded[0] ^= 0xFF;
    reseal_crc(&mut encoded);

    assert_eq!(decode(&encoded), Err(ManifestCorruption::BadMagic));
}

#[test]
fn unsupported_version() {
    let mut encoded: Vec<u8> = encode(&sample_manifest()).unwrap();
    encoded[4..6].copy_from_slice(&3u16.to_le_bytes());
    reseal_crc(&mut encoded);

    assert_eq!(
        decode(&encoded),
        Err(ManifestCorruption::UnsupportedVersion(3))
    );
}

#[test]
fn count_past_the_end_is_truncated() {
    let mut encoded: Vec<u8> = encode(&sample_manifest()).unwrap();
    // wal count sits after magic + version + next_file_number + last_seq
    encoded[22..26].copy_from_slice(&u32::MAX.to_le_bytes());
    reseal_crc(&mut encoded);

    assert_eq!(decode(&encoded), Err(ManifestCorruption::Truncated));
}

#[test]
fn trailing_bytes() {
    let mut encoded: Vec<u8> = encode(&sample_manifest()).unwrap();
    let crc_start: usize = encoded.len() - CRC_LEN;
    encoded.insert(crc_start, 0x00);
    reseal_crc(&mut encoded);

    assert_eq!(decode(&encoded), Err(ManifestCorruption::TrailingBytes));
}

#[test]
fn file_number_listed_twice() {
    let mut manifest: Manifest = sample_manifest();
    // file 4 as an SSTable and as a WAL segment
    manifest.wal_segments.push(4);

    assert_eq!(
        encode(&manifest),
        Err(ManifestCorruption::DuplicateFileNumber(4))
    );
}

#[test]
fn file_number_never_handed_out() {
    let mut manifest: Manifest = sample_manifest();
    manifest.wal_segments.push(6);

    assert_eq!(
        encode(&manifest),
        Err(ManifestCorruption::FileNumberNotAllocated(6))
    );
}

#[test]
fn bad_seq_ranges() {
    let mut backwards: Manifest = sample_manifest();
    backwards.sstables[0].min_seq = 200;
    assert_eq!(encode(&backwards), Err(ManifestCorruption::BadSeqRange(2)));

    // an SSTable can't hold a seq newer than last_seq
    let mut past_last_seq: Manifest = sample_manifest();
    past_last_seq.sstables[1].max_seq = 301;
    assert_eq!(
        encode(&past_last_seq),
        Err(ManifestCorruption::BadSeqRange(4))
    );
}

#[test]
fn bad_key_range() {
    let mut manifest: Manifest = sample_manifest();
    manifest.sstables[0].first_key = telemetry_key(60, 1, 1);

    assert_eq!(encode(&manifest), Err(ManifestCorruption::BadKeyRange(2)));
}

#[test]
fn key_too_long() {
    let mut manifest: Manifest = sample_manifest();
    manifest.sstables[0].last_key = vec![0xFF; 256];

    assert_eq!(encode(&manifest), Err(ManifestCorruption::KeyTooLong(2)));
}

#[test]
fn decode_runs_the_same_checks() {
    // build bytes for a manifest encode would refuse, by fixing one up after encoding
    let mut encoded: Vec<u8> = encode(&sample_manifest()).unwrap();
    // next_file_number 6 -> 3, so files 4 and 5 were never handed out
    encoded[6..14].copy_from_slice(&3u64.to_le_bytes());
    reseal_crc(&mut encoded);

    assert_eq!(
        decode(&encoded),
        Err(ManifestCorruption::FileNumberNotAllocated(5))
    );
}

// ---- levels (PR 4c-1) ----

// one SSTable at a level with keys first..=last, for the level checks below
fn sst_at(file_number: u64, level: u8, first: Vec<u8>, last: Vec<u8>) -> SstMeta {
    SstMeta {
        file_number,
        file_size: 100,
        min_seq: 1,
        max_seq: 1,
        level,
        first_key: first,
        last_key: last,
    }
}

fn manifest_with(sstables: Vec<SstMeta>) -> Manifest {
    Manifest {
        next_file_number: 100,
        last_seq: 1,
        wal_segments: vec![],
        sstables,
    }
}

#[test]
fn version_1_loads_every_sstable_at_level_0() {
    // a manifest written before levels: version 1, no level byte
    let mut bytes: Vec<u8> = Vec::new();
    bytes.extend_from_slice(&MAGIC.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&5u64.to_le_bytes()); // next_file_number
    bytes.extend_from_slice(&9u64.to_le_bytes()); // last_seq
    bytes.extend_from_slice(&1u32.to_le_bytes()); // 1 wal segment
    bytes.extend_from_slice(&4u64.to_le_bytes());
    bytes.extend_from_slice(&2u32.to_le_bytes()); // 2 sstables
    for (file_number, first, last, seq) in [(1u64, 0x0Au8, 0x0Bu8, 3u64), (2, 0x0A, 0x0C, 9)] {
        bytes.extend_from_slice(&file_number.to_le_bytes());
        bytes.extend_from_slice(&100u64.to_le_bytes());
        bytes.extend_from_slice(&seq.to_le_bytes());
        bytes.extend_from_slice(&seq.to_le_bytes());
        bytes.extend_from_slice(&[0x01, first]);
        bytes.extend_from_slice(&[0x01, last]);
    }
    let checksum: u32 = crc32fast::hash(&bytes);
    bytes.extend_from_slice(&checksum.to_le_bytes());

    let manifest: Manifest = decode(&bytes).unwrap();

    assert_eq!(manifest.next_file_number, 5);
    assert_eq!(manifest.wal_segments, vec![4]);
    assert_eq!(manifest.sstables.len(), 2);
    // overlapping ranges are fine: L0 files may overlap
    assert!(manifest.sstables.iter().all(|sst| sst.level == 0));
    assert_eq!(manifest.sstables[1].first_key, vec![0x0A]);
    assert_eq!(manifest.sstables[1].last_key, vec![0x0C]);
    // saved again it's version 2
    assert_eq!(&encode(&manifest).unwrap()[4..6], &2u16.to_le_bytes());
}

#[test]
fn every_level_round_trips() {
    let sstables: Vec<SstMeta> = (0..LEVELS as u8)
        .map(|level| sst_at(level as u64 + 1, level, vec![level], vec![level]))
        .collect();
    let manifest: Manifest = manifest_with(sstables);

    assert_eq!(decode(&encode(&manifest).unwrap()).unwrap(), manifest);
}

#[test]
fn level_past_the_bottom_is_refused() {
    assert_eq!(LEVELS, 7);
    assert_eq!(BOTTOM_LEVEL, 6);
    let manifest: Manifest = manifest_with(vec![sst_at(1, 7, vec![1], vec![2])]);

    assert_eq!(encode(&manifest), Err(ManifestCorruption::BadLevel(1)));

    // and on load: encode it at a good level, then change the level byte
    let good: Manifest = manifest_with(vec![sst_at(1, 6, vec![1], vec![2])]);
    let mut encoded: Vec<u8> = encode(&good).unwrap();
    // fixed fields, wal count, sst count, file_number, file_size, min_seq, max_seq
    let level_at: usize = 4 + 2 + 8 + 8 + 4 + 4 + 8 * 4;
    assert_eq!(encoded[level_at], 6);
    encoded[level_at] = 7;
    reseal_crc(&mut encoded);

    assert_eq!(decode(&encoded), Err(ManifestCorruption::BadLevel(1)));
}

#[test]
fn level_0_files_may_overlap() {
    let manifest: Manifest = manifest_with(vec![
        sst_at(1, 0, vec![1], vec![5]),
        sst_at(2, 0, vec![3], vec![9]),
        sst_at(3, 0, vec![3], vec![9]),
    ]);

    assert_eq!(decode(&encode(&manifest).unwrap()).unwrap(), manifest);
}

#[test]
fn files_in_one_deeper_level_must_not_overlap() {
    for level in 1..LEVELS as u8 {
        let overlapping: Manifest = manifest_with(vec![
            sst_at(1, level, vec![1], vec![5]),
            sst_at(2, level, vec![3], vec![9]),
        ]);
        assert_eq!(
            encode(&overlapping),
            Err(ManifestCorruption::LevelOverlap(level)),
            "level {level}"
        );
    }

    // listed out of key order, the check still finds it
    let unsorted: Manifest = manifest_with(vec![
        sst_at(1, 2, vec![20], vec![30]),
        sst_at(2, 2, vec![1], vec![5]),
        sst_at(3, 2, vec![4], vec![10]),
    ]);
    assert_eq!(encode(&unsorted), Err(ManifestCorruption::LevelOverlap(2)));

    // one file's last key is the next one's first key: both hold that key, an overlap
    let touching: Manifest = manifest_with(vec![
        sst_at(1, 1, vec![1], vec![5]),
        sst_at(2, 1, vec![5], vec![9]),
    ]);
    assert_eq!(encode(&touching), Err(ManifestCorruption::LevelOverlap(1)));
}

#[test]
fn side_by_side_files_in_one_level_are_fine() {
    let manifest: Manifest = manifest_with(vec![
        sst_at(1, 1, vec![6], vec![9]),
        sst_at(2, 1, vec![1], vec![5]),
        sst_at(3, 1, vec![10], vec![10]),
    ]);

    assert_eq!(decode(&encode(&manifest).unwrap()).unwrap(), manifest);
}

#[test]
fn the_same_range_in_different_levels_is_fine() {
    // newer data sits above older data for the same keys: the normal case
    let manifest: Manifest = manifest_with(
        (0..LEVELS as u8)
            .map(|level| sst_at(level as u64 + 1, level, vec![1], vec![9]))
            .collect(),
    );

    assert_eq!(decode(&encode(&manifest).unwrap()).unwrap(), manifest);
}

#[test]
fn decode_checks_overlap_too() {
    // two side-by-side L1 files, then the second one's first key is changed to overlap
    let good: Manifest = manifest_with(vec![
        sst_at(1, 1, vec![1], vec![5]),
        sst_at(2, 1, vec![6], vec![9]),
    ]);
    let mut encoded: Vec<u8> = encode(&good).unwrap();
    // first sst: 4 numbers + level + (len + key) + (len + key) = 32 + 1 + 2 + 2 = 37 bytes.
    // the second sst's first key byte sits after its 4 numbers, its level and its key length
    let second_first_key_at: usize = 4 + 2 + 8 + 8 + 4 + 4 + 37 + 8 * 4 + 1 + 1;
    assert_eq!(encoded[second_first_key_at], 6);
    encoded[second_first_key_at] = 4;
    reseal_crc(&mut encoded);

    assert_eq!(decode(&encoded), Err(ManifestCorruption::LevelOverlap(1)));
}
