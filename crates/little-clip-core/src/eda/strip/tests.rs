use super::*;
use crate::eda::{drawing::Drawing, eagle};

fn routing() -> Drawing {
    Drawing::new(ROUTING, String::new(), "mm")
}

#[test]
fn eagle_uses_only_placed_contacts_and_transforms_the_mirrored_footprint() {
    let body = r#"<!DOCTYPE eagle SYSTEM "eagle.dtd">
        <eagle version="9"><drawing><board>
        <libraries><library name="A"><packages>
        <package name="p"><smd x="1" y="3" dx="4" dy="2" layer="1"/></package>
        <package name="ignored"><pad x="200" y="100" drill="2"/></package>
        </packages>
        <metadata><package name="p"><pad x="800" y="400" drill="1"/></package></metadata>
        </library></libraries>
        <elements><element library="A" package="p" x="10" y="20" rot="MR90"/></elements>
        </board></drawing></eagle>"#;
    let mut drawing = routing();
    eagle::read(&mut drawing, body, &false.into()).unwrap();
    let drawing = drawing.finish(&[]).unwrap();
    assert_eq!(drawing.layers.len(), 1);
    assert_eq!(drawing.layers["Bottom pads"], 1);
    assert_eq!(drawing.bounds, [12., -23., 14., -19.]);
    let external = body.replace("eagle.dtd", "file:///external.dtd");
    assert!(eagle::read(&mut routing(), &external, &false.into()).is_err());
    assert!(eagle::read(&mut routing(), body, &true.into()).is_err());
}

#[test]
fn easyeda_routes_saved_copper_and_nested_lands_only_in_board_documents() {
    let body = br##"{"head":{"docType":"3"},"shape":[
        "TRACK~1~2~A~100 10 120 10 120 20",
        "TRACK~1~3~silk~100 10 400 400",
        "LIB~3~2~X#@$PAD~RECT~100~10~4~6~1~A~2~0~~0",
        "ARC~1~1~A~M 100 10 A 10 10 0 0 0 120 10",
        "VIA~120~10~3~A~0.75","VIA~900~800~3~A~"]}"##;
    let mut drawing = routing();
    easyeda::draw(&mut drawing, body, 4096, &false.into()).unwrap();
    let drawing = drawing.finish(&[]).unwrap();
    assert_eq!(drawing.layers["Bottom copper"], 2);
    assert!(drawing.layers["Top copper"] > 10);
    assert_eq!(drawing.layers["Top pads"], 1);
    assert_eq!(drawing.layers["Vias"], 1);
    assert_eq!(drawing.layers["Drills"], 1);
    assert!(drawing.bounds[2] < 32. && drawing.bounds[3] < 6.);
    let schematic = String::from_utf8_lossy(body).replace("\"3\"", "\"1\"");
    assert!(easyeda::draw(&mut routing(), schematic.as_bytes(), 4096, &false.into()).is_none());
    assert!(easyeda::draw(&mut routing(), body, 4096, &true.into()).is_none());
}

#[test]
fn quick_board_view_checks_revision_and_requires_copper() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.brd");
    let outline = r#"<wire x1="0" y1="0" x2="20" y2="0" width="0" layer="20"/>"#;
    let route = r#"<wire x1="1" y1="0" x2="3" y2="4" width=".25" curve="-90" layer="1"/>"#;
    let write = |line: &str| {
        std::fs::write(
            &path,
            format!(
                r#"<eagle version="9"><drawing><board>
          <plain>{outline}</plain><signals><signal>{line}</signal></signals>
          </board></drawing></eagle>"#
            ),
        )
        .unwrap();
        crate::file_inventory::current_revision(&path).unwrap()
    };
    let show = |rev| routing_preview(&path, rev, [240, 96], &false.into());
    let first = write("");
    assert!(show(first).is_none());
    let second = write(route);
    assert!(show(first).is_none());
    let view = show(second).unwrap();
    assert_eq!(view.summary.headline, "Autodesk EAGLE PCB");
    assert_eq!(view.image.unwrap().width, 240);
}
