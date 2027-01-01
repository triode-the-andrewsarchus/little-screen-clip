//! DDS, KTX, KTX2 and Valve VTF share a bounded set of mip and face previews.
//! Sample encoded blocks directly, avoiding full-size RGBA allocations.
mod dds;
mod format;
mod headers;
use super::{AtomicBool, ImageThumbnail, Report, Result, check, dword, word};
use format::Format;
use image::{Rgba, RgbaImage};
use std::{borrow::Cow, io::Read};

const MAX_LAYERS: usize = 64;
const MAX_EXPANDED: usize = 128 << 20;

pub struct Texture {
    pub mip_rows: bool,
    pub mips: Vec<Mip>,
    pub format: String,
    pub faces: usize,
    pub layers: usize,
    pub frames: bool,
}
pub struct Mip {
    pub width: usize,
    pub height: usize,
    pub surfaces: Vec<RgbaImage>,
}

/// Storage properties from the fixed header only. No surface data is decoded.
pub struct TextureInfo {
    pub dimensions: (u32, u32),
    pub levels: usize,
    pub target: &'static str,
    pub encoding: String,
    pub layers: usize,
    pub frames: bool,
}

impl Texture {
    /// The largest saved surface. No mip payload is required.
    pub fn dimensions(header: &[u8], ext: &str) -> Result<(u32, u32)> {
        if ext == "dds" {
            let h = dds::base_header(header)?;
            h.validate()?;
            return Ok((h.width as u32, h.height as u32));
        }
        Self::inventory(header, ext).map(|v| v.dimensions)
    }

    pub fn inventory(header: &[u8], ext: &str) -> Result<TextureInfo> {
        let h = match ext {
            "dds" => dds::header(header)?.0,
            "ktx" => headers::ktx_header(header)?.0,
            "ktx2" => {
                let raw =
                    ktx2::Header::from_bytes(header.first_chunk().ok_or("Short KTX2 header")?)
                        .map_err(|e| format!("Invalid KTX2 header: {e:?}"))?;
                headers::ktx2_header(raw)?.0
            }
            "vtf" => headers::vtf_header(header)?.0,
            _ => return Err("Unknown texture format".into()),
        };
        h.validate()?;
        let target = match (h.faces >= 6, !h.frames && h.layers > 1) {
            (true, true) => "Cube array",
            (true, false) => "Cube map",
            (false, true) => "2D array",
            (false, false) => "2D",
        };
        Ok(TextureInfo {
            dimensions: (h.width as u32, h.height as u32),
            levels: h.levels,
            target,
            encoding: if matches!(h.format, Format::Other) {
                h.encoding
            } else {
                h.format.name()
            },
            layers: h.layers,
            frames: h.frames,
        })
    }

    pub(super) fn thumbnail(&self) -> Option<ImageThumbnail> {
        let first = self.mips.first()?.surfaces.first()?;
        let image = if first.width().max(first.height()) > 320 {
            image::DynamicImage::ImageRgba8(first.clone())
                .thumbnail(320, 320)
                .into_rgba8()
        } else {
            first.clone()
        };
        Some(ImageThumbnail::from_rgba(image))
    }
    pub(super) fn heap_bytes(&self) -> usize {
        self.format.capacity()
            + self.mips.capacity() * size_of::<Mip>()
            + self
                .mips
                .iter()
                .map(|m| {
                    m.surfaces.capacity() * size_of::<RgbaImage>()
                        + m.surfaces
                            .iter()
                            .map(|s| s.as_raw().capacity())
                            .sum::<usize>()
                })
                .sum::<usize>()
    }
}

struct Header {
    width: usize,
    height: usize,
    layers: usize,
    faces: usize,
    levels: usize,
    format: Format,
    encoding: String,
    padded: bool,
    frames: bool,
}
impl Header {
    fn validate(&self) -> Result<()> {
        if !(1..=32768).contains(&self.width)
            || !(1..=32768).contains(&self.height)
            || !(1..=65536).contains(&self.layers)
            || !(matches!(self.faces, 1 | 6) || self.frames && self.faces == 7)
            || !(1..=16).contains(&self.levels)
        {
            Err("Invalid texture dimensions, faces or mip count".into())
        } else {
            Ok(())
        }
    }
    fn layout(&self, index: usize) -> Layout {
        let width = (self.width >> index).max(1);
        let height = (self.height >> index).max(1);
        let (bx, by, bytes) = self.format.layout();
        let raw = width.div_ceil(bx) * bytes;
        let pitch = if self.padded {
            raw.next_multiple_of(4)
        } else {
            raw
        };
        Layout {
            width,
            height,
            pitch,
            size: pitch * height.div_ceil(by),
        }
    }
}
struct Layout {
    width: usize,
    height: usize,
    pitch: usize,
    size: usize,
}

