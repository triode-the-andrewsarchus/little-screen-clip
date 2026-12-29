use super::*;
use flate2::{Compression, write::DeflateEncoder};
use std::io::Write;

#[test]
fn saved_entity_ids_resolve_after_the_curve_and_omitted_coordinates_are_zero() {
    let bytes=b"\xb1\xb2\xb3SolveSpaceREVa\nEntity.h.v=00040000\nEntity.type=11000\nEntity.point[0].v=00040001\nEntity.point[1].v=00040002\nAddEntity\nEntity.h.v=00040001\nEntity.type=2001\nEntity.actPoint.x=-3\nAddEntity\nEntity.h.v=00040002\nEntity.type=2001\nEntity.actPoint.y=6\nAddEntity\n";
    let drawing = read(Path::new("example.slvs"), bytes, &AtomicBool::new(false))
        .unwrap()
        .finish(bytes)
        .unwrap();
    assert_eq!(drawing.bounds, [-3., -6., 0., 0.]);
    assert_eq!(drawing.layers["Sketch"], 1);
}

#[test]
fn xml_definition_links_saved_component_ids() {
    let data=br#"<Archive name="Root"><items><item name="ArchiveVersion"/></items>
        <chunks><chunk name="Definition"><chunks><chunk name="DefinitionObjects"><chunks>
        <chunk name="Object"><items><item name="Name">Start</item></items><chunks>
        <chunk name="Container"><items><item name="InstanceGuid">00000000-0000-0000-0000-000000000001</item></items>
        <chunks><chunk name="Attributes"><items><item name="Bounds"><X>0</X><Y>0</Y><W>20</W><H>15</H></item></items></chunk></chunks>
        </chunk></chunks></chunk>
        <chunk name="Object"><items><item name="Name">End</item></items><chunks>
        <chunk name="Container"><items><item name="Source">00000000-0000-0000-0000-000000000001</item></items>
        <chunks><chunk name="Attributes"><items><item name="Bounds"><X>100</X><Y>20</Y><W>20</W><H>15</H></item></items></chunk></chunks>
        </chunk></chunks></chunk>
        </chunks></chunk></chunks></chunk></chunks></Archive>"#;
    let drawing = read(Path::new("graph.ghx"), data, &AtomicBool::new(false)).unwrap();
    assert_eq!(drawing.layers["Components"], 8);
    assert_eq!(drawing.layers["Wires"], 3);
    assert!(drawing.details.iter().any(|(_, value)| value == "1 of 1"));
}

#[test]
fn unknown_binary_item_types_and_truncation_stop_before_misaligned_data() {
    let mut data =
        b"\x04Root\xff\xff\xff\xff\x01\0\0\0\0\0\0\0\x0eArchiveVersion\xff\xff\xff\xff".to_vec();
    data.extend(4242u32.to_le_bytes());
    let mut stream = DeflateEncoder::new(Vec::new(), Compression::fast());
    stream.write_all(&data).unwrap();
    let bytes = stream.finish().unwrap();
    let path = Path::new("g.gh");
    assert!(detect(path, &bytes).is_some());
    let cancel = AtomicBool::new(false);
    assert!(read(path, &bytes, &cancel).unwrap_err().contains("4242"));
    for i in 0..data.len() {
        assert!(binary::parse(&data[..i], &cancel).is_err());
    }
}

#[test]
fn periodic_splines_keep_saved_knots() {
    let mut source=b"\xb1\xb2\xb3SolveSpaceREVa\nEntity.h.v=abcd\nEntity.type=12001\nEntity.point[0].v=1\nEntity.point[1].v=2\nEntity.point[2].v=3\nAddEntity\n".to_vec();
    for (id, x, y) in [(1, 0, 0), (2, 10, 0), (3, 5, 10)] {
        source.extend(format!("Entity.h.v={id}\nEntity.type=2001\nEntity.actPoint.x={x}\nEntity.actPoint.y={y}\nAddEntity\n").as_bytes());
    }
    let drawing = read(Path::new("c.slvs"), &source, &AtomicBool::new(false))
        .unwrap()
        .finish(&source)
        .unwrap();
    assert_eq!(drawing.layers["Sketch"], 3 * 72);
    assert!(drawing.bounds[0] <= 0. && drawing.bounds[1] <= -10. && drawing.bounds[2] >= 10.);
}
