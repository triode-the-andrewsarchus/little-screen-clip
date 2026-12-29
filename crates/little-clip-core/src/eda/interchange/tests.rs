use super::*;

fn parse(name: &str, text: &str) -> Drawing {
    let cancel = AtomicBool::new(false);
    let bytes = text.as_bytes();
    let layout = read(Path::new(name), bytes, &cancel)
        .unwrap()
        .finish(bytes)
        .unwrap();
    layout
        .render(None, [320, 180], &Default::default(), &cancel)
        .unwrap();
    layout.clone().comparison(&cancel).unwrap();
    layout
}

#[test]
fn gencad_resolves_quoted_shapes_rotation_and_track_width_units() {
    let board = parse(
        "probe.cad",
        r#"$HEADER
GENCAD 1.4
UNITS USER 1000
$ENDHEADER
$SHAPES
SHAPE "Surface mount"
PIN 1 PAD 100 0 TOP 0 0
$COMPONENTS
COMPONENT "U1"
PLACE 0 0
ROTATION 90
SHAPE "Surface mount" 0 0
$TRACKS
TRACK T1 8
$ROUTES
TRACK T1
LAYER INNER
LINE 0 0 200 0
$ENDROUTES"#,
    );
    assert_eq!(board.layers["Top pins"], 1);
    assert_eq!(board.layers["INNER"], 1);
    assert!((board.bounds[2] - 5.08).abs() < 0.001);
    assert!((board.bounds[1] + 2.78).abs() < 0.001);
}

#[test]
fn specctra_respects_quote_delimiter_and_resolution_is_not_the_unit_scale() {
    let board = parse(
        "probe.dsn",
        r#"(pcb "Router export"
(parser (string_quote "))
(resolution um 10)(unit um)
(structure (boundary (rect pcb 0 0 30000 20000)))
(library (image "U package" (pin pad (rotate 45) 1 0 0)))
(placement (component "U package" (place R1 10000 5000 back 90)))
(wiring (wire (path F.Cu 125 10000 5000 11000 6000)) (via via1 11000 6000)))"#,
    );
    assert_eq!(board.bounds, [0., -20., 30., 0.]);
    assert_eq!(board.layers["F.Cu"], 1);
    assert_eq!(board.layers["Bottom pins"], 1);
    assert_eq!(board.layers["Vias"], 1);
}

#[test]
fn plaintext_boardview_aligns_the_mirrored_side_to_the_header_height() {
    let board = parse(
        "probe.brd",
        "0\r\nBRDOUT: 4 1000 800\n0 0\n1000 0\n1000 200\n0 200\nNETS: 1\n1 GND\nPARTS: 1\nJ1 10 780 150 700 0 2\nPINS: 1\n50 750 1 2",
    );
    assert_eq!(board.bounds, [0., 0., 1000., 200.]);
    assert_eq!(board.layers["Bottom pins"], 1);
    assert_eq!(board.details[0], ("J1".into(), "GND".into()));
    let tabular = parse(
        "board.bvr",
        "BVRAW_FORMAT_1\n<<Layout>>\n0 0\n4 0\n4 4\n<<Pin>>\nR1 (T) 1 IN 1 2 1 A",
    );
    assert_eq!(tabular.layers["Top pins"], 1);
    let raw = parse(
        "board.bvr",
        "BVRAW_FORMAT_3\nPART_NAME P\nPIN_ID 4\nPIN_SIDE T\nPIN_ORIGIN 4 9\nPIN_RADIUS 2\nPIN_NET A\nPIN_END\nPART_END",
    );
    assert_eq!(raw.layers["Top pins"], 1);
}

#[test]
fn suffix_alone_does_not_claim_noninterchange_projects() {
    for file in ["test.brd", "other.dsn", "other.cad", "other.bvr"] {
        assert!(detect(Path::new(file), b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1").is_none());
        assert!(detect(Path::new(file), b"other content").is_none());
    }
}
