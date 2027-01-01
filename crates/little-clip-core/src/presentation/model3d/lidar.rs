//! Seek to representative runs of points instead of materializing an entire
//! survey. Subtract a local origin before converting coordinates to f32.
use super::{
    Mark, Vec3,
    import::{Geometry, coordinate},
};
mod colmap;
mod scans;
mod stats;
pub(super) use stats::describe;
pub use stats::{SurveyStats, survey_stats};
#[cfg(test)]
mod tests;
pub(super) use colmap::reconstruction;
pub use colmap::{colmap_input, is_colmap, recognize_colmap};
use glam::DVec3;
use laz::{LasZipDecompressor, LazVlr};
pub(super) use scans::{counts as scan_counts, scans};
use std::{
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub fn is_survey(path: &Path) -> bool {
    is_colmap(path)
        || path.extension().is_some_and(|s| {
            ["las", "laz", "e57"]
                .iter()
                .any(|ext| s.eq_ignore_ascii_case(ext))
        })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CloudColor {
    #[default]
    Source,
    Elevation,
    Intensity,
    Classification,
}

#[derive(Clone, Copy, Debug)]
struct Attribute {
    intensity: u16,
    class: u8,
    rgb: Option<[u16; 3]>,
}

/// One E57 scan or COLMAP image projection, in file order.
#[derive(Clone, Debug)]
pub struct Station {
    pub label: String,
    pub info: String,
    /// Geometry belonging to this station. For cameras this covers the frustum
    /// edges alone, leaving the reconstructed points visible for context.
    pub marks: std::ops::Range<usize>,
    pub has_rgb: bool,
    pub has_intensity: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Cloud {
    pub stations: Vec<Station>,
    pub has_intensity: bool,
    pub has_classification: bool,
    pub cameras: bool,
    partial: bool,
    pub count: u64,
    pub has_rgb: bool,
    attributes: Vec<Attribute>,
    z: [f32; 2],
    intensity: u16,
    rgb_shift: u8,
}

impl Cloud {
    /// Only offer channels shared by every visible scan.
    pub fn channels(&self, station: Option<usize>) -> (bool, bool) {
        if self.cameras || self.stations.is_empty() {
            return (self.has_rgb, self.has_intensity);
        }
        if let Some(scan) = station.and_then(|i| self.stations.get(i)) {
            return (scan.has_rgb, scan.has_intensity);
        }
        (
            self.stations.iter().all(|s| s.has_rgb),
            self.stations.iter().all(|s| s.has_intensity),
        )
    }

    pub fn sample_count(&self) -> usize {
        self.attributes.len()
    }
    pub(super) fn summary(&self) -> String {
        let n = self.sample_count();
        if self.cameras && n == 0 {
            return format!("{} camera views", self.stations.len());
        }
        if self.partial {
            return format!("{n} sampled points");
        }
        format!("{n} of {} points", self.count)
    }
    pub(super) fn retained_bytes(&self) -> usize {
        self.attributes.capacity() * size_of::<Attribute>()
            + self.stations.capacity() * size_of::<Station>()
            + self
                .stations
                .iter()
                .map(|s| s.label.capacity() + s.info.capacity())
                .sum::<usize>()
    }
    /// Source colors fall back to a height ramp for surveys without RGB.
    pub fn color(&self, mode: CloudColor, index: usize, z: f32) -> [u8; 3] {
        let Some(attr) = self.attributes.get(index) else {
            return [150; 3];
        };
        match mode {
            CloudColor::Source if let Some(rgb) = attr.rgb => {
                rgb.map(|v| (v >> self.rgb_shift) as u8)
            }
            CloudColor::Classification => match attr.class {
                0 | 1 => [172, 181, 195],
                2 => [195, 137, 75],
                3..=5 => [84, 214 - 25 * (attr.class - 3), 92],
                6 => [242, 109, 97],
                7 | 18 => [232, 111, 245],
                9 => [79, 168, 253],
                11 => [197, 203, 217],
                class => [class.wrapping_mul(47), class.wrapping_mul(89), 188],
            },
            CloudColor::Intensity => {
                [(255. * f32::from(attr.intensity) / f32::from(self.intensity.max(1))) as u8; 3]
            }
            _ => {
                let t = (z - self.z[0]) / (self.z[1] - self.z[0]).max(1e-6);
                [
                    (55. + 195. * t) as u8,
                    (206. - 195. * (t - 0.52).abs()) as u8,
                    (233. - 161. * t) as u8,
                ]
            }
        }
    }
}

type Result<T> = std::result::Result<T, String>;
fn err(e: impl ToString) -> String {
    e.to_string()
}

fn field<const N: usize>(bytes: &[u8], offset: usize) -> [u8; N] {
    // All offsets below are within the fixed minimum record sizes checked on entry.
    bytes[offset..offset + N]
        .try_into()
        .expect("validated fixed field")
}

// Inline geographic and projected EPSG keys in a GeoTIFF key directory.
fn geokeys(data: &[u8]) -> Option<String> {
    let mut code = None;
    for key in data.as_chunks::<8>().0.iter().skip(1) {
        let [id, offset, count, value] = [0, 2, 4, 6].map(|i| u16::from_le_bytes(field(key, i)));
        if offset != 0 || count != 1 || matches!(value, 0 | 32767) {
            continue;
        }
        if matches!(id, 2048 | 3072) {
            code = Some(format!("EPSG:{value}"));
            if id == 3072 {
                break;
            }
        }
    }
    code
}

struct Header {
    start: u64,
    len: usize,
    count: u64,
    format: usize,
    scale: [f64; 3],
    offset: [f64; 3],
    compression: Option<LazVlr>,
    bounds: [[f64; 2]; 3],
    returns: Vec<u64>,
    crs: Option<String>,
}
const LENGTHS: [usize; 11] = [20, 28, 26, 34, 57, 63, 30, 36, 38, 59, 67];

impl Header {
    fn parse(reader: &mut (impl Read + Seek)) -> Result<Self> {
        let (mut h, header_len, vlrs, compressed) = Self::fixed(reader)?;
        reader.seek(SeekFrom::Start(header_len)).map_err(err)?;
        h.metadata(reader, vlrs, compressed)?;
        reader.seek(SeekFrom::Start(h.start)).map_err(err)?;
        Ok(h)
    }

    fn fixed(reader: &mut (impl Read + Seek)) -> Result<(Self, u64, u32, bool)> {
        reader.rewind().map_err(err)?;
        let mut bytes = [0; 227];
        reader.read_exact(&mut bytes).map_err(err)?;
        let header_len = u64::from(u16::from_le_bytes(field(&bytes, 94)));
        let start = u64::from(u32::from_le_bytes(field(&bytes, 96)));
        let vlrs = u32::from_le_bytes(field(&bytes, 100));
        let format = usize::from(bytes[104] & 0x3f);
        let len = usize::from(u16::from_le_bytes(field(&bytes, 105)));

        let scale = [131, 139, 147].map(|o| f64::from_le_bytes(field(&bytes, o)));
        let offset = [155, 163, 171].map(|o| f64::from_le_bytes(field(&bytes, o)));
        Self::validate_header(&bytes, header_len, start, vlrs)?;
        let (count, returns) = Self::counts(reader, &bytes, header_len)?;
        let bounds =
            [179, 195, 211].map(|o| [o + 8, o].map(|at| f64::from_le_bytes(field(&bytes, at))));
        let h = Self {
            start,
            len,
            count,
            format,
            scale,
            offset,
            compression: None,
            bounds,
            returns,
            crs: None,
        };
        h.validate()?;
        Ok((h, header_len, vlrs, bytes[104] & 0x80 != 0))
    }

    fn validate_header(bytes: &[u8], header_len: u64, start: u64, vlrs: u32) -> Result<()> {
        if header_len < 227 || header_len > start || vlrs > 4096 || start > 64 << 20 {
            return Err("Invalid or excessive LAS header".into());
        }
        if &bytes[..4] != b"LASF" {
            return Err("Missing LAS header".into());
        }
        if bytes[24] != 1 || bytes[25] > 4 {
            return Err("Expected LAS 1.0 through 1.4".into());
        }
        Ok(())
    }

    fn counts(
        reader: &mut (impl Read + Seek),
        header: &[u8],
        header_len: u64,
    ) -> Result<(u64, Vec<u64>)> {
        if header[25] == 4 {
            if header_len < 375 {
                return Err("Short LAS 1.4 header".into());
            }
            reader.seek(SeekFrom::Start(247)).map_err(err)?;
            let mut data = [0; 128];
            reader.read_exact(&mut data).map_err(err)?;
            let count = u64::from_le_bytes(field(&data, 0));
            if count > 0 {
                return Ok((
                    count,
                    (1..=15)
                        .map(|i| u64::from_le_bytes(field(&data, i * 8)))
                        .collect(),
                ));
            }
        }
        let value = |i| u64::from(u32::from_le_bytes(field(header, i)));
        Ok((value(107), (0..5).map(|i| value(111 + 4 * i)).collect()))
    }

    fn validate(&self) -> Result<()> {
        let base = *LENGTHS.get(self.format).ok_or("Unknown LAS point format")?;
        if self.len < base || self.len > 512 || self.count == 0 || self.count > 10_000_000_000_000 {
            return Err("Unsupported LAS record size or count".into());
        }
        if self.scale.iter().any(|n| !n.is_finite() || *n == 0.)
            || self.offset.iter().any(|n| !n.is_finite())
        {
            return Err("Invalid survey transform".into());
        }
        Ok(())
    }

    fn metadata(
        &mut self,
        reader: &mut (impl Read + Seek),
        vlrs: u32,
        compressed: bool,
    ) -> Result<()> {
        for _ in 0..vlrs {
            self.record(reader, compressed)?;
        }
        if compressed {
            if self.compression.is_none() {
                return Err("Missing LASzip metadata".into());
            }
            self.check_chunks(reader)?;
        } else if reader
            .seek(SeekFrom::End(0))
            .map_err(err)?
            .saturating_sub(self.start)
            / (self.len as u64)
            < self.count
        {
            return Err("Truncated LAS point data".into());
        }
        Ok(())
    }

    fn record(&mut self, reader: &mut (impl Read + Seek), compressed: bool) -> Result<()> {
        let mut header = [0; 54];
        reader.read_exact(&mut header).map_err(err)?;
        let len = usize::from(u16::from_le_bytes(field(&header, 20)));
        if reader.stream_position().map_err(err)? + len as u64 > self.start {
            return Err("Invalid LAS metadata extent".into());
        }
        let id = u16::from_le_bytes(field(&header, 18));
        let user = &header[2..18];
        let zip =
            compressed && id == LazVlr::RECORD_ID && user.starts_with(LazVlr::USER_ID.as_bytes());
        let projection = matches!(id, 2112 | 34735) && user.starts_with(b"LASF_Projection");
        if !zip && !projection {
            reader.seek(SeekFrom::Current(len as i64)).map_err(err)?;
            return Ok(());
        }
        let mut data = vec![0; len];
        reader.read_exact(&mut data).map_err(err)?;
        if zip {
            self.compression = Some(self.check_zip(&data)?);
        } else if id == 2112 {
            self.crs = Some(
                String::from_utf8_lossy(&data)
                    .trim_end_matches(char::from(0))
                    .to_owned(),
            );
        } else if self.crs.is_none() {
            self.crs = geokeys(&data);
        }
        Ok(())
    }

    // The LAZ table compresses long runs of equal chunk lengths very
    // efficiently. Cap decoded entries independently of encoded byte count.
    fn check_chunks(&self, reader: &mut (impl Read + Seek)) -> Result<()> {
        let mut b = [0; 8];
        reader.seek(SeekFrom::Start(self.start)).map_err(err)?;
        reader.read_exact(&mut b).map_err(err)?;
        if i64::from_le_bytes(b) <= self.start as i64 {
            reader.seek(SeekFrom::End(-8)).map_err(err)?;
            reader.read_exact(&mut b).map_err(err)?;
        }
        let at = i64::from_le_bytes(b);
        if at <= self.start as i64 {
            return Err("Missing LAZ chunk table".into());
        }
        reader.seek(SeekFrom::Start(at as u64)).map_err(err)?;
        reader.read_exact(&mut b).map_err(err)?;
        let n = u32::from_le_bytes(field(&b, 4));
        if !(1..=1_000_000).contains(&n) {
            return Err("Invalid or excessive LAZ chunk count".into());
        }
        Ok(())
    }

    fn check_zip(&self, bytes: &[u8]) -> Result<LazVlr> {
        let vlr = LazVlr::from_buffer(bytes).map_err(err)?;
        if !matches!(u16::from_le_bytes(field(bytes, 0)), 2 | 3) {
            return Err("Expected chunked LAZ data".into());
        }
        let standard = laz::LazItemRecordBuilder::default_for_point_format_id(
            self.format as u8,
            (self.len - LENGTHS[self.format]) as u16,
        )
        .map_err(err)?;
        let valid = vlr.items().iter().zip(&standard).all(|(item, expected)| {
            item.item_type() == expected.item_type() && item.size() == expected.size()
        });
        if !valid || standard.len() != vlr.items().len() || vlr.items_size() != self.len as u64 {
            return Err("Invalid LASzip record layout".into());
        }
        Ok(vlr)
    }
}

// Protect layered LAZ readers from expanding an untrusted layer length by
// bounding bytes actually delivered to the decoder, including after seeking.
struct Limited<'a, R> {
    source: R,
    remaining: usize,
    token: &'a AtomicBool,
}
impl<R: Read> Read for Limited<'_, R> {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        if self.token.load(Ordering::Relaxed) || self.remaining == 0 {
            return Err(io::Error::other("LiDAR preview budget or cancellation"));
        }
        let len = data.len().min(self.remaining);
        let n = self.source.read(&mut data[..len])?;
        self.remaining -= n;
        Ok(n)
    }
}
impl<R: Seek> Seek for Limited<'_, R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.source.seek(pos)
    }
}

