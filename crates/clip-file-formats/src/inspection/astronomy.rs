//! Bounded first-plane quick looks for FITS images and monolithic XISF 1.0.
//! Neither format can request an external resource. FITS reads only sampled rows.
use super::{ImageThumbnail, Report, Visual};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use roxmltree::Node;
use std::{
    collections::BTreeMap,
    fs::File,
    io::Read,
    os::unix::fs::FileExt,
    sync::atomic::{AtomicBool, Ordering},
};

const EDGE: usize = 768;
const MAX_BLOCK: usize = 128 << 20;
const NS: &str = "http://www.pixinsight.com/xisf";

pub(super) fn read(
    file: &File,
    ext: &str,
    image: &mut Option<ImageThumbnail>,
    cancel: &AtomicBool,
) -> Result<Report, String> {
    let mut report = Report::new(ext.to_ascii_uppercase());
    let plane = match ext {
        "fits" => fits(file, &mut report, cancel)?,
        "xisf" => xisf(file, &mut report, cancel)?,
        _ => return Err("Unsupported astronomy image".into()),
    };
    if let Some(plane) = plane {
        *image = Some(plane.render(file, &mut report, cancel)?);
    } else {
        report.summary = "No supported two-dimensional image plane".into();
    }
    Ok(report)
}

#[derive(Clone, Copy)]
enum Sample {
    U8,
    U16,
    U32,
    U64,
    I16,
    I32,
    I64,
    F32,
    F64,
}
impl Sample {
    fn size(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::U16 | Self::I16 => 2,
            Self::U32 | Self::I32 | Self::F32 => 4,
            Self::I64 | Self::U64 | Self::F64 => 8,
        }
    }

    fn decode(self, bytes: &[u8], big: bool, blank: Option<i64>) -> f64 {
        let mut value = [0_u8; 8];
        value[..bytes.len()].copy_from_slice(bytes);
        if big {
            value[..bytes.len()].reverse();
        }
        let bits = u64::from_le_bytes(value);
        let signed = match self {
            Self::F32 => return f32::from_bits(bits as u32) as f64,
            Self::F64 => return f64::from_bits(bits),
            Self::I16 => bits as i16 as i64,
            Self::I32 => bits as i32 as i64,
            Self::I64 => bits as i64,
            Self::U8 | Self::U16 | Self::U32 => bits as i64,
            Self::U64 => return bits as f64,
        };
        if Some(signed) == blank {
            f64::NAN
        } else {
            signed as f64
        }
    }
}

enum Storage {
    File(u64),
    Data(Vec<u8>),
}

struct Plane {
    storage: Storage,
    width: usize,
    height: usize,
    stride: usize,
    format: Sample,
    big: bool,
    flip: bool,
    blank: Option<i64>,
    scale: f64,
    zero: f64,
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Image preview cancelled".into())
    } else {
        Ok(())
    }
}

impl Plane {
    fn row(&self, file: &File, y: usize, row: &mut [u8]) -> Result<(), String> {
        let offset = y
            .checked_mul(row.len())
            .ok_or("Image row offset overflow")?;
        match &self.storage {
            Storage::File(base) => {
                let start = base
                    .checked_add(offset as u64)
                    .ok_or("Image offset overflow")?;
                file.read_exact_at(row, start).map_err(|e| e.to_string())?;
            }
            Storage::Data(data) => {
                let bytes = data
                    .get(offset..)
                    .and_then(|s| s.get(..row.len()))
                    .ok_or("Missing image row")?;
                row.copy_from_slice(bytes);
            }
        }
        Ok(())
    }

