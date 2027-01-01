//! Scientific datasets and forecast fields. A request reads a single strided
//! plane of the last two axes, retaining the original handle across selections.
pub(super) mod atlas;
mod directory;
mod native;
pub(super) use native::Kind;
#[cfg(test)]
mod tests;

use super::{AtomicBool, File, FileSource, Inspection, Ordering, Report, Visual, sandbox};
use little_clip_core::kernel_interface::DocumentResources;
use serde::Deserialize;
use std::sync::{Arc, atomic::AtomicU64};

const EDGE: usize = 192;

#[derive(Deserialize, PartialEq, Eq, Debug)]
pub struct Weather {
    pub time: String,
    pub level: String,
    pub variable: String,
}

#[derive(Deserialize, Default)]
pub struct Dataset {
    pub name: String,
    pub shape: Vec<usize>,
    pub axes: Vec<String>,
    pub dtype: String,
    pub units: String,
    #[serde(default)]
    pub compression: String,
    #[serde(default)]
    pub coverage: std::collections::BTreeMap<String, String>,
    pub weather: Option<Weather>,
    pub numeric: bool,
    #[serde(skip)]
    string_bytes: Option<u64>,
    detail: String,
}

/// Coverage attributes are a fixed allowlist. Never turn a free-form
/// description into an instruction to read coordinates or time samples.
pub const COVERAGE_KEYS: [&str; 6] = [
    "time_coverage_start",
    "time_coverage_end",
    "geospatial_lat_min",
    "geospatial_lat_max",
    "geospatial_lon_min",
    "geospatial_lon_max",
];

pub fn coverage(attrs: &serde_json::Value) -> std::collections::BTreeMap<String, String> {
    COVERAGE_KEYS
        .iter()
        .filter_map(|&key| {
            let value = match &attrs[key] {
                serde_json::Value::Number(n) => n.to_string(),
                serde_json::Value::String(s) if s.len() <= 256 => s.clone(),
                _ => return None,
            };
            Some((key.into(), value))
        })
        .collect()
}

impl Dataset {
    /// Logical, uncompressed element bytes. Excludes container and allocator
    /// overhead. Variable-width and structured elements have no safe estimate.
    pub fn payload_bytes(&self) -> Option<u64> {
        let (name, parts) = self
            .dtype
            .strip_prefix("complex ")
            .map_or((self.dtype.as_str(), 1), |ty| (ty, 2));
        let width = match name {
            "double" | "complex64" => 8,
            "single" => 4,
            "logical" | "bool" => 1,
            "float16" => 2,
            "char" => self.string_bytes?,
            "complex128" => 16,
            _ => native::TYPES
                .into_iter()
                .find(|(_, _, ty)| name == *ty)?
                .0
                .size() as u64,
        };
        self.shape
            .iter()
            .try_fold(width * parts, |size, &n| size.checked_mul(n as u64))
    }
    pub fn dimensions(&self) -> String {
        if self.shape.is_empty() {
            return "scalar".into();
        }
        self.shape
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(" × ")
    }
    pub fn slice_axes(&self) -> &[usize] {
        &self.shape[..self.shape.len().saturating_sub(2)]
    }
    pub fn sample_stride(&self, axis: usize) -> usize {
        self.shape[axis].div_ceil(EDGE)
    }
    pub fn axis_name(&self, axis: usize) -> String {
        self.axes
            .get(axis)
            .cloned()
            .unwrap_or_else(|| format!("dim {axis}"))
    }
    fn heap_bytes(&self) -> usize {
        let weather = self.weather.as_ref().map_or(0, |w| {
            w.time.capacity() + w.level.capacity() + w.variable.capacity()
        });
        self.shape.capacity() * size_of::<usize>()
            + self.axes.capacity() * size_of::<String>()
            + self.axes.iter().map(String::capacity).sum::<usize>()
            + self.name.capacity()
            + self.dtype.capacity()
            + self.units.capacity()
            + weather
    }
}

