//! Composite simple 8-bit sRGB layers at source resolution. Leave colour
//! management, effects and non-trivial blending to GIMP.
use super::{Cursor, Document, Entry, Properties, tiles::Tiles};
use crate::palette::{linear_to_srgb, srgb_to_linear};
use image::RgbaImage;
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_PIXELS: usize = 8 * 1024 * 1024;

pub(super) struct Plane {
    hierarchy: usize,
    channels: usize,
    mask: Option<usize>,
    opacity: f32,
}

impl Plane {
    pub fn read(kind: u32, hierarchy: usize, mask: usize, props: &Properties<'_>) -> Option<Self> {
        // Only Normal or legacy Normal with the union composite operation.
        // Negative values carry the resolved automatic mode.
        if !matches!(props.word(7), Some(0 | 28))
            || !matches!(props.word(35), None | Some(1 | u32::MAX))
            || props.get(5).is_some()
            || props.get(26).is_some()
            || props.word(13).is_some_and(|v| v != 0)
        {
            return None;
        }
        let channels = match kind {
            0 => 3,
            1 => 4,
            _ => return None,
        };
        let opacity = match props.word(33) {
            Some(bits) => f32::from_bits(bits),
            None => props.word(6)? as f32 / 255.,
        };
        if !(0.0..=1.0).contains(&opacity) {
            return None;
        }
        let mask = (mask != 0 && props.word(11) != Some(0)).then_some(mask);
        Some(Self {
            hierarchy,
            channels,
            mask,
            opacity,
        })
    }
}

// Only accept non-rendering image annotations. In particular an embedded
// ICC profile requires the same conversion as the full viewer.
fn plain_metadata(bytes: &[u8]) -> Option<()> {
    let mut cursor = Cursor { bytes, position: 0 };
    for _ in 0..256 {
        if cursor.position == bytes.len() {
            return Some(());
        }
        let n = cursor.word().ok()? as usize;
        match cursor.take(n).ok()? {
            b"gimp-image-metadata\0" | b"gimp-comment\0" | b"gimp-image-grid\0" => (),
            _ => return None,
        }
        cursor.word().ok()?;
        let n = cursor.word().ok()? as usize;
        cursor.take(n).ok()?;
    }
    None
}

pub(super) fn render(
    doc: &Document<'_>,
    bytes: &[u8],
    target: (u32, u32),
    cancel: &AtomicBool,
) -> Option<RgbaImage> {
    let mut roots = doc
        .layers
        .iter()
        .filter(|layer| layer.info.depth == 0)
        .peekable();
    if roots.peek().is_some() && roots.all(|entry| entry.info.visible == Some(false)) {
        return Some(RgbaImage::new(target.0, target.1));
    }
    let header = &doc.header;
    if header.version > 13
        || header.mode != 0
        || !matches!(header.precision, None | Some(150))
        || header.width as usize * header.height as usize > MAX_PIXELS
    {
        return None;
    }
    for (_, data) in doc.properties.0.iter().filter(|(kind, _)| *kind == 21) {
        plain_metadata(data)?;
    }
    let [compression @ 0..=2] = *doc.properties.get(17)? else {
        return None;
    };
    let tiles = Tiles {
        bytes,
        wide: header.version >= 11,
        compression,
        cancel,
    };
    let layers = visible_planes(&doc.layers)?;
    let mut image = RgbaImage::new(header.width, header.height);
    for (entry, plane) in layers {
        paint(&mut image, entry, plane, &tiles)?;
    }
    if image.dimensions() == target {
        return Some(image);
    }
    // Only generate gallery-sized thumbnails here. Leave large resampling
    // requests to GIMP, keeping the wide intermediate below 16 MiB.
    (target.0 * target.1 <= 1024 * 1024).then(|| thumbnail(&image, target))
}

// Average linear light weighted by coverage, as in GIMP. Expose samples to
// the gallery's area filter on demand without a full-size linear buffer.
struct Linear<'a>(&'a RgbaImage, [u32; 256]);

impl image::GenericImageView for Linear<'_> {
    type Pixel = image::Rgba<u32>;
    fn dimensions(&self) -> (u32, u32) {
        self.0.dimensions()
    }
    fn get_pixel(&self, x: u32, y: u32) -> Self::Pixel {
        let [r, g, b, a] = self.0.get_pixel(x, y).0;
        let alpha = u32::from(a);
        let [r, g, b] = [r, g, b].map(|v| self.1[v as usize] * alpha);
        image::Rgba([r, g, b, alpha * 65535])
    }
}

fn thumbnail(image: &RgbaImage, (w, h): (u32, u32)) -> RgbaImage {
    let lut = std::array::from_fn(|i| (srgb_to_linear(i as f32 / 255.) * 65535.).round() as u32);
    let small = image::imageops::thumbnail(&Linear(image, lut), w, h);
    RgbaImage::from_fn(w, h, |x, y| {
        let [r, g, b, a] = small.get_pixel(x, y).0;
        let alpha = ((a + 32767) / 65535) as u8;
        if alpha == 0 {
            return image::Rgba([0; 4]);
        }
        let [r, g, b] =
            [r, g, b].map(|v| (linear_to_srgb(v as f32 / a as f32) * 255.).round() as u8);
        image::Rgba([r, g, b, alpha])
    })
}

