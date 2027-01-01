use super::*;
use std::io::Write;

fn record(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().as_slice(), data].concat()
}

fn container(header: &[u8], component: Option<&[u8]>) -> Vec<u8> {
    let mut file = CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    file.create_stream("FileHeader")
        .unwrap()
        .write_all(header)
        .unwrap();
    if let Some(data) = component {
        file.create_storage("R").unwrap();
        file.create_stream("R/Parameters").unwrap();
        file.create_stream("R/Data")
            .unwrap()
            .write_all(data)
            .unwrap();
    }
    file.into_inner().into_inner()
}

fn parse(name: &str, bytes: &[u8]) -> Result<Drawing, String> {
    read(Path::new(name), bytes, &AtomicBool::new(false))?.finish(bytes)
}

#[test]
fn cfb_sheet_preserves_active_parts_and_fractional_wire_locations() {
    let data = [
        record(b"|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|"),
        record(b"|RECORD=1|CurrentPartId=1|LibReference=R"),
        record(b"|RECORD=14|OwnerIndex=0|OwnerPartId=2|Corner.X=5012|Corner.Y=52"),
        record(b"|RECORD=27|LocationCount=2|X1=10|Y1=20|X2=30|X2_Frac=50000|Y2=40"),
        record(b"|RECORD=25|Location.X=20|Location.Y=25|Text=old|%UTF8%Text=Signal"),
    ]
    .concat();
    let bytes = container(&data, None);
    let mut info = crate::eda::Inventory::default();
    metrics("schdoc", &bytes, &mut info, &false.into()).unwrap();
    assert_eq!((info.components, info.wires), (Some(1), Some(1)));
    let drawing = parse("R.SchDoc", &bytes).unwrap();
    assert!(!drawing.layers.contains_key("Symbol outlines"));
    assert_eq!(drawing.layers["Wires"], 1);
    assert!((drawing.bounds[2] - 30.5 * 0.254).abs() < 1e-8);
    assert!(drawing.details.iter().any(|(_, v)| v == "Signal"));
    assert!(parse("R.SchLib", &bytes).is_err());
    assert!(parse("R.SchDoc", &container(&data[..data.len() - 1], None)).is_err());
}

#[test]
fn project_lists_path_references_without_resolving_any_of_them() {
    let bytes=b"[Design]\r\n[Document1]\r\nDocumentPath=..\\board.PcbDoc\r\n[Document2]\r\nDocumentPath=/dev/null.schdoc\r\n[OutputGroup]\r\nDocumentPath=not-a-source";
    let mut info = crate::eda::Inventory::default();
    metrics("prjpcb", bytes, &mut info, &false.into()).unwrap();
    assert_eq!(
        (info.files, info.boards, info.sheets),
        (Some(2), Some(1), Some(1))
    );
    let drawing = parse("sample.prjPCB", bytes).unwrap();
    assert_eq!(drawing.details.len(), 2);
    assert_eq!(drawing.details[1].1, "/dev/null.schdoc");
    assert!(read(Path::new("sample.PrjPcb"), bytes, &AtomicBool::new(true)).is_err());
}

#[test]
fn library_footprints_and_packed_symbol_pins_draw_in_cells() {
    let mut track = vec![0; 45];
    track[0] = 1;
    track[21..25].copy_from_slice(&40000i32.to_le_bytes());
    track[29..33].copy_from_slice(&1000i32.to_le_bytes());
    let data = [record(b"\x01R"), vec![4], record(&track)].concat();
    let bytes = container(b"\x1b\0\0\0\x1bPCB 6.0 Binary Library File", Some(&data));
    assert_eq!(parse("r.PcbLib", &bytes).unwrap().layers["Top copper"], 1);

    let mut pin = vec![0; 28];
    pin[0] = 2;
    pin[5] = 1;
    pin[16] = 10;
    let mut packed = record(&pin);
    packed[3] = 1;
    let data = [record(b"|RECORD=1|LibReference=R"), packed].concat();
    let bytes = container(
        &record(b"|HEADER=Protel for Windows - Schematic Library Editor Binary File Version 5.0"),
        Some(&data),
    );
    assert_eq!(parse("r.SchLib", &bytes).unwrap().layers["Pins"], 1);
}

