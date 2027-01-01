use super::*;
use std::fs;

fn summary(path: &Path) -> Summary {
    assert!(candidate(path), "{}", path.display());
    let Some(Preview::Summary(summary)) = load(path, &false.into()) else {
        panic!("No summary for {}", path.display());
    };
    summary
}

#[test]
fn sampler_cards_show_key_and_velocity_regions_without_opening_samples() {
    let dir = tempfile::tempdir().unwrap();
    let no_samples = dir.path().join("inert.sfz");
    fs::write(
        &no_samples,
        "<region> sample=/dev/random lokey=36 hikey=72 lovel=64 hivel=100",
    )
    .unwrap();
    let card = summary(&no_samples);
    assert!(card.subtitle.contains("Regions 1"));
    assert!(card.rows[0].1.contains("vel 64–100"));

    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../little-clip-core/tests/fixtures/multisample");
    for name in [
        "harbor.sfz",
        "harbor.sf2",
        "harbor.dspreset",
        "harbor.multisample",
        "harbor.dslibrary",
        "harbor.xrni",
    ] {
        let card = summary(&fixtures.join(name));
        assert!(!card.rows.is_empty(), "{name}");
        assert!(card.rows[0].1.contains("vel"), "{name}");
    }
}

#[test]
fn ambiguous_exs_path_falls_back_and_unsupported_sampler_types_stay_unclaimed() {
    let fixtures = tempfile::tempdir().unwrap();
    let code = fixtures.path().join("script.exs");
    fs::write(&code, b"IO.puts(\"hello\")").unwrap();
    assert!(candidate(&code));
    assert!(load(&code, &false.into()).is_none());
    assert!(!candidate(Path::new("compressed.sf3")));
    assert!(!candidate(Path::new("bank.dls")));
}

#[test]
#[ignore = "requires packaged native helper and Bubblewrap"]
fn native_sampler_cards_show_binary_mapping_regions() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../little-clip-core/tests/fixtures/multisample");
    for name in ["harbor.exs", "legacy.nki"] {
        let card = summary(&fixtures.join(name));
        assert!(!card.rows.is_empty(), "{name}");
    }
}

#[test]
fn rack_patches_and_selections_show_saved_modules() {
    let dir = tempfile::tempdir().unwrap();
    let patch = dir.path().join("rack.VCV");
    let selection = dir.path().join("selection.vcvss");
    fs::write(
        &patch,
        br#"{"modules":[{"id":1,"plugin":"Example","model":"Mixer"}]}"#,
    )
    .unwrap();
    fs::write(
        &selection,
        br#"{"rightModules":[{"id":2,"plugin":"Example","model":"Clock"}]}"#,
    )
    .unwrap();
    let card = summary(&patch);
    assert!(card.subtitle.contains("VCV Rack patch"));
    assert_eq!(card.rows[0], ("Example".into(), "Mixer".into()));
    let card = summary(&selection);
    assert!(card.subtitle.contains("VCV Rack selection"));
    assert_eq!(card.rows[0].1, "Clock");
    assert!(!candidate(Path::new("module.vcvm")));
}

#[test]
fn supported_subtitles_show_timestamps_and_cue_text() {
    let dir = tempfile::tempdir().unwrap();
    let ass = "[Events]\nFormat: Start,End,Text\nDialogue: 0:00:01.00,0:00:02.00,Garden";
    for (name, source) in [
        ("cue.SRT", "1\n00:00:01,000 --> 00:00:02,000\nGarden"),
        ("cue.vtt", "WEBVTT\n\n00:01.000 --> 00:02.000\nGarden"),
        ("cue.ass", ass),
        ("cue.ssa", ass),
        (
            "cue.ttml",
            r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p begin="1s" end="2s">Garden</p></div></body></tt>"#,
        ),
    ] {
        let path = dir.path().join(name);
        fs::write(&path, source).unwrap();
        let card = summary(&path);
        assert!(card.subtitle.contains("00:00:02.000"), "{name}");
        assert_eq!(
            card.rows[0],
            ("00:00:01.000".into(), "Garden".into()),
            "{name}"
        );
        assert!(load(&path, &true.into()).is_none());
    }
}

#[test]
fn saved_analysis_stays_available_without_referenced_recordings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("offline.clip-analysis");
    let mut recipe = serde_json::json!({
        "version": 1,
        "span": { "start": 2.0, "end": 4.0 },
        "sources": [{
            "id": 1,
            "path": "/missing/trace.vcd",
            "revision": vec![0_u8; 56],
            "channels": [["clock", ""]],
            "native_domain": { "start": 1.0, "end": 2.0 },
            "offset": 1.0
        }],
        "derived": { "equations": [{
            "id": 1, "text": "M1 = 1", "name": "M1", "kind": "Analog"
        }] }
    });
    fs::write(&path, recipe.to_string()).unwrap();
    let card = summary(&path);
    assert!(card.subtitle.contains("Recordings 1 · Equations 1"));
    assert_eq!(card.rows[1].0, "trace.vcd · 1 channels");
    assert_eq!(card.rows[1].1, "2 s … 3 s");

    recipe["version"] = 2.into();
    fs::write(&path, recipe.to_string()).unwrap();
    assert!(load(&path, &false.into()).is_none());
    let source = recipe["sources"][0].as_object_mut().unwrap();
    source.remove("offset");
    source.insert(
        "clock".into(),
        serde_json::json!({
            "native_epoch": 1.0, "workspace_epoch": 2.0, "scale": 1.0
        }),
    );
    fs::write(&path, recipe.to_string()).unwrap();
    assert_eq!(summary(&path).rows[1], card.rows[1]);
}

#[test]
fn changing_an_included_region_refreshes_the_cached_mapping() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keys.sfz");
    let regions = dir.path().join("regions.sfzi");
    fs::write(&path, "#include \"regions.sfzi\"\n").unwrap();
    fs::write(&regions, "<region> sample=c.wav lovel=60 hivel=99").unwrap();
    let renderer = crate::ScreenRenderer::fallback(Default::default());
    let item = little_clip_core::ClipItem::from_files(vec![path]);
    let first = renderer.file_preview(&item).unwrap();
    assert!(matches!(&*first,Preview::Summary(s) if s.rows[0].1.contains("60–99")));
    let replacement = dir.path().join("new.sfzi");
    fs::write(&replacement, "<region> sample=d.wav lovel=25 hivel=80").unwrap();
    fs::rename(replacement, &regions).unwrap();
    let next = renderer.file_preview(&item).unwrap();
    assert!(matches!(&*next,Preview::Summary(s) if s.rows[0].1.contains("25–80")));
}

#[test]
fn narrow_history_cards_keep_the_seconds_of_cue_times_visible() {
    use little_clip_core::{ClipItem, SlotManager};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("timing.vtt");
    let renderer = crate::ScreenRenderer::new(Default::default()).unwrap();
    let render = |second: u8| {
        let text = format!(
            "WEBVTT\n\n00:00:00.000 --> 00:00:01.000\nIntro\n\n00:00:0{second}.000 --> 00:00:04.000\nThe garden at dusk\n"
        );
        fs::write(&path, text).unwrap();
        let mut slots = SlotManager::default();
        slots.push_left(ClipItem::from_files(vec![path.clone()]));
        slots.push_left(ClipItem::from_text("Another item"));
        renderer.render_pixmap(&slots).unwrap()
    };
    // The duration, headers, file size and cue text are identical.
    assert!(render(2).data() != render(3).data());
}
