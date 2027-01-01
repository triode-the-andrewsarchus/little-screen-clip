use super::{AtomicBool, File, Ordering, Raster, position};
use ::tiff::{
    decoder::{Decoder, DecodingResult, Limits},
    tags::Tag,
};
use std::io::{BufReader, Read, Seek, SeekFrom};

pub(super) fn native(file: &mut File, edge: usize, cancel: &AtomicBool) -> Result<Raster, String> {
    match decode(BufReader::new(&mut *file), edge, cancel) {
        Ok(r) => Ok(r),
        Err(e) if !cancel.load(Ordering::Relaxed) && super::gdal::available() => {
            file.rewind().map_err(|err| err.to_string())?;
            super::gdal::read(file, "geotiff", edge, cancel)
                .map_err(|extra| format!("{e} · {extra}"))
        }
        Err(e) => Err(e),
    }
}

// For color images the TIFF decoder normally discards unspecified samples,
// expands palettes or inverts WhiteIsZero. Ask for the stored planes instead
// by presenting a BlackIsZero interpretation in the read stream. Retain the
// real tag for presentation. No file contents or offsets are changed on disk.
struct BandReader<R> {
    source: R,
    position: u64,
    byte: Option<u64>,
}

impl<R: Read> Read for BandReader<R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let n = self.source.read(out)?;
        if let Some(byte) = self.byte
            && let Some(i) = byte.checked_sub(self.position)
            && i < n as u64
        {
            out[i as usize] = 1;
        }
        self.position += n as u64;
        Ok(n)
    }
}

impl<R: Seek> Seek for BandReader<R> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.position = self.source.seek(to)?;
        Ok(self.position)
    }
}

pub(super) fn decode(
    input: impl Read + Seek,
    edge: usize,
    cancel: &AtomicBool,
) -> Result<Raster, String> {
    let (input, mode) = raw_bands(input)?;
    let mut limits = Limits::default();
    limits.decoding_buffer_size = 64 << 20;
    limits.intermediate_buffer_size = 64 << 20;
    let input = super::super::VisitBudget {
        bytes: input,
        remaining: 256 << 20,
    };
    let mut d = Decoder::new(input)
        .map_err(|e| e.to_string())?
        .with_limits(limits);
    let (w, h) = d.dimensions().map_err(|e| e.to_string())?;
    let count = d.get_tag_u32(Tag::SamplesPerPixel).unwrap_or(1) as usize;
    let mut r = Raster::new([w, h], count, edge)?;
    let keys = d
        .get_tag_u16_vec(Tag::GeoKeyDirectoryTag)
        .unwrap_or_default();
    r.epsg = epsg(&keys);
    r.coordinates = coordinates(&mut d, key(&keys, 1025) == Some(2));
    r.nodata = d
        .get_tag_ascii_string(Tag::GdalNodata)
        .ok()
        .and_then(|s| s.trim_matches('\0').trim().parse().ok());
    if d.get_tag_u16_vec(Tag::BitsPerSample)
        .is_ok_and(|bits| bits.iter().any(|&b| b < 8))
    {
        return Err("Sub-byte TIFF requires the GDAL reader".into());
    }
    appearance(&mut d, &mut r, mode)?;
    sample(&mut d, &mut r, cancel)?;
    if mode == 6 {
        convert_ycbcr(&mut r)?;
    }
    Ok(r)
}

pub(super) fn epsg(keys: &[u16]) -> Option<u16> {
    key(keys, 3072)
        .or_else(|| key(keys, 2048))
        .filter(|&v| v != 0 && v != 32767)
}

fn key(keys: &[u16], id: u16) -> Option<u16> {
    let n = usize::from(*keys.get(3)?);
    keys.get(4..)?
        .as_chunks::<4>()
        .0
        .iter()
        .take(n)
        .find(|k| k[..3] == [id, 0, 1])
        .map(|k| k[3])
}

