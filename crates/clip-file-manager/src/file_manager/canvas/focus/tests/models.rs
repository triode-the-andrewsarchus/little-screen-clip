//! Drive the Files strip and the two Canvas paths with the same model fixtures.
use super::super::*;

#[test]
fn assembly_avatar_mesh_cloud_and_drawing_render_across_hosts() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../little-clip-core/tests/fixtures/models")
        .canonicalize()
        .unwrap();
    let token = AtomicBool::new(false);
    let directory = files::filesystem::read_directory(&folder, &token).unwrap();
    let root = Arc::new(DocumentResources::in_directory(&folder).unwrap());
    for name in [
        "assembly.3mf",
        "plate.amf",
        "static.vrm",
        "face.ply",
        "cloud.ply",
        "path.dxf",
        "arm.urdf",
        "lab.sdf",
        "walk.bvh",
        "survey.las",
        "survey.laz",
    ] {
        let path = folder.join(name);
        let entry = directory
            .entries
            .iter()
            .find(|entry| entry.path == path)
            .unwrap();
        assert!(entry.is_scene() && cards::accepts(&path), "{name}");
        let image = files::scene_strip::test_first_frame(entry).unwrap();
        assert!(
            image.pixels().any(|p| p != image.get_pixel(0, 0)),
            "empty strip for {name}"
        );
        let Some(cards::Output::Pixels(tile)) =
            cards::load(&mut File::open(&path).unwrap(), name, 120, &token, None)
        else {
            panic!("missing Canvas tile for {name}")
        };
        assert!(
            tile.pixels().iter().any(|p| *p != tile.pixels()[0]),
            "empty tile for {name}"
        );
        let View::Session(session, _held) = open(root.clone(), name, "", vec![], &token).unwrap()
        else {
            panic!("no focus viewer for {name}")
        };
        if name.ends_with(".ply") {
            // PLY starts in the scene loader until the header distinguishes splats.
            assert!(matches!(*session, StudioSession::Scene(_)));
        } else {
            assert!(matches!(*session, StudioSession::Model(_)));
        }
    }
}
