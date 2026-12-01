use super::*;
use std::fs;

#[test]
fn river_caches_reject_unbounded_counts_truncation_and_invalid_references() {
    let grwl = GrwlSummaryIndex(SpatialIndex {
        segments: vec![GrwlSegment {
            width_med_m: 10.0,
            points: vec![[0.0, 0.0], [1.0, 1.0]],
        }],
        cells: vec![vec![]; COLUMNS * ROWS],
    });
    let hydro = HydroRiversIndex(SpatialIndex {
        segments: vec![RiverSegment {
            ord_stra: 3,
            dis_cms: 10.0,
            points: vec![[0.0, 0.0], [1.0, 1.0]],
        }],
        cells: vec![vec![]; COLUMNS * ROWS],
    });
    let g = grwl.encode_bin();
    let h = hydro.encode_bin();
    for bytes in [&g, &h] {
        for end in [0, 1, 4, 20, bytes.len() - 1] {
            assert!(GrwlSummaryIndex::decode_bin(&bytes[..end]).is_none());
            assert!(HydroRiversIndex::decode_bin(&bytes[..end]).is_none());
        }
    }
    for count in [u32::MAX, 1_000_001] {
        assert!(GrwlSummaryIndex::decode_bin(&count.to_le_bytes()).is_none());
        assert!(HydroRiversIndex::decode_bin(&count.to_le_bytes()).is_none());
    }
    let mut invalid = grwl;
    invalid.0.cells[0].push(1);
    assert!(GrwlSummaryIndex::decode_bin(&invalid.encode_bin()).is_none());
    let mut invalid = hydro;
    invalid.0.cells[0].push(1);
    assert!(HydroRiversIndex::decode_bin(&invalid.encode_bin()).is_none());
}
fn multipart_shp() -> Vec<u8> {
    let mut record = Vec::new();
    record.extend_from_slice(&3i32.to_le_bytes());
    for value in [0.0_f64, 0.0, 10.1, 10.0] {
        record.extend_from_slice(&value.to_le_bytes());
    }
    record.extend_from_slice(&2i32.to_le_bytes());
    record.extend_from_slice(&4i32.to_le_bytes());
    record.extend_from_slice(&0i32.to_le_bytes());
    record.extend_from_slice(&2i32.to_le_bytes());
    for value in [0.0_f64, 0.0, 0.1, 0.0, 10.0, 10.0, 10.1, 10.0] {
        record.extend_from_slice(&value.to_le_bytes());
    }
    let mut bytes = vec![0u8; 100];
    bytes[..4].copy_from_slice(&9994i32.to_be_bytes());
    bytes[24..28].copy_from_slice(&(((108 + record.len()) / 2) as i32).to_be_bytes());
    bytes[28..32].copy_from_slice(&1000i32.to_le_bytes());
    bytes[32..36].copy_from_slice(&3i32.to_le_bytes());
    bytes[36..68].copy_from_slice(&record[4..36]);
    bytes.extend_from_slice(&1i32.to_be_bytes());
    bytes.extend_from_slice(&((record.len() / 2) as i32).to_be_bytes());
    bytes.extend(record);
    bytes
}
fn test_dbf(fields: &[(&str, &str)]) -> Vec<u8> {
    let header = 33 + fields.len() * 32;
    let mut bytes = vec![0u8; 32];
    bytes[0] = 3;
    bytes[4..8].copy_from_slice(&1u32.to_le_bytes());
    bytes[8..10].copy_from_slice(&(header as u16).to_le_bytes());
    bytes[10..12].copy_from_slice(&((1 + fields.len() * 12) as u16).to_le_bytes());
    for (name, _) in fields {
        let mut field = [0u8; 32];
        field[..name.len()].copy_from_slice(name.as_bytes());
        field[11] = b'N';
        field[16] = 12;
        bytes.extend_from_slice(&field);
    }
    bytes.push(0x0d);
    bytes.push(b' ');
    for (_, value) in fields {
        bytes.extend(std::iter::repeat_n(b' ', 12 - value.len()));
        bytes.extend_from_slice(value.as_bytes());
    }
    bytes
}
#[test]
fn both_river_loaders_preserve_multipart_boundaries_and_cache_them() {
    let root = tempfile::tempdir().unwrap();
    for name in ["grwl", "hydrorivers"] {
        fs::create_dir(root.path().join(name)).unwrap();
        fs::write(root.path().join(name).join("test.shp"), multipart_shp()).unwrap();
    }
    fs::write(
        root.path().join("grwl/test.dbf"),
        test_dbf(&[("width_med", "120.0")]),
    )
    .unwrap();
    fs::write(
        root.path().join("hydrorivers/test.dbf"),
        test_dbf(&[("ORD_STRA", "6"), ("DIS_AV_CMS", "100.0")]),
    )
    .unwrap();
    for round in 0..2 {
        let grwl = GrwlSummaryIndex::load_or_build(
            root.path(),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let hydro = HydroRiversIndex::load_or_build(
            root.path(),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(grwl.segments().len(), 2);
        assert_eq!(hydro.segments().len(), 2);
        assert_eq!(grwl.segments()[0].points, vec![[0.0, 0.0], [0.1, 0.0]]);
        assert_eq!(grwl.segments()[1].points, vec![[10.0, 10.0], [10.1, 10.0]]);
        assert_eq!(grwl.segments()[1].width_med_m, 120.0);
        assert_eq!(hydro.segments()[1].ord_stra, 6);
        assert_eq!(hydro.segments()[1].dis_cms, 100.0);
        assert_eq!(grwl.query_bbox(-0.5, -0.5, 0.5, 0.5, 0.0, 10).len(), 1);
        assert_eq!(hydro.query_bbox(9.5, 9.5, 10.5, 10.5, 3, 10).len(), 1);
        if round == 0 {
            for name in ["grwl", "hydrorivers"] {
                fs::remove_file(root.path().join(name).join("test.shp")).unwrap();
            }
        }
    }
}
#[test]
fn multipart_offsets_are_checked_before_sampling() {
    let mut file = multipart_shp();
    file[108 + 48..108 + 52].copy_from_slice(&0i32.to_le_bytes());
    assert!(shp_polyline_parts(&file[108..], 32).is_none());
}

#[test]
fn shape_and_dbf_ordinals_stay_aligned_across_ignored_records() {
    let root = tempfile::tempdir().unwrap();
    let shp_path = root.path().join("test.shp");
    let dbf_path = root.path().join("test.dbf");
    let mut shp = multipart_shp();
    let mut second = shp[100..].to_vec();
    second[..4].copy_from_slice(&2i32.to_be_bytes());
    // A null shape still owns the first DBF row.
    shp.truncate(112);
    shp[104..108].copy_from_slice(&2i32.to_be_bytes());
    shp[108..112].copy_from_slice(&0i32.to_le_bytes());
    shp.extend_from_slice(&second);
    let length_words = (shp.len() / 2) as i32;
    shp[24..28].copy_from_slice(&length_words.to_be_bytes());
    fs::write(&shp_path, shp).unwrap();

    let mut dbf = test_dbf(&[("ORD_STRA", "2"), ("DIS_AV_CMS", "12.0")]);
    let second_row = test_dbf(&[("ORD_STRA", "5"), ("DIS_AV_CMS", "85.0")]);
    let header_len = u16::from_le_bytes([dbf[8], dbf[9]]) as usize;
    dbf[4..8].copy_from_slice(&2u32.to_le_bytes());
    dbf.extend_from_slice(&second_row[header_len..]);
    fs::write(&dbf_path, dbf).unwrap();
    let index =
        HydroRiversIndex::build_from_shp(&shp_path, &dbf_path, &AtomicBool::new(false)).unwrap();
    assert_eq!(index.segments().len(), 2);
    assert!(
        index
            .segments()
            .iter()
            .all(|segment| segment.ord_stra == 5 && segment.dis_cms == 85.0)
    );
    assert!(index.query_bbox(-1.0, -1.0, 11.0, 11.0, 3, 0).is_empty());

    let bytes = index.encode_bin();
    // Legacy v3 layout: segment count, order, discharge, point count, interleaved XY.
    let mut prefix = 2u32.to_le_bytes().to_vec();
    prefix.push(5);
    prefix.extend_from_slice(&85f32.to_le_bytes());
    prefix.extend_from_slice(&2u16.to_le_bytes());
    for value in [0.0_f32, 0.0, 0.1, 0.0] {
        prefix.extend_from_slice(&value.to_le_bytes());
    }
    assert!(bytes.starts_with(&prefix));
}