fn coordinates<R: Read + Seek>(d: &mut Decoder<R>, point: bool) -> Option<[f64; 6]> {
    let [x, a, b, y, c, e] = if let Ok(m) = d.get_tag_f64_vec(Tag::ModelTransformationTag) {
        let m = m.first_chunk::<16>()?;
        [m[3], m[0], m[1], m[7], m[4], m[5]]
    } else {
        let points = d.get_tag_f64_vec(Tag::ModelTiepointTag).ok()?;
        let &[i, j, _, x, y, _] = points.first_chunk::<6>()?;
        if let Ok(scale) = d.get_tag_f64_vec(Tag::ModelPixelScaleTag) {
            let &[a, e] = scale.first_chunk::<2>()?;
            [x - a * i, a, 0., y + e * j, 0., -e]
        } else {
            fit(&points)?
        }
    };
    // GeoTIFF PixelIsPoint anchors sample centers. Use a corner convention
    // internally so translated GDAL grids and native reads share one map.
    let offset = if point { 0.5 } else { 0. };
    Some([x - offset * (a + b), a, b, y - offset * (c + e), c, e])
}

fn fit(data: &[f64]) -> Option<[f64; 6]> {
    use glam::{DMat2, DVec2};
    let (pairs, tail) = data.as_chunks::<6>();
    if !tail.is_empty() || pairs.len() < 3 {
        return None;
    }
    let p = |v: &[f64; 6]| DVec2::new(v[0], v[1]);
    let q = |v: &[f64; 6]| DVec2::new(v[3], v[4]);
    let (o, x) = (&pairs[0], &pairs[1]);
    let dx = p(x) - p(o);
    let y = pairs
        .iter()
        .skip(2)
        .find(|v| dx.perp_dot(p(v) - p(o)).abs() > 1e-9)?;
    let m =
        DMat2::from_cols(q(x) - q(o), q(y) - q(o)) * DMat2::from_cols(dx, p(y) - p(o)).inverse();
    let origin = q(o) - m * p(o);
    let error = m.x_axis.length().max(m.y_axis.length()) * 1e-3;
    if pairs
        .iter()
        .any(|v| (origin + m * p(v)).distance(q(v)) > error)
    {
        return None;
    }
    Some([
        origin.x, m.x_axis.x, m.y_axis.x, origin.y, m.x_axis.y, m.y_axis.y,
    ])
}

fn appearance<R: Read + Seek>(d: &mut Decoder<R>, r: &mut Raster, mode: u16) -> Result<(), String> {
    if !matches!(mode, 0..=3 | 6) {
        return Err("Unsupported raster color space".into());
    }
    r.color = matches!(mode, 2 | 6) && r.bands.len() >= 3;
    if r.color {
        for (band, name) in r.bands.iter_mut().zip(["Red", "Green", "Blue"]) {
            band.name = name.into()
        }
    }
    if let Ok(extra) = d.get_tag_u16_vec(Tag::ExtraSamples)
        && let Some(i) = extra.iter().position(|v| matches!(v, 1 | 2))
    {
        let index = r
            .bands
            .len()
            .checked_sub(extra.len())
            .ok_or("Invalid extra samples")?
            + i;
        r.alpha = Some(index);
        r.bands[index].name = "Alpha".into();
    }
    if mode == 3 || mode == 0 && d.find_tag(Tag::ColorMap).ok().flatten().is_some() {
        let map = d
            .get_tag_u16_vec(Tag::ColorMap)
            .map_err(|e| e.to_string())?;
        let n = map.len() / 3;
        if n > 65536 || n == 0 {
            return Err("Invalid raster palette".into());
        }
        r.palette = (0..n)
            .map(|i| [map[i], map[i + n], map[i + 2 * n]].map(|v| (v >> 8) as u8))
            .collect();
    }
    Ok(())
}

fn convert_ycbcr(r: &mut Raster) -> Result<(), String> {
    let [y, cb, cr] = r.bands.as_mut_slice() else {
        return Err("Unsupported YCbCr bands".into());
    };
    for ((l, u), v) in y.values.iter_mut().zip(&mut cb.values).zip(&mut cr.values) {
        let (a, b, c) = (*l, *u - 128., *v - 128.);
        let value = |x: f32| x.round().clamp(0., 255.);
        *l = value(a + 1.402 * c);
        *u = value(a - 0.344136 * b - 0.714136 * c);
        *v = value(a + 1.772 * b);
    }
    Ok(())
}

struct Target {
    index: usize,
    start: [u32; 2],
    end: [u32; 2],
    band: usize,
    samples: usize,
}

