use super::*;
use std::fs::File;

const ARRAY: &[u8] = br#"{"zarr_format":2,"shape":[2,2],"chunks":[2,2],"dtype":"<i2","compressor":null,"fill_value":0,"order":"C","filters":null}"#;

fn card(path: &Path) -> Summary {
    let Some(Preview::Summary(summary)) = load(path, &AtomicBool::new(false)) else {
        panic!("expected a package summary from {}", path.display());
    };
    summary
}

#[test]
fn explicitly_selected_metadata_does_not_cross_into_the_parent_package() {
    let root = tempfile::tempdir().unwrap();
    let dataset = root.path().join(".zarray");
    std::fs::write(&dataset, ARRAY).unwrap();
    std::fs::write(root.path().join(".zattrs"), br#"{"units":"nearby-only"}"#).unwrap();
    let summary = card(&dataset);
    assert_eq!(summary.title, "Zarr v2 array");
    assert_eq!(summary.subtitle, "Metadata only");
    assert!(
        summary
            .rows
            .iter()
            .all(|(_, value)| !value.contains("nearby-only"))
    );
    assert!(
        summary
            .rows
            .iter()
            .any(|(label, value)| label == "Shape" && value == "2 × 2")
    );

    let group = root.path().join(".zgroup");
    std::fs::write(&group, br#"{"zarr_format":2}"#).unwrap();
    assert_eq!(card(&group).title, "Zarr v2 group");
    std::fs::write(&dataset, br#"{"zarr_format":2}"#).unwrap();
    assert!(load(&dataset, &AtomicBool::new(false)).is_none());
    assert!(load(&group, &AtomicBool::new(true)).is_none());
}

#[test]
fn copied_zarr_roots_only_use_their_own_markers() {
    let root = tempfile::tempdir().unwrap();
    let nearby = root.path().join("nearby.zarr");
    let unrelated = root.path().join("unrelated");
    std::fs::create_dir(&nearby).unwrap();
    std::fs::create_dir(&unrelated).unwrap();
    std::fs::write(unrelated.join(".zarray"), ARRAY).unwrap();
    assert!(!candidate(&unrelated));
    assert!(load(&unrelated, &AtomicBool::new(false)).is_none());

    std::os::unix::fs::symlink(unrelated.join(".zarray"), nearby.join(".zarray")).unwrap();
    assert!(load(&nearby, &AtomicBool::new(false)).is_none());
    std::fs::remove_file(nearby.join(".zarray")).unwrap();
    std::fs::write(nearby.join(".zarray"), ARRAY).unwrap();
    std::fs::write(nearby.join("0.0"), [1, 0, 2, 0, 3, 0, 4, 0]).unwrap();
    let Some(Preview::Page(page)) = load(&nearby, &false.into()) else {
        panic!("the copied array should use its heatmap")
    };
    // The cache retains only the four source pixels. The display scales
    // them to the current slot, preserving the array's sharp cell edges.
    assert_eq!((page.thumbnail.width, page.thumbnail.height), (2, 2));
    let pixels = &page.thumbnail.premultiplied_rgba;
    assert_ne!(pixels.first_chunk::<4>(), pixels.last_chunk::<4>());
    let mut slots = little_clip_core::SlotManager::default();
    slots.push_left(little_clip_core::ClipItem::from_directory(nearby));
    let display = crate::ScreenRenderer::fallback(Default::default());
    let screen = display.render_pixmap(&slots).unwrap();
    for cell in [pixels.first_chunk::<4>(), pixels.last_chunk::<4>()] {
        let color = cell.unwrap();
        assert!(
            screen
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|px| *px == color)
                .count()
                >= 10000
        );
    }
}

#[test]
#[ignore = "requires the bundled design worker or isolated Pixelmator reader"]
fn pixelmator_directory_packages_show_the_saved_thumbnail() {
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../clip-file-formats/tests/fixtures");
    let root = tempfile::tempdir().unwrap();
    for (ext, marker, prefix) in [("pxd", "metadata.info", 0), ("pxm", "document/info", 12)] {
        let fixture = File::open(fixtures.join(format!("harbor.{ext}"))).unwrap();
        let mut archive =
            little_clip_core::zip_content::absolute_package_archive(fixture, prefix).unwrap();
        let path = root.path().join(format!("harbor.{ext}"));
        for name in [
            marker,
            "QuickLook/Preview.tiff",
            "QuickLook/Thumbnail.webp",
            "QuickLook/Thumbnail.png",
        ] {
            if let Ok(bytes) = little_clip_core::zip_content::entry(&mut archive, name, 16 << 20) {
                let target = path.join(name);
                std::fs::create_dir_all(target.parent().unwrap()).unwrap();
                std::fs::write(target, bytes).unwrap();
            }
        }
        assert!(candidate(&path));
        assert!(
            matches!(load(&path, &AtomicBool::new(false)), Some(Preview::Page(_))),
            "{ext}"
        );
    }
}

#[test]
fn regular_folders_only_show_visible_direct_names_and_mark_partial_lists() {
    use little_clip_core::ClipItem;
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    std::fs::create_dir(path.join("subfolder")).unwrap();
    std::fs::write(path.join("subfolder/private"), "secret").unwrap();
    std::fs::write(path.join(".hidden"), "secret").unwrap();
    std::fs::write(path.join("alpha"), "secret").unwrap();
    std::os::unix::fs::symlink("/dev/random", path.join("link")).unwrap();
    let item = ClipItem::from_directory(path.to_owned());
    let renderer = crate::ScreenRenderer::fallback(Default::default());
    let preview = renderer.file_preview(&item).unwrap();
    let Preview::Summary(card) = preview.as_ref() else {
        panic!("missing listing")
    };
    assert_eq!(card.subtitle, "3 visible");
    assert_eq!(
        card.rows,
        [
            ("Folder".into(), "subfolder".into()),
            ("File".into(), "alpha".into()),
            ("Link".into(), "link".into())
        ]
    );
    assert!(!renderer.cached_minecraft_map_for_file(path));
    for index in 0..130 {
        std::fs::write(path.join(index.to_string()), []).unwrap();
    }
    assert!(
        matches!(renderer.file_preview(&item).as_deref(), Some(Preview::Summary(c))
        if c.rows.len() == 6 && c.subtitle.ends_with("in first 128"))
    );
    assert!(folder(Path::new("/proc")).is_none());
}

#[test]
fn ros2_directory_previews_require_a_real_recording() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    std::fs::write(path.join("metadata.yaml"),"rosbag2_bagfile_information:\n  storage_identifier: mcap\n  relative_file_paths: [segment.mcap]\n").unwrap();
    assert!(recording(path).is_none());
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../clip-file-formats/tests/fixtures/rover.mcap"),
        path.join("segment.mcap"),
    )
    .unwrap();
    assert!(matches!(recording(path), Some(Preview::Page(_))));
}
