use bace_dat::{DatArchive, DatStore, Landblock, SpellTable, fingerprint};
use std::{io::Write, sync::Arc};

fn image() -> Vec<u8> {
    let mut bytes = vec![0; 4096];
    let put = |b: &mut [u8], p: usize, n: u32| b[p..p + 4].copy_from_slice(&n.to_le_bytes());
    put(&mut bytes, 0x140, 0x5442);
    put(&mut bytes, 0x144, 1024);
    put(&mut bytes, 0x148, 4096);
    put(&mut bytes, 0x14c, 2);
    put(&mut bytes, 0x160, 1024);
    put(&mut bytes, 1024, 2048); // Directory chain.
    put(&mut bytes, 1028 + 248, 1);
    put(&mut bytes, 1028 + 256, 0x1234ffff);
    put(&mut bytes, 1028 + 260, 3072);
    put(&mut bytes, 1028 + 264, 252);
    put(&mut bytes, 3076, 0x1234ffff);
    put(&mut bytes, 3080, 1);
    bytes[3076 + 170] = 12;
    bytes
}

fn file(bytes: &[u8]) -> tempfile::NamedTempFile {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(bytes).unwrap();
    file
}

#[test]
fn bounded_archive_and_landblock_decode() {
    let file = file(&image());
    let mut dat = DatArchive::open(file.path()).unwrap();
    assert_eq!(dat.records().len(), 1);
    let landblock = Landblock::decode(&dat.read(0x1234ffff).unwrap()).unwrap();
    assert!(landblock.has_objects);
    assert_eq!(landblock.heights[0], 12);
    assert!(dat.read(0x9999).is_err());
}

#[test]
fn directory_cycles_and_bad_counts_are_rejected() {
    let mut bytes = image();
    bytes[1024..1028].copy_from_slice(&1024_u32.to_le_bytes());
    assert!(DatArchive::open(file(&bytes).path()).is_err());
    let mut bytes = image();
    bytes[1276..1280].copy_from_slice(&62_u32.to_le_bytes());
    assert!(DatArchive::open(file(&bytes).path()).is_err());
    let mut bytes = image();
    bytes[2048..2052].copy_from_slice(&2048_u32.to_le_bytes());
    assert!(DatArchive::open(file(&bytes).path()).is_err());
    let mut bytes = image();
    bytes[3072..3076].copy_from_slice(&3072_u32.to_le_bytes());
    let fixture = file(&bytes);
    let mut dat = DatArchive::open(fixture.path()).unwrap();
    assert!(dat.read(0x1234ffff).is_err());
}

#[test]
fn multi_sector_record_preserves_payload_and_rejects_extra_link() {
    let mut bytes = image();
    bytes.resize(5120, 0);
    bytes[0x148..0x14c].copy_from_slice(&5120_u32.to_le_bytes());
    bytes[1292..1296].copy_from_slice(&1021_u32.to_le_bytes());
    bytes[3072..3076].copy_from_slice(&4096_u32.to_le_bytes());
    for (index, byte) in bytes[3076..4096].iter_mut().enumerate() {
        *byte = index as u8;
    }
    bytes[4100] = 0xa5;
    let fixture = file(&bytes);
    let mut dat = DatArchive::open(fixture.path()).unwrap();
    let record = dat.read(0x1234ffff).unwrap();
    assert_eq!(record.len(), 1021);
    assert_eq!(&record[..1020], &bytes[3076..4096]);
    assert_eq!(record[1020], 0xa5);

    bytes[4096..4100].copy_from_slice(&3072_u32.to_le_bytes());
    let fixture = file(&bytes);
    let mut dat = DatArchive::open(fixture.path()).unwrap();
    assert!(dat.read(0x1234ffff).is_err());
}

#[test]
fn verified_archive_clones_read_concurrently_and_reject_wrong_hash() {
    let fixture = file(&image());
    let expected = fingerprint(fixture.path()).unwrap();
    assert!(DatArchive::open_verified(fixture.path(), &"0".repeat(64)).is_err());
    let archive = DatArchive::open_verified(fixture.path(), &expected).unwrap();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let mut reader = archive.clone();
                scope.spawn(move || {
                    for _ in 0..100 {
                        let bytes = reader.read(0x1234ffff).unwrap();
                        assert_eq!(bytes.len(), 252);
                        assert_eq!(Landblock::decode(&bytes).unwrap().id, 0x1234ffff);
                    }
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
    });
}