#[derive(Deserialize, Default)]
pub struct Plane {
    #[serde(default)]
    pub magnitude: bool,
    pub width: usize,
    pub height: usize,
    pub values: Vec<Option<f64>>,
    #[serde(default)]
    pub lat: Vec<Option<f64>>,
    #[serde(default)]
    pub lon: Vec<Option<f64>>,
    #[serde(skip)]
    pub limits: Option<[f64; 2]>,
    #[serde(skip)]
    pub histogram: [usize; 32],
    #[serde(skip)]
    pub rgba: Vec<u8>,
    #[serde(skip)]
    pub borders: Vec<[[f32; 2]; 2]>,
}

impl Plane {
    fn prepare(&mut self) -> Result<(), String> {
        let n = self.values.len();
        if !(1..=EDGE).contains(&self.width)
            || !(1..=EDGE).contains(&self.height)
            || n != self.width * self.height
            || self.lat.len() != self.lon.len()
            || !self.lat.is_empty() && self.lat.len() != n
        {
            return Err("Invalid scientific sample dimensions".into());
        }
        self.borders = atlas::outlines(self);
        self.limits = self.values.iter().flatten().fold(None, |range, v| {
            Some(match range {
                None => [*v, *v],
                Some([lo, hi]) => [lo.min(*v), hi.max(*v)],
            })
        });
        self.rgba = Vec::with_capacity(n * 4);
        self.histogram.fill(0);
        for value in &self.values {
            let pixel = if let Some(v) = value {
                let t = self.normalized(*v);
                self.histogram[((t * 32.) as usize).min(31)] += 1;
                color(t)
            } else {
                [0; 4]
            };
            self.rgba.extend_from_slice(&pixel);
        }
        Ok(())
    }

    pub fn normalized(&self, v: f64) -> f32 {
        let Some([lo, hi]) = self.limits else {
            return 0.5;
        };
        if hi == lo {
            return 0.5;
        }
        let scale = hi.abs().max(lo.abs());
        ((v / scale - lo / scale) / (hi / scale - lo / scale)).clamp(0., 1.) as f32
    }

    fn heap_bytes(&self) -> usize {
        self.borders.capacity() * size_of::<[[f32; 2]; 2]>()
            + self.rgba.capacity()
            + (self.values.capacity() + self.lat.capacity() + self.lon.capacity())
                * size_of::<Option<f64>>()
    }
}

/// A common low-to-high scale for the strip, Canvas and full reader.
pub fn color(t: f32) -> [u8; 4] {
    const STOPS: [[u8; 3]; 5] = [
        [55, 21, 95],
        [55, 86, 145],
        [33, 145, 140],
        [99, 201, 90],
        [253, 231, 37],
    ];
    let x = t.clamp(0., 1.) * 4.;
    let i = (x as usize).min(3);
    let mut rgb = [255; 4];
    for (k, value) in rgb[..3].iter_mut().enumerate() {
        let (a, b) = (f32::from(STOPS[i][k]), f32::from(STOPS[i + 1][k]));
        *value = (a + (b - a) * (x - i as f32)).round() as u8;
    }
    rgb
}

pub struct Arrays {
    pub generation: u64,
    pub datasets: Vec<Dataset>,
    pub first: Option<Plane>,
    pub error: Option<String>,
    /// Only interactive readers need to keep the original file pinned.
    pub reader: Option<Arc<Reader>>,
}

impl Arrays {
    pub fn heap_bytes(&self) -> usize {
        size_of::<Self>()
            + self.datasets.capacity() * size_of::<Dataset>()
            + self.datasets.iter().map(Dataset::heap_bytes).sum::<usize>()
            + self.first.as_ref().map_or(0, Plane::heap_bytes)
            + self.error.as_ref().map_or(0, String::capacity)
            + self.reader.as_ref().map_or(0, |reader| {
                size_of::<Reader>()
                    + reader.ext.capacity()
                    + reader
                        .store
                        .as_ref()
                        .map_or(0, directory::Store::heap_bytes)
            })
    }
}

pub struct Reader {
    source: FileSource,
    file: File,
    ext: String,
    store: Option<directory::Store>,
}

#[derive(Deserialize, Default)]
struct Packet {
    title: String,
    info: String,
    items: Vec<Dataset>,
    limited: bool,
    plane: Option<Plane>,
    error: Option<String>,
    plan: Option<directory::Plan>,
}

