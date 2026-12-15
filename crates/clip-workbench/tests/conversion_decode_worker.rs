#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "Integration fixtures exercise real child binaries"
    )
)]
use image::{ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;
use std::process::Command;

#[test]
fn helper_matches_image_decoder_for_png_jpeg_and_webp() {
    let source = RgbaImage::from_fn(37, 19, |x, y| {
        Rgba([
            ((x * 17 + y * 3) % 256) as u8,
            ((x * 5 + y * 19) % 256) as u8,
            ((x * 13 + y * 7) % 256) as u8,
            ((x * 11 + y * 23) % 256) as u8,
        ])
    });
    let mut png = Vec::new();
    source
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .unwrap();
    let mut jpeg = Vec::new();
    let rgb = image::DynamicImage::ImageRgba8(source.clone()).to_rgb8();
    rgb.write_to(&mut Cursor::new(&mut jpeg), ImageFormat::Jpeg)
        .unwrap();
    let webp = webpx::Encoder::new_rgba(source.as_raw(), source.width(), source.height())
        .quality(80.0)
        .encode(webpx::Unstoppable)
        .unwrap();
    let webp_lossless = webpx::Encoder::new_rgba(source.as_raw(), source.width(), source.height())
        .lossless(true)
        .encode(webpx::Unstoppable)
        .unwrap();

    for (name, encoded) in [
        ("png", png),
        ("jpeg", jpeg),
        ("webp", webp),
        ("webp-lossless", webp_lossless),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join(format!("input.{name}"));
        let output = directory.path().join("output.rgba");
        std::fs::write(&input, &encoded).unwrap();
        let status = Command::new(env!("CARGO_BIN_EXE_clip-workbench"))
            .arg("--internal-conversion-decode-worker")
            .arg(&input)
            .arg(&output)
            .status()
            .unwrap();
        assert!(status.success(), "{name} helper failed: {status}");
        let actual = std::fs::read(output).unwrap();
        let expected = image::load_from_memory(&encoded).unwrap().to_rgba8();
        assert_eq!(actual[0], 1, "{name}");
        assert_eq!(
            u32::from_le_bytes(actual[1..5].try_into().unwrap()),
            expected.width()
        );
        assert_eq!(
            u32::from_le_bytes(actual[5..9].try_into().unwrap()),
            expected.height()
        );
        assert_eq!(&actual[9..], expected.as_raw(), "{name} pixels changed");
        if name == "png" {
            let optimized = directory.path().join("optimized.png");
            let status = Command::new(env!("CARGO_BIN_EXE_clip-workbench"))
                .current_dir(directory.path())
                .arg("--internal-png-optimize-worker")
                .arg(&input)
                .arg(&optimized)
                .status()
                .unwrap();
            assert!(status.success());
            let bytes = std::fs::read(optimized).unwrap();
            assert!(bytes.len() <= encoded.len());
            assert_eq!(
                image::load_from_memory(&bytes).unwrap().to_rgba8(),
                expected
            );
        }
    }
}

#[test]
fn helper_reports_decode_failure_as_existing_source_fallback() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("invalid.image");
    let output = directory.path().join("output.rgba");
    std::fs::write(&input, b"invalid image").unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_clip-workbench"))
        .arg("--internal-conversion-decode-worker")
        .arg(&input)
        .arg(&output)
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(std::fs::read(output).unwrap(), [0]);
}

#[test]
fn png_optimizer_reports_invalid_input_without_replacing_output() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("invalid.png");
    let output = directory.path().join("output.png");
    std::fs::write(&input, b"invalid PNG").unwrap();
    std::fs::write(&output, b"previous output").unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_clip-workbench"))
        .current_dir(directory.path())
        .arg("--internal-png-optimize-worker")
        .arg(input)
        .arg(&output)
        .status()
        .unwrap();
    assert!(!status.success());
    assert_eq!(std::fs::read(&output).unwrap(), b"previous output");
    assert!(
        std::fs::read_to_string(output.with_extension("error"))
            .unwrap()
            .contains("PNG")
    );
}