#[test]
fn store_rejects_crossed_datasets() {
    let fixture = file(&image());
    let raw = DatArchive::open(fixture.path()).unwrap();
    assert!(DatStore::new(raw.clone(), raw.clone(), raw).is_err());
    let archive =
        DatArchive::open_verified(fixture.path(), &fingerprint(fixture.path()).unwrap()).unwrap();
    assert!(DatStore::new(archive.clone(), archive.clone(), archive).is_err());
}

#[test]
fn portal_clones_share_decoded_spells_and_each_charges_the_read_budget() {
    let mut bytes = image();
    bytes[0x14c..0x150].copy_from_slice(&1_u32.to_le_bytes());
    bytes[1284..1288].copy_from_slice(&SpellTable::RECORD_ID.to_le_bytes());
    bytes[1292..1296].copy_from_slice(&12_u32.to_le_bytes());
    bytes[3076..3080].copy_from_slice(&SpellTable::RECORD_ID.to_le_bytes());
    bytes[3080..3088].fill(0);
    let fixture = file(&bytes);
    let hash = fingerprint(fixture.path()).unwrap();
    let mut portal = DatArchive::open_verified(fixture.path(), &hash).unwrap();
    let mut clone = portal.clone();
    let mut first_budget = 12;
    let first = portal.read_spell_table(&mut first_budget).unwrap();
    let mut second_budget = 24;
    let second = clone.read_spell_table(&mut second_budget).unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!((first_budget, second_budget), (0, 12));
    let mut small_budget = 11;
    assert!(clone.read_spell_table(&mut small_budget).is_err());
    assert_eq!(small_budget, 11);
}

#[test]
#[ignore = "requires user-supplied DAT assets; set BACE_DAT_DIRECTORY and run --ignored"]
fn supplied_dat_archives_and_actual_landblocks() {
    let root = std::path::PathBuf::from(
        std::env::var("BACE_DAT_DIRECTORY").expect("BACE_DAT_DIRECTORY required"),
    );
    for (name, dataset) in [
        ("client_portal.dat", 1),
        ("client_cell_1.dat", 2),
        ("client_local_English.dat", 3),
    ] {
        let mut dat = DatArchive::open(root.join(name)).unwrap();
        assert_eq!(dat.header().dataset, dataset);
        assert!(!dat.records().is_empty());
        eprintln!("{name}: {} records", dat.records().len());
        if dataset == 2 {
            let ids: Vec<_> = dat
                .records()
                .keys()
                .copied()
                .filter(|id| id & 0xffff == 0xffff)
                .collect();
            assert!(!ids.is_empty());
            for id in ids {
                assert_eq!(Landblock::decode(&dat.read(id).unwrap()).unwrap().id, id);
            }
        }
    }
}

#[test]
fn verified_directory_at_a_scan_boundary_follows_only_reachable_children() {
    // The root straddles the fingerprint read boundary. Its child is
    // fragmented and points backwards. An unreachable duplicate is a decoy.
    let boundary = 64 * 1024;
    let root = boundary - 1024;
    let mut bytes = image();
    bytes.resize(boundary + 1024, 0);
    let length = bytes.len() as u32;
    let put = |b: &mut [u8], pos: usize, n: u32| b[pos..pos + 4].copy_from_slice(&n.to_le_bytes());
    put(&mut bytes, 0x148, length);
    put(&mut bytes, 0x160, root as u32);
    put(&mut bytes, root, boundary as u32);
    put(&mut bytes, root + 4, 1024);
    bytes.copy_within(1024..3072, 5120);
    put(&mut bytes, 5120, 6144);
    put(&mut bytes, 1024, 4096);
    bytes.copy_within(2048..3072, 4096);
    let open = |bytes: &[u8]| {
        let fixture = file(bytes);
        DatArchive::open_verified(fixture.path(), &fingerprint(fixture.path()).unwrap())
    };
    let mut verified = open(&bytes).unwrap();
    assert_eq!(verified.records().len(), 1);
    assert_eq!(verified.read(0x1234ffff).unwrap(), bytes[3076..3328]);

    put(&mut bytes, boundary, 1024);
    assert!(open(&bytes).is_err(), "extra directory link");
    put(&mut bytes, boundary, 0);
    put(&mut bytes, root + 4, root as u32);
    assert!(open(&bytes).is_err(), "reachable directory cycle");
    put(&mut bytes, root + 4, 1024);
    put(&mut bytes, root + 8, 5120);
    put(&mut bytes, root + 252, 1);
    put(&mut bytes, root + 260, 0x1234ffff);
    assert!(open(&bytes).is_err(), "duplicate reachable record");
}

