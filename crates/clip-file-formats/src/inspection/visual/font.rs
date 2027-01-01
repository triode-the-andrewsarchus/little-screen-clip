//! Import monochrome bitmap faces into one bounded alpha atlas on the preview worker.
mod inventory;
pub use inventory::{FontInfo, font_info};
mod pcf;
mod psf;
mod windows;
use super::{AtomicBool, Report, Result, check, dword, word};
use std::collections::BTreeMap;

const WIDTH: usize = 1024;
const MAX_PIXELS: usize = 4 << 20;
const MAX_GLYPHS: usize = 65536;

pub struct BitmapFont {
    pub label: String,
    pub glyphs: BTreeMap<u32, Glyph>,
    pub mask: Vec<u8>,
    pub width: usize,
    pub height: usize,
    pub ascent: i16,
    pub descent: i16,
}

#[derive(Clone, Copy)]
pub struct Glyph {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    pub advance: i16,
    pub left: i16,
    pub top: i16,
}

impl BitmapFont {
    pub(super) fn heap_bytes(&self) -> usize {
        self.label.capacity() + self.mask.capacity() + self.glyphs.len() * (size_of::<Glyph>() + 32)
    }
}

#[derive(Default)]
struct Atlas {
    mask: Vec<u8>,
    x: usize,
    y: usize,
    row: usize,
    glyphs: BTreeMap<u32, Glyph>,
}
impl Atlas {
    fn glyph(&mut self, metrics: [i32; 5], stride: usize, bits: &[u8]) -> Result<Glyph> {
        let [w, h, advance, left, top] = metrics;
        if !(0..=256).contains(&w)
            || !(0..=256).contains(&h)
            || [advance, left, top]
                .iter()
                .any(|n| !(-512..=512).contains(n))
        {
            return Err("Unsupported glyph dimensions".into());
        }
        let (width, height) = (w as usize, h as usize);
        if stride < width.div_ceil(8) || bits.len() < height * stride {
            return Err("Incomplete glyph bitmap".into());
        }
        if self.x + width > WIDTH {
            self.y += self.row;
            self.x = 0;
            self.row = 0;
        }
        self.row = self.row.max(height);
        let end = (self.y + self.row) * WIDTH;
        if end > MAX_PIXELS {
            return Err("Font exceeds the glyph atlas limit".into());
        }
        self.mask.resize(end, 0);
        for y in 0..height {
            let begin = (self.y + y) * WIDTH + self.x;
            for (x, pixel) in self.mask[begin..begin + width].iter_mut().enumerate() {
                if bits[y * stride + x / 8] & (0x80 >> (x % 8)) != 0 {
                    *pixel = 255;
                }
            }
        }
        let glyph = Glyph {
            x: self.x,
            y: self.y,
            width,
            height,
            advance: advance as i16,
            left: left as i16,
            top: top as i16,
        };
        self.x += width;
        Ok(glyph)
    }

    fn map(&mut self, code: u32, glyph: Glyph) -> Result<()> {
        if self.glyphs.len() >= MAX_GLYPHS {
            return Err("Too many character mappings".into());
        }
        self.glyphs.entry(code).or_insert(glyph);
        Ok(())
    }

    fn finish(self) -> Result<BitmapFont> {
        if self.glyphs.is_empty() || self.mask.is_empty() {
            return Err("Font has no mapped glyph bitmaps".into());
        }
        let (ascent, descent) = self.glyphs.values().fold((0, 0), |(a, d), g| {
            (a.max(g.top), d.max(g.height as i16 - g.top))
        });
        Ok(BitmapFont {
            label: String::new(),
            width: WIDTH,
            height: self.mask.len() / WIDTH,
            mask: self.mask,
            glyphs: self.glyphs,
            ascent,
            descent,
        })
    }
}

pub(super) fn faces(
    data: &[u8],
    ext: &str,
    report: &mut Report,
    token: &AtomicBool,
) -> Result<Vec<BitmapFont>> {
    match ext {
        "fnt" | "fon" => windows::read(data, report, token),
        _ => read(data, ext, report, token).map(|face| vec![face]),
    }
}

fn expanded<'a>(
    data: &'a [u8],
    ext: &'a str,
    token: &AtomicBool,
) -> Result<(std::borrow::Cow<'a, [u8]>, &'a str)> {
    use std::io::Read;
    const LIMIT: usize = 16 << 20;
    let Some(format) = ext.strip_suffix(".gz") else {
        return Ok((data.into(), ext));
    };
    let mut expanded = Vec::new();
    flate2::read::GzDecoder::new(data)
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut expanded)
        .map_err(|e| e.to_string())?;
    if expanded.len() > LIMIT {
        return Err("Expanded bitmap font exceeds 16 MiB".into());
    }
    check(token)?;
    Ok((expanded.into(), format))
}

