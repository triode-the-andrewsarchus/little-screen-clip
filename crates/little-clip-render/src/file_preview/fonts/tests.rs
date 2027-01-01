use super::*;
use std::fs;

const TTF: &[u8] = little_clip_core::font_assets::GRAPHVIZ_FONT_BYTES[5];
const OTF: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../vendor/tikra/src/fonts/texgyretermes-regular-subset.otf"
));

fn preview(name: &str, bytes: &[u8]) -> Option<Preview> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    fs::write(&path, bytes).unwrap();
    assert!(candidate(&path), "{name}");
    load(&path, &AtomicBool::new(false))
}

fn image(name: &str, bytes: &[u8]) -> ImageThumbnail {
    let Some(Preview::Page(page)) = preview(name, bytes) else {
        panic!("expected a specimen for {name}");
    };
    let (pixels, _) = page.thumbnail.premultiplied_rgba.as_chunks::<4>();
    assert!(pixels.iter().any(|pixel| pixel != &pixels[0]), "{name}");
    assert!(page.thumbnail.width <= 320 && page.thumbnail.height <= 112);
    page.thumbnail
}

fn collection(face: &[u8]) -> Vec<u8> {
    let mut result = b"ttcf\0\x01\0\0\0\0\0\x01\0\0\0\x10".to_vec();
    result.extend(face);
    let count = usize::from(u16::from_be_bytes([face[4], face[5]]));
    for record in result[28..28 + 16 * count].as_chunks_mut::<16>().0 {
        let offset = u32::from_be_bytes(record[8..12].try_into().unwrap());
        record[8..12].copy_from_slice(&(offset + 16).to_be_bytes());
    }
    result
}

#[test]
fn outline_faces_and_wrappers_render_real_glyphs() {
    let mut eot = vec![0; 82];
    eot[..4].copy_from_slice(&((TTF.len() + 82) as u32).to_le_bytes());
    eot[4..8].copy_from_slice(&(TTF.len() as u32).to_le_bytes());
    eot[8..12].copy_from_slice(&0x10000u32.to_le_bytes());
    eot[34..36].copy_from_slice(b"LP");
    eot.extend(TTF);
    for (name, bytes) in [
        ("mono.ttf", TTF),
        ("serif.otf", OTF),
        ("mono.ttc", &collection(TTF)),
        ("serif.OTC", &collection(OTF)),
        ("mono.eot", eot.as_slice()),
        (
            "latin.woff",
            include_bytes!("../../../../clip-file-manager/tests/fixtures/fonts/latin.woff"),
        ),
        (
            "latin.woff2",
            include_bytes!("../../../../clip-file-manager/tests/fixtures/fonts/latin.woff2"),
        ),
    ] {
        image(name, bytes);
    }
}

#[test]
fn outline_sample_falls_back_to_glyph_ids_without_a_unicode_map() {
    let mut data = TTF.to_vec();
    let count = usize::from(u16::from_be_bytes([data[4], data[5]]));
    let (records, _) = data[12..12 + count * 16].as_chunks_mut::<16>();
    let cmap = records
        .iter_mut()
        .find(|record| &record[..4] == b"cmap")
        .unwrap();
    cmap[12..].fill(0);
    assert!(Face::parse(&data, 0).unwrap().glyph_index('A').is_none());
    image("icons.ttf", &data);
}

fn windows_bitmap() -> Vec<u8> {
    let mut data = vec![0; 170];
    data[1] = 2;
    data[2] = 170;
    data[74] = 2;
    data[88] = 2;
    data[95] = 65;
    data[96] = 65;
    data[105] = 164;
    data[113] = 160;
    data[118] = 9;
    data[120] = 160;
    data[160..168].copy_from_slice(b"\x80\x40\x80\0Test");
    data
}

#[test]
fn bitmap_specimen_preserves_aspect_and_uses_mapped_or_raw_codes() {
    let result = image(
        "wide.bdf",
        b"STARTFONT 2.1\nSTARTCHAR wide\nENCODING 61441\nDWIDTH 7 0\nBBX 7 2 0 0\nBITMAP\nFE\nFE\nENDCHAR\nENDFONT\n",
    );
    let (pixels, _) = result.premultiplied_rgba.as_chunks::<4>();
    let rows: Vec<_> = pixels
        .chunks_exact(result.width as usize)
        .map(|row| row.iter().filter(|pixel| *pixel == &INK).count())
        .filter(|count| *count > 0)
        .collect();
    assert!((rows[0] as f32 / rows.len() as f32 - 3.5).abs() < 0.1);

    let fnt = windows_bitmap();
    image("small.FNT", &fnt);
    let mut fon = vec![0; 160];
    fon[..2].copy_from_slice(b"MZ");
    fon[60] = 64;
    fon[64..66].copy_from_slice(b"NE");
    fon[100] = 48;
    fon[102] = 84;
    fon[112] = 1;
    fon[114..117].copy_from_slice(&[8, 0x80, 1]);
    fon[122] = 80;
    fon[124] = 85;
    fon.extend(&fnt);
    image("small.fon", &fon);

    let mut psf: Vec<u8> = [0x864ab572u32, 0, 32, 0, 1, 3, 3, 3]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    psf.extend([0x40, 0xa0, 0xe0]);
    image("console.psf", &psf);
    image("console.PSFU", &psf);
}

