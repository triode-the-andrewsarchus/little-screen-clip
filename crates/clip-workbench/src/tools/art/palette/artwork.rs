use super::graph::*;
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use image::{DynamicImage, ImageDecoder, Rgba, RgbaImage};
use little_clip_ops::creative_fx::{DitherMethod, DitherPaletteParams, apply_custom_palette};
use std::sync::{Arc, atomic::AtomicBool};

pub struct Artwork {
    pub full: Arc<RgbaImage>,
    pub small: Arc<RgbaImage>,
    pub original: TextureHandle,
    pub seeds: Vec<Rgb>,
}
pub fn texture(ctx: &Context, img: &RgbaImage) -> TextureHandle {
    let size = [img.width() as usize, img.height() as usize];
    ctx.load_texture(
        "palette preview",
        ColorImage::from_rgba_unmultiplied(size, img),
        TextureOptions::NEAREST,
    )
}
pub fn decode(bytes: &[u8], mime: Option<&str>) -> Result<RgbaImage, String> {
    use little_clip_core::item::{image_reader, raster_preview_limits};
    let mut reader = image_reader(bytes, mime).map_err(|e| e.to_string())?;
    reader.limits(raster_preview_limits());
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 16_777_216 {
        return Err("Choose an image up to 16 megapixels".into());
    }
    let orientation = decoder.orientation().map_err(|e| e.to_string())?;
    let mut img = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    img.apply_orientation(orientation);
    Ok(img.into_rgba8())
}
impl Artwork {
    pub fn new(ctx: &Context, img: RgbaImage) -> Self {
        let full = Arc::new(img);
        let small = if full.width().max(full.height()) > 512 {
            let factor = 512. / full.width().max(full.height()) as f32;
            Arc::new(image::imageops::resize(
                &*full,
                (factor * full.width() as f32).max(1.) as u32,
                (factor * full.height() as f32).max(1.) as u32,
                image::imageops::FilterType::Nearest,
            ))
        } else {
            full.clone()
        };
        let seeds = clip_studios::image_preview::extract_palette(&small, 8)
            .0
            .into_iter()
            .map(|p| rgb(p.color))
            .collect();
        Self {
            full,
            original: texture(ctx, &small),
            small,
            seeds,
        }
    }
}
#[derive(Clone, PartialEq, Default)]
pub struct Mapping {
    pub colors: Vec<Rgb>,
    pub method: DitherMethod,
}
impl Mapping {
    pub fn apply(&self, img: &RgbaImage, cancel: &AtomicBool) -> Result<RgbaImage, String> {
        if self.colors.len() > 256 {
            return Err("Use up to 256 colors to recolor art".into());
        }
        let params = DitherPaletteParams {
            method: self.method,
            pixel_scale: 1,
            ..Default::default()
        };
        apply_custom_palette(img, &self.colors, &params, Some(cancel))
            .ok_or_else(|| "Recoloring cancelled".into())
    }
}
#[derive(Clone)]
pub struct Preview(pub Mapping, pub Arc<RgbaImage>, pub Context);
impl PartialEq for Preview {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0 && Arc::ptr_eq(&self.1, &other.1)
    }
}
pub fn render(
    Preview(map, img, ctx): Preview,
    cancel: &AtomicBool,
) -> Result<TextureHandle, String> {
    Ok(texture(&ctx, &map.apply(&img, cancel)?))
}

pub fn example() -> RgbaImage {
    RgbaImage::from_fn(320, 220, |x, y| {
        let (x, y) = (x as f32, y as f32);
        let ripple = (x * 0.17 + y * 1.8).sin() * 4. + (y * 5.7).cos() * 9.;
        let water = y > 147.;
        let h = if water {
            147. - (y - 147.) * 1.6 + ripple * 0.45
        } else {
            y
        };
        let u = if water { x + ripple } else { x };
        let mut c = mix(
            [48, 57, 130],
            [255, 179, 95],
            (h / 119.).clamp(0., 1.),
            false,
        );
        if (u - 206.).hypot(h - 87.) < 31. {
            c = [255, 244, 186];
        }
        for (cx, cy, s, tint) in [
            (136., 49., 0.66, [157, 100, 126]),
            (300., 68., 0.60, [111, 76, 126]),
            (44., 68., 0.52, [70, 73, 118]),
            (335., 87., 0.42, [42, 57, 91]),
        ] {
            let ridge = cy + (u - cx).abs() * s + (u * 0.12).sin() * 4. + (u * 0.41).cos() * 1.6;
            if h > ridge {
                c = tint;
            }
        }
        if water {
            c = mix(c, [36, 106, 142], 0.2 + (y - 147.) / 145., false);
        }
        let ground = 150. + x * 0.45 + (x * 0.08).sin() * 3.;
        if y > ground || y > 331. - x * 0.52 {
            c = [17, 31, 53];
        }
        for (cx, base, height) in [
            (20., 169., 79.),
            (52., 184., 58.),
            (81., 195., 38.),
            (281., 202., 62.),
            (306., 185., 89.),
        ] {
            let t = (base - y) / height;
            if (0.0..1.).contains(&t)
                && (x - cx).abs()
                    < height * (0.19 * (1. - t) + 0.035 * (t * 27.).sin().abs() + 0.009)
            {
                c = [17, 31, 53];
            }
        }
        Rgba([c[0], c[1], c[2], 255])
    })
}