#[test]
#[ignore = "requires the three approved local DATs"]
fn verified_indexes_match_positioned_walk() {
    use std::time::Instant;
    let root = std::path::PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
    for (name, expected) in APPROVED {
        let path = root.join(name);
        let start = Instant::now();
        let verified = DatArchive::open_verified(&path, expected).unwrap();
        let verified_time = start.elapsed();
        let start = Instant::now();
        assert_eq!(fingerprint(&path).unwrap(), expected);
        let hash_time = start.elapsed();
        let plain = DatArchive::open(&path).unwrap();
        let control = start.elapsed();
        assert_eq!(plain.records().len(), verified.records().len());
        for left in plain.records().values() {
            let right = &verified.records()[&left.id];
            assert_eq!(
                (left.id, left.offset, left.size, left.iteration),
                (right.id, right.offset, right.size, right.iteration)
            );
        }
        eprintln!(
            "{name} records={} verified={verified_time:?} separate_hash={hash_time:?} separate_total={control:?}",
            verified.records().len()
        );
    }
}

#[test]
fn payload_batches_follow_links_across_gaps_and_check_the_final_sector() {
    let mut bytes = image();
    bytes.resize(84 * 1024, 0);
    let put = |b: &mut [u8], p: usize, n: u32| b[p..p + 4].copy_from_slice(&n.to_le_bytes());
    let len = bytes.len() as u32;
    put(&mut bytes, 0x148, len);
    let chain: Vec<_> = (3..8).chain(10..84).chain(8..10).collect();
    let mut expected = Vec::new();
    for (i, &sector) in chain.iter().enumerate() {
        let next = chain.get(i + 1).copied().unwrap_or(0) * 1024;
        put(&mut bytes, sector * 1024, next as u32);
        let payload = &mut bytes[sector * 1024 + 4..(sector + 1) * 1024];
        payload.fill(sector as u8);
        expected.extend_from_slice(payload);
    }
    expected.truncate(expected.len() - 1);
    put(&mut bytes, 1292, expected.len() as u32);
    let read = |bytes: &[u8]| {
        let fixture = file(bytes);
        let archive = DatArchive::open(fixture.path()).unwrap();
        let entry = archive.entry(0x1234ffff).unwrap();
        assert_eq!(entry.metadata().size as usize, expected.len());
        entry.read()
    };
    assert_eq!(read(&bytes).unwrap(), expected);
    for (sector, link) in [(9, 3072), (7, 0), (7, len), (7, 10241), (7, 3072)] {
        put(&mut bytes, sector * 1024, link);
        assert!(read(&bytes).is_err());
        put(&mut bytes, 9 * 1024, 0);
    }
}

const APPROVED: [(&str, &str); 3] = [
    (
        "client_cell_1.dat",
        "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e",
    ),
    (
        "client_portal.dat",
        "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4",
    ),
    (
        "client_local_English.dat",
        "e85c820280c88fac7df6c8043f5e24596e9c8774193af4123d756546f78fb2bb",
    ),
];

#[test]
#[ignore = "manual release probe with approved DATs and BACE_DAT_SAMPLE set to an archive filename"]
fn sample_payload_reads() {
    use std::hash::{DefaultHasher, Hasher};
    use std::time::Instant;
    let root = std::path::PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
    let sample = std::env::var("BACE_DAT_SAMPLE").unwrap();
    let (name, expected) = APPROVED
        .into_iter()
        .find(|(name, _)| *name == sample)
        .unwrap();
    let limit = if name == "client_cell_1.dat" {
        32768
    } else {
        4096
    };
    let start = Instant::now();
    let mut archive = DatArchive::open_verified(root.join(name), expected).unwrap();
    eprintln!(
        "open {name} {:?} records={}",
        start.elapsed(),
        archive.records().len()
    );
    let lookup = archive.clone();
    let mut first = None;
    for pass in 0..=20 {
        let mut digest = DefaultHasher::new();
        let mut bytes = 0;
        let start = Instant::now();
        for &id in lookup.records().keys().take(limit) {
            let payload = archive.read(id).unwrap();
            digest.write(&payload);
            bytes += payload.len();
        }
        let elapsed = start.elapsed();
        let checksum = digest.finish();
        assert_eq!(*first.get_or_insert((bytes, checksum)), (bytes, checksum));
        eprintln!("pass={pass} bytes={bytes} checksum={checksum:x} elapsed={elapsed:?}");
    }
}