pub(super) fn read(
    src: impl Read + Seek + Send + Sync,
    preview: bool,
    token: &AtomicBool,
) -> Result<Geometry> {
    let mut samples = Samples::with_budget(preview);
    let header = visit(src, preview, token, |h, b| samples.add(h, b))?;
    samples.cloud.count = header.count;
    samples.cloud.has_intensity = true;
    samples.cloud.has_classification = true;
    samples.finish(header)
}

fn visit(
    src: impl Read + Seek + Send + Sync,
    preview: bool,
    token: &AtomicBool,
    consume: impl FnMut(&Header, &[u8]) -> Result<()>,
) -> Result<Header> {
    let mut reader = BufReader::new(Limited {
        source: src,
        remaining: if preview { 32 << 20 } else { 96 << 20 },
        token,
    });
    let mut header = Header::parse(&mut reader)?;
    let mut samples = Windows {
        cap: sample_limit(preview).min((20 << 20) / header.len),
        epoch: crate::memory::pressure_epoch(),
        consume,
    };
    if let Some(vlr) = header.compression.take() {
        let chunk = vlr.chunk_size();
        let mut decoder = LasZipDecompressor::new(&mut reader, vlr).map_err(err)?;
        // Fixed-size LAZ chunks allow direct seeks without decompressing
        // unknown numbers of preceding records inside a chunk.
        let alignment = match chunk {
            0 => return Err("Invalid LAZ chunk size".into()),
            u32::MAX => header.count,
            n => u64::from(n),
        };
        let limit = if preview { 8 } else { 32 };
        samples.stream(&header, token, limit, alignment, |window, data| {
            if let Some(at) = window {
                decoder.seek(at).map_err(err)?;
            }
            decoder.decompress_one(data).map_err(err)
        })?;
    } else {
        samples.stream(&header, token, 1024, 1, |window, data| {
            if let Some(at) = window {
                reader
                    .seek(SeekFrom::Start(header.start + at * header.len as u64))
                    .map_err(err)?;
            }
            reader.read_exact(data).map_err(err)
        })?;
    }
    Ok(header)
}

