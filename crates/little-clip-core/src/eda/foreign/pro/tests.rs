use super::*;
use crate::eda::{parse_bytes, read_viewer_document};

const TOP: &[u8] = br#"["DOCTYPE","PCB","1.6"]
["LINE","a",0,"GND",1,0,10,1000,20,10,0]
["ARC","b",0,"N1",2,8,40,12,80,90,4,0]
["VIA","v1",0,"GND","",24,92,7,14,0]
["POLY","p",0,"",11,10,[0,0,"L",1000,0,"ARC",90,1100,100,"L",1100,500,0,500,0,0],0]
["COMPONENT","U1",0,1,0,23,0,{},0]"#;
const OTHER: &[u8] = br#"["DOCTYPE","PCB","1.4"]
["POLY","p",0,"",3,8,["CIRCLE",50,50,40],0]"#;

fn project(metadata: &[u8]) -> Vec<u8> {
    archive_with_layouts(metadata, TOP, OTHER)
}

fn archive_with_layouts(metadata: &[u8], a: &[u8], b: &[u8]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut budget = MAX_BYTES;
    for (name, bytes) in [
        ("project.json", metadata),
        ("PCB/one.epcb", a),
        ("PCB/two.epcb", b),
        ("FOOTPRINT/part.efoo", b"footprint"),
        ("FOOTPRINT/nested/a.efoo", b"nested"),
        ("SHEET/unrelated.esch", b"ignored"),
    ] {
        add(&mut zip, name, bytes, &mut budget).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

const PROJECT: &[u8] = br#"{"pcbs":{"one":"Main","two":{"title":"Body"}},
"boards":{"board":{"pcb":"one"},"shell":{"pcb":"two"}}}"#;

#[test]
fn board_strips_reuse_only_matching_snapshot_and_size() {
    use crate::eda::read_board_strip;
    use std::sync::Arc;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("boards.epro");
    let bytes = project(PROJECT);
    std::fs::write(&path, &bytes).unwrap();
    let load = |size| {
        read_board_strip(&path, size, &false.into())
            .unwrap()
            .unwrap()
    };
    let first = load([240, 96]);
    assert!(first.image.is_some());
    assert!(Arc::ptr_eq(&first, &load([240, 96])));
    assert!(!Arc::ptr_eq(&first, &load([180, 72])));
    assert!(read_board_strip(&path, [240, 96], &true.into()).is_err());

    let other = dir.path().join("replacement");
    std::fs::write(&other, &bytes).unwrap();
    std::fs::rename(&other, &path).unwrap();
    assert!(!Arc::ptr_eq(&first, &load([240, 96])));

    let schematic = dir.path().join("same-suffix.asc");
    std::fs::write(&schematic, b"Version 4\nSHEET 1 880 680\n").unwrap();
    assert!(
        read_board_strip(&schematic, [240, 96], &false.into())
            .unwrap()
            .is_none()
    );
}

#[test]
fn parallel_tiles_and_extended_trace_records_match_the_regular_layouts() {
    let path = Path::new("paired.epro");
    let render = |bytes: &[u8]| {
        let doc = parse_bytes(path, bytes, &false.into()).unwrap();
        doc.render_thumbnail([300, 170], &false.into()).unwrap()
    };
    let expected = render(&project(PROJECT));
    let mut extended = std::str::from_utf8(TOP)
        .unwrap()
        .replace("1000,20,10,0]", "1000,20,10,0,null]")
        .into_bytes();
    let mut other = OTHER.to_vec();
    for bytes in [&mut extended, &mut other] {
        bytes.extend_from_slice(b"\n");
        bytes.extend_from_slice(&b"[\"NET\",\"ignored\"]\n".repeat(9000));
    }
    let packed = archive_with_layouts(PROJECT, &extended, &other);
    for threads in [1, 4] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        assert_eq!(pool.install(|| render(&packed)), expected);
    }
}