#[test]
fn draws_pcf_and_compressed_bitmap_fonts() {
    let mut pcf = vec![0; 56];
    pcf[..4].copy_from_slice(b"\x01fcp");
    pcf[4] = 3;
    let metrics = vec![0, 1, 0, 0, 1, 0, 128, 131, 132, 129, 128];
    let mut bitmap = vec![0; 28];
    bitmap[4] = 1;
    bitmap[12] = 1;
    bitmap.push(5);
    let encoding = vec![0, 0, 0, 0, 65, 0, 65, 0, 0, 0, 0, 0, 65, 0, 0, 0];
    for (offset, (kind, table)) in [(4, metrics), (8, bitmap), (32, encoding)]
        .into_iter()
        .enumerate()
    {
        let at = 8 + offset * 16;
        pcf[at] = kind;
        pcf[at + 8] = table.len() as u8;
        pcf[at + 12] = pcf.len() as u8;
        pcf.extend(table);
    }

    // The miniature PCF above and the PSF2 in the preceding test, with gzip envelopes.
    const PCF_GZ: &[u8] = &[
        0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0xff, 0x63, 0x4c, 0x4b, 0x2e, 0x60,
        0x66, 0x60, 0x60, 0x60, 0x61, 0x80, 0x00, 0x6e, 0x20, 0xb6, 0x00, 0x62, 0x0e, 0x28, 0x5f,
        0x16, 0x88, 0x9d, 0x81, 0x58, 0x01, 0xca, 0x17, 0x00, 0xe2, 0x04, 0x10, 0x83, 0x11, 0x84,
        0x1a, 0x9a, 0x5b, 0x1a, 0x1b, 0xa0, 0x3c, 0x06, 0x64, 0x1a, 0x06, 0x58, 0x41, 0x84, 0x23,
        0x10, 0x42, 0x68, 0x06, 0x06, 0x00, 0xcb, 0x2e, 0x1d, 0x86, 0x70, 0x00, 0x00, 0x00,
    ];
    const PSF_GZ: &[u8] = &[
        0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0xff, 0x2b, 0xda, 0xea, 0xd5, 0xc6,
        0x00, 0x04, 0x0a, 0x0c, 0x10, 0xc0, 0x08, 0xc4, 0xcc, 0x48, 0xd8, 0x61, 0xc1, 0x03, 0x00,
        0x40, 0x80, 0x12, 0x88, 0x23, 0x00, 0x00, 0x00,
    ];
    assert_eq!(image("small.pcf", &pcf), image("small.PCF.GZ", PCF_GZ));
    assert_eq!(
        image("console.psf.gz", PSF_GZ),
        image("console.psfu.gz", PSF_GZ)
    );
}

#[test]
#[ignore = "requires bubblewrap and the clip-font-worker executable beside the test binary"]
fn draws_sandboxed_type1_and_fontforge_fonts() {
    for (name, bytes) in [
        (
            "beacon.pfa",
            include_bytes!("../../../../clip-file-formats/tests/fixtures/beacon.pfa").as_slice(),
        ),
        (
            "beacon.pfb",
            include_bytes!("../../../../clip-file-formats/tests/fixtures/beacon.pfb").as_slice(),
        ),
        (
            "simple.sfd",
            b"SplineFontDB: 1.0\nStartChar: A\nEncoding: 65 65\nWidth: 500\nFore\n10 0 m 1\n80 50 l 1\n0 100 l 1\n10 0 l 1\nEndSplineSet\nEndChar",
        ),
    ] {
        image(name, bytes);
    }
}

#[test]
fn font_metrics_and_blank_bitmaps_get_summary_cards() {
    let Some(Preview::Summary(summary)) = preview(
        "metrics.afm",
        b"StartFontMetrics 4.1\nFontName Preview\nStartCharMetrics 1\nC 65 ; WX 625 ; N A ;\nEndCharMetrics\nEndFontMetrics\n",
    ) else {
        panic!("expected AFM metrics");
    };
    assert_eq!(summary.title, "AFM · Preview");
    assert!(summary.rows.iter().any(|row| row.1 == "625 units"));
    let mut pfm = vec![0; 154];
    pfm[1] = 1;
    pfm[2] = 154;
    pfm[86] = 42;
    pfm[95] = 65;
    pfm[96] = 65;
    pfm[105] = 147;
    pfm[117] = 30;
    pfm[147..153].copy_from_slice(b"Sample");
    let Some(Preview::Summary(summary)) = preview("metrics.PFM", &pfm) else {
        panic!("expected PFM metrics");
    };
    assert_eq!(summary.title, "PFM · Sample");
    let mut blank = windows_bitmap();
    blank[160..164].fill(0);
    assert!(matches!(
        preview("blank.fnt", &blank),
        Some(Preview::Summary(_))
    ));
}

#[test]
fn ambiguous_file_names_require_a_windows_font_header() {
    assert!(preview("texture.PFM", b"PF\n320 240\n-1.0\n").is_none());
    assert!(preview("texture.fnt", b"info face=Texture size=14\n").is_none());
    assert!(!candidate(Path::new("ordinary.gz")));
}
