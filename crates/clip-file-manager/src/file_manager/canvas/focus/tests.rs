mod models;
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
fn focused_attachments_use_cues_toolpaths_and_orbital_controls() {
    let dir = tempfile::tempdir().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"));
    for (source, name) in [
        (
            "../../docs/examples/solar-system/Example-orbit.csv",
            "orbit.csv",
        ),
        (
            "../little-clip-core/tests/fixtures/gcode/frame.gcode",
            "frame.gcode",
        ),
    ] {
        std::fs::copy(fixtures.join(source), dir.path().join(name)).unwrap();
    }
    std::fs::write(dir.path().join("gate.ttml"), r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p begin="0.2s" end="1.8s">Open</p></div></body></tt>"#).unwrap();
    std::fs::write(dir.path().join("table.csv"), "a,b\n1,2").unwrap();
    let root = Arc::new(DocumentResources::in_directory(dir.path()).unwrap());
    let load = |name| open(root.clone(), name, "", vec![], &AtomicBool::new(false)).unwrap();
    assert!(matches!(load("orbit.csv"), View::Map(_)));
    assert!(
        matches!(load("table.csv"), View::Session(session, _) if matches!(*session, StudioSession::Sheet(_)))
    );
    assert!(matches!(load("frame.gcode"), View::Toolpath(_)));
    assert!(matches!(load("gate.ttml"), View::Subtitles(_)));
}

#[test]
fn geographic_imports_render_as_strips_cards_and_focused_maps() {
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../little-clip-core/tests/fixtures/geography");
    let root = Arc::new(DocumentResources::in_directory(&dir).unwrap());
    let token = AtomicBool::new(false);
    for name in [
        "harbor.kml",
        "harbor.kmz",
        "harbor.tcx",
        "harbor.fit",
        "harbor.osm",
    ] {
        let path = dir.join(name);
        assert!(
            files::geography::load(&path, &token).geography().is_some(),
            "{name}"
        );
        assert!(cards::accepts(&path), "{name}");
        let mut file = File::open(&path).unwrap();
        assert!(
            matches!(
                cards::load(&mut file, name, 128, &token, None),
                Some(cards::Output::Card(cards::Card::Map(_)))
            ),
            "{name}"
        );
        assert!(
            matches!(
                open(root.clone(), name, "", vec![], &token),
                Ok(View::Map(_))
            ),
            "{name}"
        );
    }
}

#[test]
fn office_templates_render_as_strips_and_canvas_attachments() {
    let dir = tempfile::tempdir().unwrap();
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../little-clip-core/tests/fixtures/office");
    let token = AtomicBool::new(false);
    let root = Arc::new(DocumentResources::in_directory(dir.path()).unwrap());

    std::fs::copy(
        fixtures.join("preview.dotx"),
        dir.path().join("preview.dotx"),
    )
    .unwrap();
    check_paginated(dir.path(), root.clone(), "preview.dotx", 1);

    let sheet = dir.path().join("forecast.ots");
    std::fs::copy(fixtures.join("forecast.ots"), &sheet).unwrap();
    let entries = files::filesystem::read_directory(dir.path(), &token).unwrap();
    let entry = entries
        .entries
        .iter()
        .find(|entry| entry.path == sheet)
        .unwrap();
    let preview = files::spreadsheet_strip::load(&sheet, entry.revision, &token);
    assert_eq!(
        preview.spreadsheet().unwrap().cell(0, 0),
        "Native office preview sample"
    );
    assert!(matches!(
        cards::load(&mut File::open(&sheet).unwrap(), "forecast.ots", 128, &token, None),
        Some(cards::Output::Card(cards::Card::Sheet(sheet))) if sheet.name == "Forecast"
    ));
    assert!(matches!(
        open(root, "forecast.ots", "", vec![], &token),
        Ok(View::Session(session, _)) if matches!(*session, StudioSession::Sheet(_))
    ));
    for name in ["preview.dotx", "forecast.ots"] {
        assert_eq!(
            std::fs::read(dir.path().join(name)).unwrap(),
            std::fs::read(fixtures.join(name)).unwrap()
        );
    }
}

fn check_paginated(folder: &Path, root: Arc<DocumentResources>, name: &str, page: usize) {
    let path = folder.join(name);
    let token = AtomicBool::new(false);
    let page = files::pdf_strip::load_page(&path, page, 128, &token);
    assert!(page.image.is_some(), "{name}: {}", page.text);
    assert!(
        matches!(
            cards::load(&mut File::open(&path).unwrap(), name, 128, &token, None),
            Some(cards::Output::Pixels(_))
        ),
        "{name}"
    );
    assert!(
        matches!(open(root, name, "", vec![], &token), Ok(View::Paper(_))),
        "{name}"
    );
}

#[test]
#[ignore = "requires LibreOffice Draw, bubblewrap and Poppler"]
fn visio_strips_and_canvas_load_multipage_drawings() {
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../little-clip-core/tests/fixtures/office");
    let root = Arc::new(DocumentResources::in_directory(&fixtures).unwrap());
    for name in ["process.vsdx", "process.vdx"] {
        check_paginated(&fixtures, root.clone(), name, 2);
    }
}

#[test]
fn outlook_cards_and_focused_messages_share_the_mail_reader() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../clip-file-formats/tests/fixtures");
    let root = Arc::new(DocumentResources::in_directory(&folder).unwrap());
    let token = AtomicBool::new(false);
    for name in ["harbor.msg", "harbor.oft", "winmail.dat"] {
        let path = folder.join(name);
        assert!(cards::accepts(&path));
        let Some(cards::Output::Card(cards::Card::Record(card))) =
            cards::load(&mut File::open(&path).unwrap(), name, 256, &token, None)
        else {
            panic!("missing mail card {name}")
        };
        assert!(card.ready.data.mail().is_some(), "{name}");
        assert!(
            matches!(
                open(root.clone(), name, "", vec![], &token),
                Ok(View::Mail(_))
            ),
            "{name}"
        );
    }
}

