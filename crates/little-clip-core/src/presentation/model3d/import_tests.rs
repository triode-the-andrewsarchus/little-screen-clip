use super::{Model3d, ModelFormat, Vec3};
use std::io::{Cursor, Write};

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/models/",
            $name
        ))
    };
}

fn package(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for &(name, body) in files {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(body).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn load(ext: &str, bytes: &[u8]) -> Result<Model3d, String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(format!("sample.{ext}"));
    std::fs::write(&path, bytes).unwrap();
    Model3d::load_file(path)
}

#[test]
fn manufacturing_package_resolves_component_part_units_and_plate_metadata() {
    // Synthetic multi-part build of one red triangle with a saved plate image.
    let m = load("3MF", fixture!("assembly.3mf")).unwrap();
    assert_eq!(m.format, ModelFormat::ThreeMf);
    assert_eq!(m.min_bounds, Vec3::new(-40., 30., 40.));
    assert_eq!(m.max_bounds, Vec3::new(-30., 40., 40.));
    assert_eq!(m.triangles[0].color, Some([1., 0., 0., 1.]));
    assert_eq!(m.details.plates.len(), 1);
    assert!(m.details.properties.iter().any(|(_, v)| v == "9.2"));
}

#[test]
fn cyclic_or_missing_3mf_component_fails_closed() {
    for reference in ["1", "2"] {
        let src = format!(
            r#"<model><resources><object id="1"><components><component objectid="{reference}"/></components></object></resources><build><item objectid="1"/></build></model>"#
        );
        assert!(load("3mf", &package(&[("3D/3dmodel.model", src.as_bytes())])).is_err());
    }
}

#[test]
fn amf_defaults_to_mm_and_accepts_a_zip_member() {
    let src = fixture!("plate.amf");
    for bytes in [src.as_slice(), &package(&[("part.amf", src)])] {
        let model = load("amf", bytes).unwrap();
        assert_eq!(model.size, Vec3::new(5., 2., 0.));
        assert_eq!(model.triangles[0].color, Some([0., 1., 0., 1.]));
    }
}

#[test]
fn vrm_reads_embedded_rest_mesh_and_metadata() {
    let mesh = load("vrm", fixture!("static.vrm")).unwrap();
    assert_eq!(mesh.center, Vec3::new(2.5, 3.5, 4.));
    assert!(
        mesh.details
            .properties
            .iter()
            .any(|(k, v)| k == "Avatar" && v == "Panel")
    );
    assert!(load("vrm", b"glTF").is_err());
    for (key, bad) in [
        ("\"count\":3", b'0'),
        ("\"POSITION\":0", b'9'),
        ("\"componentType\":5126", b'3'),
    ] {
        let mut bytes = fixture!("static.vrm").to_vec();
        let pos = bytes
            .windows(key.len())
            .position(|s| s == key.as_bytes())
            .unwrap();
        bytes[pos + key.len() - 1] = bad;
        assert!(load("vrm", &bytes).is_err(), "{key}");
    }
}

#[test]
fn ordinary_ply_faces_validate_indices_and_keep_rgb() {
    let src = fixture!("face.ply");
    let mesh = load("ply", src).unwrap();
    assert_eq!(mesh.triangles.len(), 2);
    assert_eq!(mesh.triangles[0].color, Some([1., 0., 0., 1.]));
    let mut invalid = src.to_vec();
    invalid[src.len() - 2] = b'5';
    assert!(load("ply", &invalid).is_err());
}
#[test]
fn binary_ply_points_preserve_both_byte_orders() {
    for (order, pack) in [
        ("big", f32::to_be_bytes as fn(f32) -> [u8; 4]),
        ("little", f32::to_le_bytes),
    ] {
        let mut bytes=format!("ply\nformat binary_{order}_endian 1.0\nelement vertex 2\nproperty float x\nproperty float y\nproperty float z\nend_header\n").into_bytes();
        bytes.extend([0., 1., 2., 5., 4., 3.].into_iter().flat_map(pack));
        let cloud = load("ply", &bytes).unwrap();
        assert_eq!(cloud.size, Vec3::new(5., 3., 1.));
        assert_eq!(cloud.details.marks.len(), 2);
        assert!(cloud.triangles.is_empty());
    }
}
#[test]
fn dxf_draws_explicit_lines_closed_polylines_faces_and_arcs() {
    let src = fixture!("path.dxf");
    let mesh = load("DXF", src).unwrap();
    assert_eq!(mesh.format, ModelFormat::Dxf);
    assert_eq!(mesh.triangles.len(), 1);
    assert_eq!(mesh.details.marks.len(), 76);
    assert!(mesh.details.marks[4].color.is_some());
    assert_eq!(mesh.size, Vec3::new(9., 5., 0.));
    assert!(load("dxf", b"AutoCAD Binary DXF\0").is_err());
}

#[test]
fn cad_checks_headers_before_invoking_helpers() {
    assert!(
        load("step", b"solid\nendsolid")
            .unwrap_err()
            .contains("STEP")
    );
    assert!(load("igs", b"ISO-10303-21;").unwrap_err().contains("IGES"));
}

#[test]
#[ignore = "Requires Open CASCADE DRAW, bubblewrap and unprivileged user namespaces"]
fn isolated_cad_import_recovers_dimensions_and_faces() {
    // Generated in DRAWEXE 7.9 using box b 25 15 4, stepwrite a b box.step
    // and igeswrite b box.igs. Author and timestamps have been normalized.
    let bytes = fixture!("box-cad.zip");
    let mut archive = crate::zip_content::archive(bytes).unwrap();
    for (member, ext, format) in [
        ("box.step", "stp", ModelFormat::Step),
        ("box.igs", "iges", ModelFormat::Iges),
    ] {
        let data = crate::zip_content::entry(&mut archive, member, 32 << 10).unwrap();
        let mesh = load(ext, &data).unwrap();
        assert_eq!(mesh.triangles.len(), 12);
        assert_eq!(mesh.format, format);
        assert_eq!(mesh.size, Vec3::new(25., 15., 4.));
    }
}
