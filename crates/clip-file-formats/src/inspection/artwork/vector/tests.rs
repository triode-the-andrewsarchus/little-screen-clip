use super::*;
use crate::inspection::Visual;
use std::io::{Cursor, Write};
use tempfile::NamedTempFile;

fn inspect(ext: &str, data: &[u8]) -> Result<Inspection> {
    let mut source = NamedTempFile::new().unwrap();
    source.write_all(data).unwrap();
    crate::inspection::read(source.as_file_mut(), ext, &AtomicBool::new(false))
}

#[test]
fn oversized_drawing_is_rejected_before_import() {
    let source = NamedTempFile::new().unwrap();
    source.as_file().set_len((64 << 20) + 1).unwrap();
    let error = read(source.as_file(), "eps", &AtomicBool::new(false), true)
        .err()
        .unwrap();
    assert!(error.contains("64 MiB"));
}

#[test]
fn wrong_signatures_and_partial_metafile_records_are_rejected() {
    assert!(inspect("ai", b"%PDF-1.4\n%%EOF").is_err());
    assert!(inspect("ai", b"%PDF-1.40\nstartxref\n21\n%%EOF").is_err());
    assert!(inspect("eps", b"\xc5\xd0\xd3\xc6\xff\xff\xff\xff\xff\xff\xff\xff").is_err());
    for ext in ["wmf", "emf", "cgm", "cdr", "ai", "eps"] {
        assert!(inspect(ext, b"Not a vector drawing").is_err(), "{ext}");
    }
    // 12 words, but the last record claims four words instead of three.
    let mut wmf = [0u8; 24];
    wmf[..8].copy_from_slice(&[1, 0, 9, 0, 0, 3, 12, 0]);
    wmf[18] = 4;
    assert!(inspect("wmf", &wmf).is_err());
    wmf[18..22].fill(255);
    assert!(inspect("wmf", &wmf).is_err());
    assert!(inspect("wmf", b"\xd7\xcd\xc6\x9a").is_err());
}

#[test]
fn eps_uses_the_trailer_box_and_rejects_nonfinite_or_reversed_extents() {
    let mut source = NamedTempFile::new().unwrap();
    source
        .write_all(b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: (atend)\n%%Title: Port\n")
        .unwrap();
    source.write_all(&[b' '; 132_000]).unwrap();
    source
        .write_all(b"\n%%Trailer\n%%BoundingBox: 10 -5 410 195\n%%EOF\n")
        .unwrap();
    let render = Render {
        file: source.as_file(),
        edge: 1024,
        cancel: &AtomicBool::new(false),
        deadline: Instant::now(),
    };
    let mut doc = Drawing::new("EPS");
    let meta = source.as_file().metadata().unwrap();
    assert!(matches!(
        postscript::inspect(&mut doc, &render, "eps", meta.len()).unwrap(),
        Import::PostScript([1024, 512])
    ));
    assert!(
        doc.report
            .rows
            .iter()
            .any(|r| r.name == "Title" && r.value == "Port")
    );
    for bounds in [
        "10 0 10 100",
        "20 40 10 50",
        "0 0 nan 1",
        "1 2 3 inf",
        "0 1 2",
    ] {
        let bad = format!("%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: {bounds}\n");
        assert!(inspect("eps", bad.as_bytes()).is_err(), "{bounds}");
    }
}

#[test]
fn ambiguous_package_names_are_rejected() {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for name in ["content/root.dat", "Content/Root.dat"] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"RIFF\x04\0\0\0CDRX").unwrap();
    }
    assert!(
        inspect("cdr", &zip.finish().unwrap().into_inner())
            .err()
            .unwrap()
            .contains("Ambiguous")
    );
}

#[test]
fn packaged_coreldraw_uses_the_named_preview() {
    let mut image = Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(24, 12, image::Rgba([30, 60, 90, 255]))
        .write_to(&mut image, image::ImageFormat::Png)
        .unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in [
        ("Content/Root.dat", b"RIFF\x04\0\0\0CDRX".as_slice()),
        ("Previews/Thumbnail.png", image.get_ref().as_slice()),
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
#[ignore = "requires bubblewrap and Ghostscript"]
fn eps_preview_keeps_bounds_and_ink() {
    let source = b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 360 180\n%%Title: Pier\n(log) print\n0 1 0 setrgbcolor 20 20 180 110 rectfill showpage\n%%EOF\n";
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
        let doc = crate::inspection::read(&mut file, ext, &AtomicBool::new(false)).unwrap();
        let strip = crate::inspection::read_strip(&mut file, ext, &AtomicBool::new(false)).unwrap();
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
