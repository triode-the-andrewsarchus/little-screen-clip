use super::super::Visual;
use super::*;
use std::io::{Cursor, Write};
use tempfile::NamedTempFile;

fn inspect(ext: &str, data: &[u8]) -> Result<Inspection, String> {
    let mut source = NamedTempFile::new().unwrap();
    source.write_all(data).unwrap();
    super::super::read(source.as_file_mut(), ext, &AtomicBool::new(false))
}

#[test]
fn oversized_drawing_is_rejected_before_import() {
    let mut source = NamedTempFile::new().unwrap();
    source.as_file().set_len((64 << 20) + 1).unwrap();
    let error = read(source.as_file_mut(), "eps", &AtomicBool::new(false), true)
        .err()
        .unwrap();
    assert!(error.contains("64 MiB"));
}

#[test]
#[ignore = "requires bubblewrap and Python"]
fn wrong_signatures_and_partial_metafile_records_are_rejected() {
    assert!(inspect("ai", b"%PDF-1.4\n%%EOF").is_err());
    for ext in ["wmf", "emf", "cgm", "cdr", "ai", "eps"] {
        assert!(inspect(ext, b"Not a vector drawing").is_err(), "{ext}");
    }
    // 12 words, but the last record claims four words instead of three.
    let mut wmf = [0u8; 24];
    wmf[..8].copy_from_slice(&[1, 0, 9, 0, 0, 3, 12, 0]);
    wmf[18] = 4;
    assert!(inspect("wmf", &wmf).is_err());
}

#[test]
#[ignore = "requires bubblewrap and Python"]
fn packaged_coreldraw_uses_the_named_preview() {
    let mut image = Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(24, 12, image::Rgba([30, 60, 90, 255]))
        .write_to(&mut image, image::ImageFormat::Png)
        .unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in [
        ("content/root.dat", b"RIFF\x04\0\0\0CDRX".as_slice()),
        ("previews/thumbnail.png", image.get_ref().as_slice()),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(bytes).unwrap();
    }
    let doc = inspect("cdr", &zip.finish().unwrap().into_inner()).unwrap();
    assert!(matches!(doc.report.visual, Visual::Artwork(_)));
    let preview = doc.image.unwrap();
    assert_eq!((preview.width, preview.height), (24, 12));
    assert_eq!(&preview.premultiplied_rgba[..4], &[30, 60, 90, 255]);
}

#[test]
#[ignore = "requires bubblewrap, Python and Ghostscript"]
fn eps_preview_keeps_bounds_and_ink() {
    let source = b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 360 180\n%%Title: Pier\n0 1 0 setrgbcolor 20 20 180 110 rectfill showpage\n%%EOF\n";
    let doc = inspect("eps", source).unwrap();
    assert!(
        doc.report
            .rows
            .iter()
            .any(|r| r.name == "Title" && r.value == "Pier")
    );
    let preview = doc.image.unwrap();
    assert_eq!(preview.width, preview.height * 2);
    assert!(preview.width <= 1440);
    assert!(
        preview
            .premultiplied_rgba
            .as_chunks::<4>()
            .0
            .contains(&[0, 255, 0, 255])
    );
}

#[test]
#[ignore = "requires isolated Inkscape, Ghostscript, Poppler and librsvg"]
fn harbor_drawings_keep_a_landscape_preview_and_visible_ink() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for ext in ["ai", "eps", "cdr", "wmf", "emf", "cgm"] {
        let path = root.join(format!("harbor.{ext}"));
        let mut file = little_clip_core::kernel_interface::open_content(&path, true).unwrap();
        let doc = super::super::read(&mut file, ext, &AtomicBool::new(false)).unwrap();
        let strip = super::super::read_strip(&mut file, ext, &AtomicBool::new(false)).unwrap();
        assert_eq!(strip.report.rows.len(), doc.report.rows.len());
        assert_eq!(strip.report.summary, doc.report.summary);
        for (view, edge) in [(doc, 1440), (strip, 1024)] {
            let image = view
                .image
                .unwrap_or_else(|| panic!("{ext} · {}", view.report.summary));
            assert!(image.width <= edge && image.width > 480, "{ext}");
            let aspect = image.width as f32 / image.height as f32;
            assert!((aspect - 1.6).abs() < 0.02, "{ext}");
            let pixel = |y: u32| {
                let start = ((image.width * y + image.width / 4) * 4) as usize;
                &image.premultiplied_rgba[start..start + 4]
            };
            assert_ne!(
                pixel(image.height / 12),
                pixel(image.height * 11 / 12),
                "{ext}"
            );
            assert!(view.report.rows.len() >= 2, "{ext}");
        }
    }
}
