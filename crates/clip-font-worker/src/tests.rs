use super::*;
use read_fonts::model::glyph::outline::PathElement;
use ttf_parser::{Face, GlyphId};

// Two encodings of the same synthetic fontTools face. A is a triangle,
// B a cubic, a1 is unmapped and uni03A9 exercises an explicit Unicode name.
const ASCII: &[u8] = include_bytes!("../../clip-file-formats/tests/fixtures/beacon.pfa");
const BINARY: &[u8] = include_bytes!("../../clip-file-formats/tests/fixtures/beacon.pfb");

#[test]
fn type1_containers_produce_the_same_readable_face() {
    let bytes = convert("pfa", ASCII).unwrap();
    assert_eq!(bytes, convert("pfb", BINARY).unwrap());
    let face = Face::parse(&bytes, 0).unwrap();
    assert_eq!(face.number_of_glyphs(), 5);
    assert_eq!(face.units_per_em(), 1000);
    assert_eq!((face.ascender(), face.descender()), (800, -200));
    assert_eq!(face.glyph_index('A'), Some(GlyphId(1)));
    assert_eq!(face.glyph_index('Ω'), Some(GlyphId(4)));
    assert!(face.glyph_index('✁').is_none());
    assert_eq!(face.glyph_hor_advance(GlyphId(2)), Some(465));
    let a = face.glyph_bounding_box(GlyphId(1)).unwrap();
    assert_eq!((a.x_min, a.y_max, a.x_max), (30, 600, 430));
    let b = face.glyph_bounding_box(GlyphId(2)).unwrap();
    assert_eq!((b.x_min, b.y_min, b.y_max), (30, 30, 530));
    let name = face
        .names()
        .into_iter()
        .find(|n| n.name_id == ttf_parser::name_id::FAMILY)
        .unwrap();
    assert_eq!(name.to_string().as_deref(), Some("Beacon"));
}

#[test]
fn unsupported_sources_request_the_original_converter() {
    assert!(convert("pfb", ASCII).is_none());
    assert!(convert("pfa", BINARY).is_none());
    assert!(convert("pfb", &BINARY[..64]).is_none());
    assert!(convert("pfa", b"%!PS\n/FontName /Incomplete").is_none());
    assert!(convert("ttf", ASCII).is_none());
}

#[test]
fn long_supplementary_names_cannot_wrap_utf16_offsets() {
    let mut face = Outlines::default();
    face.add(0, "A", None, 520, &[]).unwrap();
    let long = "🪶".repeat(4096);
    let fields = [0, 1, 2, 4, 5, 6, 10].map(|id| (id, Some(long.as_str())));
    assert!(face.build(800, 200, fields).is_none());
}

#[test]
fn fontforge_preserves_source_order_and_resolves_forward_references_by_id() {
    let sfd = b"SplineFontDB: 3.0
Ascent: 1556
Descent: 492
Layer: 1 1 \"Fore\" 0
StartChar: copy
Encoding: 0 66 130
Width: 700
Back
Refer: 130 66 N 1 0 0 1 0 0
Layer: 1
Refer: 22 67 N 2 0 0 1 70 0
EndChar
StartChar: C
Encoding: 22 -1
Refer: 49 65 N 1 0 0 1 15 0
EndChar
StartChar: A
Encoding: 7 65 49
SplineSet
-0.25 0 m 1
150 300 150 300 300 0 c 1
EndSplineSet
EndChar";
    let bytes = convert("sfd", sfd).unwrap();
    let face = Face::parse(&bytes, 0).unwrap();
    assert_eq!(face.units_per_em(), 2048);
    assert_eq!(face.number_of_glyphs(), 4);
    assert_eq!(face.glyph_index('C'), Some(GlyphId(2)));
    assert_eq!(face.glyph_index('A'), Some(GlyphId(3)));
    let b = face.glyph_index('B').unwrap();
    assert_eq!(b, GlyphId(1));
    assert_eq!(face.glyph_hor_advance(b), Some(700));
    let bounds = face.glyph_bounding_box(b).unwrap();
    // Quadratic raised to cubic. The control points are 2/3 of the
    // distance to the original handle. Round after both transforms.
    assert_eq!((bounds.x_min, bounds.x_max, bounds.y_max), (100, 700, 200));
}

#[test]
fn fontforge_accepts_implicit_version_one_paths_but_declines_invalid_geometry() {
    let header = "SplineFontDB: 1.0\nStartChar: A\nEncoding: 65 65\nFore\n";
    let text = format!("{header}10 0 m 1\n80 50 l 1\n0 100 l 1\nEndSplineSet\nEndChar");
    let bytes = convert("sfd", text.as_bytes()).unwrap();
    let face = Face::parse(&bytes, 0).unwrap();
    let a = face
        .glyph_bounding_box(face.glyph_index('A').unwrap())
        .unwrap();
    assert_eq!((a.x_min, a.x_max, a.y_max), (0, 80, 100));
    for bad in [
        "Refer: 65 65 N 1 0 0 1 0 0",
        "Refer: 999 65 N 1 0 0 1 0 0",
        "0 1 m 1\n1 NaN l 1\nEndSplineSet",
        "0 1 m 1\n2 3 l 1",
        "SplineSet\n1 2 l 1\nEndSplineSet",
        "Width: -1",
    ] {
        assert!(
            sfd::read(&format!("{header}{bad}\nEndChar")).is_none(),
            "{bad}"
        );
    }
}

#[test]
fn round_before_computing_deltas_and_decline_out_of_range_outlines() {
    use PathElement::*;
    let mut bounds = [0; 4];
    let path = [MoveTo { x: 0.5, y: -1.5 }, LineTo { x: 0.75, y: 1.2 }];
    assert_eq!(
        cff::charstring(0, &path, &mut bounds).unwrap(),
        [139, 140, 138, 21, 139, 141, 5, 14]
    );
    for x in [f32::NAN, 33000., -50000.] {
        assert!(cff::charstring(0, &[MoveTo { x, y: 0. }], &mut bounds).is_none());
    }
    let path = [MoveTo { x: -20000., y: 0. }, LineTo { x: 20000., y: 0. }];
    assert!(cff::charstring(0, &path, &mut bounds).is_none());
}
