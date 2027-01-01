use super::super::{fixture, read_with_resources};
use super::*;
use std::{fs, os::unix::fs::symlink};

fn snapshot(name: &str) -> Inspection {
    super::super::read(
        &mut fixture(name),
        name.rsplit_once('.').unwrap().1,
        &false.into(),
    )
    .unwrap()
}

#[test]
fn all_three_adjustment_formats_retain_their_native_fields() {
    for (name, count) in [("harbor.xmp", 13), ("harbor.cos", 5), ("harbor.aae", 14)] {
        let data = snapshot(name);
        let Visual::Photo(p) = data.report.visual else {
            panic!()
        };
        assert_eq!(data.report.rows.len(), count);
        assert!(!data.report.limited);
        assert!(data.image.is_none());
        assert_eq!(p.original, "Standalone sidecar");
        match name {
            "harbor.xmp" => {
                assert_eq!(p.crop, Some([0.1, 0.15, 0.8, 0.85]));
                assert_eq!(p.comparison["Keywords"], ["Harbor, Twilight"]);
            }
            "harbor.aae" => {
                let crop = p.crop.unwrap();
                assert!((crop[1] - 0.4).abs() < 1e-5);
                assert_eq!(p.comparison["Crop"][0], "10.0%, 40.0% to 70.0%, 90.0%");
            }
            _ => assert_eq!(p.comparison["Temperature"], ["4900"]),
        }
    }
}

#[test]
fn pairs_a_unique_original_and_compares_sidecars_without_following_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let xmp = root.join("cliff.xmp");
    let original = root.join("cliff.PNG");
    let resource = DocumentResources::in_directory(root).unwrap();
    let sidecar = |path: &Path, ext: &str| {
        read_with_resources(
            &mut File::open(path).unwrap(),
            ext,
            &false.into(),
            Some(&resource),
        )
        .unwrap()
    };
    fs::write(&xmp, include_bytes!("../../../tests/fixtures/harbor.xmp")).unwrap();
    image::RgbaImage::new(23, 17).save(&original).unwrap();
    let settings = root.join("CaptureOne/Settings152");
    fs::create_dir_all(&settings).unwrap();
    let cos = settings.join("cliff.PNG.cos");
    fs::write(&cos, include_bytes!("../../../tests/fixtures/harbor.cos")).unwrap();
    let doc = sidecar(&cos, "cos");
    assert_eq!(doc.image.unwrap().width, 23);
    let Visual::Photo(info) = doc.report.visual else {
        panic!()
    };
    assert_eq!(info.comparison["Rating"], ["5", "4"]);
    assert!(sidecar(&xmp, "xmp").image.is_some());
    fs::copy(&original, root.join("cliff.jpg")).unwrap();
    let ambiguous = sidecar(&xmp, "xmp");
    assert!(ambiguous.image.is_none());
    assert!(ambiguous.report.summary.contains("Multiple matching"));
    fs::remove_file(&original).unwrap();
    symlink(root.join("cliff.jpg"), &original).unwrap();
    assert!(sidecar(&cos, "cos").image.is_none());
}

#[test]
fn apple_archives_and_packet_envelopes_remain_bounded() {
    let mut xml = include_bytes!("../../../tests/fixtures/harbor.xmp").to_vec();
    xml.insert(17, 0x1a);
    assert!(parse(&xml, "xmp").is_ok());
    assert!(parse(b"<x/>", "xmp").is_err());
    assert!(parse(b"<Evil/>", "cos").is_err());
    assert!(
        parse(
            br#"<!DOCTYPE a [<!ENTITY x SYSTEM "file:///not-read">]><a>&x;</a>"#,
            "cos"
        )
        .is_err()
    );
    let mut dict = plist::Dictionary::new();
    dict.insert("adjustmentData".into(), plist::Value::Data(vec![9, 5, 2]));
    let mut bytes = Vec::new();
    plist::Value::Dictionary(dict)
        .to_writer_binary(&mut bytes)
        .unwrap();
    let record = parse(&bytes, "aae").unwrap();
    assert!(record.limited && record.rows[0].value.contains("opaque"));
}
