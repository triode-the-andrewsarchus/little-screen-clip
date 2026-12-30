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
