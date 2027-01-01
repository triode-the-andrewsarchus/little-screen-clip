use super::*;
use std::os::unix::fs::FileExt;
static CANCEL: AtomicBool = AtomicBool::new(false);

fn fixture(ext: &str) -> File {
    File::open(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/reef.{ext}")),
    )
    .unwrap()
}

#[test]
fn paged_jobs_decode_equivalent_layers_and_real_thumbnail_colors() {
    let mut samples = Vec::new();
    for ext in ["ctb", "photon", "pws", "pwma"] {
        let mut file = fixture(ext);
        let h = inventory(&file, ext).unwrap();
        assert_eq!(
            (h.layers, h.seconds, h.width, h.height),
            (14, 112, 160, 100)
        );
        let inspection = super::super::read(&mut file, ext, &CANCEL).unwrap();
        let image = inspection.image.unwrap();
        assert_eq!((image.width, image.height), (120, 80));
        assert!(
            image
                .premultiplied_rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|c| c[2] > 130 && c[2] > c[0])
        );
        assert!(
            inspection
                .report
                .summary
                .contains("14 layers · 0.1 mm · 160 × 100 px · 0h 01m 52s")
        );
        let nav = inspection.report.navigation.unwrap();
        let layer = |page| {
            nav.request(
                Location {
                    page,
                    ..Default::default()
                },
                &CANCEL,
            )
        };
        let mut pixels = Vec::new();
        for page in [1, 7, 14] {
            let report = layer(page).unwrap();
            assert!(report.summary.contains("Mask preview 160 × 100 px"));
            let Visual::Frames(frame) = report.visual else {
                panic!()
            };
            assert_eq!((frame.width, frame.height), (160, 100));
            assert!(frame.pixels.as_chunks::<4>().0.iter().any(|c| c[0] == 255));
            pixels.push(frame.pixels)
        }
        assert_ne!(pixels[0], pixels[1]);
        assert_ne!(pixels[0], pixels[2]);
        assert!(layer(15).is_err());
        samples.push(pixels);
    }
    assert!(samples.windows(2).all(|p| p[0] == p[1]));
}

#[test]
fn protected_ctb_preserves_only_preview_and_settings() {
    let mut file = tempfile::tempfile().unwrap();
    std::io::copy(&mut fixture("ctb"), &mut file).unwrap();
    file.write_all_at(&1_u32.to_le_bytes(), 100).unwrap();
    let sample = read(&file, "ctb", &CANCEL).unwrap();
    assert!(sample.image.is_some());
    assert!(sample.report.summary.contains("protected"));
    assert!(sample.report.navigation.is_none());
}

#[test]
fn missing_preview_falls_back_to_layer_and_replaced_layer_is_rejected() {
    let mut file = tempfile::tempfile().unwrap();
    std::io::copy(&mut fixture("ctb"), &mut file).unwrap();
    file.write_all_at(&[0; 4], 60).unwrap();
    let sample = read(&file, "ctb", &CANCEL).unwrap();
    assert_eq!(sample.image.unwrap().width, 160);
    let nav = sample.report.navigation.unwrap();
    file.set_len(100).unwrap();
    assert!(
        nav.request(
            Location {
                page: 2,
                ..Default::default()
            },
            &CANCEL
        )
        .is_err()
    );
}

#[test]
fn invalid_lengths_offsets_and_truncated_runs_return_errors() {
    let mut file = tempfile::tempfile().unwrap();
    std::io::copy(&mut fixture("ctb"), &mut file).unwrap();
    let table = Record::<68>::load(&file, 0).unwrap().address(64);
    let encoded = Record::<16>::load(&file, table).unwrap().address(12);
    file.write_all_at(&[0xff, 0xf0], encoded).unwrap();
    assert!(page(&file, "ctb", 1, &CANCEL).is_err());
    file.write_all_at(&u32::MAX.to_le_bytes(), table + 16)
        .unwrap();
    assert!(page(&file, "ctb", 1, &CANCEL).is_err());
    file.write_all_at(&u32::MAX.to_le_bytes(), 64).unwrap();
    assert!(page(&file, "ctb", 1, &CANCEL).is_err());
    let mut pwma = tempfile::tempfile().unwrap();
    std::io::copy(&mut fixture("pwma"), &mut pwma).unwrap();
    let table = Record::<40>::load(&pwma, 0).unwrap().address(36) + 20;
    pwma.write_all_at(&1_u32.to_le_bytes(), table + 4).unwrap();
    assert!(page(&pwma, "pwma", 1, &CANCEL).is_err());
}
