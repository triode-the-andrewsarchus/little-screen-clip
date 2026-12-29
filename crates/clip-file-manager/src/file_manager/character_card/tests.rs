use super::*;
use crate::{
    file_manager::{filesystem, image_strip},
    image_preview::DecodedImageData,
};
use base64::prelude::*;
use std::{io::Cursor, sync::atomic::AtomicBool};

#[test]
fn row_and_viewer_detect_the_same_real_image_and_reject_a_substituted_source() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("harbour.png");
    let cancelled = AtomicBool::new(false);
    let mut raw = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(40, 56)
        .write_to(&mut raw, image::ImageFormat::Png)
        .unwrap();
    let mut bytes = raw.into_inner();
    let inspect = |input: &[u8]| {
        std::fs::write(&path, input).unwrap();
        let entry = filesystem::read_directory(folder.path(), &cancelled)
            .unwrap()
            .entries
            .pop()
            .unwrap();
        let data = image_strip::load(&path, entry.revision, &cancelled);
        let analysis = data.photo.expect("decoded photo");
        let decoded = DecodedImageData::from_path(&path).unwrap();
        let prepared = Prepared::detect(&decoded, &cancelled, &mut None);
        assert_eq!(analysis.card.is_some(), prepared.is_some());
        (entry, analysis)
    };
    let (ordinary, photo) = inspect(&bytes);
    assert!(photo.card.is_none());
    let end = bytes.split_off(bytes.len() - 12);
    let json = r#"{"name":"Harbour","description":"Charts the tides","first_mes":"High tide!"}"#;
    let chunk = format!("tEXtchara\0{}", BASE64_STANDARD.encode(json));
    let mut crc = flate2::Crc::new();
    crc.update(chunk.as_bytes());
    bytes.extend(((chunk.len() - 4) as u32).to_be_bytes());
    bytes.extend(chunk.as_bytes());
    bytes.extend(crc.sum().to_be_bytes());
    bytes.extend(end);
    let (_, photo) = inspect(&bytes);
    assert_eq!(photo.card.as_ref().unwrap().name, "Harbour");
    assert!(
        image_strip::load(&path, ordinary.revision, &cancelled)
            .photo
            .is_none()
    );
}