#[test]
fn midi_attachment_opens_the_playable_score() {
    let dir = tempfile::tempdir().unwrap();
    let score =
        b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk\0\0\0\x0c\0\x90\x3c\x60\x60\x80\x3c\0\0\xff\x2f\0";
    let mut wrapper = b"RIFF".to_vec();
    wrapper.extend((12 + score.len() as u32).to_le_bytes());
    wrapper.extend(b"RMIDdata");
    wrapper.extend((score.len() as u32).to_le_bytes());
    wrapper.extend(score);
    let root = Arc::new(DocumentResources::in_directory(dir.path()).unwrap());
    let token = AtomicBool::new(false);
    for (name, bytes) in [
        ("note.mid", score.as_slice()),
        ("note.KAR", score),
        ("note.rmi", &wrapper),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        assert!(cards::accepts(&path));
        assert_eq!(
            files::midi_strip::load(&path, &token)
                .unwrap()
                .data
                .total_notes,
            1
        );
        let mut file = File::open(&path).unwrap();
        assert!(matches!(
            cards::load(&mut file, name, 128, &token, None),
            Some(cards::Output::Pixels(_))
        ));
        assert!(matches!(
            open(root.clone(), name, "", vec![], &token),
            Ok(View::Midi(_))
        ));
    }
    wrapper[8..12].copy_from_slice(b"WAVE");
    std::fs::write(dir.path().join("other.rmi"), wrapper).unwrap();
    assert!(open(root, "other.rmi", "", vec![], &token).is_err());
}

