use super::super::{Model3d, ModelFormat, Vec3};
use super::*;
use std::{fs, path::PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/models")
        .join(name)
}

#[test]
fn e57_samples_each_transformed_scan_with_rgb_and_intensity() {
    let data = fs::read(fixture("atrium.e57")).unwrap();
    let model = Model3d::load_bytes(&data, "e57", "Hall".into()).unwrap();
    let mut cloud = model.details.cloud.unwrap();
    assert_eq!(model.format, ModelFormat::E57);
    assert!(cloud.has_rgb && cloud.has_intensity && !cloud.has_classification);
    assert_eq!(cloud.stations.len(), 2);
    let right = cloud.stations[1].marks.start;
    let marks = &model.details.marks;
    assert_eq!(marks[right].start - marks[0].start, Vec3::new(4., 0., 0.));
    assert_eq!(marks[0].color, Some([255, 200, 100]));
    assert!(cloud.stations[0].info.contains("Synthetic lidar"));
    assert_eq!(cloud.channels(None), (true, true));
    cloud.stations[1].has_rgb = false;
    cloud.stations[0].has_intensity = false;
    assert_eq!(cloud.channels(None), (false, false));
    assert_eq!(cloud.channels(Some(0)), (true, false));
    assert_eq!(cloud.channels(Some(1)), (false, true));
    assert!(scans(io::Cursor::new(&data), true, &AtomicBool::new(true)).is_err());
    let mut corrupt = data;
    corrupt[2048] ^= 0x80;
    assert!(Model3d::load_bytes(&corrupt, "e57", "Bad CRC".into()).is_err());
}

#[test]
fn colmap_opens_every_component_as_the_same_reconstruction() {
    for file in ["images.txt", "cameras.txt", "points3D.txt"] {
        let path = fixture("colmap").join(file);
        assert!(recognize_colmap(&path));
        let model = Model3d::load_file(path).unwrap();
        assert_eq!(model.format, ModelFormat::Colmap);
        let cloud = model.details.cloud.unwrap();
        assert_eq!(cloud.stations.len(), 9);
        assert_eq!(cloud.count, 1680);
        assert_eq!(cloud.sample_count(), 1680);
        assert_eq!(model.details.marks.len(), 1680 + 9 * 8);
        assert!(cloud.stations[0].info.contains("1366 × 768"));
        assert_eq!(model.details.marks[0].color, Some([255, 184, 65]));
        assert!(model.details.marks.last().unwrap().end.is_some());
    }
}

#[test]
fn colmap_binary_tracks_and_poses_are_decoded_and_observation_lengths_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str| dir.path().join(name);
    let mut cameras = 1u64.to_le_bytes().to_vec();
    cameras.extend(3u32.to_le_bytes());
    cameras.extend(1i32.to_le_bytes());
    for v in [1280u64, 720] {
        cameras.extend(v.to_le_bytes());
    }
    for v in [600f64, 600., 640., 360.] {
        cameras.extend(v.to_le_bytes());
    }
    fs::write(file("cameras.bin"), cameras).unwrap();
    let mut images = 1u64.to_le_bytes().to_vec();
    images.extend(8u32.to_le_bytes());
    for v in [1f64, 0., 0., 0., 1., 2., 3.] {
        images.extend(v.to_le_bytes());
    }
    images.extend(3u32.to_le_bytes());
    images.extend(b"../outside.jpg\0");
    images.extend(1u64.to_le_bytes());
    images.extend([0u8; 24]);
    fs::write(file("images.bin"), images).unwrap();
    let mut points = 1u64.to_le_bytes().to_vec();
    points.extend(1000u64.to_le_bytes());
    points.extend([0u8; 24]);
    points.extend([4, 117, 202]);
    points.extend(0.44f64.to_le_bytes());
    points.extend(1u64.to_le_bytes());
    points.extend([0u8; 8]);
    fs::write(file("points3D.bin"), &points).unwrap();
    for name in ["cameras.bin", "images.bin", "points3D.bin"] {
        let path = file(name);
        assert!(recognize_colmap(&path), "{name}");
        let model = Model3d::load_file(path).unwrap();
        assert_eq!(model.details.marks[0].color, Some([4, 117, 202]));
        assert_eq!(model.details.marks[1].start, Vec3::new(-1., -2., -3.));
        assert!(
            model.details.cloud.unwrap().stations[0]
                .info
                .contains("PINHOLE")
        );
    }
    points.pop();
    fs::write(file("points3D.bin"), points).unwrap();
    assert!(!recognize_colmap(&file("points3D.bin")));
    assert!(Model3d::load_file(file("points3D.bin")).is_err());
}

#[test]
fn colmap_generic_names_keep_normal_text_or_binary_routing() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("images.txt"), "1 descriptions and dates").unwrap();
    fs::write(dir.path().join("cameras.bin"), [0; 4096]).unwrap();
    let entries =
        crate::file_inventory::read_directory(dir.path(), &AtomicBool::new(false)).unwrap();
    assert!(entries.entries.iter().all(|entry| !entry.is_scene()));
}

#[test]
fn colmap_reloading_one_file_invalidates_the_whole_strip_set() {
    let dir = tempfile::tempdir().unwrap();
    let cameras = dir.path().join("cameras.txt");
    let points = dir.path().join("points3D.txt");
    fs::copy(fixture("colmap/cameras.txt"), &cameras).unwrap();
    fs::copy(fixture("colmap/points3D.txt"), &points).unwrap();
    let snapshot = || {
        crate::file_inventory::read_directory(dir.path(), &AtomicBool::new(false))
            .unwrap()
            .entries
            .into_iter()
            .find(|e| e.path == cameras)
            .unwrap()
    };
    let before = snapshot();
    assert!(before.is_scene());
    fs::write(&points, b"2 0 0 0 0 0 0 0.1\n").unwrap();
    let after = snapshot();
    assert_eq!(before.revision, after.revision);
    assert_ne!(before.scene_revision(), after.scene_revision());
}

#[test]
fn fixed_chunks_have_disjoint_aligned_samples() {
    for (count, budget) in [
        (249_999, 240_000),
        (250_001, 240_000),
        (100_000_001, 32_000),
        (500_000, 12_000),
    ] {
        let runs = sample_windows(count, budget, 32, 50_000).collect::<Vec<_>>();
        assert!(runs.iter().all(|r| r.start % 50_000 == 0 && r.end <= count));
        assert!(runs.windows(2).all(|r| r[0].end <= r[1].start));
        assert_eq!(runs.iter().map(|r| r.end - r.start).sum::<u64>(), budget);
        if count < 300_000 {
            assert_eq!(runs.last().unwrap().end, count);
        }
    }
}