    fn render(
        &self,
        file: &File,
        report: &mut Report,
        cancel: &AtomicBool,
    ) -> Result<ImageThumbnail, String> {
        let pixel = self
            .stride
            .checked_mul(self.format.size())
            .ok_or("Invalid pixel stride")?;
        let row_size = self
            .width
            .checked_mul(pixel)
            .filter(|n| *n > 0 && *n <= 4 << 20)
            .ok_or("Astronomy image row exceeds 4 MiB")?;
        let mut row = vec![0; row_size];
        let factor = self.width.max(self.height) as f64 / EDGE as f64;
        let dimension = |n: usize| ((n as f64 / factor.max(1.)).round() as usize).clamp(1, EDGE);
        let (width, height) = (dimension(self.width), dimension(self.height));
        if row_size * height > MAX_BLOCK {
            return Err("Sampled rows exceed 128 MiB".into());
        }
        let mut raw = Vec::with_capacity(width * height);
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        for y in 0..height {
            check(cancel)?;
            let src = (y as u128 * self.height as u128 / height as u128) as usize;
            self.row(
                file,
                if self.flip {
                    self.height - 1 - src
                } else {
                    src
                },
                &mut row,
            )?;
            for x in 0..width {
                let offset = x * self.width / width * pixel;
                let sample = self.format.decode(
                    &row[offset..offset + self.format.size()],
                    self.big,
                    self.blank,
                );
                let value = sample * self.scale + self.zero;
                if value.is_finite() {
                    low = low.min(value);
                    high = high.max(value);
                }
                raw.push(value);
            }
        }
        if !low.is_finite() {
            return Err("Image has no finite samples".into());
        }
        let samples = normalize(raw, low, high);
        let pixels = image::RgbaImage::from_fn(width as u32, height as u32, |x, y| {
            let value = samples[y as usize * width + x as usize];
            let gray = (255.0 * (value * 64.).asinh() / 64f32.asinh()).round() as u8;
            image::Rgba([gray, gray, gray, 255])
        });
        let thumb = image::DynamicImage::ImageRgba8(pixels)
            .thumbnail(256, 256)
            .to_rgba8();
        report.summary = format!(
            "{} × {} · first plane · sampled range {low:.5e} to {high:.5e}",
            self.width, self.height
        );
        report.visual = Visual::Sky {
            width,
            height,
            samples,
        };
        Ok(ImageThumbnail::from_rgba(thumb))
    }
}

fn normalize(raw: Vec<f64>, low: f64, high: f64) -> Vec<f32> {
    // Scale the extrema before differencing to avoid overflowing on extreme values.
    let magnitude = low.abs().max(high.abs()).max(f64::MIN_POSITIVE);
    let min = low / magnitude;
    let range = high / magnitude - min;
    raw.into_iter()
        .map(|v| {
            if !v.is_finite() {
                0.
            } else if range == 0. {
                0.5
            } else {
                ((v / magnitude - min) / range).clamp(0., 1.) as f32
            }
        })
        .collect()
}

type Cards = BTreeMap<String, String>;

fn card_value(field: &str) -> String {
    let field = field.trim_start();
    if let Some(quoted) = field.strip_prefix('\'') {
        let mut text = String::new();
        let mut chars = quoted.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\'' && chars.next_if_eq(&'\'').is_none() {
                break;
            }
            text.push(c);
        }
        return text.trim_end().to_owned();
    }
    field
        .split('/')
        .next()
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn read_cards(
    file: &File,
    offset: &mut u64,
    hdu: usize,
    report: &mut Report,
) -> Result<Cards, String> {
    let mut cards = Cards::new();
    let mut block = [0; 2880];
    for index in 0..128 {
        file.read_exact_at(&mut block, *offset)
            .map_err(|e| e.to_string())?;
        *offset += 2880;
        for (number, record) in block.as_chunks::<80>().0.iter().enumerate() {
            if !record.iter().all(|b| matches!(b, 32..=126)) {
                return Err("Invalid FITS header card".into());
            }
            let card = std::str::from_utf8(record).map_err(|e| e.to_string())?;
            let key = card[..8].trim_end();
            if index == 0 && number == 0 && key != if hdu == 0 { "SIMPLE" } else { "XTENSION" } {
                return Err("Invalid FITS header".into());
            }
            if key == "END" {
                return Ok(cards);
            }
            if key.is_empty() {
                continue;
            }
            let value = if &card[8..10] == "= " {
                let value = card_value(&card[10..]);
                cards.entry(key.to_owned()).or_insert_with(|| value.clone());
                value
            } else {
                card[8..].trim().to_owned()
            };
            if !report.row(key, value, format!("HDU {hdu}\n{}", card.trim_end())) {
                return Err("Too many FITS header cards".into());
            }
        }
    }
    Err("Missing FITS END card within header budget".into())
}