// Reject unsupported top layers before decoding a large background that
// would then have to be decoded again by GIMP.
fn visible_planes(layers: &[Entry]) -> Option<Vec<(&Entry, &Plane)>> {
    let mut visible = Vec::new();
    for entry in layers.iter().rev() {
        if entry.info.group {
            // Fully visible normal groups with no mask are associative in
            // the opaque/disjoint cases accepted by paint.
            let plane = entry.plane.as_ref()?;
            if !entry.info.visible? || plane.mask.is_some() || plane.opacity != 1.0 {
                return None;
            }
        } else if entry.info.visible? {
            visible.push((entry, entry.plane.as_ref()?));
        }
    }
    (!visible.is_empty()).then_some(visible)
}

fn read_mask(tiles: &Tiles<'_>, position: usize, size: [usize; 2]) -> Option<Vec<u8>> {
    let mut mask = Cursor {
        bytes: tiles.bytes,
        position,
    };
    if [mask.word().ok()? as usize, mask.word().ok()? as usize] != size {
        return None;
    }
    let n = mask.word().ok()? as usize;
    mask.take(n).ok()?;
    mask.properties().ok()?;
    tiles.read(mask.offset(tiles.wide).ok()?, size, 1)
}

fn paint(image: &mut RgbaImage, entry: &Entry, plane: &Plane, tiles: &Tiles<'_>) -> Option<()> {
    let [top, left, bottom, right] = entry.info.bounds?;
    let size = [(right - left) as usize, (bottom - top) as usize];
    if size.contains(&0) || size[0] * size[1] > MAX_PIXELS {
        return None;
    }
    let pixels = tiles.read(plane.hierarchy, size, plane.channels)?;
    let mask = match plane.mask {
        Some(pos) => Some(read_mask(tiles, pos, size)?),
        None => None,
    };
    for y in top.max(0)..bottom.min(image.height() as i32) {
        if tiles.cancel.load(Ordering::Relaxed) {
            return None;
        }
        for x in left.max(0)..right.min(image.width() as i32) {
            let index = (y - top) as usize * size[0] + (x - left) as usize;
            let start = index * plane.channels;
            let src = &pixels[start..start + plane.channels];
            let coverage = mask.as_ref().map_or(1., |m| m[index] as f32 / 255.);
            let alpha = *src.get(3).unwrap_or(&255) as f32 * coverage * plane.opacity;
            if alpha == 0. {
                continue;
            }
            let dest = image.get_pixel_mut(x as u32, y as u32);
            if dest[3] != 0 && alpha != 255. {
                // Overlapping translucent layers depend on blend space.
                return None;
            }
            let alpha = alpha.round_ties_even() as u8;
            if alpha != 0 {
                dest.0 = [src[0], src[1], src[2], alpha];
            }
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_masked_group_matches_the_gimp_projection_at_every_pixel() {
        let bytes = include_bytes!("../../tests/fixtures/layered.xcf");
        let doc = Document::read(bytes).unwrap();
        let cancel = AtomicBool::new(false);
        let image = render(&doc, bytes, (96, 64), &cancel).unwrap();
        for (x, y, pixel) in image.enumerate_pixels() {
            let expected = if (48..72).contains(&x) && (16..48).contains(&y) {
                [25, 100, 220, 255]
            } else {
                [230, 230, 230, 255]
            };
            assert_eq!(pixel.0, expected, "{x},{y}");
        }
        let small = render(&doc, bytes, (48, 32), &cancel).unwrap();
        assert_eq!(small.dimensions(), (48, 32));
        assert_eq!(small.get_pixel(24, 8).0, [25, 100, 220, 255]);
        assert_eq!(small.get_pixel(23, 8).0, [230, 230, 230, 255]);
        // The final tile precedes a 12-byte placeholder for the unused
        // half-size level. Truncate the actual alpha run in the tile.
        assert!(render(&doc, &bytes[..bytes.len() - 13], (96, 64), &cancel).is_none());
    }

    #[test]
    fn high_precision_and_partial_blends_request_the_isolated_renderer() {
        let cancel = AtomicBool::new(false);
        let bytes = include_bytes!("../../tests/fixtures/layered-float.xcf");
        let doc = Document::read(bytes).unwrap();
        assert!(render(&doc, bytes, (96, 64), &cancel).is_none());
        let bytes = include_bytes!("../../tests/fixtures/layered.xcf");
        let mut doc = Document::read(bytes).unwrap();
        doc.layers[2].plane.as_mut().unwrap().opacity = 0.5;
        assert!(render(&doc, bytes, (96, 64), &cancel).is_none());
    }

    #[test]
    fn averaging_weights_linear_colours_by_coverage() {
        let image = RgbaImage::from_raw(
            4,
            1,
            vec![
                255, 255, 255, 255, 0, 0, 0, 255, 255, 0, 0, 255, 0, 255, 0, 0,
            ],
        )
        .unwrap();
        let small = thumbnail(&image, (2, 1));
        assert_eq!(small.get_pixel(0, 0).0, [188, 188, 188, 255]);
        assert_eq!(small.get_pixel(1, 0).0, [255, 0, 0, 128]);
    }

    #[test]
    fn unknown_image_parasites_and_enabled_mask_display_require_gimp() {
        assert!(plain_metadata(b"\0\0\0\x0cicc-profile\0\0\0\0\0\0\0\0\0").is_none());
        let props = Properties(vec![
            (7, &[0, 0, 0, 28]),
            (6, &[0, 0, 0, 255]),
            (13, &[0, 0, 0, 1]),
        ]);
        assert!(Plane::read(0, 1, 2, &props).is_none());
    }
}
