use super::*;
use little_clip_core::ClipItem;
use std::{fs, path::PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../clip-file-formats/tests/fixtures")
        .join(name)
}

#[test]
fn display_uses_positive_signatures_and_preserves_plain_text_fallbacks() {
    let dir = tempfile::tempdir().unwrap();
    let renderer = crate::ScreenRenderer::fallback(Default::default());
    for (name, text) in [
        ("ordinary.json", r#"{"name":"Test","value":42}"#),
        ("plain.xml", "<root><name>Hello</name></root>"),
        ("program.scala", "object Main extends App { println(42) }"),
    ] {
        let path = dir.path().join(name);
        fs::write(&path, text).unwrap();
        assert!(candidate(&path));
        assert!(load(&path, &false.into()).is_none(), "{name}");
        let item = ClipItem::from_files(vec![path]);
        assert!(
            matches!(
                renderer.file_preview(&item).as_deref(),
                Some(Preview::Text { .. })
            ),
            "{name}"
        );
    }
    for (name, data) in [
        ("gray.pgm", b"P5\n1 1\n255\n\x80".as_slice()),
        ("ordinary.img", b"just data"),
        ("master.key", b"unrelated key file"),
        ("junk.dts", b"ordinary text"),
        ("solid.prt", b"arbitrary part"),
    ] {
        let path = dir.path().join(name);
        fs::write(&path, data).unwrap();
        assert!(load(&path, &false.into()).is_none(), "{name}");
    }
}

#[test]
fn geographic_grids_and_volume_posters_reach_the_display() {
    let renderer = crate::ScreenRenderer::fallback(Default::default());
    for name in ["ridge.tif", "ridge.asc", "phantom.nii.gz", "phantom.nrrd"] {
        let item = ClipItem::from_files(vec![fixture(name)]);
        assert!(
            matches!(
                renderer.file_preview(&item).as_deref(),
                Some(Preview::Page(_))
            ),
            "{name}"
        );
    }
}

#[test]
fn scientific_maps_and_textures_retain_only_pixels_that_fit() {
    for name in [
        "tide.nc",
        "pennant.lbrn",
        "tile.lbrn2",
        "rover.bag",
        "rover.mcap",
        "phantom.nii.gz",
        "phantom.nrrd",
        "ridge.tif",
        "ridge.asc",
        "surface.npy",
        "surface.npz",
        "tide.mat",
        "breeze.grib",
        "breeze.grib2",
        "survey.ktx",
        "harbor.vtf",
    ] {
        let path = fixture(name);
        assert!(candidate(&path), "{name}");
        let Some(Preview::Page(page)) = load(&path, &false.into()) else {
            panic!("no thumbnail for {name}")
        };
        let image = &page.thumbnail;
        assert!((1..=320).contains(&image.width) && (1..=192).contains(&image.height));
        assert_eq!(
            image.premultiplied_rgba.len(),
            (image.width * image.height * 4) as usize
        );
        assert!(
            image
                .premultiplied_rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] > 0),
            "{name}"
        );
        assert!(load(&path, &true.into()).is_none());
    }
}

#[test]
fn copied_metadata_uses_actual_records_and_bounds_the_number_of_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.ris");
    fs::write(
        &path,
        "TY  - JOUR\nTI  - Coastal Survey\nAU  - Yang, Janet\nPY  - 2017\nER  - \n",
    )
    .unwrap();
    let renderer = crate::ScreenRenderer::fallback(Default::default());
    let item = ClipItem::from_text(path.to_str().unwrap());
    let card = renderer.file_preview(&item).unwrap();
    let Preview::Summary(summary) = &*card else {
        panic!("no bibliography")
    };
    assert!(
        summary
            .rows
            .iter()
            .any(|(k, v)| k.contains("Coastal Survey") || v.contains("Coastal Survey"))
    );
    let path = dir.path().join("shaders.godot");
    fs::write(&path,"config_version=5\n[application]\nconfig/name=\"An island\"\nrun/main_scene=\"res://unavailable.tscn\"\n").unwrap();
    let Some(Preview::Summary(summary)) = load(&path, &false.into()) else {
        panic!("no project")
    };
    assert!((1..=6).contains(&summary.rows.len()));
    assert!(
        summary
            .rows
            .iter()
            .any(|(k, v)| k.contains("An island") || v.contains("An island"))
    );
}

#[test]
fn selected_wave_and_patch_card_are_bounded() {
    let Some(Preview::Summary(wave)) = load(&fixture("tide.wt"), &false.into()) else {
        panic!("expected wavetable")
    };
    assert!((1..=160).contains(&wave.bars.len()));
    for name in [
        "harbor.maxpat",
        "harbor.blocks",
        "harbor-node-red.json",
        "harbor-n8n.json",
    ] {
        let Some(Preview::Summary(card)) = load(&fixture(name), &false.into()) else {
            panic!("no graph {name}")
        };
        assert!(
            !card.title.is_empty() && (1..=6).contains(&card.rows.len()),
            "{name}"
        );
    }
}