impl Packet {
    fn validate(&mut self) -> Result<(), String> {
        if self.items.len() > 512
            || self
                .items
                .iter()
                .any(|d| d.shape.len() > 32 || (d.numeric && d.shape.contains(&0)))
        {
            return Err("Invalid scientific dataset list".into());
        }
        if let Some(plane) = &mut self.plane {
            plane.prepare()?;
        }
        Ok(())
    }
}

impl Reader {
    fn open(file: &File, ext: &str, store: Option<directory::Store>) -> Result<Self, String> {
        Ok(Self {
            source: FileSource::capture_file(file)?,
            file: file.try_clone().map_err(|e| e.to_string())?,
            ext: ext.into(),
            store,
        })
    }
    fn run(
        &self,
        selection: Option<(usize, &[usize])>,
        token: &AtomicBool,
    ) -> Result<Packet, String> {
        let (row, fixed) = selection.unwrap_or_default();
        if row >= 512 || fixed.len() > 30 || token.load(Ordering::Relaxed) {
            return Err("Invalid or cancelled slice request".into());
        }
        self.source.check_file(&self.file)?;
        let decode = |file: &File, mode: &str| -> Result<Packet, String> {
            // A directory store snapshots only its index first. Catalog mode
            // never returns a chunk plan, so no array payloads are requested.
            let mode = if selection.is_none() { "catalog" } else { mode };
            if matches!(self.ext.as_str(), "npy" | "npz") {
                return native::numpy::read(file, &self.ext, selection, token);
            }
            if let Some(packet) = native::read(file, &self.ext, row, fixed, mode, token) {
                return Ok(packet);
            }
            sandboxed(file, &self.ext, row, fixed, mode, token)
        };
        let mut packet = if let Some(store) = &self.store {
            store.decode(token, decode)?
        } else {
            decode(&self.file, "read")?
        };
        self.source.check_file(&self.file)?;
        if token.load(Ordering::Relaxed) {
            return Err("Cancelled slice".into());
        }
        packet.validate()?;
        Ok(packet)
    }

    pub fn request(
        &self,
        row: usize,
        fixed: &[usize],
        token: &AtomicBool,
    ) -> Result<Plane, String> {
        let packet = self.run(Some((row, fixed)), token)?;
        packet.plane.ok_or_else(|| {
            packet
                .error
                .unwrap_or_else(|| "No numeric samples for this field".into())
        })
    }
}

fn sandboxed(
    file: &File,
    ext: &str,
    row: usize,
    fixed: &[usize],
    mode: &str,
    token: &AtomicBool,
) -> Result<Packet, String> {
    if token.load(Ordering::Relaxed) {
        return Err("Cancelled slice".into());
    }
    let args = [
        ext.to_owned(),
        row.to_string(),
        serde_json::to_string(fixed).map_err(|e| e.to_string())?,
        mode.to_string(),
        EDGE.to_string(),
    ];
    let native = if matches!(mode, "read" | "catalog") && is_hdf5(file, ext) {
        sandbox::Worker::Table.read(file, &args, token)?
    } else {
        None
    };
    let data = match native {
        Some(data) => data,
        None => sandbox::run(file, include_str!("arrays/read.py"), &args, false, token)?,
    };
    serde_json::from_slice(&data).map_err(|e| format!("Invalid scientific preview: {e}"))
}

fn is_hdf5(file: &File, ext: &str) -> bool {
    use std::os::unix::fs::FileExt;
    let mut magic = [0; 8];
    matches!(ext, "hdf" | "h5" | "hdf5" | "nc" | "nc4" | "mat")
        && file.metadata().is_ok_and(|meta| meta.len() <= 16 << 20)
        && file.read_exact_at(&mut magic, 0).is_ok()
        && (magic == *b"\x89HDF\r\n\x1a\n" || (ext == "mat" && magic == *b"MATLAB 7"))
}

/// Reads the viewer's dataset order and metadata without asking for samples.
/// A directory store must supply its own pinned root and root marker.
pub fn catalog(
    file: &File,
    ext: &str,
    root: Option<&DocumentResources>,
    token: &AtomicBool,
) -> Result<(Vec<Dataset>, bool), String> {
    let store = root
        .map(|dir| directory::Store::open(file, dir, token))
        .transpose()?;
    let packet = Reader::open(file, ext, store)?.run(None, token)?;
    Ok((packet.items, packet.limited))
}

