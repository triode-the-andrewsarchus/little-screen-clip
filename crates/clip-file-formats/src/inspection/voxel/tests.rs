use super::*;
use std::io::Write;

fn fixture(ext: &str) -> Inspection {
    let base = if ext == "mcr" { "r.0.0" } else { "arch" };
    let path = format!(
        "{}/tests/fixtures/voxel/{base}.{ext}",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut file = File::open(path).unwrap();
    read(&mut file, ext, &AtomicBool::new(false)).unwrap()
}

#[test]
fn structures_agree_across_formats_and_packed_word_boundaries() {
    let mut expected = None;
    for ext in ["schematic", "schem", "litematic"] {
        let report = fixture(ext).report;
        let Visual::Voxel(model) = report.visual else {
            panic!()
        };
        assert_eq!(model.min, [0; 3]);
        assert_eq!(model.max, [10, 6, 4]);
        assert_eq!(model.colors.len(), 4);
        assert_eq!(model.blocks.len(), 133);
        assert!(model.heap_bytes() > 0);
        let points = model.blocks.iter().map(|b| b.pos).collect::<Vec<_>>();
        assert_eq!(points, *expected.get_or_insert_with(|| points.clone()));
        assert!(model.blocks.iter().all(|b| b.row < report.rows.len()));
        let top = model.blocks.iter().find(|b| b.pos == [5, 6, 3]).unwrap();
        assert!(
            report.rows[top.row]
                .name
                .to_ascii_lowercase()
                .contains("gold")
                || report.rows[top.row].name.contains("41:0")
        );
    }
}

#[test]
fn nbt_tree_includes_world_settings_and_boundaries() {
    let report = fixture("nbt").report;
    let Visual::Graph(graph) = report.visual else {
        panic!()
    };
    assert!(
        report
            .summary
            .contains("Garden · Creative (1) · seed 12345 · spawn -7, 65, 30")
    );
    let health = report.rows.iter().position(|r| r.name == "Health").unwrap();
    assert_eq!(
        report.rows[graph.nodes[health].parent.unwrap()].name,
        "Player"
    );
    let cancel = AtomicBool::new(false);
    let mut too_deep = [10, 0, 0].repeat(66);
    too_deep.extend([0; 66]);
    assert!(nbt::parse(&too_deep, &cancel).is_err());
    assert!(nbt::parse(&[7, 0, 0, 255, 255, 255, 255], &cancel).is_err());
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(&[10, 0, 0, 0]).unwrap();
    let z = z.finish().unwrap();
    assert_eq!(nbt::decode(&z, 4, &cancel).unwrap(), [10, 0, 0, 0]);
    assert!(nbt::decode(&z, 3, &cancel).is_err());
    assert!(nbt::decode(&z, 4, &AtomicBool::new(true)).is_err());
}

#[test]
fn archive_metadata_icons_and_nested_inventory() {
    for ext in ["mcpack", "mcaddon", "mcworld", "mctemplate"] {
        let doc = fixture(ext);
        assert!(doc.image.is_some());
        let rows = &doc.report.rows;
        if ext == "mcpack" || ext == "mcaddon" {
            assert!(
                rows.iter()
                    .any(|r| r.name == "min_engine_version" && r.value == "[1,21,0]")
            );
            assert!(rows.iter().any(|r| r.name.ends_with("textures/readme.txt")));
        } else {
            assert!(
                rows.iter()
                    .any(|r| r.value.contains("Sunset Garden · Creative"))
            );
        }
    }
}

#[test]
fn region_coordinates_dates_and_invalid_locations() {
    let doc = fixture("mcr");
    assert!(doc.image.is_some());
    assert!(doc.report.summary.contains("Region 0, 0 · 2 / 1024"));
    assert_eq!(doc.report.rows[0].name, "Chunk 4, 3");
    assert!(doc.report.rows[0].value.starts_with("2025-"));
    let mut invalid = [0; 8192];
    invalid[3] = 1;
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(&invalid).unwrap();
    std::io::Seek::rewind(&mut file).unwrap();
    assert!(read(&mut file, "mcr", &AtomicBool::new(false)).is_err());
}

#[test]
fn large_grids_keep_counts_and_reject_truncated_or_oversized_arrays() {
    let mut raw=b"\x0a\x00\x00\x02\x00\x05Width\x01\x00\x02\x00\x06Height\x00\x01\x02\x00\x06Length\x00\x80\x07\x00\x06Blocks\x00\x00\x80\x00".to_vec();
    raw.extend(std::iter::repeat_n(1, 32768));
    raw.push(0);
    let token = AtomicBool::new(false);
    let root = nbt::parse(&raw, &token).unwrap();
    let report = structure::read(&root, "schematic", &token).unwrap();
    let Visual::Voxel(model) = report.visual else {
        panic!()
    };
    assert_eq!(report.rows[0].value, "32768 blocks");
    assert_eq!(model.step, 2);
    assert_eq!(model.blocks.len(), 8192);
    assert!(report.limited);
    assert!(nbt::parse(&raw[..raw.len() - 2], &token).is_err());
    raw[11] = 127;
    let root = nbt::parse(&raw, &token).unwrap();
    assert!(structure::read(&root, "schematic", &token).is_err());
}

#[test]
fn sponge_v2_multibyte_palette_ids_must_exist() {
    let mut raw=b"\x0a\x00\x00\x02\x00\x05Width\x00\x01\x02\x00\x06Height\x00\x01\x02\x00\x06Length\x00\x01\x0a\x00\x07Palette\x03\x00\x05stone\x00\x00\x00\x80\x00\x07\x00\x09BlockData\x00\x00\x00\x02\x80\x01\x00".to_vec();
    let token = AtomicBool::new(false);
    let decode = |data: &[u8]| structure::read(&nbt::parse(data, &token)?, "schem", &token);
    assert_eq!(decode(&raw).unwrap().rows[0].name, "stone");
    let last = raw.len() - 2;
    raw[last] = 2;
    assert!(decode(&raw).is_err());
    raw[last] = 128;
    assert!(decode(&raw).is_err());
}

#[test]
fn world_settings_keep_signed_seeds_and_generator_identity() {
    let mut level=b"\x0a\0\0\x03\0\x08GameType\0\0\0\x01\x08\0\x0dgeneratorName\0\x04flat\x04\0\x0aRandomSeed".to_vec();
    level.extend(i64::MIN.to_be_bytes());
    level.push(0);
    let mut props = Properties::default();
    metadata(&level, &mut props, &false.into()).unwrap();
    assert_eq!(props.minecraft.seed, Some(i64::MIN));
    assert_eq!(props.minecraft.mode, "Creative");
    assert_eq!(props.minecraft.generator, "flat");
}
