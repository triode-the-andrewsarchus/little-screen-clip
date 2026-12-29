//! Each thumbnail comes from the selected archive alone. Without PLAYPAL,
//! display the palette indices as grayscale and flag that in the resource row.
use super::{Catalog, ImageThumbnail, Texture};
use image::{ImageFormat, ImageReader, Rgba, RgbaImage};
use std::io::Cursor;

#[derive(Clone, Copy)]
pub(super) enum Encoding {
    Flat,
    Patch,
    Image(ImageFormat),
}

pub(super) fn add(
    c: &mut Catalog<'_>,
    row: usize,
    bytes: &[u8],
    kind: Encoding,
    palette: Option<&[u8]>,
) {
    let embedded = image::guess_format(bytes)
        .ok()
        .filter(|f| matches!(f, ImageFormat::Png | ImageFormat::Jpeg));
    let encoding = embedded.map_or(kind, Encoding::Image);
    let pixels = match encoding {
        Encoding::Flat if bytes.len() == 4096 && c.pixels >= 4096 => {
            c.pixels -= 4096;
            Some(RgbaImage::from_fn(64, 64, |x, y| {
                color(bytes[(y * 64 + x) as usize], palette)
            }))
        }
        Encoding::Flat => None,
        Encoding::Patch => patch(bytes, palette, &mut c.pixels),
        Encoding::Image(format) => raster(bytes, format, &mut c.pixels),
    };
    let Some(image) = pixels else { return };
    let (w, h) = image.dimensions();
    let r = &mut c.report.rows[row];
    r.value = format!("{w} × {h} · texture");
    if palette.is_none() && !matches!(encoding, Encoding::Image(_)) {
        r.detail += "\nPalette missing · showing grayscale indices";
    }
    let thumb = if w > 160 || h > 160 {
        image::DynamicImage::ImageRgba8(image)
            .thumbnail(160, 160)
            .into_rgba8()
    } else {
        image
    };
    c.view.textures.push(Texture {
        row,
        image: ImageThumbnail::from_rgba(thumb),
    });
}

fn raster(bytes: &[u8], format: ImageFormat, budget: &mut usize) -> Option<RgbaImage> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 << 20);
    let reader = || {
        let mut r = ImageReader::with_format(Cursor::new(bytes), format);
        r.limits(limits.clone());
        r
    };
    let (w, h) = reader().into_dimensions().ok()?;
    if w == 0 || h == 0 || w as u64 * h as u64 > (*budget).min(4 << 20) as u64 {
        return None;
    }
    *budget -= (w * h) as usize;
    Some(reader().decode().ok()?.into_rgba8())
}

fn color(index: u8, palette: Option<&[u8]>) -> Rgba<u8> {
    let start = 3 * index as usize;
    if let Some([r, g, b]) = palette.and_then(|p| p.get(start..start + 3)) {
        Rgba([*r, *g, *b, 255])
    } else {
        Rgba([index, index, index, 255])
    }
}

fn patch(bytes: &[u8], palette: Option<&[u8]>, budget: &mut usize) -> Option<RgbaImage> {
    let [a, b, c, d] = *bytes.first_chunk()?;
    let width = u16::from_le_bytes([a, b]) as usize;
    let height = u16::from_le_bytes([c, d]) as usize;
    if width == 0 || height == 0 || width > 2048 || height > 2048 || width * height > *budget {
        return None;
    }
    let offsets = bytes.get(8..8 + width * 4)?.as_chunks::<4>().0;
    *budget -= width * height;
    let mut image = RgbaImage::new(width as u32, height as u32);
    for (x, offset) in offsets.iter().enumerate() {
        let src = bytes.get(u32::from_le_bytes(*offset) as usize..)?;
        column(&mut image, x as u32, src, palette)?;
    }
    Some(image)
}

fn column(image: &mut RgbaImage, x: u32, mut src: &[u8], palette: Option<&[u8]>) -> Option<()> {
    let height = image.height() as usize;
    let mut end = 0;
    while *src.first()? != 255 {
        let top = src[0] as usize;
        let len = *src.get(1)? as usize;
        if len == 0 || top < end || top + len > height {
            return None;
        }
        for (dy, &index) in src.get(3..3 + len)?.iter().enumerate() {
            image.put_pixel(x, (top + dy) as u32, color(index, palette));
        }
        end = top + len;
        src = src.get(4 + len..)?;
    }

    Some(())
}