enum Level<'a> {
    // KTX and VTF store all surfaces of one mip together.
    Linear {
        encoded: &'a [u8],
        scheme: u32,
    },
    // DDS stores a whole mip chain per surface. Stride over chains rather
    // than copying them into mip order or expanding the entire texture.
    Chains {
        encoded: &'a [u8],
        stride: usize,
        alpha: dds::Alpha,
    },
}
impl<'a> Level<'a> {
    fn unpack(&self, expected: usize) -> Result<Cow<'a, [u8]>> {
        let (encoded, scheme) = match *self {
            Self::Chains { encoded, .. } => return Ok(Cow::Borrowed(encoded)),
            Self::Linear { encoded, scheme } => (encoded, scheme),
        };
        if scheme == 0 {
            return encoded
                .get(..expected)
                .map(Cow::Borrowed)
                .ok_or("Missing texture data".into());
        }
        let mut stream: Box<dyn Read + '_> = match scheme {
            2 => {
                let mut decoder =
                    zstd::stream::read::Decoder::new(encoded).map_err(|e| e.to_string())?;
                decoder.window_log_max(26).map_err(|e| e.to_string())?;
                Box::new(decoder)
            }
            3 => Box::new(flate2::read::ZlibDecoder::new(encoded)),
            _ => return Err("Unsupported KTX2 supercompression".into()),
        };
        let mut bytes = vec![0; expected];
        stream.read_exact(&mut bytes).map_err(|e| e.to_string())?;
        if stream.read(&mut [0]).map_err(|e| e.to_string())? != 0 {
            return Err("Invalid mip size".into());
        }
        Ok(Cow::Owned(bytes))
    }
}

pub(super) fn read(
    data: &[u8],
    ext: &str,
    report: &mut Report,
    token: &AtomicBool,
) -> Result<Texture> {
    let (h, levels) = match ext {
        "dds" => dds::parse(data)?,
        "ktx2" => headers::ktx2(data)?,
        "ktx" => headers::ktx(data)?,
        _ => headers::valve(data)?,
    };
    let layers = h.layers.min(MAX_LAYERS);
    let faces = h.faces.min(6); // VTF 7.0-7.4 can include a legacy sphere map.
    let mut texture = Texture {
        mip_rows: true,
        format: h.format.name(),
        layers,
        faces,
        mips: Vec::new(),
        frames: h.frames,
    };
    let kind = if h.frames { "frames" } else { "layers" };
    report.summary = format!(
        "{} × {} · {} mips · {} {kind} · {faces} faces",
        h.width, h.height, h.levels, h.layers
    );
    report.row("Encoding", &h.encoding, &texture.format);
    report.limited = layers < h.layers;
    if matches!(h.format, Format::Other) {
        report.limited = true;
        report.summary += &format!(" · {} · metadata only", h.encoding);
        texture.format = h.encoding;
        return Ok(texture);
    }
    let mut remaining = MAX_EXPANDED;
    for (i, level) in levels.iter().enumerate() {
        check(token)?;
        let layout = h.layout(i);
        let expected = layout.size * h.layers * h.faces;
        remaining = remaining
            .checked_sub(expected)
            .ok_or("Expanded texture exceeds 128 MiB")?;
        let data = level.unpack(expected)?;
        let edge = ((768. / ((faces * layers) as f64).sqrt()) as usize >> i).max(16);
        let surfaces = decode_mip(&h, &layout, level, &data, edge, token)?;
        report.row(
            format!("Mip {i}"),
            format!("{} × {}", layout.width, layout.height),
            format!(
                "{expected} encoded bytes across {} surfaces",
                h.layers * h.faces
            ),
        );
        texture.mips.push(Mip {
            width: layout.width,
            height: layout.height,
            surfaces,
        });
    }
    Ok(texture)
}

fn decode_mip(
    h: &Header,
    layout: &Layout,
    level: &Level<'_>,
    data: &[u8],
    edge: usize,
    token: &AtomicBool,
) -> Result<Vec<RgbaImage>> {
    let mut surfaces = Vec::new();
    let (stride, alpha) = match *level {
        Level::Linear { .. } => (layout.size, dds::Alpha::Straight),
        Level::Chains { stride, alpha, .. } => (stride, alpha),
    };
    for layer in 0..h.layers.min(MAX_LAYERS) {
        for face in 0..h.faces.min(6) {
            let start = (layer * h.faces + face)
                .checked_mul(stride)
                .ok_or("Invalid texture stride")?;
            let plane = data
                .get(start..)
                .and_then(|p| p.get(..layout.size))
                .ok_or("Short texture surface")?;
            // The Rust block decoder rejects some malformed ASTC encodings by panicking.
            let mut image =
                std::panic::catch_unwind(|| sample(plane, h.format, layout, edge, token))
                    .map_err(|_| "Invalid compressed texture block")??;
            alpha.apply(&mut image);
            surfaces.push(image);
        }
    }
    Ok(surfaces)
}

fn sample(
    plane: &[u8],
    format: Format,
    layout: &Layout,
    edge: usize,
    token: &AtomicBool,
) -> Result<RgbaImage> {
    let (bx, by, bytes) = format.layout();
    let scale = layout.width.max(layout.height).max(edge);
    let width = (layout.width * edge / scale).max(1);
    let height = (layout.height * edge / scale).max(1);
    let mut image = RgbaImage::new(width as u32, height as u32);
    let mut block = [0xff000000u32; 144];
    let mut last = usize::MAX;
    for y in 0..height {
        check(token)?;
        let sy = (2 * y + 1) * layout.height / (height * 2);
        for x in 0..width {
            let sx = (2 * x + 1) * layout.width / (width * 2);
            let start = (sy / by) * layout.pitch + (sx / bx) * bytes;
            if start != last {
                format.decode(&plane[start..start + bytes], &mut block);
                last = start;
            }
            let [b, g, r, a] = block[sy % by * bx + sx % bx].to_le_bytes();
            image.put_pixel(x as u32, y as u32, Rgba([r, g, b, a]));
        }
    }
    Ok(image)
}

#[cfg(test)]
mod tests;
