use super::*;
use std::io::{Cursor, Write};

#[test]
fn unrelated_bundle_marker_cannot_authorize_a_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let root = DocumentResources::in_directory(tmp.path()).unwrap();
    for name in ["metadata.info", "other"] {
        std::fs::write(tmp.path().join(name), b"same content").unwrap();
    }
    let file = root.open_reference("other").unwrap();
    let result = read_directory(&file, &root, &AtomicBool::new(false));
    assert!(matches!(result, Err(reason) if reason.contains("metadata changed")));
}

fn inspect(data: &[u8], ext: &str) -> Result<Inspection, String> {
    let mut source = tempfile::NamedTempFile::new().unwrap();
    source.write_all(data).unwrap();
    read(&mut source.reopen().unwrap(), ext, &AtomicBool::new(false))
}

#[test]
fn affinity_uses_the_current_thumbnail_instead_of_carving_unrelated_pngs() {
    let mut png = Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(4, 2, image::Rgba([0, 128, 255, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let mut data = vec![0; 72 + 59];
    data[..16].copy_from_slice(b"\x00\xffKA\x09\0\0\0nsrP#Inf");
    data[16..24].copy_from_slice(&72_u64.to_le_bytes());
    data[72..76].copy_from_slice(b"#FAT");
    data.extend_from_slice(png.get_ref());
    assert!(inspect(&data, "afpub").unwrap().image.is_none());
    let offset = data.len() as u64;
    data[24..32].copy_from_slice(&offset.to_le_bytes());
    data.extend_from_slice(b"\xff\xff\xff\xffThmb");
    let size = png.get_ref().len() as u32;
    for field in [1, size + 13, 29, 0, size] {
        data.extend(field.to_le_bytes());
    }
    data.push(1);
    data.extend_from_slice(png.get_ref());
    let mut bad = data.clone();
    bad[24..32].copy_from_slice(&u64::MAX.to_le_bytes());
    let stale = inspect(&bad, "afphoto").unwrap();
    assert!(stale.image.is_none() && stale.report.limited);
    for ext in ["afdesign", "afphoto", "afpub"] {
        let preview = inspect(&data, ext).unwrap();
        let image = preview.image.unwrap();
        assert_eq!((image.width, image.height), (4, 2));
        assert!(matches!(preview.report.visual, Visual::Artwork(_)));
    }
}

#[test]
fn pixlr_composite_uses_big_endian_argb_and_preserves_layer_names() {
    let mut compressed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut raw = Vec::new();
    raw.extend(3_u16.to_be_bytes());
    raw.extend(0_u16.to_be_bytes());
    raw.extend(1_u32.to_be_bytes());
    raw.extend(1_u32.to_be_bytes());
    raw.extend(1_u16.to_be_bytes());
    raw.extend(48_u32.to_be_bytes());
    raw.extend(26_u32.to_be_bytes());
    raw.extend_from_slice(b"\x00\x04Blue");
    raw.extend([0; 20]);
    raw.extend([255, 1, 2, 210]);
    compressed.write_all(&raw).unwrap();
    let mut stream = compressed.finish().unwrap();
    let doc = inspect(&stream, "pxd").unwrap();
    assert!(inspect(&stream[..stream.len() - 1], "pxd").is_err());
    stream.push(42);
    assert!(inspect(&stream, "pxd").is_err());
    assert_eq!(doc.report.rows[1].name, "Blue");
    assert_eq!(
        &doc.image.unwrap().premultiplied_rgba[..],
        &[1, 2, 210, 255]
    );
    assert!(inspect(b"cdef int count", "pxd").is_err());
}

#[test]
#[ignore = "requires bubblewrap, Python and Pillow"]
fn classic_and_pro_archives_match_their_directory_bundles() {
    for (ext, marker, title) in [
        ("pxd", "metadata.info", "Pixelmator Pro"),
        ("pxm", "document/info", "Pixelmator Classic"),
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/harbor.{ext}"));
        let mut file = File::open(&path).unwrap();
        let token = AtomicBool::new(false);
        let packed = read(&mut file, ext, &token).unwrap();
        let folder = tempfile::tempdir().unwrap();
        zip::ZipArchive::new(File::open(path).unwrap())
            .unwrap()
            .extract(folder.path())
            .unwrap();
        let root = DocumentResources::in_directory(folder.path()).unwrap();
        let mut metadata = root.open_reference(marker).unwrap();
        let bundle = read_directory(&metadata, &root, &token).unwrap();
        let layered = read_layered_design(&mut file, ext, &token, None).unwrap();
        let directory = read_layered_design(
            &mut metadata,
            &format!("{ext}-directory"),
            &token,
            Some(&root),
        )
        .unwrap();
        for viewer in [&layered, &directory] {
            let stack = viewer.report.layers.as_ref().unwrap();
            assert_eq!(stack.size, [520., 320.]);
            assert_eq!(stack.items.len(), 4);
            assert!(
                stack
                    .items
                    .iter()
                    .all(|l| matches!(l.content, layers::Content::Unavailable))
            );
            assert_eq!(viewer.report.rows[0].name, "Sky");
            assert!(viewer.image.is_some());
        }
        for result in [&packed, &bundle] {
            assert!(result.report.layers.is_none());
            assert_eq!(result.report.title, title);
            assert_eq!(result.report.summary, "520 × 320 px · 4 layers");
            assert_eq!(result.report.rows[1].name, "Sky");
            assert_eq!(result.report.rows[4].name, "Water");
            assert_eq!(result.image.as_ref().unwrap().width, 520);
        }
        assert_eq!(
            packed.image.unwrap().premultiplied_rgba,
            bundle.image.unwrap().premultiplied_rgba
        );
    }
}