fn number(cards: &Cards, key: &str, default: Option<u64>) -> Result<u64, String> {
    cards.get(key).map_or_else(
        || default.ok_or_else(|| format!("Missing FITS {key}")),
        |s| s.parse().map_err(|_| format!("Invalid FITS {key}")),
    )
}

fn factor(cards: &Cards, key: &str, default: f64) -> Result<f64, String> {
    match cards.get(key) {
        None => Ok(default),
        Some(raw) => raw
            .replace(['D', 'd'], "E")
            .parse()
            .ok()
            .filter(|x: &f64| x.is_finite())
            .ok_or_else(|| format!("Invalid FITS {key}")),
    }
}

fn fits_sample(cards: &Cards) -> Result<Sample, String> {
    match cards.get("BITPIX").map(String::as_str) {
        Some("8") => Ok(Sample::U8),
        Some("16") => Ok(Sample::I16),
        Some("32") => Ok(Sample::I32),
        Some("64") => Ok(Sample::I64),
        Some("-32") => Ok(Sample::F32),
        Some("-64") => Ok(Sample::F64),
        _ => Err("Unknown FITS BITPIX".into()),
    }
}

fn axes(cards: &Cards, format: Sample) -> Result<(Vec<u64>, u64), String> {
    let count = number(cards, "NAXIS", None)?;
    if count > 999 {
        return Err("Invalid FITS axis count".into());
    }
    let mut dimensions = Vec::new();
    let mut pixels = u64::from(count != 0);
    for axis in 1..=count {
        let length = number(cards, &format!("NAXIS{axis}"), None)?;
        dimensions.push(length);
        pixels = pixels.checked_mul(length).ok_or("FITS axis overflow")?;
    }
    let padding = number(cards, "PCOUNT", Some(0))?;
    let groups = number(cards, "GCOUNT", Some(1))?;
    let size = pixels
        .checked_add(padding)
        .and_then(|n| n.checked_mul(groups))
        .and_then(|n| n.checked_mul(format.size() as u64))
        .ok_or("FITS HDU size overflow")?;
    Ok((dimensions, size))
}

fn fits(file: &File, report: &mut Report, cancel: &AtomicBool) -> Result<Option<Plane>, String> {
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    let mut offset = 0;
    let mut selected = None;
    for hdu in 0..64 {
        check(cancel)?;
        let cards = read_cards(file, &mut offset, hdu, report)?;
        let tag = |key: &str| cards.get(key).map(String::as_str);
        if hdu == 0 && tag("SIMPLE") != Some("T") {
            return Err("Unsupported FITS primary HDU".into());
        }
        if tag("GROUPS") == Some("T") {
            return Err("Random-group FITS images are unsupported".into());
        }
        let format = fits_sample(&cards)?;
        let (dimensions, size) = axes(&cards, format)?;
        let end = offset
            .checked_add(size)
            .filter(|n| *n <= len)
            .ok_or("Truncated FITS image")?;
        if selected.is_none()
            && (hdu == 0 || tag("XTENSION") == Some("IMAGE"))
            && dimensions.len() >= 2
            && size > 0
            && !dimensions.contains(&0)
        {
            report.title = format!("FITS · HDU {hdu}");
            selected = Some(Plane {
                storage: Storage::File(offset),
                width: usize::try_from(dimensions[0]).map_err(|e| e.to_string())?,
                height: usize::try_from(dimensions[1]).map_err(|e| e.to_string())?,
                stride: 1,
                format,
                big: true,
                flip: tag("ROWORDER") != Some("TOP-DOWN"),
                blank: tag("BLANK")
                    .map(str::parse)
                    .transpose()
                    .map_err(|_| "Invalid blank value")?,
                scale: factor(&cards, "BSCALE", 1.)?,
                zero: factor(&cards, "BZERO", 0.)?,
            });
        }
        offset = end
            .checked_next_multiple_of(2880)
            .ok_or("FITS padding overflow")?;
        if offset >= len {
            return Ok(selected);
        }
    }
    report.limited = true;
    Ok(selected)
}