#[test]
fn project_tiles_keep_layer_roles_and_selected_import_has_one_layout() {
    let bytes = project(PROJECT);
    let Document::Drawing(doc) = parse_bytes(Path::new("a.epro"), &bytes, &false.into()).unwrap()
    else {
        panic!()
    };
    assert_eq!(doc.layouts.len(), 2);
    for layer in [
        "Top copper",
        "Bottom copper",
        "Top silk",
        "Vias",
        "Board outline",
        "Parts",
    ] {
        assert!(doc.layers.contains_key(layer), "{layer}");
    }
    assert_eq!(doc.layers["Layouts"], 2);
    assert!(doc.summary_line().contains("2 layouts"));
    assert!(doc.clone().comparison(&false.into()).is_err());
    let layout = doc.layouts.iter().find(|p| p.name == "Body").unwrap();
    let selected = layout.isolate(&bytes, &false.into()).unwrap();
    let mut isolated = zip_content::archive(&selected).unwrap();
    assert_eq!(isolated.len(), 3);
    assert_eq!(
        zip_content::entry(&mut isolated, "PCB/two.epcb", 2048).unwrap(),
        OTHER
    );
    assert!(isolated.index_for_name("FOOTPRINT/part.efoo").is_some());
    let manifest = manifest(&mut isolated).unwrap();
    assert_eq!(
        manifest["boards"],
        serde_json::json!({"shell":{"pcb":"two"}})
    );
    assert_eq!(layouts(&manifest).unwrap(), std::slice::from_ref(layout));
    assert!(layout.isolate(&bytes, &true.into()).is_err());
}

#[test]
fn preview_uses_mm_and_keeps_the_single_layout_import_for_viewers() {
    let bytes = project(br#"{"pcbs":{"one":"Main"}}"#);
    let path = Path::new("a.EPRO");
    let Some(Document::Drawing(doc)) = overview(path, &bytes, false, &false.into()).unwrap() else {
        panic!()
    };
    let [x, _, right, _] = doc.bounds;
    assert!((27.9..28.6).contains(&(right - x)));
    assert!(
        overview(path, &bytes, true, &false.into())
            .unwrap()
            .is_none()
    );
    assert!(overview(path, &bytes, false, &true.into()).is_err());
    assert!(
        overview(Path::new("other.zip"), &bytes, false, &false.into())
            .unwrap()
            .is_none()
    );
}

#[test]
fn previews_refuse_bad_ids_and_enforce_a_shared_project_budget() {
    for id in ["../a", "a/b", r"a\b", "", ".", "name.epcb"] {
        assert!(layouts(&serde_json::json!({"pcbs":{id:"name"}})).is_err());
    }
    let mut huge = serde_json::Map::new();
    for n in 0..=MAX_LAYOUTS {
        huge.insert(n.to_string(), Value::Null);
    }
    assert!(layouts(&serde_json::json!({"pcbs":huge})).is_err());
    let bytes = project(PROJECT);
    let mut zip = zip_content::archive(&bytes).unwrap();
    let boards = layouts(&manifest(&mut zip).unwrap()).unwrap();
    let mut left = TOP.len() + OTHER.len() - 1;
    let results = drawing::tiles(&mut zip, &boards, &mut left, &false.into()).collect::<Vec<_>>();
    assert!(results[0].is_ok());
    assert!(results[1].is_err());
}

#[test]
fn one_missing_member_leaves_the_rest_selectable_and_replacement_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("boards.epro");
    let bytes = project(br#"{"pcbs":{"one":"Main","none":"Missing"}}"#);
    std::fs::write(&path, &bytes).unwrap();
    let (Document::Drawing(doc), source) = read_viewer_document(&path, &false.into()).unwrap()
    else {
        panic!()
    };
    assert_eq!(doc.layouts.len(), 2);
    assert!(doc.layers.contains_key("Vias"));
    assert!(doc.notes.iter().any(|n| n.contains("Missing layout")));
    let next = dir.path().join("new");
    std::fs::write(&next, &bytes).unwrap();
    std::fs::rename(next, &path).unwrap();
    assert!(
        doc.layouts[0]
            .load(&source, &false.into())
            .unwrap_err()
            .contains("changed")
    );
}

#[test]
#[ignore = "set LSC_EASYEDA_PROJECT to a multi-layout Pro project and install KiCad 10+ and bubblewrap"]
fn selected_layouts_import_from_the_guarded_project() {
    let path = std::env::var_os("LSC_EASYEDA_PROJECT").unwrap();
    let (Document::Drawing(project), source) =
        read_viewer_document(Path::new(&path), &false.into()).unwrap()
    else {
        panic!()
    };
    assert!(project.layouts.len() > 1);
    for layout in &project.layouts {
        let Document::KicadPcb(board) = layout.load(&source, &false.into()).unwrap() else {
            panic!()
        };
        board.render_thumbnail([320, 180], &false.into()).unwrap();
        eprintln!("{} · {}", layout.name, board.summary_line());
    }
    source.check().unwrap();
}