// Partition whole chunks before assigning record quotas. Reserve the last
// partial chunk when most records fit, so the tail survives small reductions.
fn sample_windows(
    count: u64,
    budget: u64,
    limit: u64,
    chunk: u64,
) -> impl Iterator<Item = std::ops::Range<u64>> {
    let chunks = count.div_ceil(chunk);
    let windows = if count == budget {
        1
    } else {
        chunks.min(limit).min(budget)
    };
    let mut remaining = budget;
    (0..windows).map(move |i| {
        let start = i * chunks / windows * chunk;
        let end = ((i + 1) * chunks / windows * chunk).min(count);
        let runs = windows - i;
        let quota = if runs > 1 && budget > count / 2 && chunks == windows {
            let tail = count - (chunks - 1) * chunk;
            (remaining - tail) / (runs - 1)
        } else {
            remaining / runs
        };
        let take = quota
            .max(remaining.saturating_sub(count - end))
            .min(end - start);
        remaining -= take;
        start..start + take
    })
}

struct Samples {
    geometry: Geometry,
    cloud: Cloud,
    origin: Option<DVec3>,
    gps: Option<[f64; 2]>,
    cap: usize,
    epoch: usize,
}
fn sample_limit(preview: bool) -> usize {
    let available = crate::memory::cache_headroom().unwrap_or_default();
    if available < 512 << 20 {
        12_000
    } else if preview || available < 2 << 30 {
        32_000
    } else {
        240_000
    }
}
impl Samples {
    fn with_budget(preview: bool) -> Self {
        let cap = sample_limit(preview);
        Self {
            geometry: Geometry::default(),
            cloud: Cloud {
                z: [f32::INFINITY, f32::NEG_INFINITY],
                ..Default::default()
            },
            origin: None,
            gps: None,
            cap,
            epoch: crate::memory::pressure_epoch(),
        }
    }
}
struct Windows<F> {
    cap: usize,
    epoch: usize,
    consume: F,
}
impl<F: FnMut(&Header, &[u8]) -> Result<()>> Windows<F> {
    fn stream(
        &mut self,
        h: &Header,
        token: &AtomicBool,
        windows: u64,
        alignment: u64,
        mut next: impl FnMut(Option<u64>, &mut [u8]) -> Result<()>,
    ) -> Result<()> {
        let budget = (self.cap as u64).min(h.count);
        let mut record = vec![0; h.len];
        let mut visited = 0;
        for window in sample_windows(h.count, budget, windows, alignment) {
            let start = window.start;
            let n = window.end - start;
            for i in 0..n {
                if token.load(Ordering::Relaxed) {
                    return Err("LiDAR read cancelled".into());
                }
                if self.epoch != crate::memory::pressure_epoch() && visited >= 12_000 {
                    return Ok(());
                }
                next((i == 0 && start > 0).then_some(start), &mut record)?;
                (self.consume)(h, &record)?;
                visited += 1;
            }
        }
        Ok(())
    }
}
impl Samples {
    fn add(&mut self, h: &Header, bytes: &[u8]) -> Result<()> {
        let point = [0, 4, 8].map(|o| i32::from_le_bytes(field(bytes, o)));
        let point = DVec3::from_array(point.map(f64::from));
        let p = self.local(point) * DVec3::from_array(h.scale);
        if let Some(t) = h.time(bytes) {
            let [lo, hi] = self.gps.unwrap_or([t, t]);
            self.gps = Some([lo.min(t), hi.max(t)]);
        }
        let rgb = match h.format {
            2 => Some(20),
            3 | 5 => Some(28),
            7 | 8 | 10 => Some(30),
            _ => None,
        }
        .map(|index| [0, 2, 4].map(|i| u16::from_le_bytes(field(bytes, index + i))));
        let attr = Attribute {
            intensity: u16::from_le_bytes(field(bytes, 12)),
            class: h.class(bytes),
            rgb,
        };
        self.push_point(p, attr)
    }

