use super::*;
use crate::inspection::Visual;
use std::{io::Write, sync::atomic::AtomicBool};

const SOURCE: &[u8] = include_bytes!("../../../../tests/fixtures/valve/atrium.bsp");
const GOLD: &[u8] = include_bytes!("../../../../tests/fixtures/valve/courtyard.bsp");
const VMF: &[u8] = include_bytes!("../../../../tests/fixtures/valve/atrium.vmf");

fn load(data: &[u8], ext: &str) -> Result<crate::inspection::Report, String> {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(data).unwrap();
    std::io::Seek::rewind(&mut file).unwrap();
    super::super::read(&mut file, ext, &AtomicBool::new(false)).map(|d| d.report)
}

#[test]
fn hammer_planes_and_both_compiled_directories_match() {
    for (ext, data, label) in [
        ("bsp", SOURCE, "Source v20"),
        ("bsp", GOLD, "GoldSrc v30"),
        ("vmf", VMF, "Hammer 400"),
    ] {
        let report = load(data, ext).unwrap();
        assert!(report.summary.contains(label));
        assert!(
            report
                .rows
                .iter()
                .any(|r| r.name == "light" && r.detail.contains("240 144 244"))
        );
        let Visual::Levels(levels) = report.visual else {
            panic!()
        };
        let map = &levels.maps[0];
        assert_eq!(map.min, [0., 0.]);
        assert_eq!(map.max, [480., 288.]);
        assert_eq!(map.edges.len(), 80);
        if ext == "vmf" {
            assert!(
                report
                    .summary
                    .contains("10 brushes (10 world) · 1 visgroups")
            );
        } else {
            assert!(report.summary.contains("Courtyard"));
        }
    }
}

#[test]
fn invalid_lump_ranges_and_vertex_indices_are_rejected() {
    let mut bad = SOURCE.to_vec();
    bad[8..12].fill(255);
    assert!(load(&bad, "bsp").is_err());
    let mut bad = GOLD.to_vec();
    let end = bad.len();
    bad[end - 2..].fill(255);
    assert!(load(&bad, "bsp").is_err());
    assert!(load(&SOURCE[..100], "bsp").is_err());
}

#[test]
fn key_values_respect_quoted_paths_and_reject_bad_nesting() {
    assert_eq!(
        tokens(
            r#"// heading
    LightmappedGeneric { "$basetexture" "walls//stone" }"#
        )
        .unwrap(),
        [
            "LightmappedGeneric",
            "{",
            "$basetexture",
            "walls//stone",
            "}"
        ]
    );
    assert!(sections(&"world {".repeat(80)).is_err());
    assert!(sections("world { \"foo\" \"").is_err());
    assert!(sections("}").is_err());
}

#[test]
fn distinct_collision_representations_and_light_lumps() {
    fn append(data: &mut Vec<u8>, index: usize, bytes: &[u8]) {
        let at = if data.starts_with(b"VBSP") {
            8 + 16 * index
        } else {
            4 + 8 * index
        };
        let len = data.len() as u32;
        data[at..at + 4].copy_from_slice(&len.to_le_bytes());
        data[at + 4..at + 8].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
        data.extend(bytes);
    }
    let mut gold = GOLD.to_vec();
    let mut model = [0u8; 64];
    model[48..52].copy_from_slice(&(-1i32).to_le_bytes());
    append(&mut gold, 9, &[0; 8]);
    append(&mut gold, 14, &model);
    let mut source = SOURCE.to_vec();
    append(&mut source, 53, &[0; 4]);
    append(&mut source, 18, &[0; 36]);
    let mut physics = vec![0; 36];
    physics[4] = 4;
    physics[12] = 1;
    physics[20..24].copy_from_slice(&(-1i32).to_le_bytes());
    append(&mut source, 29, &physics);
    for (data, hulls, solids, lit, brushes) in [
        (gold, Some(2), None, false, None),
        (source, None, Some(1), true, Some(3)),
    ] {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&data).unwrap();
        std::io::Seek::rewind(&mut file).unwrap();
        let map = inventory(&mut file, "bsp", &false.into()).unwrap().map;
        assert_eq!(
            (map.hulls, map.solids, map.baked, map.brushes),
            (hulls, solids, Some(lit), brushes)
        );
    }
}