fn read(data: &[u8], ext: &str, report: &mut Report, token: &AtomicBool) -> Result<BitmapFont> {
    let (data, ext) = expanded(data, ext, token)?;
    let data = data.as_ref();
    let font = match ext {
        "bdf" => bdf(data, report, token)?,
        "pcf" => pcf::read(data, token)?,
        _ => psf::read(data, report, token)?,
    }
    .finish()?;
    let width = font
        .glyphs
        .values()
        .map(|g| g.width)
        .max()
        .unwrap_or_default();
    report.title = format!("{} bitmap font", ext.to_uppercase());
    report.summary = format!(
        "{} glyph mappings · up to {width} px wide · {} px line height",
        font.glyphs.len(),
        font.ascent + font.descent
    );
    report.row(
        "Ascent",
        format!("{} px", font.ascent),
        "Extent above the baseline",
    );
    report.row(
        "Descent",
        format!("{} px", font.descent),
        "Extent below the baseline",
    );
    Ok(font)
}

fn bdf(data: &[u8], report: &mut Report, token: &AtomicBool) -> Result<Atlas> {
    let mut lines = data
        .split(|&b| b == b'\n')
        .map(|line| String::from_utf8_lossy(line.trim_ascii()));
    if !lines.next().is_some_and(|s| s.starts_with("STARTFONT ")) {
        return Err("Invalid BDF header".into());
    }
    let mut atlas = Atlas::default();
    let mut code = None;
    let mut advance = None;
    let mut bbox = None;
    while let Some(line) = lines.next() {
        check(token)?;
        let mut fields = line.split_ascii_whitespace();
        match fields.next().unwrap_or_default() {
            "FONT" | "FAMILY_NAME" | "COPYRIGHT" | "CHARSET_REGISTRY" => {
                if let Some((key, value)) = line.split_once(' ') {
                    report.row(key, value, "");
                }
            }
            "STARTCHAR" => {
                code = None;
                advance = None;
                bbox = None;
            }
            "ENCODING" => code = fields.find_map(|s| s.parse::<u32>().ok()),
            "DWIDTH" => advance = fields.next().and_then(|s| s.parse::<i32>().ok()),
            "BBX" => {
                let mut values = [0; 4];
                for v in &mut values {
                    *v = fields
                        .next()
                        .and_then(|s| s.parse::<i16>().ok())
                        .ok_or("Invalid BDF bounding box")? as i32;
                }
                bbox = Some(values);
            }
            "BITMAP" if code.is_some() => {
                let [w, h, left, bottom] = bbox.take().ok_or("Missing BDF bounding box")?;
                let glyph = bitmap(
                    &mut atlas,
                    [w, h, advance.unwrap_or(w), left, bottom + h],
                    &mut lines,
                )?;
                atlas.map(code.take().ok_or("No encoding")?, glyph)?;
            }
            _ => (),
        }
    }
    Ok(atlas)
}

fn bitmap<'a>(
    atlas: &mut Atlas,
    metrics: [i32; 5],
    lines: &mut impl Iterator<Item = std::borrow::Cow<'a, str>>,
) -> Result<Glyph> {
    let [w, h, ..] = metrics;
    if !(0..=256).contains(&w) || !(0..=256).contains(&h) {
        return Err("Oversized BDF glyph".into());
    }
    let stride = (w as usize).div_ceil(8);
    let mut bits = Vec::new();
    for _ in 0..h {
        let line = lines.next().ok_or("Missing BDF bitmap")?;
        if !line.is_ascii() || line.len() != 2 * stride {
            return Err("Invalid BDF bitmap row".into());
        }
        for x in (0..line.len()).step_by(2) {
            bits.push(
                u8::from_str_radix(&line[x..x + 2], 16).map_err(|_| "Invalid BDF bitmap data")?,
            );
        }
    }
    atlas.glyph(metrics, stride, &bits)
}

#[test]
fn bdf_uses_declared_width_and_baseline() {
    let bytes=b"STARTFONT 2.1\nSTARTCHAR A\nENCODING 65\nDWIDTH 4 0\nBBX 3 2 0 -1\nBITMAP\n40\nA0\nENDCHAR\nENDFONT";
    let font = read(
        bytes,
        "bdf",
        &mut Report::default(),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(font.glyphs[&65].advance, 4);
    assert_eq!((font.ascent, font.descent), (1, 1));
    assert_eq!(&font.mask[..3], &[0, 255, 0]);
    assert!(
        read(
            &bytes[..64],
            "bdf",
            &mut Report::default(),
            &AtomicBool::new(false)
        )
        .is_err()
    );
}

#[test]
fn gzipped_console_fonts_retain_unicode_mappings_and_validate_crc() {
    use std::io::Write;
    let mut input = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    for field in [0x864ab572u32, 0, 32, 1, 1, 1, 1, 8] {
        input.write_all(&field.to_le_bytes()).unwrap();
    }
    input.write_all(&[0x40, 65, 255]).unwrap();
    let mut data = input.finish().unwrap();
    let decode = |data: &[u8]| {
        read(
            data,
            "psfu.gz",
            &mut Report::default(),
            &AtomicBool::new(false),
        )
    };
    let font = decode(&data).unwrap();
    assert_eq!(font.glyphs[&65].width, 8);
    assert_eq!(font.mask[1], 255);
    data.pop();
    assert!(decode(&data).is_err());
}
