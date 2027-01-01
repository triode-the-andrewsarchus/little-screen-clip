use super::*;
use std::fs;

fn assert_drawing(name: &str, bytes: &[u8]) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(name);
    fs::write(&path, bytes).unwrap();
    assert!(candidate(&path), "{name}");
    let Some(Preview::Page(page)) = load(&path, &AtomicBool::new(false)) else {
        panic!("expected drawing for {name}");
    };
    let (pixels, _) = page.thumbnail.premultiplied_rgba.as_chunks::<4>();
    assert!(pixels.iter().any(|pixel| *pixel != pixels[0]), "{name}");
}

#[test]
fn renders_board_and_schematic_imports_by_contents() {
    assert_drawing(
        "router.DSN",
        br#"(pcb "Router export" (resolution um 10) (unit um)
        (structure (boundary (rect pcb 0 0 30000 20000)))
        (wiring (wire (path F.Cu 125 10000 5000 11000 6000))))"#,
    );
    assert_drawing(
        "layout.PCB",
        b"PCB FILE 5\nFT\n0 0 500 500 10 6 1\nENDPCB\n",
    );
    let logic = b"*PADS-LOGIC-V9.0* DESIGN EXPORT FILE\n*SCH*\nUNITS 0\n*SHT* 1 A\n*SIGNAL* Net1\nR1.1 R2.1 3 0\n100 0\n200 0\n200 100\n";
    assert_drawing("sheet.asc", logic);
    assert_drawing("sheet.txt", logic);
    assert_drawing(
        "sheet.json",
        br#"{"head":{"docType":"1"},"shape":["W~0 0 20 15 23 15~red~1"]}"#,
    );
    assert_drawing(
        "fabrication.xml",
        br#"<IPC-2581><Ecad><CadHeader units="MILLIMETER"/><CadData><Step name="board">
        <LayerFeature layerRef="F.Cu"><Set><Features>
        <Line startX="1" startY="1" endX="2" endY="2"/>
        </Features></Set></LayerFeature></Step></CadData></Ecad></IPC-2581>"#,
    );
}

#[test]
fn summarizes_model_only_decks_and_ads_netlists() {
    let directory = tempfile::tempdir().unwrap();
    for (name, data, title, finding) in [
        (
            "model.LIB",
            "* PSpice diode\n.model DFOO D(IS=1e-14)\n.end\n",
            "SPICE Netlist",
            ("First model", "DFOO"),
        ),
        (
            "netlist.log",
            "Options UseNutmegFormat=no TopDesignName=\"test:filter:schematic\"\nR:R1 A B R=50\n",
            "Keysight ADS netlist",
            ("R:R1", "A B R=50"),
        ),
    ] {
        let path = directory.path().join(name);
        fs::write(&path, data).unwrap();
        assert!(candidate(&path), "{name}");
        let Some(Preview::Summary(summary)) = load(&path, &AtomicBool::new(false)) else {
            panic!("expected summary for {name}");
        };
        assert_eq!(summary.title, title, "{name}");
        assert!(
            summary
                .rows
                .iter()
                .any(|(label, value)| { (label.as_str(), value.as_str()) == finding })
        );
        assert!(load(&path, &AtomicBool::new(true)).is_none());
    }
}

#[test]
fn summarizes_project_manifests_with_missing_companions() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("Project.PrjPcb");
    fs::write(
        &path,
        "[Design]\n[Document1]\nDocumentPath=missing.SchDoc\n[Document2]\nDocumentPath=../layout.PcbDoc\n",
    )
    .unwrap();
    let Some(Preview::Summary(summary)) = load(&path, &AtomicBool::new(false)) else {
        panic!("expected an Altium project summary");
    };
    assert_eq!(summary.subtitle, "Project · 2 documents");
    assert_eq!(
        summary.rows,
        [
            ("Schematics".into(), "missing.SchDoc".into()),
            ("Boards".into(), "../layout.PcbDoc".into()),
        ]
    );
}

#[test]
fn leaves_unrelated_shared_suffixes_to_their_existing_routes() {
    let directory = tempfile::tempdir().unwrap();
    for (name, data) in [
        ("chip.def", "LIBRARY example\nEXPORTS function"),
        ("crystal.cif", "data_example\n_cell_length_a 4.1"),
        ("code.lib", "library(x) { cell() {} }"),
        ("document.json", "{\"docType\":1}"),
        ("measurement.txt", "Voltage, Current\n1.0, 0.02"),
        ("sheet.asc", "Version 4\nSHEET 1 840 680\nWIRE 0 0 40 0"),
        (
            "trace.asc",
            "date Tue Mar 5 00:00:00 2024\nbase hex timestamps absolute",
        ),
    ] {
        let path = directory.path().join(name);
        fs::write(&path, data).unwrap();
        assert!(candidate(&path), "{name}");
        assert!(load(&path, &AtomicBool::new(false)).is_none(), "{name}");
    }
    assert!(!candidate(Path::new("build.log")));
    assert!(!candidate(Path::new("sim.cir")));
}

#[test]
#[ignore = "requires sandboxed KLayout, prepared by scripts/prepare_klayout.sh"]
fn renders_a_chip_layout_in_the_existing_sandbox() {
    assert_drawing(
        "mask.cif",
        b"(mask);DS1 1 10;9 CORE;L M1;B 4000 2000 0,0;DF;E\n",
    );
}
