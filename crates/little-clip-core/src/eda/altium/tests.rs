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
