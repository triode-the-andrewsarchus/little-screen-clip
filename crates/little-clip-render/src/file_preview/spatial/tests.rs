use super::*;
use little_clip_core::ClipItem;
use std::fs;

fn card(path: &Path) -> Summary {
    let Some(Preview::Summary(summary)) = load(path, &AtomicBool::new(false)) else {
        panic!("expected a spatial summary for {}", path.display());
    };
    summary
}

#[test]
fn copies_named_colmap_components_with_the_existing_calibration_and_point_reader() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../little-clip-core/tests/fixtures/models/colmap");
    for name in ["cameras.txt", "images.txt", "points3D.txt"] {
        let path = fixtures.join(name);
        assert!(candidate(&path));
        let summary = card(&path);
        assert_eq!(summary.title, "COLMAP");
        assert!(summary.rows.iter().any(|(key, value)| {
            key == "Reconstruction" && value.starts_with("1 cameras · 9 images · ")
        }));
        assert!(
            summary
                .rows
                .iter()
                .any(|(key, value)| { key == "Intrinsics" && value.contains("PINHOLE") })
        );
        assert_eq!(summary.companions.len(), 2);
        assert!(
            summary
                .companions
                .iter()
                .all(|(_, source)| source.is_some())
        );
    }
}

#[test]
fn a_new_or_changed_sibling_refreshes_the_existing_clipboard_item() {
    let root = tempfile::tempdir().unwrap();
    let points = root.path().join("points3D.txt");
    fs::write(&points, "1 1 2 3 255 0 0 0.25\n").unwrap();
    let renderer = crate::ScreenRenderer::new(Default::default()).unwrap();
    let item = ClipItem::from_files(vec![points]);
    let cameras = root.path().join("cameras.txt");
    for (lens, width) in [("", ""), ("PINHOLE", "1920"), ("PINHOLE", "2560")] {
        if !lens.is_empty() {
            fs::write(
                &cameras,
                format!("1 {lens} {width} 1080 1300 1300 960 540\n"),
            )
            .unwrap();
        }
        let preview = renderer.file_preview(&item).unwrap();
        let Preview::Summary(data) = preview.as_ref() else {
            panic!("expected a cached COLMAP summary");
        };
        if width.is_empty() {
            assert!(!data.rows.iter().any(|(label, _)| label == "Intrinsics"));
        } else {
            assert!(
                data.rows
                    .iter()
                    .any(|(label, value)| label == "Intrinsics" && value.contains(width))
            );
        }
    }
}

#[test]
fn unrelated_images_text_keeps_its_normal_preview() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("images.txt");
    fs::write(&path, "Gift shop photographs\nNorth quay aerials\n").unwrap();
    assert!(candidate(&path));
    assert!(load(&path, &AtomicBool::new(false)).is_none());
    let renderer = crate::ScreenRenderer::new(Default::default()).unwrap();
    let item = ClipItem::from_files(vec![path]);
    assert!(matches!(
        renderer.file_preview(&item).as_deref(),
        Some(Preview::Text { contents, .. }) if contents.contains("North quay aerials")
    ));
}

#[test]
fn binary_calibration_keeps_other_file_kinds_and_non_matching_siblings_separate() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("cameras.bin");
    let mut bytes = 1_u64.to_le_bytes().to_vec();
    bytes.extend(3_u32.to_le_bytes()); // camera ID
    bytes.extend(1_i32.to_le_bytes()); // PINHOLE
    for value in [1280_u64, 720] {
        bytes.extend(value.to_le_bytes());
    }
    for value in [600_f64, 600., 640., 360.] {
        bytes.extend(value.to_le_bytes());
    }
    fs::write(&path, bytes).unwrap();
    fs::write(
        root.path().join("images.txt"),
        "Unrelated names are not part of a binary reconstruction",
    )
    .unwrap();
    let data = card(&path);
    assert_eq!(data.title, "COLMAP");
    assert!(
        data.rows
            .iter()
            .any(|(_, value)| value.contains("1280 × 720"))
    );
    assert!(data.companions.iter().all(|(name, source)| {
        name.extension().is_some_and(|ext| ext == "bin") && source.is_none()
    }));
    fs::write(&path, b"arbitrary binary").unwrap();
    assert!(load(&path, &AtomicBool::new(false)).is_none());
}

#[test]
fn materials_list_diffuse_color_and_opacity_without_opening_texture_references() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("harbor.mtl");
    fs::write(
        &path,
        "newmtl Sea glass\nKd 0.1 0.5 1.0\nd 0.75\nmap_Kd ../outside.png\nnewmtl Sand\nKd 1.0 0.75 0.1\n",
    )
    .unwrap();
    let summary = card(&path);
    assert_eq!(
        summary.rows[0],
        ("Sea glass".into(), "#1A80FF · 75% opacity".into())
    );
    assert_eq!(summary.rows[1].0, "Sand");
    assert!(summary.companions.is_empty());
    assert!(load(&path, &AtomicBool::new(true)).is_none());
}
