use crate::eda::{self, Document, EdaFormat};
use std::{path::Path, sync::atomic::AtomicBool};

fn drawing(name: &str, body: &str) -> Box<super::Drawing> {
    let Document::Drawing(d) =
        eda::parse_bytes(Path::new(name), body.as_bytes(), &AtomicBool::new(false)).unwrap()
    else {
        panic!("expected drawing")
    };
    d
}

#[test]
fn eagle_uses_embedded_gate_transform_and_fits_only_the_first_sheet() {
    let body = r#"<?xml version="1.0"?>
<!DOCTYPE eagle SYSTEM "eagle.dtd">
<eagle version="9"><drawing><schematic>
<libraries><library name="lib"><symbols><symbol name="s"><wire x1="0" y1="0" x2="4" y2="0" width="0"/></symbol></symbols>
<devicesets><deviceset name="d"><gates><gate name="g" symbol="s"/></gates></deviceset></devicesets></library></libraries>
<parts><part name="R1" library="lib" deviceset="d"/></parts>
<sheets><sheet><instances><instance part="R1" gate="g" x="10" y="5" rot="R90"/></instances></sheet>
<sheet><wire x1="1" y1="3" x2="200" y2="0" width="0"/></sheet></sheets>
</schematic></drawing></eagle>"#;
    let d = drawing("sheet.SCH", body);
    assert_eq!(d.layers["Symbols"], 1);
    assert_eq!(d.bounds, [10., -9., 10., -5.]);
    assert!(d.notes[0].contains("1 of 2"));
    assert_eq!(drawing("symbols.lbr", body).units, "cells");
}

#[test]
fn recognized_sheets_render_and_respect_hidden_layers() {
    let cancel = &AtomicBool::new(false);
    for (name, body, layer) in [
        (
            "test.json",
            r#"{"head":{"docType":"1"},"shape":["W~0 0 20 15 23 15~red~1"]}"#,
            "Nets",
        ),
        ("test.sch", "v 20130925 2\nN 0 0 200 20 4", "Nets"),
        (
            "test.sch",
            "<Qucs Schematic 0.0.19>\n<Wires>\n<10 0 20 30 \"\" 0 0 0 \"\">\n</Wires>",
            "Wires",
        ),
        (
            "test.sch",
            "EESchema Schematic File Version 4\nWire Wire Line\n  0 0 23 24",
            "Wires",
        ),
    ] {
        let d = drawing(name, body);
        assert!(d.layers.contains_key(layer));
        let hidden = d.layers.keys().cloned().collect();
        let image = d.render(None, [256, 168], &hidden, cancel).unwrap();
        let visible = d
            .render(None, [256, 168], &Default::default(), cancel)
            .unwrap();
        assert_ne!(image.premultiplied_rgba, visible.premultiplied_rgba);
        assert!(
            image
                .premultiplied_rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p == &image.premultiplied_rgba[..4])
        );
        assert!(
            eda::parse_bytes(Path::new(name), body.as_bytes(), &AtomicBool::new(true)).is_err()
        );
    }
}

#[test]
fn schematic_signatures_preserve_unrelated_documents() {
    for (file, other) in [
        ("note.json", "{\"docType\":1}"),
        ("model.lib", "library(x) { cell() {} }"),
        ("doc.sch", "<schema/>"),
        ("header.sym", "v unknown"),
        ("x.net", "graph g {}"),
    ] {
        assert!(
            !eda::recognizes_import(Path::new(file), other.as_bytes()),
            "{file}"
        );
    }
    assert!(eda::recognizes_import(
        Path::new("amp.lib"),
        b"* PSpice model\n.subckt amp a b c"
    ));
}

#[test]
fn net_geometry_compares_without_depending_on_serialization_order() {
    let dir = tempfile::tempdir().unwrap();
    let inputs = [
        "N 0 10 20 10 4\nN 0 0 5 0 4",
        "N 0 0 5 0 4\nN 0 10 20 10 4",
        "N 0 0 5 0 4\nN 0 10 21 10 4",
    ];
    let sources: Vec<_> = inputs
        .iter()
        .enumerate()
        .map(|(id, lines)| {
            let path = dir.path().join(format!("sheet-{id}.sch"));
            std::fs::write(&path, format!("v 20130925 2\n{lines}")).unwrap();
            crate::file_source::FileSource::capture(&path).unwrap()
        })
        .collect();
    let compare = |i: usize| {
        eda::source_compare::compare_sources(
            EdaFormat::Drawing(super::GEDA, "mil"),
            [&sources[0], &sources[i]],
            &AtomicBool::new(false),
        )
        .unwrap()
    };
    assert!(compare(1).changes.is_empty());
    assert!(!compare(2).changes.is_empty());
}
