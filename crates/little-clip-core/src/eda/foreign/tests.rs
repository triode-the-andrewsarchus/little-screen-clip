use super::*;
use std::io::{Cursor, Write};

const GEDA: &[u8] = br#"PCB["Probe" 50000 20000]
Groups("1,c:2,s")
Layer(1 "top")
(
 Line[5000 5000 30000 12000 1600 2000 "clearline"]
)
"#;

#[test]
fn shared_names_require_layout_records() {
    for (file, prefix) in [
        ("wave.asc", "Version 4\nSHEET 1 880 680\n"),
        ("logic.asc", "!PADS-LOGIC-V9.0! DESIGN DATABASE ASCII FILE"),
        ("notes.txt", "A!REFDES!Not a drawing"),
        ("game.brd", "other board"),
        ("config.json", r#"{"docType":"3","head":{}}"#),
        ("sheet.json", r#"{"head":{"docType":1},"shape":[]}"#),
        ("snapshot.zip", "PK\u{3}\u{4}"),
        ("other.pcb", "not layout data"),
    ] {
        assert_eq!(detect(Path::new(file), prefix.as_bytes()), None, "{file}");
    }
    for (file, prefix, expected) in [
        ("old.BRD", "PCBNEW-BOARD Version 1", "Legacy KiCad PCB"),
        (
            "board.brd",
            r#"<eagle version="8"><drawing>"#,
            "Autodesk EAGLE PCB",
        ),
        ("board.asc", "!PADS-POWERPCB-V10.0", "PADS Layout"),
        ("board.PCB", "!PADS-POWERPCB-V9.4-BASIC!", "PADS Layout"),
        (
            "board.CPA",
            "\n(CADSTARPCB\n (HEADER",
            "CADSTAR PCB archive",
        ),
        ("board.txt", "A!REFDES!COMP_CLASS!", "Fabmaster PCB"),
        ("board.PCB", "ACCEL_ASCII \"board\"", "P-CAD PCB"),
    ] {
        assert_eq!(detect(Path::new(file), prefix.as_bytes()), Some(expected));
    }
    assert_eq!(
        detect(Path::new("a.pcbDOC"), COMPOUND),
        Some("Altium Designer PCB")
    );
    let mut header = [0; 260];
    header[248..251].copy_from_slice(b"all");
    assert_eq!(
        detect(Path::new("a.brd"), &header),
        Some("Cadence Allegro PCB")
    );
    assert_eq!(detect(Path::new("a.pcb"), GEDA), Some("gEDA / Lepton PCB"));
}

fn archive(name: &str, data: &[u8]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file(name, zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(data).unwrap();
    zip.finish().unwrap().into_inner()
}

#[test]
fn easyeda_single_layout_backups_are_bounded_and_unambiguous() {
    let data = br#"{"head":{"docType":"3"},"shape":[]}"#;
    let inner = archive("1-PCB_PCB_Test.json", data);
    let backup = archive("project.zip", &inner);
    assert_eq!(
        detect(Path::new("BackupProjects_Project.zip"), &backup),
        Some("EasyEDA Standard PCB")
    );
    assert_eq!(detect(Path::new("other.zip"), &backup), None);
    assert_eq!(easyeda::project(&backup).unwrap(), ("json", data.to_vec()));
    let open = || crate::zip_content::archive(&backup).unwrap();
    assert!(standard_project(open(), inner.len() - 1).is_err());
    assert_eq!(standard_project(open(), inner.len()).unwrap(), data);
    assert!(easyeda::project(&archive("outer.zip", &backup)).is_err());
    let multiple = archive("project.json", br#"{"pcbs":{"A":"main","B":"sub"}}"#);
    assert!(
        easyeda::project(&multiple)
            .unwrap_err()
            .contains("2 boards")
    );
}

#[test]
fn cancellation_precedes_import() {
    assert!(
        read(Path::new("test.pcb"), GEDA, &AtomicBool::new(true))
            .unwrap_err()
            .contains("cancelled")
    );
}

#[test]
#[ignore = "requires KiCad 10 and unprivileged bubblewrap"]
fn duplicated_imports_keep_independent_revisions_and_raster_sizes() {
    use crate::eda::read_board_strip;
    use std::sync::Arc;

    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("first.PCB");
    let b = dir.path().join("second.pcb");
    std::fs::write(&a, GEDA).unwrap();
    std::fs::write(&b, GEDA).unwrap();
    let load = |path: &Path, size| {
        read_board_strip(path, size, &false.into())
            .unwrap()
            .unwrap()
    };
    let size = [240, 96];
    let first = load(&a, size);
    assert!(first.image.is_some());
    let copy = load(&b, size);
    assert!(!Arc::ptr_eq(&first, &copy));
    assert!(first.image == copy.image);
    assert!(read_board_strip(&b, size, &true.into()).is_err());
    let larger = load(&b, [320, 180]);
    assert!(larger.image.is_some() && copy.image != larger.image);
    let changed = std::str::from_utf8(GEDA).unwrap().replace("30000", "26000");
    std::fs::write(&b, changed).unwrap();
    let second = load(&b, size);
    assert!(!Arc::ptr_eq(&copy, &second));
    assert_ne!(first.summary.specs, second.summary.specs);
    assert!(Arc::ptr_eq(&first, &load(&a, size)));
}

#[test]
#[ignore = "requires KiCad 10 and unprivileged bubblewrap"]
fn geda_import_draws_the_copper_track_and_warns_in_comparison() {
    let path = Path::new("a.pcb");
    let cancel = AtomicBool::new(false);
    let Document::KicadPcb(board) = read(path, GEDA, &cancel).unwrap() else {
        panic!()
    };
    assert_eq!(board.track_segment_count, 1);
    assert!(board.strip_summary().headline.contains("gEDA"));
    assert!(board.source_excerpt.contains("KiCad conversion"));
    board.render_thumbnail([320, 180], &cancel).unwrap();
    let drawing = comparison(path, GEDA, &cancel).unwrap();
    assert!(drawing.warnings.iter().any(|s| s.contains("gEDA")));
}