fn xisf_sample(name: &str) -> Result<Sample, String> {
    match name {
        "UInt8" => Ok(Sample::U8),
        "UInt16" => Ok(Sample::U16),
        "UInt32" => Ok(Sample::U32),
        "UInt64" => Ok(Sample::U64),
        "Float32" => Ok(Sample::F32),
        "Float64" => Ok(Sample::F64),
        _ => Err(format!("Unsupported XISF sample format {name}")),
    }
}

fn length(raw: &str) -> Result<usize, String> {
    raw.parse()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| "Invalid XISF length".to_owned())
}

fn geometry(image: Node<'_, '_>) -> Result<(usize, usize, usize), String> {
    let mut fields = image
        .attribute("geometry")
        .ok_or("Missing geometry")?
        .split(':');
    let mut next = || length(fields.next().unwrap_or(""));
    let result = (next()?, next()?, next()?);
    if fields.next().is_some() {
        return Err("XISF requires two spatial axes".into());
    }
    Ok(result)
}

fn embedded(node: Node<'_, '_>, encoding: &str) -> Result<Vec<u8>, String> {
    let encoded = node
        .children()
        .filter(Node::is_text)
        .filter_map(|n| n.text())
        .flat_map(str::bytes)
        .filter(|b| !b.is_ascii_whitespace())
        .collect::<Vec<_>>();
    match encoding {
        "base64" => STANDARD.decode(encoded).map_err(|e| e.to_string()),
        "hex" if encoded.len().is_multiple_of(2) => encoded
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| {
                let value = std::str::from_utf8(pair).map_err(|e| e.to_string())?;
                u8::from_str_radix(value, 16).map_err(|e| e.to_string())
            })
            .collect(),
        _ => Err("Unsupported embedded image encoding".into()),
    }
}

fn attachment(
    file: &File,
    location: &str,
    header_end: usize,
    expected: usize,
    compressed: bool,
) -> Result<Storage, String> {
    let (start, count) = location
        .split_once(':')
        .ok_or("Invalid XISF attachment location")?;
    let (start, count) = (length(start)?, length(count)?);
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    if start < header_end || start.checked_add(count).is_none_or(|end| end as u64 > len) {
        return Err("Attachment outside XISF file".into());
    }
    if !compressed {
        if count != expected {
            return Err("XISF pixel data size mismatch".into());
        }
        return Ok(Storage::File(start as u64));
    }
    if count > MAX_BLOCK || expected > MAX_BLOCK {
        return Err("Compressed XISF plane exceeds 128 MiB".into());
    }
    let mut data = vec![0; count];
    file.read_exact_at(&mut data, start as u64)
        .map_err(|e| e.to_string())?;
    Ok(Storage::Data(data))
}

fn decompress(codec: &str, input: &[u8], output: &mut [u8]) -> Result<(), String> {
    // XISF 1.0 revision 2 stores incompressible subblocks verbatim.
    if input.len() == output.len() {
        output.copy_from_slice(input);
        return Ok(());
    }
    let mut decoder: Box<dyn Read + '_> = match codec {
        "lz4" | "lz4hc" => {
            let n = lz4_flex::block::decompress_into(input, output).map_err(|e| e.to_string())?;
            return if n == output.len() {
                Ok(())
            } else {
                Err("Invalid LZ4 subblock size".into())
            };
        }
        "zlib" => Box::new(flate2::read::ZlibDecoder::new(input)),
        "zstd" => {
            let mut decoder = zstd::stream::read::Decoder::new(input).map_err(|e| e.to_string())?;
            decoder.window_log_max(26).map_err(|e| e.to_string())?;
            Box::new(decoder)
        }
        _ => return Err("Unsupported XISF compression".into()),
    };
    decoder.read_exact(output).map_err(|e| e.to_string())?;
    if decoder.read(&mut [0]).map_err(|e| e.to_string())? != 0 {
        return Err("Oversized XISF data".into());
    }
    Ok(())
}

