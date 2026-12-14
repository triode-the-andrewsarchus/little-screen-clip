use super::graph::*;
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use image::{DynamicImage, ImageDecoder, RgbaImage};
use little_clip_ops::creative_fx::{DitherMethod, DitherPaletteParams, apply_custom_palette};
use std::sync::{Arc, atomic::AtomicBool};

#[derive(Clone, Copy, PartialEq)]
pub enum Reference {
    Synth,
    Pedals,
    Cat,
}
impl Reference {
    pub fn image(self) -> Result<RgbaImage, String> {
        let bytes: &[u8] = match self {
            Self::Synth => include_bytes!("../../../../assets/palette/synth.jpg"),
            Self::Cat => include_bytes!("../../../../assets/palette/cat.jpg"),
            Self::Pedals => include_bytes!("../../../../assets/palette/pedals.jpg"),
        };
        decode(bytes, Some("image/jpeg"))
    }
}

pub struct Artwork {
    pub reference: Option<Reference>,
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
        Self::prepare(ctx, img, None)
    }
    pub fn prepare(ctx: &Context, img: RgbaImage, reference: Option<Reference>) -> Self {
        let full = Arc::new(img);
        let scaled;
        let display = if full.width().max(full.height()) > 2048 {
            let scale = 2048. / full.width().max(full.height()) as f32;
            scaled = image::imageops::thumbnail(
                &*full,
                (full.width() as f32 * scale).round().max(1.) as u32,
                (full.height() as f32 * scale).round().max(1.) as u32,
            );
            &scaled
        } else {
            &*full
        };
        let original = ctx.load_texture(
            "palette original",
            ColorImage::from_rgba_unmultiplied(
                [display.width() as usize, display.height() as usize],
                display,
            ),
            TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
        );
        let small = if full.width().max(full.height()) > 512 {
            let factor = 512. / full.width().max(full.height()) as f32;
            Arc::new(image::imageops::resize(
                &*full,
                (factor * full.width() as f32).max(1.) as u32,
                (factor * full.height() as f32).max(1.) as u32,
                if reference.is_some() {
                    image::imageops::FilterType::Triangle
                } else {
                    image::imageops::FilterType::Nearest
                },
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
            reference,
            full,
            original,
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

#[test]
fn bundled_photos_open_in_display_orientation() {
    assert_eq!(Reference::Cat.image().unwrap().dimensions(), (1152, 1536));
    let synth = Artwork::prepare(
        &Context::default(),
        Reference::Synth.image().unwrap(),
        Some(Reference::Synth),
    );
    assert_eq!(synth.full.dimensions(), (1536, 1152));
    assert_eq!(synth.original.size(), [1536, 1152]);
    assert_eq!(synth.small.dimensions(), (512, 384));
    assert_eq!(
        Reference::Pedals.image().unwrap().dimensions(),
        (1152, 1536)
    );
}
