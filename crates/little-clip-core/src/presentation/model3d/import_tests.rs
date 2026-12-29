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
    for (label, value) in [
        ("Saved estimate (s)", "532"),
        ("Layer height (mm)", "0.2"),
        ("Nozzle (°C)", "210, 215"),
        ("Infill", "15%"),
    ] {
        assert!(
            m.details
                .properties
                .iter()
                .any(|(k, v)| k == label && v == value)
        );
    }
}

#[test]
fn prusa_profile_is_limited_to_known_print_settings() {
    let bytes=package(&[
        ("3D/3dmodel.model",b"<model/>"),
        ("Metadata/Slic3r_PE.config",b"; printer_model = MK4\n; temperature = 215\n; printer_password = private\n; start_gcode = G28"),
    ]);
    let mut archive = crate::zip_content::archive(&bytes).unwrap();
    let mut details = super::Details::default();
    super::printing::slicer(&mut archive, &mut details);
    assert_eq!(
        details.properties,
        [
            ("Printer".into(), "MK4".into()),
            ("Nozzle (°C)".into(), "215".into())
        ]
    );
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

#[test]
fn survey_coordinate_precision_and_attributes_survive_laszip() {
    use super::CloudColor::*;
    let raw = fixture!("survey.las");
    let zipped = fixture!("survey.laz");
    let plain = load("las", raw).unwrap();
    let compressed = load("laz", zipped).unwrap();
    let cloud = compressed.details.cloud.as_ref().unwrap();
    assert!(cloud.has_rgb);
    assert_eq!(cloud.count, 1140);
    assert_eq!(plain.details.marks.len(), 1140);
    assert_eq!(plain.size, compressed.size);
    assert_eq!(plain.details.marks[0].start, Vec3::new(0., 0., 0.));
    for (index, mark) in compressed.details.marks.iter().enumerate() {
        let original = plain.details.marks[index];
        assert_eq!(mark.start, original.start);
        assert_eq!(mark.color, original.color);
        assert_eq!(mark.color, Some(cloud.color(Source, index, mark.start.z)));
    }
    assert_ne!(
        cloud.color(Elevation, 0, 0.),
        cloud.color(Classification, 0, 0.)
    );
    let [r, g, b] = cloud.color(Intensity, 0, 0.);
    assert!(r == g && g == b);
    assert!(load("las", &raw[..raw.len() - 1]).is_err());
    assert!(load("laz", &zipped[..236]).is_err());
    // Even tiny compressed files must not request an enormous chunk table.
    let mut malformed = zipped.to_vec();
    let start = u32::from_le_bytes(malformed[96..100].try_into().unwrap()) as usize;
    let table = u64::from_le_bytes(malformed[start..start + 8].try_into().unwrap()) as usize;
    malformed[table + 4..table + 8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(load("laz", &malformed).is_err());
}

#[test]
fn sparse_survey_uses_a_bounded_sample_across_the_source() {
    let mut header = fixture!("survey.las")[..227].to_vec();
    let count = 15_000_000u32;
    header[107..111].copy_from_slice(&count.to_le_bytes());
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(&header).unwrap();
    file.set_len(227 + u64::from(count) * 26).unwrap();
    use std::os::unix::fs::FileExt;
    file.write_all_at(&100i32.to_le_bytes(), 227 + (u64::from(count) / 2) * 26)
        .unwrap();
    let model = Model3d::load_spatial_input(
        std::path::Path::new("sparse.las"),
        &mut file,
        true,
        &false.into(),
        |_| None,
    )
    .unwrap();
    assert!(model.size.x > 0.);
    assert!(model.details.marks.len() <= 32000);
    assert_eq!(model.details.cloud.unwrap().count, u64::from(count));
}

#[test]
fn bvh_poses_follow_channel_order_and_parent_transforms() {
    let motion = load("bvh", fixture!("walk.bvh")).unwrap();
    let rig = motion.details.rig.unwrap();
    assert_eq!(rig.frames, 32);
    assert!((rig.fps - 24.).abs() < 0.01);
    assert_eq!(rig.channels(0, 0).count(), 6);
    assert_ne!(
        rig.pose(0, &[], false, false, None).positions,
        rig.pose(5, &[], false, false, None).positions
    );
    let tiny=b"HIERARCHY ROOT A { OFFSET 0 0 0 CHANNELS 2 Zrotation Xposition End Site { OFFSET 1 0 0 } } MOTION Frames: 1 Frame Time: 0.1 90 2";
    let motion = load("bvh", tiny).unwrap();
    let pose = motion.details.rig.unwrap().pose(0, &[], false, false, None);
    assert!((pose.positions[1].y - 3.).abs() < 1e-5);
    assert!(load("bvh", &tiny[..tiny.len() - 2]).is_err());
}

#[test]
fn robot_display_layers_and_joint_limits_affect_descendants() {
    let arm = load("urdf", fixture!("arm.urdf")).unwrap();
    assert_eq!(arm.summary(), "3 links");
    let rig = arm.details.rig.unwrap();
    assert_eq!(rig.joints.len(), 3);
    assert!(rig.visual && rig.collision);
    let bones = rig.pose(0, &[], false, false, None);
    let visual = rig.pose(0, &[], true, false, None);
    let collision = rig.pose(0, &[], false, true, None);
    assert!(visual.marks.len() > bones.marks.len() && collision.marks.len() > bones.marks.len());
    assert!((bones.positions[2].z - 0.81).abs() < 1e-5);
    let moved = rig.pose(0, &[0., 9.], true, false, Some(1));
    assert!((moved.positions[2].x - 0.72).abs() < 0.001);

    let lift = load("sdf", fixture!("lab.sdf")).unwrap();
    assert_eq!(lift.summary(), "2 links");
    let rig = lift.details.rig.unwrap();
    assert!(rig.joints[1].linear);
    let p = rig.pose(0, &[0., 1.], true, false, None).positions[1];
    assert_eq!(p, Vec3::new(2., 0., 1.));
}

#[test]
fn robot_rejects_cycles_and_never_opens_remote_or_escaping_mesh_names() {
    let cycle=br#"<robot><link name="a"/><link name="b"/><joint name="1" type="fixed"><parent link="a"/><child link="b"/></joint><joint name="2" type="fixed"><parent link="b"/><child link="a"/></joint></robot>"#;
    assert!(load("urdf", cycle).is_err());
    for path in [
        "../part.stl",
        "/root.stl",
        "https://host/part.stl",
        "package://package/part.stl",
    ] {
        let src = format!(
            r#"<robot><link name="a"><visual><geometry><mesh filename="{path}"/></geometry></visual></link></robot>"#
        );
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(src.as_bytes()).unwrap();
        Model3d::load_spatial_input(
            std::path::Path::new("arm.urdf"),
            &mut file,
            true,
            &false.into(),
            |_| panic!("unconfined read"),
        )
        .unwrap();
    }
}

#[test]
fn robot_mesh_reads_relative_to_the_held_directory_and_reports_escaped_symlinks() {
    let dir = tempfile::tempdir().unwrap();
    let private = dir.path().join("robot");
    std::fs::create_dir(&private).unwrap();
    let path = private.join("robot.urdf");
    let part = private.join("shape.ply");
    std::fs::write(&path,br#"<robot><link name="body"><visual><geometry><mesh filename="shape.ply" scale="2 1 1"/></geometry></visual></link></robot>"#).unwrap();
    std::fs::write(&part, fixture!("face.ply")).unwrap();
    let model = Model3d::load_file(&path).unwrap();
    assert!(model.details.rig.unwrap().visual);
    let outside = dir.path().join("outside.ply");
    std::fs::rename(&part, &outside).unwrap();
    std::os::unix::fs::symlink(outside, part).unwrap();
    let model = Model3d::load_file(&path).unwrap();
    assert!(!model.details.rig.unwrap().visual);
    assert!(
        model
            .details
            .properties
            .iter()
            .any(|(k, _)| k.contains("Missing"))
    );
}

#[test]
fn las14_extended_counts_projection_and_sample_time() {
    let mut header = fixture!("survey.las")[..227].to_vec();
    header.resize(375, 0);
    header[25] = 4;
    header[94..96].copy_from_slice(&375u16.to_le_bytes());
    let start = 375 + 54 + 16;
    header[96..100].copy_from_slice(&(start as u32).to_le_bytes());
    header[100] = 1;
    header[104] = 6;
    header[105..107].copy_from_slice(&30u16.to_le_bytes());
    header[107..131].fill(0);
    header[247] = 1;
    header[255] = 1;
    let mut vlr = [0; 54];
    vlr[2..17].copy_from_slice(b"LASF_Projection");
    vlr[18..20].copy_from_slice(&34735u16.to_le_bytes());
    vlr[20] = 16;
    header.extend(vlr);
    for v in [1u16, 1, 0, 1, 3072, 0, 1, 32613] {
        header.extend(v.to_le_bytes());
    }
    header.resize(start + 22, 0);
    header.extend(12.25f64.to_le_bytes());
    let model = load("las", &header).unwrap();
    let properties = &model.details.properties;
    assert_eq!(model.details.cloud.unwrap().count, 1);
    for value in ["EPSG:32613", "12.250000", "1 → 1"] {
        assert!(properties.iter().any(|(_, v)| v.contains(value)), "{value}");
    }
}