fn decode_blocks(
    codec: &str,
    mut input: &[u8],
    mut output: &mut [u8],
    layout: &str,
    cancel: &AtomicBool,
) -> Result<(), String> {
    for (i, block) in layout.split(':').enumerate() {
        check(cancel)?;
        if i >= 4096 {
            return Err("Too many XISF subblocks".into());
        }
        let (a, b) = block.split_once(',').ok_or("Invalid XISF subblock")?;
        let (encoded, rest) = input
            .split_at_checked(length(a)?)
            .ok_or("Truncated XISF subblock")?;
        let (destination, next) = output
            .split_at_mut_checked(length(b)?)
            .ok_or("Oversized XISF subblock")?;
        decompress(codec, encoded, destination)?;
        input = rest;
        output = next;
    }
    if input.is_empty() && output.is_empty() {
        Ok(())
    } else {
        Err("XISF subblocks do not cover the declared size".into())
    }
}

fn expand(
    node: Node<'_, '_>,
    input: &[u8],
    spec: &str,
    expected: usize,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let mut parts = spec.split(':');
    let id = parts.next().unwrap_or_default();
    let codec = id.strip_suffix("+sh").unwrap_or(id);
    if !matches!(codec, "lz4" | "lz4hc" | "zlib" | "zstd") {
        return Err("Unknown XISF compression codec".into());
    }
    if length(parts.next().unwrap_or_default())? != expected || expected > MAX_BLOCK {
        return Err("Invalid XISF decoded size".into());
    }
    let mut bytes = vec![0; expected];
    if let Some(layout) = node.attribute("subblocks") {
        decode_blocks(codec, input, &mut bytes, layout, cancel)?;
    } else {
        decompress(codec, input, &mut bytes)?;
    }
    if codec == id {
        return Ok(bytes);
    }
    let size = length(parts.next().unwrap_or_default())?;
    if size > 16 {
        return Err("Unsupported XISF shuffle width".into());
    }
    // Shuffling precedes compression and division into subblocks.
    let count = expected / size;
    let mut samples = vec![0; expected];
    for (i, chunk) in samples.chunks_exact_mut(size).enumerate() {
        if i % 65536 == 0 {
            check(cancel)?;
        }
        for (byte, out) in chunk.iter_mut().enumerate() {
            *out = bytes[count * byte + i];
        }
    }
    samples[count * size..].copy_from_slice(&bytes[count * size..]);
    Ok(samples)
}

fn xisf_data(
    file: &File,
    node: Node<'_, '_>,
    offset: usize,
    expected: usize,
    cancel: &AtomicBool,
) -> Result<Storage, String> {
    let location = node
        .attribute("location")
        .ok_or("Missing XISF data location")?;
    let compression = node.attribute("compression");
    let content = if let Some(sizes) = location.strip_prefix("attachment:") {
        attachment(file, sizes, offset, expected, compression.is_some())?
    } else if let Some(encoding) = location.strip_prefix("inline:") {
        Storage::Data(embedded(node, encoding)?)
    } else if location == "embedded" {
        let data = node
            .children()
            .find(|n| n.has_tag_name((NS, "Data")))
            .ok_or("Missing embedded XISF Data")?;
        Storage::Data(embedded(
            data,
            data.attribute("encoding").unwrap_or_default(),
        )?)
    } else {
        return Err("Linked XISF resources stay offline".into());
    };
    match (content, compression) {
        (Storage::Data(data), Some(spec)) => {
            Ok(Storage::Data(expand(node, &data, spec, expected, cancel)?))
        }
        (Storage::Data(data), None) if data.len() != expected => {
            Err("XISF image size mismatch".into())
        }
        (storage, _) => Ok(storage),
    }
}