// A copied metadata file does not authorize reads from its parent directory.
// Show only what is stored in this one JSON file.
pub(super) fn zarr_metadata(file: &mut File, name: &str) -> Option<Inspection> {
    let (bytes, _) = little_clip_core::file_source::read_held_snapshot(file, 256 << 10).ok()?;
    let metadata: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let node = match (name, metadata["zarr_format"].as_u64()?) {
        (".zarray", 2) => "array",
        (".zgroup", 2) => "group",
        ("zarr.json", 3) => metadata["node_type"].as_str()?,
        _ => return None,
    };
    let version = metadata["zarr_format"].as_u64()?;
    let mut report = Report::new(format!("Zarr v{version} {node}"));
    report.summary = "Metadata only".into();
    match node {
        "array" => {
            let shape = dimensions(&metadata["shape"])?;
            let (dtype, chunks) = if version == 2 {
                (&metadata["dtype"], &metadata["chunks"])
            } else {
                (
                    &metadata["data_type"],
                    &metadata["chunk_grid"]["configuration"]["chunk_shape"],
                )
            };
            if !dtype.is_string() && !dtype.is_array() {
                return None;
            }
            let dtype = dtype.as_str().unwrap_or("Structured type");
            report.row("Shape", shape, "");
            report.row("Type", dtype, "");
            if let Some(chunks) = dimensions(chunks) {
                report.row("Chunk shape", chunks, "");
            }
        }
        "group" => (),
        _ => return None,
    }
    Some(Inspection {
        report,
        image: None,
    })
}

fn dimensions(value: &serde_json::Value) -> Option<String> {
    let axes = value.as_array()?;
    if axes.is_empty() {
        return Some("Scalar".into());
    }
    if axes.len() > 32 {
        return None;
    }
    let axes = axes
        .iter()
        .map(|axis| axis.as_u64().map(|n| n.to_string()))
        .collect::<Option<Vec<_>>>()?;
    Some(axes.join(" × "))
}

pub(super) fn read(file: &File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    inspect(file, ext, None, cancel)
}

pub(super) fn read_directory(
    file: &File,
    dir: &DocumentResources,
    cancel: &AtomicBool,
) -> Result<Inspection, String> {
    let store = directory::Store::open(file, dir, cancel)?;
    inspect(file, "zarr", Some(store), cancel)
}

fn inspect(
    file: &File,
    ext: &str,
    store: Option<directory::Store>,
    cancel: &AtomicBool,
) -> Result<Inspection, String> {
    let reader = Reader::open(file, ext, store)?;
    let mut packet = reader.run(Some((0, &[])), cancel)?;
    let mut report = Report::new(packet.title);
    report.limited = packet.limited;
    let count = packet.items.len();
    report.summary = format!("{count} dataset{}", if count == 1 { "" } else { "s" });
    if let Some(d) = packet.items.first() {
        report.summary += &format!(
            "  ·  First field  {}  ·  {}  {}",
            d.name,
            d.dimensions(),
            d.units
        );
    }
    for d in &mut packet.items {
        let value = format!("{}  ·  {}  {}", d.dimensions(), d.dtype, d.units);
        let mut details = std::mem::take(&mut d.detail);
        if !d.axes.is_empty() {
            details += &format!("\nAxes · {}", d.axes.join(" × "));
        }
        if !d.numeric {
            details += "\nMetadata only · empty, unsupported or beyond the numeric preview limit.";
        }
        if !packet.info.is_empty() {
            details += &format!("\n\n{}", packet.info);
        }
        if !report.row(&d.name, value, details) {
            break;
        }
    }
    packet.items.truncate(report.rows.len());
    if packet.items.is_empty() && !packet.info.is_empty() {
        report.summary += &format!("  ·  {}", packet.info);
    }
    static NEXT: AtomicU64 = AtomicU64::new(1);
    report.visual = Visual::Arrays(Box::new(Arrays {
        generation: NEXT.fetch_add(1, Ordering::Relaxed),
        datasets: packet.items,
        first: packet.plane,
        error: packet.error,
        reader: Some(Arc::new(reader)),
    }));
    Ok(Inspection {
        report,
        image: None,
    })
}