#[test]
fn confined_studios_identify_real_attachments_and_reject_an_escaped_base() {
    let dir = tempfile::tempdir().unwrap();
    let root = Arc::new(DocumentResources::in_directory(dir.path()).unwrap());
    let load = |name| open(root.clone(), name, "", vec![], &AtomicBool::new(false));
    let put = |name: &str, bytes: &[u8]| std::fs::write(dir.path().join(name), bytes).unwrap();
    for (name, source) in [
        ("Wiring.sch", "v 20241001 2\nN 10 10 100 100 4\n"),
        (
            "Easy.json",
            r#"{"head":{"docType":"1"},"shape":["W~10 15 35 20~green~1"]}"#,
        ),
        (
            "Logic.sch",
            "<Qucs Schematic 0.0.19>\n<Wires>\n<1 2 3 4>\n</Wires>",
        ),
    ] {
        put(name, source.as_bytes());
        assert!(matches!(load(name).unwrap(), View::Eda(..)), "{name}");
    }
    put("score.ly", br#"{ c'4 r2. }"#);
    assert!(matches!(load("score.ly").unwrap(), View::Reference(_)));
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
    for layer in ["line.gbr", "line.PHO"] {
        put(
            layer,
            b"%MOMM*%\n%FSLAX46Y46*%\n%ADD10C,0.4*%\nD10*\nX0Y0D02*\nX5000000Y5000000D01*\nM02*\n",
        );
        assert!(matches!(load(layer).unwrap(), View::Eda(..)));
    }
    put(
        "brush.vbr",
        b"GIMP-VBR\n1.5\nStar Tip\ncircle\n15\n24\n5\n0.75\n1.0\n0.0\n",
    );
    assert!(matches!(load("brush.vbr").unwrap(), View::Brushes(_)));
    put("rack.vcv",br#"{"version":"2.6.0","modules":[{"id":1,"plugin":"Fundamental","model":"VCO","pos":[0,0]}],"cables":[]}"#);
    assert!(matches!(load("rack.vcv").unwrap(), View::Rack(_)));
}

#[test]
fn focused_archive_and_book_readers_retain_their_private_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let token = AtomicBool::new(false);
    let root = Arc::new(DocumentResources::in_directory(dir.path()).unwrap());
    for (fixture, name) in [
        ("comic.cbt", "comic.cbt"),
        ("comic.cb7", "comic.cb7"),
        ("comic.cbr", "comic.cbr"),
        (
            "../../../clip-file-formats/tests/fixtures/harbor.fb2",
            "harbor.fb2",
        ),
        ("comic.cbr", "book.rar"),
        ("comic.cb7", "book.7z"),
    ] {
        let source = dir.path().join(name);
        std::fs::copy(fixtures.join(fixture), &source).unwrap();
        let mut file = File::open(&source).unwrap();
        assert!(cards::accepts(&source), "{name}");
        assert!(
            cards::load(&mut file, name, 128, &token, None).is_some(),
            "{name}"
        );
        let view = open(root.clone(), name, "", vec![], &token).unwrap();
        std::fs::remove_file(source).unwrap();
        let snapshot = match &view {
            View::Book(_, dir) if fixture == name || name.ends_with(".fb2") => {
                dir.path().join(name)
            }
            View::Archive(_, dir) if name.ends_with(".rar") || name.ends_with(".7z") => {
                dir.path().join(name)
            }
            _ => panic!("wrong focused view for {name}"),
        };
        assert!(snapshot.is_file());
        drop(view);
        assert!(!snapshot.exists());
    }
}

#[test]
fn structured_records_reach_strips_readers_and_inline_canvas_controls() {
    let dir = tempfile::tempdir().unwrap();
    let root = Arc::new(DocumentResources::in_directory(dir.path()).unwrap());
    let token = AtomicBool::new(false);
    for (name, text) in [
        (
            "advance.afm",
            "StartFontMetrics 2.0\nStartCharMetrics 1\nC 65 ; N A ; WX 500 ;\nEndCharMetrics\nEndFontMetrics\n",
        ),
        ("harbor.pd", "#N canvas 0 0 100 100 12;\n#X obj 5 5 inlet;"),
        (
            "source.bib",
            "@article{bay,title={Soundings},author={Bell, A.}}",
        ),
        ("source.ris", "TY  - BOOK\nTI  - Harbor\nER  - \n"),
        (
            "main.tscn",
            "[gd_scene format=3]\n[node name=\"Root\" type=\"Node2D\"]",
        ),
        ("project.godot", "[application]\nconfig/name=\"Harbor\""),
        (
            "color.tres",
            "[gd_resource type=\"Resource\" format=3]\n[resource]\nname=\"Color\"",
        ),
        (
            "synth.vcvm",
            r#"{"plugin":"Test","model":"Input","params":[{"id":1,"value":0.8}]}"#,
        ),
        (
            "concert.m3u8",
            "#EXTM3U\n#EXT-X-TARGETDURATION:3\n#EXTINF:3,\ntrack.m4s\n#EXT-X-ENDLIST",
        ),
        (
            "concert.mpd",
            r#"<MPD><Period><AdaptationSet><Representation id="v1" bandwidth="512000"/></AdaptationSet></Period></MPD>"#,
        ),
        ("match.pgn", "1. e4 e5 2. Nf3 *"),
        (
            "family.ged",
            "0 HEAD\n0 @I1@ INDI\n1 NAME Kit /Hill/\n0 TRLR",
        ),
        (
            "sensor.dbc",
            "VERSION \"Synthetic\"\n\nNS_ :\n\nBS_:\n\nBU_: Console\n\nBO_ 291 ConsoleReading: 8 Console\n SG_ Signal : 16|8@1+ (1,0) [0|255] \"dB\" Console\n",
        ),
        (
            "project.rpp",
            "<REAPER_PROJECT 0.1\n <TRACK\n NAME Demo\n >\n>",
        ),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        check_inspection_route(&path, name, root.clone(), &token);
    }
}

#[test]
fn audacity_timeline_reaches_the_strip_and_the_canvas_without_opening_an_editor() {
    check_fixtures(&["workshop.aup"]);
}

#[test]
#[ignore = "Set LITTLE_CLIP_TEST_AUDACITY to a folder with rich-3.aup3, rich-4.aup4 and edit.lscdaw"]
fn saved_timelines_reach_the_strip_and_canvas() {
    let folder = PathBuf::from(std::env::var_os("LITTLE_CLIP_TEST_AUDACITY").unwrap());
    let root = Arc::new(DocumentResources::in_directory(&folder).unwrap());
    for name in ["rich-3.aup3", "rich-4.aup4", "edit.lscdaw"] {
        check_inspection_route(&folder.join(name), name, root.clone(), &false.into());
    }
}

#[test]
fn visual_records_reach_the_file_and_canvas_readers() {
    check_fixtures(&[
        "harbor.xmp",
        "harbor.aae",
        "harbor.cos",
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
        "survey.ktx",
        "harbor.wad",
        "reef.ctb",
        "reef.photon",
        "reef.pws",
        "reef.pwma",
        "tide.wt",
        "harbor.maxpat",
        "harbor.blocks",
        "harbor.sb3",
        "harbor-n8n.json",
        "harbor-node-red.json",
        "voxel/arch.schem",
        "voxel/arch.schematic",
        "voxel/arch.litematic",
        "voxel/arch.nbt",
        "voxel/r.0.0.mcr",
        "voxel/arch.mcpack",
        "voxel/arch.mcworld",
        "voxel/arch.mctemplate",
        "voxel/arch.mcaddon",
        "valve/atrium.bsp",
        "valve/courtyard.bsp",
        "valve/atrium.vmf",
        "harbor.vmt",
        "harbor_dir.vpk",
    ]);
}
#[test]
#[ignore = "requires bubblewrap and optional page, package, animation and table readers"]
fn isolated_formats_reach_the_file_and_canvas_readers() {
    check_fixtures(&[
        "harbor.deb",
        "beacon.lottie",
        "shore.djvu",
        "harbor.xps",
        "wide.parquet",
        "harbor.apk",
        "harbor.jar",
        "harbor.war",
        "harbor.ear",
        "harbor.crx",
        "harbor.xpi",
        "harbor.iso",
        "harbor.squashfs",
        "harbor.clip",
        "harbor.sketch",
        "harbor.idml",
        "harbor.ai",
        "harbor.eps",
        "harbor.cdr",
        "harbor.emf",
        "harbor.wmf",
        "harbor.cgm",
        "harbor.afdesign",
        "harbor.pxd",
        "harbor.pxm",
        "bars.dpx",
        "embedded-preview.drm",
        "harbor.heics",
        "harbor.heifs",
        "tide.hdf",
        "tide.h5",
        "tide.nc",
        "tide.nc4",
        "tide.mat",
        "tide73.mat",
        "tide.zarr",
        "breeze.grib",
        "breeze.grib2",
    ]);
}

fn check_fixtures(names: &[&str]) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../clip-file-formats/tests/fixtures");
    let root = Arc::new(DocumentResources::in_directory(&folder).unwrap());
    for name in names {
        check_inspection_route(
            &folder.join(name),
            name,
            root.clone(),
            &AtomicBool::new(false),
        );
    }
}
fn check_inspection_route(
    path: &Path,
    name: &str,
    root: Arc<DocumentResources>,
    token: &AtomicBool,
) {
    use clip_file_formats::reference::Content;
    let data = if files::reference::probe::candidate(path) {
        files::shelf::preview::Source::Text(path.to_owned())
            .load_scoped(CompanionScope::Local, token)
    } else {
        files::reference::load(path, token)
    };
    let Some(Content::Inspection(strip)) = data.reference().map(AsRef::as_ref) else {
        panic!("Missing {name} strip: {}", data.detail);
    };
    assert!(
        !strip.rows.is_empty() || strip.navigation.is_some(),
        "{name}"
    );
    files::reference::Viewer::load(path, token, CompanionScope::Local).unwrap();
    assert!(cards::accepts(path), "{name}");
    let Some(cards::Output::Card(cards::Card::Record(card))) =
        cards::load(&mut File::open(path).unwrap(), name, 128, token, None)
    else {
        panic!("Missing {name} card");
    };
    let Some(Content::Inspection(canvas)) = card.reference() else {
        panic!("Missing {name} controls")
    };
    assert_eq!(canvas.rows.len(), strip.rows.len());
    let focused = open(root, name, "", vec![], token).unwrap();
    if matches!(
        name,
        "rover.mcap" | "rover.bag" | "phantom.nii.gz" | "phantom.nrrd"
    ) {
        assert!(matches!(focused, View::Reference(_)), "{name}");
    } else {
        assert!(matches!(focused, View::Preview), "{name}");
    }
}

