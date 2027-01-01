use super::*;
use base64::prelude::*;
use std::io::{Cursor, Write};

const V1: &str = r#"{"name":"Atlas","description":"Navigator","first_mes":"Hello"}"#;
const V2: &str = r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"Iona","description":"Sky\nsurveyor","first_mes":"Hi","creator":"Observatory","character_version":"2.7","tags":["Maps","Sky"],"alternate_greetings":["Welcome"],"character_book":{"entries":[{"keys":["star"],"content":"The observatory"}]}}}"#;
const V3: &str = r#"{"spec":"chara_card_v3","spec_version":"3.0","data":{"name":"Étoile","first_mes":"Hi","system_prompt":"{{char}}","group_only_greetings":["Welcome everyone"]}}"#;

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend(kind);
    out.extend(data);
    out.extend(crc32fast::hash(&out[4..]).to_be_bytes());
    out
}
fn png(chunks: Vec<Vec<u8>>) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(3, 4)
        .write_to(&mut buf, image::ImageFormat::Png)
        .unwrap();
    let mut png = buf.into_inner();
    let end = png.split_off(png.len() - 12);
    png.extend(chunks.into_iter().flatten());
    png.extend(end);
    png
}
fn card(bytes: Vec<u8>) -> Option<Document> {
    document(&mut Cursor::new(bytes), &AtomicBool::new(false))
}
fn text(keyword: &str, json: &str) -> Vec<u8> {
    png_chunk(
        b"tEXt",
        format!("{keyword}\0{}", BASE64_STANDARD.encode(json)).as_bytes(),
    )
}
#[test]
fn prefers_explicit_ccv3_over_legacy_fallback_after_pixels() {
    let doc = card(png(vec![text("chara", V2), text("ccv3", V3)])).unwrap();
    assert_eq!(doc.summary.name, "Étoile");
    assert_eq!(doc.summary.spec, "CCv3");
    assert_eq!(doc.summary.greetings, 2);
    assert!(
        doc.fields
            .iter()
            .any(|f| f.section == Section::Prompts && f.body == "{{char}}")
    );
    let fallback = card(png(vec![text("ccv3", "{}"), text("Chara", V1)])).unwrap();
    assert_eq!(fallback.summary.name, "Atlas");
}
#[test]
fn compressed_card_has_bounded_summary_and_full_lore() {
    let mut encoder =
        flate2::write::ZlibEncoder::new(b"chara\0\0".to_vec(), flate2::Compression::fast());
    encoder
        .write_all(BASE64_STANDARD.encode(V2).as_bytes())
        .unwrap();
    let doc = card(png(vec![png_chunk(b"zTXt", &encoder.finish().unwrap())])).unwrap();
    assert_eq!(doc.summary.description, "Sky surveyor");
    assert_eq!(doc.summary.version, "2.7");
    assert_eq!(doc.summary.tags, ["Maps", "Sky"]);
    assert_eq!((doc.summary.greetings, doc.summary.lore), (2, 1));
    assert!(
        doc.fields
            .iter()
            .any(|f| f.section == Section::Lore && f.body.contains("star"))
    );
}

#[test]
fn international_text_is_read_and_oversized_compressed_fields_are_rejected() {
    let mut i18n = b"ccv3\0\0\0en\0Card\0".to_vec();
    i18n.extend(BASE64_STANDARD.encode(V3).as_bytes());
    assert_eq!(
        card(png(vec![png_chunk(b"iTXt", &i18n)]))
            .unwrap()
            .summary
            .name,
        "Étoile"
    );
    let mut bomb =
        flate2::write::ZlibEncoder::new(b"chara\0\0".to_vec(), flate2::Compression::fast());
    bomb.write_all(V1.as_bytes()).unwrap();
    bomb.write_all(&vec![b' '; 2 * 1024 * 1024]).unwrap();
    assert!(card(png(vec![png_chunk(b"zTXt", &bomb.finish().unwrap())])).is_none());
}
#[test]
fn ordinary_images_invalid_data_and_cancelled_previews_stay_images() {
    assert!(card(png(vec![])).is_none());
    assert!(card(png(vec![text("comment", V2)])).is_none());
    assert!(
        card(png(vec![text(
            "chara",
            r#"{"name":"Photo","description":"An ordinary portrait"}"#
        )]))
        .is_none()
    );
    let mut corrupt = text("chara", V1);
    *corrupt.last_mut().unwrap() ^= 1;
    assert!(card(png(vec![corrupt])).is_none());
    assert!(card(png(vec![text("chara", "not JSON")])).is_none());
    let image = png(vec![text("ccv3", V3)]);
    assert!(summary(&mut Cursor::new(&image), &AtomicBool::new(true)).is_none());
    assert!(summary(&mut Cursor::new(&image), &AtomicBool::new(false)).is_some());
    let mut huge = b"\x89PNG\r\n\x1a\n".to_vec();
    huge.extend(u32::MAX.to_be_bytes());
    huge.extend(b"tEXt");
    assert!(card(huge).is_none());
}

