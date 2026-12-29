use super::*;

#[test]
fn note_anchors_stop_at_sibling_headings_and_keep_child_sections() {
    let note = "# Start\n\n## Waves\nwind\n### Notes\nboats ^blue\n## Harbor\nWater";
    assert_eq!(
        section(note, "#waves").as_deref(),
        Some("## Waves\nwind\n### Notes\nboats ^blue")
    );
    assert_eq!(section(note, "#^blue").as_deref(), Some("boats "));
    assert_eq!(
        section("~~~\nfake ^blue\n~~~\nreal ^blue", "#^blue").as_deref(),
        Some("real ")
    );
    assert!(section(note, "#nothing").is_none());
    assert!(section("x^blue", "#^blue").is_none());
}
#[test]
fn nested_boards_share_a_confined_root_and_stop_at_cycles() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("b.canvas");
    std::fs::write(&path, r#"{"nodes":[],"edges":[]}"#).unwrap();
    let root = Arc::new(DocumentResources::in_directory(folder.path()).unwrap());
    let load = |ancestors| {
        open(
            root.clone(),
            "b.canvas",
            "",
            ancestors,
            &AtomicBool::new(false),
        )
    };
    assert!(matches!(load(vec![]), Ok(View::Board(_))));
    assert!(load(vec![path.clone()]).is_err());
    assert!(load(vec![PathBuf::from("a"); 4]).is_err());
}
#[test]
fn double_click_and_escape_return_to_the_unchanged_parent_camera() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("layout.canvas");
    std::fs::write(dir.path().join("table.csv"), "a,b\n1,2").unwrap();
    std::fs::write(&path,r#"{"nodes":[{"type":"file","file":"table.csv","id":"1","x":0,"y":0,"width":300,"height":200}]}"#).unwrap();
    let mut viewer = Viewer::load(&path, &AtomicBool::new(false), CompanionScope::Local).unwrap();
    viewer.inspect = false;
    viewer.scale = Some(1.75);
    viewer.center = Some(pos2(151., 104.));
    let ctx = egui::Context::default();
    let pos = pos2(360., 250.);
    let mut close = false;
    let mut frame = |events: Vec<egui::Event>, v: &mut Viewer| {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(720., 500.))),
            events,
            ..Default::default()
        };
        clip_ui::test_support::run_ui(&ctx, input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                v.ui(
                    ui,
                    &mut close,
                    &AppPalette::default(),
                    &mut Default::default(),
                )
            });
        });
    };
    frame(vec![egui::Event::PointerMoved(pos)], &mut viewer);
    for pressed in [true, false, true, false] {
        frame(
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            }],
            &mut viewer,
        );
    }
    assert!(viewer.focus.is_some());
    for _ in 0..100 {
        frame(vec![], &mut viewer);
        if !matches!(viewer.focus.as_ref().unwrap().view, View::Opening(_)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(matches!(
        viewer.focus.as_ref().unwrap().view,
        View::Session(_, _)
    ));
    frame(
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }],
        &mut viewer,
    );
    assert!(!close && viewer.focus.is_none());
    assert_eq!(viewer.scale, Some(1.75));
    assert_eq!(viewer.center, Some(pos2(151., 104.)));
}

#[test]
fn focused_svg_and_map_load_against_held_resources() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("figure.svg"),r#"<svg width="120" height="80" xmlns="http://www.w3.org/2000/svg"><rect width="40" height="50" fill="blue"/><text x="8" y="32">Label</text></svg>"#).unwrap();
    std::fs::write(
        dir.path().join("route.geojson"),
        r#"{"type":"LineString","coordinates":[[3,4],[5,6]]}"#,
    )
    .unwrap();
    let root = Arc::new(DocumentResources::in_directory(dir.path()).unwrap());
    let load = |name| open(root.clone(), name, "", vec![], &AtomicBool::new(false)).unwrap();
    assert!(matches!(load("figure.svg"), View::Vector(_)));
    assert!(matches!(load("route.geojson"), View::Map(_)));
}

#[test]
fn midi_attachment_opens_the_playable_score() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("note.mid"),
        b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk\0\0\0\x0c\0\x90\x3c\x60\x60\x80\x3c\0\0\xff\x2f\0",
    )
    .unwrap();
    let root = Arc::new(DocumentResources::in_directory(dir.path()).unwrap());
    assert!(matches!(
        open(root, "note.mid", "", vec![], &AtomicBool::new(false)),
        Ok(View::Midi(_))
    ));
}

#[test]
fn confined_studios_identify_real_attachments_and_reject_an_escaped_base() {
    let dir = tempfile::tempdir().unwrap();
    let root = Arc::new(DocumentResources::in_directory(dir.path()).unwrap());
    let load = |name| open(root.clone(), name, "", vec![], &AtomicBool::new(false));
    let put = |name: &str, bytes: &[u8]| std::fs::write(dir.path().join(name), bytes).unwrap();
    put("score.ly", br#"{ c'4 r2. }"#);
    assert!(matches!(load("score.ly").unwrap(), View::Score(_)));
    put(
        "work.base",
        b"views:\n  - type: table\n    name: Reading\n    order: [file.name, author]\n",
    );
    put("note.md", b"---\nauthor: Jane\n---\nBook");
    assert!(matches!(load("work.base").unwrap(), View::Base(_)));
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), dir.path().join("escape")).unwrap();
    std::fs::copy(
        dir.path().join("work.base"),
        outside.path().join("work.base"),
    )
    .unwrap();
    assert!(matches!(load("escape/work.base").unwrap(), View::Preview));
    put(
        "sew.pes",
        include_bytes!("../../../../../little-clip-core/tests/fixtures/embroidery/Wildflower.pes"),
    );
    assert!(matches!(load("sew.pes").unwrap(), View::Embroidery(_)));
    put(
        "line.gbr",
        b"%MOMM*%\n%FSLAX46Y46*%\n%ADD10C,0.4*%\nD10*\nX0Y0D02*\nX5000000Y5000000D01*\nM02*\n",
    );
    assert!(matches!(load("line.gbr").unwrap(), View::Eda(..)));
    put(
        "brush.vbr",
        b"GIMP-VBR\n1.5\nStar Tip\ncircle\n15\n24\n5\n0.75\n1.0\n0.0\n",
    );
    assert!(matches!(load("brush.vbr").unwrap(), View::Brushes(_)));
    put("rack.vcv",br#"{"version":"2.6.0","modules":[{"id":1,"plugin":"Fundamental","model":"VCO","pos":[0,0]}],"cables":[]}"#);
    assert!(matches!(load("rack.vcv").unwrap(), View::Rack(_)));
}