#[test]
fn focused_camera_develops_the_sensor_while_the_node_uses_the_embedded_image() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("shot.DNG");
    let original =
        include_bytes!("../../../../../little-clip-core/tests/fixtures/raw/oriented-preview.dng");
    std::fs::write(&path, original).unwrap();
    let token = AtomicBool::new(false);
    let mut file = File::open(&path).unwrap();
    let Some(cards::Output::Pixels(picture)) =
        cards::load(&mut file, "shot.DNG", 256, &token, None)
    else {
        panic!("missing embedded photo")
    };
    assert!(picture.width() > 0);
    let View::Raster(Some(picture), None) =
        documents::open_named(&path, directory, "", &token).unwrap()
    else {
        panic!("missing developed image")
    };
    assert_eq!((picture.width, picture.height), (20, 32));
}

#[test]
fn a_web_font_card_has_visible_ink_and_opens_the_specimen_viewer() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts");
    let root = Arc::new(DocumentResources::in_directory(&folder).unwrap());
    let token = AtomicBool::new(false);
    let name = "latin.woff2";
    let mut file = File::open(folder.join(name)).unwrap();
    let Some(cards::Output::Pixels(sample)) = cards::load(&mut file, name, 256, &token, None)
    else {
        panic!("No font specimen on the board");
    };
    assert!(sample.pixels().iter().any(|p| p.a() > 0));
    let view = open(root, name, "", Vec::new(), &token).unwrap();
    assert!(matches!(view, View::Font(_)));
}

#[test]
fn volume_and_recording_focus_stays_in_the_bound_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../clip-file-formats/tests/fixtures");
    let dir = tmp.path().join("recording");
    std::fs::create_dir(&dir).unwrap();
    std::fs::copy(fixture.join("rover.mcap"), dir.join("part.mcap")).unwrap();
    std::fs::write(dir.join("metadata.yaml"),
        "rosbag2_bagfile_information:\n  storage_identifier: mcap\n  relative_file_paths: [part.mcap]\n").unwrap();
    std::fs::copy(fixture.join("phantom.dcm"), tmp.path().join("image.dcm")).unwrap();
    let root = Arc::new(DocumentResources::in_directory(tmp.path()).unwrap());
    let focus = |name| open(root.clone(), name, "", vec![], &false.into()).unwrap();
    assert!(matches!(focus("recording"), View::Reference(_)));
    assert!(!cards::accepts(Path::new("image.dcm")));
    assert!(matches!(focus("image.dcm"), View::Preview));
    assert!(matches!(focus("../recording"), View::Preview));
}