// A TIFF IFD points to an EXIF IFD containing UserComment as undefined bytes.
fn webp(comment: &[u8]) -> Vec<u8> {
    let mut tiff = b"II\x2a\0\x08\0\0\0\x01\0\x69\x87\x04\0\x01\0\0\0\x1a\0\0\0\0\0\0\0".to_vec();
    tiff.extend(b"\x01\0\x86\x92\x07\0");
    tiff.extend((comment.len() as u32).to_le_bytes());
    tiff.extend(44_u32.to_le_bytes());
    tiff.extend([0; 4]);
    tiff.extend(comment);
    let mut riff = b"WEBPJUNK\x01\0\0\0X\0EXIF".to_vec();
    riff.extend((tiff.len() as u32).to_le_bytes());
    riff.extend(tiff);
    if riff.len() % 2 == 1 {
        riff.push(0);
    }
    [
        b"RIFF".as_slice(),
        &(riff.len() as u32).to_le_bytes(),
        &riff,
    ]
    .concat()
}

#[test]
fn reads_webp_exif_comments_with_riff_padding_and_legacy_serializations() {
    let ascii = format!("ASCII\0\0\0{V1}");
    assert_eq!(card(webp(ascii.as_bytes())).unwrap().summary.spec, "V1");
    let decimal = V2
        .bytes()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join(",");
    assert_eq!(card(webp(decimal.as_bytes())).unwrap().summary.name, "Iona");
    let mut unicode = b"UNICODE\0".to_vec();
    unicode.extend(V3.encode_utf16().flat_map(u16::to_le_bytes));
    assert_eq!(card(webp(&unicode)).unwrap().summary.name, "Étoile");
    assert!(card(webp(b"ASCII\0\0\0Nice view")).is_none());
    let mut truncated = webp(ascii.as_bytes());
    truncated[4..8].copy_from_slice(&4_u32.to_le_bytes());
    assert!(card(truncated).is_none());
}

#[test]
fn png_metadata_prefers_layout_to_prompt_and_character_to_either() {
    let layout = png_chunk(
        b"tEXt",
        b"workflow\0{\"nodes\":[{\"type\":\"Layout\",\"pos\":[0,0],\"id\":1}],\"links\":[]}",
    );
    let prompt = png_chunk(
        b"tEXt",
        b"prompt\0{\"1\":{\"class_type\":\"API\",\"inputs\":{}}}",
    );
    let read = |chunks| ImageMetadata::read(&mut Cursor::new(png(chunks)), &AtomicBool::new(false));
    for chunks in [
        vec![layout.clone(), prompt.clone()],
        vec![prompt, layout.clone()],
    ] {
        assert_eq!(read(chunks).workflow.unwrap().nodes[0].0, "Layout");
    }
    let mixed = read(vec![layout, text("chara", V2)]);
    assert_eq!(mixed.card.unwrap().name, "Iona");
    assert!(mixed.workflow.is_none());
}

#[test]
fn named_png_field_skips_unrelated_or_corrupt_chunks() {
    let mut bad = png_chunk(b"tEXt", b"mxfile\0bad");
    *bad.last_mut().unwrap() ^= 1;
    let bytes = png(vec![
        png_chunk(b"tEXt", b"other\0ignore"),
        bad,
        png_chunk(b"tEXt", b"mxfile\0%3Cmxfile%2F%3E"),
    ]);
    let get = |stop: bool| png_text_field(&mut Cursor::new(&bytes), b"mxfile", &stop.into());
    assert!(get(true).is_none());
    assert_eq!(get(false).as_deref(), Some(b"%3Cmxfile%2F%3E".as_slice()));
}