    fn local(&mut self, point: DVec3) -> DVec3 {
        point - *self.origin.get_or_insert(point)
    }
    fn push_point(&mut self, p: DVec3, attr: Attribute) -> Result<()> {
        let [x, y, z] = p.as_vec3().to_array();
        let p = Vec3::new(coordinate(x)?, coordinate(y)?, coordinate(z)?);
        let cloud = &mut self.cloud;
        let rgb = attr.rgb;
        cloud.intensity = cloud.intensity.max(attr.intensity);
        cloud.has_rgb |= rgb.is_some();
        if rgb.is_some_and(|channels| channels.into_iter().any(|c| c > 255)) {
            cloud.rgb_shift = 8
        }
        cloud.z = [cloud.z[0].min(p.z), cloud.z[1].max(p.z)];
        cloud.attributes.push(attr);
        self.geometry.details.marks.push(Mark {
            start: p,
            end: None,
            color: None,
        });
        Ok(())
    }

    fn finish(mut self, h: Header) -> Result<Geometry> {
        let origin = self.origin.ok_or("Empty point cloud")?;
        let [x, y, z] = [0, 1, 2].map(|i| origin[i] * h.scale[i] + h.offset[i]);
        let details = &mut self.geometry.details;
        details.add(
            "Survey",
            format!("{} points · LAS record format {}", h.count, h.format),
        );
        details.add("Local origin", format!("{x:.3}, {y:.3}, {z:.3}"));
        details.add(
            "Sample",
            format!(
                "{} points · {}",
                details.marks.len(),
                if self.cloud.has_rgb {
                    "RGB"
                } else {
                    "Elevation"
                }
            ),
        );
        if let Some(crs) = h.crs {
            details.add("Reference system", crs);
        }
        for (name, [lo, hi]) in ["X range", "Y range", "Z range"].into_iter().zip(h.bounds) {
            details.add(name, format!("{lo:.3} to {hi:.3}"));
        }
        let counts = h
            .returns
            .iter()
            .enumerate()
            .filter(|(_, n)| **n > 0)
            .map(|(i, n)| format!("{} → {n}", i + 1))
            .collect::<Vec<_>>()
            .join(" · ");
        details.add("Returns", counts);
        if let Some([lo, hi]) = self.gps {
            details.add("GPS time (sample)", format!("{lo:.6} to {hi:.6}"));
        }
        Ok(self.complete())
    }

    fn complete(mut self) -> Geometry {
        let details = &mut self.geometry.details;
        for (i, mark) in details
            .marks
            .iter_mut()
            .take(self.cloud.sample_count())
            .enumerate()
        {
            mark.color = Some(self.cloud.color(CloudColor::Source, i, mark.start.z));
        }
        details.cloud = Some(Box::new(self.cloud));
        self.geometry
    }
}
