use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use std::time::Instant;

fn loaded() -> Open {
    let pixels = Arc::new(RgbaImage::from_pixel(
        48,
        30,
        image::Rgba([64, 128, 200, 255]),
    ));
    let decoded = DecodedImageData::from_rendered(pixels.clone()).unwrap();
    let open = Open::new(
        decoded,
        Sampling {
            pitch_mm: Some(0.002),
            nm: 550.,
            title: "Sample",
        },
        &AppConfig::default(),
    );
    assert!(Arc::ptr_eq(&open.state.original_rgba, &pixels));
    assert!(open.state.file_source().is_none());
    open
}

#[test]
fn editing_a_display_copy_returns_the_drawn_pixels_to_a_physical_image_plate() {
    let config = AppConfig::default();
    let palette = crate::ui_appearance::palette(config.workbench.appearance);
    let mut b = Bench::default();
    b.wave.studio.live = true;
    let mut open = loaded();
    assert_eq!(open.extent([20, 15]), Some(0.04));
    open.scale = Scale::Span;
    assert_eq!(open.extent([20, 15]), Some(0.096));
    let updated = Arc::new(RgbaImage::from_pixel(
        26,
        37,
        image::Rgba([23, 24, 25, 255]),
    ));
    open.state.current_rgba = updated.clone();
    open.state.mark_pixels_changed();
    assert!(open.state.has_unsaved_changes());
    b.wave.studio.open = Some(open);
    let mut h = Harness::builder()
        .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
        .with_size(egui::vec2(1290., 900.))
        .build_ui_state(
            |ui, (b, photo): &mut (Bench, ImageInput)| {
                b.wave.poll_studio(ui.ctx());
                b.edit_image(ui, &config, &palette, photo);
            },
            (b, ImageInput::default()),
        );
    h.get_by_label("Amplitude mask").click();
    let deadline = Instant::now() + Duration::from_secs(8);
    while h.state().0.wave.studio.live {
        h.step();
        assert!(
            Instant::now() < deadline,
            "{:?}",
            h.state().0.wave.studio.error
        );
        std::thread::sleep(Duration::from_millis(3));
    }
    let b = &h.state().0;
    assert_eq!(b.project.wave.image_mask, ImageMask::Amplitude);
    assert_eq!(b.project.wave.image_plate.unwrap().span_mm, 0.096);
    assert_eq!(b.wave.mask_input.art.as_ref().unwrap().full, updated);
    let open = b.wave.studio.open.as_ref().unwrap();
    assert_eq!(open.state.original_rgba.dimensions(), (48, 30));
    assert!(!open.state.has_unsaved_changes());
}

#[test]
fn a_pending_image_copy_keeps_its_studio_owner_and_error_until_delivery() {
    let jobs = BackgroundJobs::new(1, 2);
    let mut b = Bench::default();
    let mut open = loaded();
    let (release, wait) = std::sync::mpsc::channel();
    clip_studios::image_preview::test_support::install_pending_encoded_copy(
        &mut open.state,
        &jobs,
        move || {
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
            Err("test optical transfer failure".into())
        },
    );
    b.wave.studio.open = Some(open);
    b.wave.studio.live = true;
    b.wave.studio.close();
    assert!(b.wave.studio.live && b.image_write_pending());
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let ctx = egui::Context::default();
    while b.image_write_pending() {
        b.wave.poll_studio(&ctx);
        std::thread::sleep(Duration::from_millis(3));
        assert!(Instant::now() < deadline);
    }
    let status = &b.wave.studio.open.as_ref().unwrap().state.status_toast;
    assert!(format!("{status:?}").contains("test optical transfer failure"));
    b.wave.studio.close();
    assert!(!b.wave.studio.live);
}