#[test]
fn artwork_probe_reaches_the_reader_and_programs_bypass_image_collection() {
    let dir = tempfile::tempdir().unwrap();
    let renderer = crate::ScreenRenderer::fallback(Default::default());
    let program = dir.path().join("patch.PGM");
    fs::write(&program, [0xc0, 31, 0xc1, 8]).unwrap();
    let item = ClipItem::from_text(program.to_str().unwrap());
    assert!(
        matches!(renderer.file_preview(&item).as_deref(), Some(Preview::Summary(summary)) if summary.title.contains("MIDI"))
    );

    let image = dir.path().join("photo.pgm");
    fs::write(&image, b"P5\n1 1\n255\n\xff").unwrap();
    assert!(matches!(
        ClipItem::from_text(image.to_str().unwrap()).payload,
        little_clip_core::ClipPayload::Image {
            thumbnail: Some(_),
            ..
        }
    ));

    let drawing = dir.path().join("placeable.wfm");
    fs::copy(fixture("harbor.wmf"), &drawing).unwrap();
    let file = std::fs::File::open(&drawing).unwrap();
    assert_eq!(
        probe::recognize(&file, &drawing, &false.into()),
        Some("wmf")
    );
}

#[test]
#[ignore = "uses isolated external design readers"]
fn copied_artwork_disguised_as_engineering_files_uses_the_same_inspector() {
    let dir = tempfile::tempdir().unwrap();
    let renderer = crate::ScreenRenderer::fallback(Default::default());
    for (name, source) in [
        ("placeable.wfm", "harbor.wmf"),
        ("frame.dupx", "bars.dpx"),
        ("image.pxd", "harbor.pxd"),
    ] {
        let drawing = dir.path().join(name);
        fs::copy(fixture(source), &drawing).unwrap();
        let item = ClipItem::from_text(drawing.to_str().unwrap());
        assert!(
            matches!(
                renderer.file_preview(&item).as_deref(),
                Some(Preview::Page(_))
            ),
            "{name}"
        );
    }
}

#[test]
fn standalone_sidecars_keep_their_adjustments_without_browsing_neighbors() {
    for name in ["harbor.xmp", "harbor.aae", "harbor.cos"] {
        let path = fixture(name);
        assert!(candidate(&path));
        let Some(Preview::Summary(card)) = load(&path, &false.into()) else {
            panic!("{name}")
        };
        assert!(!card.rows.is_empty());
        assert!(
            card.rows
                .iter()
                .any(|(label, _)| label == "Rating" || label == "Crop bounds")
        );
    }
}

#[test]
fn volume_rendering_does_not_route_dicom_pixels_to_the_device() {
    let renderer = crate::ScreenRenderer::fallback(Default::default());
    let path = fixture("phantom.dcm");
    assert!(!candidate(&path));
    let item = ClipItem::from_files(vec![path]);
    assert!(!matches!(
        renderer.file_preview(&item).as_deref(),
        Some(Preview::Page(_))
    ));
}

#[test]
fn audacity_card_prioritizes_the_clip_and_label() {
    let renderer = crate::ScreenRenderer::fallback(Default::default());
    let item = ClipItem::from_files(vec![fixture("workshop.aup")]);
    let preview = renderer.file_preview(&item).unwrap();
    let Preview::Summary(card) = &*preview else {
        panic!("Expected a project summary")
    };
    assert!(card.title.contains("Audacity"));
    assert!(card.rows.iter().any(|(name, _)| name == "Room tone"));
    assert!(card.rows.iter().any(|(name, _)| name == "Splice"));
}

#[test]
#[ignore = "Set LITTLE_CLIP_TEST_AUDACITY to a folder with rich-3.aup3, rich-4.aup4 and edit.lscdaw"]
fn saved_timelines_reach_the_little_screen() {
    let folder = PathBuf::from(std::env::var_os("LITTLE_CLIP_TEST_AUDACITY").unwrap());
    let renderer = crate::ScreenRenderer::fallback(Default::default());
    for name in ["rich-3.aup3", "rich-4.aup4", "edit.lscdaw"] {
        let item = ClipItem::from_files(vec![folder.join(name)]);
        let preview = renderer.file_preview(&item).unwrap();
        let Preview::Summary(card) = &*preview else {
            panic!("Expected a project summary for {name}")
        };
        assert!(
            card.subtitle.contains("tracks") && !card.rows.is_empty(),
            "{name}"
        );
    }
}