fn xisf_metadata(image: Node<'_, '_>, report: &mut Report) {
    for attr in image.attributes() {
        report.row(attr.name(), attr.value(), "Image");
    }
    for node in image.children().filter(Node::is_element) {
        if node.has_tag_name((NS, "FITSKeyword")) {
            report.row(
                node.attribute("name").unwrap_or_default(),
                node.attribute("value").unwrap_or_default(),
                node.attribute("comment").unwrap_or_default(),
            );
        } else if node.has_tag_name((NS, "Property")) {
            let value = node
                .attribute("value")
                .or_else(|| {
                    node.attribute("location")
                        .is_none()
                        .then(|| node.text())
                        .flatten()
                })
                .unwrap_or("Binary data");
            report.row(
                node.attribute("id").unwrap_or_default(),
                value,
                node.attribute("type").unwrap_or_default(),
            );
        }
    }
}

fn xisf_header(file: &File) -> Result<Vec<u8>, String> {
    let mut signature = [0; 16];
    file.read_exact_at(&mut signature, 0)
        .map_err(|e| e.to_string())?;
    if &signature[..8] != b"XISF0100" || signature[12..] != [0; 4] {
        return Err("Invalid XISF header".into());
    }
    let length = u32::from_le_bytes(signature[8..12].try_into().unwrap()) as usize;
    if length > 8 << 20 {
        return Err("XISF header exceeds 8 MiB".into());
    }
    let mut xml = vec![0; length];
    file.read_exact_at(&mut xml, 16)
        .map_err(|e| e.to_string())?;
    Ok(xml)
}

fn xisf_image<'a>(doc: &'a roxmltree::Document<'a>) -> Result<Option<Node<'a, 'a>>, String> {
    let root = doc.root_element();
    if !root.has_tag_name((NS, "xisf")) || root.attribute("version") != Some("1.0") {
        return Err("Expected XISF 1.0".into());
    }
    Ok(root.children().find(|n| n.has_tag_name((NS, "Image"))))
}

/// Collect observational keywords and image dimensions. Never read pixel
/// attachments, decode inline XISF blocks or sample FITS rows.
pub fn headers(
    file: &File,
    ext: &str,
    cancel: &AtomicBool,
) -> Result<(Report, Option<[usize; 2]>), String> {
    check(cancel)?;
    let mut report = Report::new(ext.to_ascii_uppercase());
    let size = match ext {
        "fits" => fits(file, &mut report, cancel)?.map(|plane| [plane.width, plane.height]),
        "xisf" => {
            let xml = xisf_header(file)?;
            let doc = crate::xml(&xml)?;
            let Some(image) = xisf_image(&doc)? else {
                return Ok((report, None));
            };
            xisf_metadata(image, &mut report);
            let (w, h, _) = geometry(image)?;
            Some([w, h])
        }
        _ => return Err("Unsupported astronomy image".into()),
    };
    Ok((report, size))
}

