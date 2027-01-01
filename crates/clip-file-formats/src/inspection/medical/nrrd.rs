//! Attached NRRD data only. A passive preview must never follow a detached
//! header's list, printf pattern or path to another file.
use super::{
    AtomicBool, File, Kind, Read, Space, Volume,
    data::{self, Layout},
};
use glam::Vec3;
use std::{
    collections::HashMap,
    io::{BufReader, Seek, SeekFrom},
};

struct Header(HashMap<String, String>);

impl Header {
    fn parse(input: &mut BufReader<&mut File>) -> Result<Self, String> {
        let mut budget = 256 << 10;
        let magic = data::line(input, &mut budget)?;
        if !matches!(
            magic.as_str(),
            "NRRD0001" | "NRRD0002" | "NRRD0003" | "NRRD0004" | "NRRD0005" | "NRRD00.01"
        ) {
            return Err("Expected an NRRD header".into());
        }
        let mut fields = HashMap::new();
        loop {
            let line = data::line(input, &mut budget)?;
            if line.is_empty() {
                break;
            }
            if line.starts_with('#') {
                continue;
            }
            let (name, value) = line.split_once(':').ok_or("Invalid NRRD header field")?;
            let key = name.trim().to_ascii_lowercase().replace(' ', "");
            if value.starts_with('=') {
                if key == "segmentation_sourcerepresentation" {
                    fields.insert("segmentation".to_owned(), String::new());
                }
                continue;
            }
            if key == "datafile" {
                return Err("Detached NRRD sources are not followed".into());
            }
            if fields.len() >= 256
                || fields
                    .insert(key, value.trim().to_ascii_lowercase())
                    .is_some()
            {
                return Err("Repeated or oversized NRRD header".into());
            }
        }
        Ok(Self(fields))
    }

    fn field(&self, name: &str) -> &str {
        self.0.get(name).map_or("", String::as_str)
    }

    fn layout(&self) -> Result<Layout, String> {
        let kind = kind(self.field("type"))?;
        let sizes = self
            .field("sizes")
            .split_ascii_whitespace()
            .map(str::parse)
            .collect::<Result<Vec<usize>, _>>()
            .map_err(|e| e.to_string())?;
        let rank = self
            .field("dimension")
            .parse::<usize>()
            .map_err(|e| e.to_string())?;
        if sizes.len() != rank || !(1..=5).contains(&rank) {
            return Err("Invalid NRRD dimensions".into());
        }
        let first = self
            .field("kinds")
            .split_ascii_whitespace()
            .next()
            .unwrap_or_default();
        let color = matches!(first, "rgb-color" | "rgba-color" | "3-color" | "4-color");
        let vector = color
            || matches!(
                first,
                "vector"
                    | "3-vector"
                    | "2-vector"
                    | "normal"
                    | "3-normal"
                    | "covariant-vector"
                    | "complex"
            );
        let channels = if vector { sizes[0] } else { 1 };
        if color && (kind != Kind::U8 || !matches!(channels, 3 | 4)) {
            return Err("Expected RGB8 or RGBA8 samples".into());
        }
        let start = usize::from(vector);
        let dims = &sizes[start..];
        if dims.is_empty() || dims.len() > 4 {
            return Err("Unsupported NRRD axis layout".into());
        }
        let dimensions = std::array::from_fn(|i| dims.get(i).copied().unwrap_or(1));
        let space = self.space(start, dims.len())?;
        Ok(Layout {
            dimensions,
            frames: dims.get(3).copied().unwrap_or(1),
            kind,
            components: channels,
            rgb: color,
            scale: [1., 0.],
            space,
            labels: self.0.contains_key("segmentation"),
            little: self.endian(kind)?,
        })
    }

    fn endian(&self, kind: Kind) -> Result<bool, String> {
        match self.field("endian") {
            "little" => Ok(true),
            "big" => Ok(false),
            "" if kind.size() == 1
                || matches!(self.field("encoding"), "ascii" | "text" | "txt") =>
            {
                Ok(true)
            }
            _ => Err("Ambiguous NRRD byte order".into()),
        }
    }

    fn space(&self, start: usize, rank: usize) -> Result<Space, String> {
        let sign = match self.field("space") {
            "right-anterior-superior" | "ras" => Some(Vec3::ONE),
            "left-posterior-superior" | "lps" => Some(Vec3::new(-1., -1., 1.)),
            "left-anterior-superior" | "las" => Some(Vec3::new(-1., 1., 1.)),
            _ => None,
        };
        let units = self.field("spaceunits");
        let factor = match units
            .split_ascii_whitespace()
            .next()
            .map(|s| s.trim_matches('"'))
        {
            Some("m") => Some(1000.),
            Some("cm") => Some(10.),
            Some("mm") => Some(1.),
            Some("um" | "µm") => Some(0.001),
            None if sign.is_some() => Some(1.),
            _ => None,
        };
        let to_ras = sign.unwrap_or(Vec3::ONE) * factor.unwrap_or(1.);
        let mut axes = Vec3::AXES;
        let spacing: Vec<_> = self
            .field("spacings")
            .split_ascii_whitespace()
            .skip(start)
            .collect();
        let directions = self.field("spacedirections");
        let columns = vectors(directions)?;
        for (i, axis) in axes.iter_mut().enumerate().take(rank) {
            if !columns.is_empty() {
                *axis = columns
                    .get(i + start)
                    .copied()
                    .flatten()
                    .ok_or("Non-spatial NRRD axis")?;
            } else if let Some(scale) = spacing
                .get(i)
                .and_then(|s| s.parse::<f32>().ok())
                .filter(|v| v.is_finite())
            {
                *axis *= scale;
            }
        }
        let origin = match self.field("spaceorigin") {
            "" => Vec3::ZERO,
            text => vector(text)?,
        };
        Ok(Space {
            axes: axes.map(|a| a * to_ras),
            origin: origin * to_ras,
            mm: factor.is_some(),
            anatomical: sign.is_some(),
        })
    }
}