fn sample<R: Read + Seek>(
    d: &mut Decoder<R>,
    r: &mut Raster,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let (cw, ch) = d.chunk_dimensions();
    let [w, h] = r.size;
    if cw == 0 || ch == 0 {
        return Err("Empty TIFF tile".into());
    }
    let cols = w.div_ceil(cw);
    let rows = h.div_ceil(ch);
    let separate = d.get_tag_u32(Tag::PlanarConfiguration).unwrap_or(1) == 2;
    let planes = if separate { r.bands.len() } else { 1 };
    let samples = r.bands.len() / planes;
    let total = u64::from(cols) * u64::from(rows);
    if total > 131072 / planes as u64 {
        return Err("Too many TIFF chunks for a native preview".into());
    }
    let xs = axis(w, r.preview[0], cw);
    let ys = axis(h, r.preview[1], ch);
    let mut work = 0u64;
    for band in 0..planes {
        for &(row, y0, y1) in &ys {
            for &(col, x0, x1) in &xs {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Preview cancelled".into());
                }
                let index = (band as u32 * cols * rows + row * cols + col) as usize;
                let width = cw.min(w - col * cw);
                let height = ch.min(h - row * ch);
                work = work.saturating_add(
                    (u64::from(width) * u64::from(height)).saturating_mul(samples as u64),
                );
                if work > 192 << 20 {
                    return Err("TIFF preview exceeds the sample budget".into());
                }
                let target = Target {
                    index,
                    start: [x0, y0],
                    end: [x1, y1],
                    band,
                    samples,
                };
                let data = d.read_chunk(index as u32).map_err(|e| e.to_string())?;
                write(r, target, width, [col * cw, row * ch], data)?;
            }
        }
    }
    Ok(())
}

// Associate destination rows or columns with each source strip or tile.
// This also skips strips that contain no requested sample centers.
fn axis(n: u32, out: usize, stride: u32) -> Vec<(u32, u32, u32)> {
    let mut runs = Vec::new();
    let mut start = 0;
    while start < out {
        let chunk = position(start, n, out) / stride;
        let mut end = start + 1;
        while end < out && position(end, n, out) / stride == chunk {
            end += 1
        }
        runs.push((chunk, start as u32, end as u32));
        start = end;
    }
    runs
}

fn write(
    r: &mut Raster,
    t: Target,
    width: u32,
    offset: [u32; 2],
    data: DecodingResult,
) -> Result<(), String> {
    let [w, h] = r.preview;
    let mut copy = |value: &dyn Fn(usize) -> Option<f32>| {
        for y in t.start[1]..t.end[1] {
            let local_y = position(y as usize, r.size[1], h) - offset[1];
            for x in t.start[0]..t.end[0] {
                let local_x = position(x as usize, r.size[0], w) - offset[0];
                let from = (local_y as usize * width as usize + local_x as usize) * t.samples;
                for b in 0..t.samples {
                    r.bands[t.band + b].values[y as usize * w + x as usize] =
                        value(from + b).ok_or_else(|| format!("Short TIFF chunk {}", t.index))?;
                }
            }
        }
        Ok(())
    };
    macro_rules! convert {
        ($($name:ident),*)=>{match data{
            $(DecodingResult::$name(v)=>copy(&|i|v.get(i).map(|s|*s as f32)),)*
            DecodingResult::F16(v)=>copy(&|i|v.get(i).map(|s|s.to_f32())),
        }}
    }
    convert!(U8, U16, U32, U64, I8, I16, I32, I64, F32, F64)
}

fn raw_bands<R: Read + Seek>(mut input: R) -> Result<(BandReader<R>, u16), String> {
    let len = input.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
    let dir = super::probe::directory(len as usize, |out, at| {
        input.seek(SeekFrom::Start(at))?;
        input.read_exact(out)
    })
    .ok_or("Invalid TIFF directory")?;
    input.rewind().map_err(|e| e.to_string())?;
    let byte = dir
        .photo
        .filter(|&(_, v)| matches!(v, 0 | 2 | 3))
        .map(|v| v.0);
    let input = BandReader {
        source: input,
        byte,
        position: 0,
    };
    let mode = dir.photo.map(|v| v.1).unwrap_or(1);
    Ok((input, mode))
}
