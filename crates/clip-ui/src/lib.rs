//! Shared desktop widgets, SVG icons, tabs, appearance and font setup.
//!
//! Application navigation, document sessions, native dialogs and audio-device
//! ownership belong to their hosts. This crate does not depend on either app
//! or on the raster/scene renderers.
pub mod animation;
pub mod buttons;
pub mod icons;
pub mod sliders;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod ui_appearance;
pub mod ui_ext;
pub mod ui_tabs;
pub mod vectors;

pub fn hex_to_c32(hex: &str) -> egui::Color32 {
    let (r, g, b, a) = little_clip_core::color::parse_hex_color_rgba_or_white(hex);
    egui::Color32::from_rgba_unmultiplied(r, g, b, a)
}

pub fn hex_to_c32_alpha(hex: &str, alpha: u8) -> egui::Color32 {
    let (r, g, b, _) = little_clip_core::color::parse_hex_color_rgba_or_white(hex);
    egui::Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

/// Fit only the display copy to the active renderer. Preserve premultiplied
/// alpha and source dimensions for pointer mapping and full-resolution exports.
pub fn fit_texture(ctx: &egui::Context, image: egui::ColorImage) -> egui::ColorImage {
    fit_texture_side(image, ctx.input(|input| input.max_texture_side))
}

fn fit_texture_side(image: egui::ColorImage, limit: usize) -> egui::ColorImage {
    let [w, h] = image.resolution();
    let edge = w.max(h);
    if edge <= limit || w == 0 || h == 0 {
        return image;
    }
    let width = (w * limit / edge).max(1);
    let height = (h * limit / edge).max(1);
    let pixels =
        image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(w as u32, h as u32, image.as_raw())
            .expect("ColorImage buffer matches resolution");
    let scaled = image::imageops::thumbnail(&pixels, width as u32, height as u32);
    egui::ColorImage::from_rgba_premultiplied([width, height], &scaled)
        .with_source_size(image.source_size())
}

#[test]
fn display_copy_respects_the_renderer_limit_in_both_orientations() {
    for (size, expected) in [
        ([36, 12], [18, 6]),
        ([8, 24], [6, 18]),
        ([14, 12], [14, 12]),
    ] {
        let input =
            egui::ColorImage::filled(size, egui::Color32::from_rgba_premultiplied(32, 32, 32, 64));
        let original = input.source_size();
        let scaled = fit_texture_side(input, 18);
        assert_eq!(scaled.resolution(), expected);
        assert_eq!(scaled.source_size(), original);
        assert_eq!(scaled.pixels()[0].a(), 64);
    }
}