fn board_snapshot(tracks: &[u8]) -> Vec<u8> {
    let mut file = CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    file.create_stream("FileHeaderSix")
        .unwrap()
        .write_all(b"\x13\0\0\0\x13PCB 6.0 Binary File")
        .unwrap();
    let outline =
        record(b"|VX0=0mil|VY0=0mil|VX1=200mil|VY1=0mil|VX2=200mil|VY2=100mil|VX3=0mil|VY3=100mil");
    let mut pad = [0; 60];
    pad[0] = 74;
    for (offset, value) in [
        (13, 500_000i32),
        (17, 500_000),
        (21, 300_000),
        (25, 300_000),
        (45, 100_000),
    ] {
        pad[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    pad[49] = 1;
    let pads = [
        vec![2],
        record(b"1"),
        vec![0; 12],
        record(&pad),
        record(&[]),
    ]
    .concat();
    for (name, data) in [
        ("Board6", outline.as_slice()),
        ("Tracks6", tracks),
        ("Pads6", &pads),
    ] {
        file.create_storage(name).unwrap();
        file.create_stream(format!("{name}/Data"))
            .unwrap()
            .write_all(data)
            .unwrap();
    }
    file.into_inner().into_inner()
}

#[test]
fn provisional_board_recovers_tracks_and_plated_pads_only_for_current_sources() {
    use crate::{eda::routing_preview, file_inventory::current_revision};
    let mut track = [0; 45];
    track[0] = 32;
    for (offset, value) in [
        (13, 500_000i32),
        (17, 500_000),
        (21, 1_500_000),
        (25, 500_000),
        (29, 40_000),
    ] {
        track[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    let bytes = board_snapshot(&[vec![4], record(&track)].concat());
    let cancel = AtomicBool::new(false);
    let mut out = Drawing::new(crate::eda::strip::ROUTING, String::new(), "mm");
    draw_routing(&bytes, &mut out, &cancel).unwrap();
    for layer in ["Board outline", "Bottom copper", "Through pads", "Drills"] {
        assert!(out.layers.contains_key(layer), "{layer}");
    }
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("test.PcBDoc");
    std::fs::write(&path, &bytes).unwrap();
    let revision = current_revision(&path).unwrap();
    let preview = || routing_preview(&path, revision, [240, 96], &cancel);
    let strip = preview().unwrap();
    let image = strip.image.unwrap();
    let (pixels, tail) = image.premultiplied_rgba.as_chunks::<4>();
    assert!(tail.is_empty());
    assert_eq!(pixels.len(), (image.width * image.height) as usize);
    assert!(pixels.iter().any(|pixel| pixel[0] > 160));
    assert!(strip.summary.specs.contains("Loading"));
    assert!(routing_preview(&path, revision, [240, 96], &AtomicBool::new(true)).is_none());
    let replacement = folder.path().join("replacement.PcbDoc");
    std::fs::write(&replacement, &bytes).unwrap();
    std::fs::rename(replacement, &path).unwrap();
    assert!(preview().is_none());
    assert!(routing_preview(&path, current_revision(&path).unwrap(), [240, 96], &cancel).is_some());
    assert_eq!(std::fs::read(path).unwrap(), bytes);
}

#[test]
fn truncated_or_mismatched_tracks_do_not_publish_a_partial_import() {
    let mut out = Drawing::new(crate::eda::strip::ROUTING, String::new(), "mm");
    let cancel = AtomicBool::new(false);
    for tracks in [vec![4, 25, 0], vec![1, 0, 0, 0, 0], vec![4, 1, 0, 0, 0, 1]] {
        assert!(draw_routing(&board_snapshot(&tracks), &mut out, &cancel).is_err());
    }
}