fn vectors(mut text: &str) -> Result<Vec<Option<Vec3>>, String> {
    let mut out = Vec::new();
    while !text.is_empty() {
        if out.len() >= 5 {
            return Err("Too many space directions".into());
        }
        if let Some(tail) = text.strip_prefix("none") {
            out.push(None);
            text = tail.trim_start();
        } else {
            let end = text.find(')').ok_or("Unclosed NRRD vector")? + 1;
            out.push(Some(vector(&text[..end])?));
            text = text[end..].trim_start();
        }
    }
    Ok(out)
}

fn vector(text: &str) -> Result<Vec3, String> {
    let values = text
        .trim_matches(['(', ')'])
        .split(',')
        .map(|s| s.trim().parse::<f32>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    match *values.as_slice() {
        [x, y, z] => Ok(Vec3::new(x, y, z)),
        [x, y] => Ok(Vec3::new(x, y, 0.)),
        _ => Err("Expected two or three NRRD coordinates".into()),
    }
}

fn kind(text: &str) -> Result<Kind, String> {
    Ok(match text.trim_end_matches("_t") {
        "signed char" | "int8" => Kind::I8,
        "uchar" | "unsigned char" | "uint8" => Kind::U8,
        "short" | "short int" | "signed short" | "signed short int" | "int16" => Kind::I16,
        "ushort" | "unsigned short" | "unsigned short int" | "uint16" => Kind::U16,
        "int" | "signed int" | "int32" => Kind::I32,
        "uint" | "unsigned int" | "uint32" => Kind::U32,
        "longlong"
        | "long long"
        | "long long int"
        | "signed long long"
        | "signed long long int"
        | "int64" => Kind::I64,
        "ulonglong" | "unsigned long long" | "unsigned long long int" | "uint64" => Kind::U64,
        "float" => Kind::F32,
        "double" => Kind::F64,
        _ => return Err("Unsupported NRRD type".into()),
    })
}

pub(super) fn layout(file: &mut File) -> Result<Layout, String> {
    Header::parse(&mut BufReader::new(file))?.layout()
}

pub(super) fn read(file: &mut File, strip: bool, cancel: &AtomicBool) -> Result<Volume, String> {
    let mut input = BufReader::with_capacity(64 << 10, file);
    let header = Header::parse(&mut input)?;
    let layout = header.layout()?;
    let encoding = header.field("encoding");
    let skipped = locate(&mut input, &header, layout.bytes()?)?;
    let source = input.take((data::MAX_STREAM + (16 << 20)) as u64);
    let mut stream: Box<dyn Read + '_> = match encoding {
        "gz" | "gzip" => Box::new(flate2::read::GzDecoder::new(source)),
        "bz2" | "bzip2" => Box::new(bzip2::read::BzDecoder::new(source)),
        "raw" | "ascii" | "text" | "txt" => Box::new(source),
        _ => return Err("Unsupported NRRD encoding".into()),
    };
    if skipped > 0 && skipped <= 16 << 20 {
        data::skip(&mut stream, skipped as usize, cancel)?;
    } else if skipped != 0 && !(skipped == -1 && encoding == "raw") {
        return Err("Unsupported NRRD byte skip".into());
    }
    if matches!(encoding, "ascii" | "text" | "txt") {
        return ascii(stream, layout, strip, cancel);
    }
    layout.read(BufReader::with_capacity(64 << 10, stream), strip, cancel)
}

fn locate(input: &mut BufReader<&mut File>, header: &Header, len: usize) -> Result<i64, String> {
    let encoding = header.field("encoding");
    let skipped = header
        .0
        .get("byteskip")
        .map_or(Ok(0), |s| s.parse::<i64>())
        .map_err(|e| e.to_string())?;

    if skipped == -1 && encoding == "raw" {
        let start = input.stream_position().map_err(|e| e.to_string())?;
        if input
            .seek(SeekFrom::End(-(len as i64)))
            .map_err(|e| e.to_string())?
            < start
        {
            return Err("NRRD data overlaps header".into());
        }
    } else {
        skip_lines(input, header)?;
    }
    Ok(skipped)
}

fn skip_lines(input: &mut BufReader<&mut File>, header: &Header) -> Result<(), String> {
    let n = header
        .0
        .get("lineskip")
        .map_or(Ok(0), |s| s.parse::<usize>())
        .map_err(|e| e.to_string())?;
    let mut left = 1 << 20;
    for _ in 0..n {
        data::line(input, &mut left)?;
    }
    Ok(())
}

fn ascii(
    input: impl Read,
    mut layout: Layout,
    strip: bool,
    cancel: &AtomicBool,
) -> Result<Volume, String> {
    const LIMIT: usize = 16 << 20;
    let mut text = String::new();
    input
        .take(LIMIT as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    if text.len() > LIMIT {
        return Err("Oversized NRRD text data".into());
    }
    let mut values = Vec::new();
    for (i, s) in text.split_ascii_whitespace().enumerate() {
        if i % 4096 == 0 {
            super::check(cancel)?;
        }
        if layout.rgb {
            values.push(s.parse::<u8>().map_err(|e| e.to_string())?);
        } else {
            values.extend(s.parse::<f32>().map_err(|e| e.to_string())?.to_le_bytes());
        }
    }
    if !layout.rgb {
        layout.kind = Kind::F32;
    }
    layout.little = true;
    if layout.bytes()? != values.len() {
        return Err("Wrong number of text samples".into());
    }
    layout.read(values.as_slice(), strip, cancel)
}