fn xisf(file: &File, report: &mut Report, cancel: &AtomicBool) -> Result<Option<Plane>, String> {
    let xml = xisf_header(file)?;
    let doc = crate::xml(&xml)?;
    let Some(image) = xisf_image(&doc)? else {
        return Ok(None);
    };
    xisf_metadata(image, report);
    let format = xisf_sample(
        image
            .attribute("sampleFormat")
            .ok_or("Missing sample format")?,
    )?;
    let (width, height, channels) = geometry(image)?;
    let stride = match image.attribute("pixelStorage").unwrap_or("Planar") {
        "Planar" => 1,
        "Normal" => channels,
        _ => return Err("Invalid XISF pixel storage".into()),
    };
    let big = match image.attribute("byteOrder").unwrap_or("little") {
        "little" => false,
        "big" => true,
        _ => return Err("Invalid XISF byte order".into()),
    };
    let expected = [width, height, channels]
        .into_iter()
        .try_fold(format.size(), usize::checked_mul)
        .ok_or("Image dimensions overflow")?;
    let storage = xisf_data(file, image, xml.len() + 16, expected, cancel)?;
    Ok(Some(Plane {
        storage,
        width,
        height,
        stride,
        format,
        big,
        flip: false,
        blank: None,
        scale: 1.,
        zero: 0.,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn render(ext: &str, bytes: &[u8]) -> Result<Report, String> {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(bytes).unwrap();
        let mut image = None;
        let report = read(&file, ext, &mut image, &AtomicBool::new(false))?;
        assert_eq!(matches!(report.visual, Visual::Sky { .. }), image.is_some());
        Ok(report)
    }

    fn hdu(cards: &[(&str, &str)], pixels: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (name, value) in cards {
            write!(&mut bytes, "{name:<8}= {value:>20}{:50}", "").unwrap();
        }
        bytes.extend_from_slice(b"END");
        bytes.resize(2880, b' ');
        bytes.extend_from_slice(pixels);
        bytes.resize(bytes.len().next_multiple_of(2880), 0);
        bytes
    }

    #[test]
    fn fits_selects_image_extension_and_preserves_cards_scaled_pixels_and_orientation() {
        let mut bytes = hdu(
            &[
                ("SIMPLE", "T"),
                ("BITPIX", "8"),
                ("NAXIS", "0"),
                ("EXTEND", "T"),
            ],
            &[],
        );
        let data = [-5i16, 5, 0, -999].map(i16::to_be_bytes);
        bytes.extend(hdu(
            &[
                ("XTENSION", "'IMAGE   '"),
                ("BITPIX", "16"),
                ("NAXIS", "2"),
                ("NAXIS1", "2"),
                ("NAXIS2", "2"),
                ("PCOUNT", "0"),
                ("GCOUNT", "1"),
                ("BSCALE", "2D0"),
                ("BZERO", "10"),
                ("BLANK", "-999"),
                ("TELESCOP", "'Observatory / 1'"),
                ("CRPIX1", "0.5"),
            ],
            data.as_flattened(),
        ));
        let report = render("fits", &bytes).unwrap();
        assert_eq!(report.title, "FITS · HDU 1");
        assert!(
            report
                .rows
                .iter()
                .any(|r| r.name == "TELESCOP" && r.value == "Observatory / 1")
        );
        assert!(report.summary.contains("2.00000e1"));
        let Visual::Sky {
            width,
            height,
            samples,
        } = report.visual
        else {
            panic!()
        };
        assert_eq!((width, height), (2, 2));
        assert_eq!(samples, [0.5, 0., 0., 1.]);
        assert!(render("fits", &bytes[..5762]).is_err());
    }

    #[test]
    fn fits_ignores_invalid_float_pixels_and_never_allocates_a_complete_cube() {
        let pixels = [0f32, f32::NAN, -0.5, 0.5, 2., 4., 5., 8.].map(f32::to_be_bytes);
        let bytes = hdu(
            &[
                ("SIMPLE", "T"),
                ("BITPIX", "-32"),
                ("NAXIS", "3"),
                ("NAXIS1", "2"),
                ("NAXIS2", "2"),
                ("NAXIS3", "2"),
                ("ROWORDER", "'TOP-DOWN'"),
            ],
            pixels.as_flattened(),
        );
        let result = render("fits", &bytes).unwrap();
        assert!(matches!(result.visual,Visual::Sky{samples,..} if samples==[0.5,0.,0.,1.]));
        let bad = hdu(
            &[
                ("SIMPLE", "T"),
                ("BITPIX", "-32"),
                ("NAXIS", "2"),
                ("NAXIS1", "4294967296"),
                ("NAXIS2", "4294967296"),
            ],
            &[],
        );
        assert!(render("fits", &bad).is_err());
    }

    fn unit(image: &str, data: &[u8]) -> Vec<u8> {
        let xml = format!(r#"<xisf xmlns="{NS}" version="1.0">{image}</xisf>"#);
        let mut bytes = b"XISF0100".to_vec();
        bytes.extend((xml.len() as u32).to_le_bytes());
        bytes.extend([0; 4]);
        bytes.extend(xml.as_bytes());
        bytes.resize(1024, 0);
        bytes.extend_from_slice(data);
        bytes
    }

    #[test]
    fn xisf_attached_interleaved_rgb_uses_first_channel_and_keyword_rows() {
        let image = r#"<Image geometry="2:2:3" sampleFormat="UInt8" pixelStorage="Normal" location="attachment:1024:12">
          <FITSKeyword name="INSTRUME" value="Camera" comment="detector"/>
          <Property id="ExposureTime" value="1.25" type="Float32"/>
        </Image>"#;
        let data = [0, 200, 11, 15, 9, 10, 30, 11, 11, 60, 15, 18];
        let report = render("xisf", &unit(image, &data)).unwrap();
        assert!(
            report
                .rows
                .iter()
                .any(|r| r.value == "Camera" && r.detail == "detector")
        );
        assert!(matches!(report.visual,Visual::Sky{samples,..} if samples==[0.,0.25,0.5,1.]));
        assert!(render("xisf", &unit(image, &data[..9])).is_err());
        for bad in [
            "attachment:10:12",
            "url:https://example.invalid",
            "path:/tmp/stars",
        ] {
            assert!(
                render(
                    "xisf",
                    &unit(&image.replace("attachment:1024:12", bad), &data)
                )
                .is_err()
            );
        }
    }

    fn attached_samples(image: &str, data: &[u8]) -> Vec<f32> {
        let report = render("xisf", &unit(image, data)).unwrap();
        let Visual::Sky { samples, .. } = report.visual else {
            panic!("Expected a decoded image")
        };
        samples
    }

    #[test]
    fn xisf_reassembles_compressed_and_verbatim_subblocks_before_unshuffling() {
        let mut raw = vec![0u8; 64];
        raw.extend(0..64);
        let mut packed = lz4_flex::block::compress(&raw[..64]);
        let first = packed.len();
        packed.extend(&raw[64..]);
        let image = format!(
            r#"<Image geometry="8:8:1" sampleFormat="UInt16" location="attachment:1024:{}" compression="lz4hc+sh:128:2" subblocks="{first},64:64,64"/>"#,
            packed.len()
        );
        let samples = attached_samples(&image, &packed);
        assert_eq!((samples[0], samples[63]), (0., 1.));
        assert!(render("xisf", &unit(&image.replace(":128:2", ":64:2"), &packed)).is_err());
    }

    #[test]
    fn inline_hex_and_embedded_images_retain_big_endian_values() {
        for data in [
            r#"location="inline:hex">0001 0002 0004 0005"#.into(),
            format!(
                r#"location="embedded"><Data encoding="base64">{}</Data>"#,
                STANDARD.encode([0, 1, 0, 2, 0, 4, 0, 5])
            ),
        ] {
            let image = format!(
                r#"<Image geometry="2:2:1" sampleFormat="UInt16" byteOrder="big" {data}</Image>"#
            );
            let report = render("xisf", &unit(&image, &[])).unwrap();
            assert!(matches!(report.visual,Visual::Sky{samples,..} if samples==[0.,0.25,0.75,1.]));
        }
    }

    #[test]
    fn zlib_and_zstd_blocks_must_expand_to_declared_geometry() {
        let pixels = vec![7u8; 4096];
        let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        zlib.write_all(&pixels).unwrap();
        for (codec, packed) in [
            ("zlib", zlib.finish().unwrap()),
            (
                "zstd",
                zstd::stream::encode_all(pixels.as_slice(), 1).unwrap(),
            ),
        ] {
            let image = format!(
                r#"<Image geometry="64:64:1" sampleFormat="UInt8" location="attachment:1024:{}" compression="{codec}:4096"/>"#,
                packed.len()
            );
            assert_eq!(attached_samples(&image, &packed), vec![0.5; 4096]);
            assert!(
                render(
                    "xisf",
                    &unit(&image.replace(":4096", ":999999999"), &packed)
                )
                .is_err()
            );
        }
    }
}
