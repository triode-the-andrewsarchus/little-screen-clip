//! Bounded, passive inspection from a single retained ordinary file. Rows carry
//! their visual data so a selection in a strip and a reader uses the same source.
pub mod appliance;
pub mod arrays;
pub mod artwork;
mod bibliography;
pub use bibliography::{CitationInventory, citation_inventory};
pub mod binary;
pub mod blocks;
pub mod boot;
mod chd;
#[cfg(test)]
mod collections_tests;
pub mod engineering;
pub mod firmware;
pub mod hardware;
pub mod levels;
pub mod lightburn;
pub mod linux_config;
pub mod medical;
pub mod outline;
pub mod probe;
pub mod profile;
mod property_list;
pub mod raster_gis;
pub mod robotics;
pub mod sidecar;
mod software;
mod special_raster;
pub use special_raster::raster_dimensions;
pub mod storage;
pub(crate) mod streaming;
mod torrent;
pub use torrent::{Metainfo as TorrentInfo, metainfo as torrent_info};
mod virtual_disk;
pub mod visual;
pub mod voxel;
pub use software::{
    LIBARCHIVE_READER, packing,
    summary::{PackageInfo, package_info},
};
pub mod astronomy;
mod correspondence;
pub use correspondence::{HttpStats, http_stats};
mod design;
pub use design::{
    AffinityHeader, affinity_inventory, layer_inventory, layers as design_layers,
    pixelmator_previews, read_layered_design,
};
mod games;
pub use games::{ChessInventory, FamilyInventory, chess_inventory, family_inventory};
pub mod graph;
pub mod models;
pub mod notation;
mod packages;
pub use packages::cad::{FreeCadInventory, freecad_inventory};
pub mod paging;
pub mod projects;
mod resin;
pub use resin::{Job as ResinJob, Settings as ResinSettings, inventory as resin_inventory};
mod sandbox;
pub(crate) use sandbox::outlook_text;
pub mod tables;

use little_clip_core::{ImageThumbnail, file_source::FileSource};
use std::{
    fs::File,
    io::{Read, Seek},
    sync::atomic::{AtomicBool, Ordering},
};

#[cfg(test)]
fn fixture(name: &str) -> File {
    File::open(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name),
    )
    .unwrap()
}

const MAX_ROWS: usize = 16_384;
const MAX_TEXT: usize = 8 << 20;

/// Format counts shared by preview summaries and their viewer controls.
/// Use a singular noun with a regular English plural ("layer", "topic").
pub fn counted(n: u64, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

#[derive(Default)]
pub struct Report {
    pub title: String,
    pub summary: String,
    pub rows: Vec<Row>,
    /// Indices of paragraphs or slides in reading order, excluding metadata.
    pub reading_order: Vec<usize>,
    pub visual: Visual,
    pub storage: storage::Storage,
    pub boot: Option<Box<boot::Index>>,
    pub layers: Option<Box<design_layers::Stack>>,
    pub profile: Option<Box<profile::Profile>>,
    pub branches: Vec<hardware::Branch>,
    pub register_bits: Vec<hardware::RegisterLayout>,
    pub limited: bool,
    pub offline: Option<std::sync::Arc<str>>,
    pub navigation: Option<paging::Navigation>,
    text_bytes: usize,
    pub lane_colors: std::collections::BTreeMap<usize, [u8; 3]>,
    media: Vec<(usize, String)>,
}

#[derive(Default)]
pub enum Visual {
    #[default]
    List,
    Artwork(Box<artwork::Artwork>),
    Arrays(Box<arrays::Arrays>),
    Voxel(Box<voxel::Voxel>),
    Blocks(Box<blocks::Blocks>),
    Levels(Box<levels::Levels>),
    LightBurn(std::sync::Arc<lightburn::Project>),
    Photo(Box<sidecar::Photo>),
    Raster(std::sync::Arc<raster_gis::Raster>),
    Recording(std::sync::Arc<robotics::Recording>),
    Volume(Option<std::sync::Arc<medical::Study>>),
    Graph(Box<graph::Graph>),
    Asset(Box<visual::Asset>),
    Frames(paging::Frames),
    Timeline {
        unit: &'static str,
    },
    Board(Vec<[u8; 64]>),
    Score(Vec<Vec<crate::reference::score::Mark>>),
    Table(Vec<Vec<Option<String>>>),
    Family(Vec<Vec<usize>>),
    Bits(Vec<SignalLayout>),
    Binary(Box<binary::Profile>),
    Sky {
        width: usize,
        height: usize,
        samples: Vec<f32>,
    },
}

pub struct SignalLayout {
    pub payload_bytes: u64,
    pub bits: Vec<u16>,
}

pub struct Row {
    pub name: String,
    pub value: String,
    pub detail: String,
    pub span: Option<Span>,
}

#[derive(Clone, Copy)]
pub struct Span {
    pub lane: usize,
    pub start: f64,
    pub end: f64,
}

impl Report {
    fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Default::default()
        }
    }
    fn row(
        &mut self,
        name: impl Into<String>,
        value: impl Into<String>,
        detail: impl Into<String>,
    ) -> bool {
        let mut r = Row {
            name: name.into(),
            value: value.into(),
            detail: detail.into(),
            span: None,
        };
        for (s, n) in [
            (&mut r.name, 512),
            (&mut r.value, 1024),
            (&mut r.detail, 256 << 10),
        ] {
            if s.len() > n {
                s.truncate(s.floor_char_boundary(n));
                s.push('…');
                s.shrink_to_fit();
                self.limited = true;
            }
        }
        let len = r.name.capacity() + r.value.capacity() + r.detail.capacity();
        if self.rows.len() >= MAX_ROWS || self.text_bytes + len > MAX_TEXT {
            self.limited = true;
            return false;
        }
        self.text_bytes += len;
        self.rows.push(r);
        true
    }
    fn track_color(&mut self, lane: usize, value: &str) {
        if let Some(rgb) = value
            .strip_prefix('#')
            .filter(|s| s.len() == 6)
            .and_then(|s| u32::from_str_radix(s, 16).ok())
        {
            let [_, r, g, b] = rgb.to_be_bytes();
            self.lane_colors.insert(lane, [r, g, b]);
        }
    }
    fn media_reference(&mut self, reference: &str) {
        if self.media.len() < 256 && reference.len() <= 4096 {
            self.media.push((self.rows.len(), reference.to_string()));
        } else {
            self.limited = true;
        }
    }
    /// Check relative samples only within the source directory of a locally
    /// opened project. Canvas and passive folder strips never perform this scan.
    pub fn check_media(
        &mut self,
        dir: &little_clip_core::kernel_interface::DocumentResources,
        token: &AtomicBool,
    ) {
        let mut missing = 0;
        for (index, name) in std::mem::take(&mut self.media) {
            if token.load(Ordering::Relaxed) {
                break;
            }
            let Some(row) = self.rows.get_mut(index) else {
                continue;
            };
            let status = match dir.open_reference(&name) {
                Ok(_) => "Available",
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    missing += 1;
                    "Missing"
                }
                Err(_) => "Unavailable or outside project",
            };
            row.detail += &format!("\n{status} · {name}");
            self.text_bytes += status.len() + name.len() + 4;
        }
        if missing > 0 {
            self.summary += &format!(" · {missing} missing local references");
        }
    }
    fn span(&mut self, lane: usize, start: f64, end: f64) {
        if start.is_finite()
            && end.is_finite()
            && start >= 0.
            && end >= start
            && end < 1e25
            && let Some(row) = self.rows.last_mut()
        {
            row.span = Some(Span { lane, start, end });
        }
    }
    pub fn heap_bytes(&self) -> usize {
        let visual = match &self.visual {
            Visual::Raster(v) => v.heap_bytes(),
            Visual::Recording(v) => v.heap_bytes(),
            Visual::Volume(study) => study.as_ref().map_or(0, |s| s.heap_bytes()),
            Visual::Photo(v) => v.heap_bytes(),
            Visual::LightBurn(v) => v.heap_bytes(),
            Visual::Artwork(v) => v.heap_bytes(),
            Visual::Arrays(v) => v.heap_bytes(),
            Visual::Voxel(v) => v.heap_bytes(),
            Visual::Blocks(v) => v.heap_bytes(),
            Visual::Levels(v) => v.heap_bytes(),
            Visual::Graph(g) => g.heap_bytes(),
            Visual::Frames(f) => f.pixels.capacity() + f.timestamps.capacity() * size_of::<f64>(),
            Visual::Asset(asset) => asset.heap_bytes(),
            Visual::Table(v) => {
                v.capacity() * size_of::<Vec<Option<String>>>()
                    + v.iter()
                        .map(|r| {
                            r.capacity() * size_of::<Option<String>>()
                                + r.iter().flatten().map(String::capacity).sum::<usize>()
                        })
                        .sum::<usize>()
            }
            Visual::Score(v) => {
                v.capacity() * size_of::<Vec<crate::reference::score::Mark>>()
                    + v.iter()
                        .map(|m| m.capacity() * size_of::<crate::reference::score::Mark>())
                        .sum::<usize>()
            }
            Visual::Board(v) => v.capacity() * 64,
            Visual::Family(v) => {
                v.capacity() * size_of::<Vec<usize>>()
                    + v.iter()
                        .map(|a| a.capacity() * size_of::<usize>())
                        .sum::<usize>()
            }
            Visual::Binary(profile) => profile.heap_bytes(),
            Visual::Bits(v) => {
                v.capacity() * size_of::<SignalLayout>()
                    + v.iter().map(|a| a.bits.capacity() * 2).sum::<usize>()
            }
            Visual::Sky { samples, .. } => samples.capacity() * 4,
            _ => 0,
        };
        self.text_bytes
            + self.reading_order.capacity() * size_of::<usize>()
            + self.offline.as_ref().map_or(0, |s| s.len())
            + self.navigation.as_ref().map_or(0, |n| {
                n.sections.iter().map(String::capacity).sum::<usize>()
            })
            + self.media.capacity() * size_of::<(usize, String)>()
            + self
                .media
                .iter()
                .map(|(_, name)| name.capacity())
                .sum::<usize>()
            + self.lane_colors.len() * 32
            + self.storage.heap_bytes()
            + self
                .layers
                .as_deref()
                .map_or(0, design_layers::Stack::heap_bytes)
            + self
                .profile
                .as_deref()
                .map_or(0, profile::Profile::heap_bytes)
            + self.boot.as_deref().map_or(0, boot::Index::heap_bytes)
            + self.branches.capacity() * size_of::<hardware::Branch>()
            + self.register_bits.capacity() * size_of::<hardware::RegisterLayout>()
            + self
                .register_bits
                .iter()
                .map(|v| v.bits.capacity() * size_of::<u16>())
                .sum::<usize>()
            + self.summary.capacity()
            + self.title.capacity()
            + self.rows.capacity() * size_of::<Row>()
            + visual
    }
}

pub struct Inspection {
    pub report: Report,
    pub image: Option<ImageThumbnail>,
}

fn field_at<const N: usize>(bytes: &[u8], offset: usize) -> Result<[u8; N], String> {
    bytes
        .get(offset..)
        .and_then(|s| s.first_chunk())
        .copied()
        .ok_or_else(|| format!("Truncated field at byte {offset}"))
}

fn le16_at(bytes: &[u8], offset: usize) -> Result<usize, String> {
    Ok(usize::from(u16::from_le_bytes(field_at(bytes, offset)?)))
}

fn le32_at(bytes: &[u8], offset: usize) -> Result<u32, String> {
    Ok(u32::from_le_bytes(field_at(bytes, offset)?))
}

// Cap aggregate bytes read across seeks, including repeated offsets in
// binary property lists and tiled raster directories.
struct VisitBudget<R> {
    bytes: R,
    remaining: usize,
}

impl<R: Read> Read for VisitBudget<R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let len = out.len().min(self.remaining);
        let read = self.bytes.read(&mut out[..len])?;
        self.remaining -= read;
        Ok(read)
    }
}
impl<R: Seek> Seek for VisitBudget<R> {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.bytes.seek(to)
    }
}

fn bytes(file: &mut File, limit: u64) -> Result<Vec<u8>, String> {
    if file.metadata().map_err(|e| e.to_string())?.len() > limit {
        return Err("File exceeds the preview limit".into());
    }
    let mut result = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut result)
        .map_err(|e| e.to_string())?;
    if result.len() as u64 > limit {
        return Err("Source grew while reading".into());
    }
    Ok(result)
}

/// Keep legacy font parsers outside the process. Only normalized outlines
/// cross the sandbox boundary, using the same pinned file as the other readers.
pub fn outline_bytes(file: &mut File, ext: &str, token: &AtomicBool) -> Result<Vec<u8>, String> {
    const MAX: u64 = 32 << 20;
    if token.load(Ordering::Relaxed) {
        return Err("Font preview cancelled".into());
    }
    if !matches!(ext, "pfa" | "pfb" | "sfd") {
        return bytes(file, MAX);
    }
    if file.metadata().map_err(|e| e.to_string())?.len() > MAX {
        return Err("Font preview is limited to 32 MiB".into());
    }
    let args = [ext.into()];
    if let Some(font) = sandbox::Worker::Font.read(file, &args, token)? {
        return Ok(font);
    }
    sandbox::run(file, include_str!("outline.py"), &args, true, token)
}

pub fn read(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    read_with_resources(file, ext, cancel, None)
}

pub fn read_with_resources(
    file: &mut File,
    ext: &str,
    cancel: &AtomicBool,
    root: Option<&little_clip_core::kernel_interface::DocumentResources>,
) -> Result<Inspection, String> {
    read_scoped(file, ext, cancel, root, false)
}

/// Self-contained list and Shelf previews have a smaller drawing surface
/// than the full viewer or a zoomable Canvas tile.
pub fn read_strip(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    read_scoped(file, ext, cancel, None, true)
}

fn read_scoped(
    file: &mut File,
    ext: &str,
    cancel: &AtomicBool,
    root: Option<&little_clip_core::kernel_interface::DocumentResources>,
    strip: bool,
) -> Result<Inspection, String> {
    let source = FileSource::capture_file(file)?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Preview cancelled".into());
    }
    file.rewind().map_err(|e| e.to_string())?;
    let result = match (ext, root) {
        ("nii" | "nii.gz" | "nrrd" | "dcm", dir) => medical::read(file, ext, dir, strip, cancel)?,
        ("mcap" | "bag" | "ros2-directory", dir) => robotics::read(file, ext, dir, strip, cancel)?,
        ("zarr-directory", Some(dir)) => arrays::read_directory(file, dir, cancel)?,
        (".zarray" | ".zgroup" | "zarr.json", _) => {
            arrays::zarr_metadata(file, ext).ok_or("Invalid Zarr metadata")?
        }
        ("pxd-directory" | "pxm-directory", Some(dir)) => {
            design::read_directory(file, dir, cancel)?
        }
        ("xmp" | "aae" | "cos", dir) => sidecar::read(file, ext, &source, dir, cancel)?,
        ("vmt", dir) => levels::material(file, dir, cancel)?,
        _ => decode(file, ext, cancel, strip)?,
    };
    if cancel.load(Ordering::Relaxed) {
        return Err("Preview cancelled".into());
    }
    source.check_file(file)?;
    Ok(result)
}

fn decode(
    file: &mut File,
    ext: &str,
    cancel: &AtomicBool,
    strip: bool,
) -> Result<Inspection, String> {
    match ext {
        tag if tag.starts_with("capture-") => profile::read(file, tag, cancel),
        tag if tag.starts_with("boot-") => boot::read(file, tag, cancel, true),
        "mpd" | "m4s" | "insv" | "m3u8" | "m3u" => streaming::read(file, ext, cancel),
        "bpg" | "jxr" | "wdp" => special_raster::read(file, ext, cancel),
        "pgm" | "scala" | "scl" => visual::instrument(file, ext, cancel),
        unit if linux_config::candidate(unit) => linux_config::read(file, unit, cancel),
        "wpd" | "key" | "pages" => artwork::read(file, ext, cancel),
        "msi" | "dmg" | "img" | "msix" | "appx" | "cab" => software::read(file, ext, cancel),
        "ova" | "ovf" | "vbox" => appliance::read(file, ext, cancel),
        "vdi" | "vmdk" | "qcow2" => virtual_disk::read(file, ext, cancel),
        "chd" => chd::read(file, cancel),
        "hex" | "srec" | "s19" | "s28" | "s37" | "uf2" => firmware::read(file, ext, cancel),
        "dts" | "dtsi" | "dtb" | "svd" => hardware::read(file, ext, cancel),
        "map" | "svf" | "bit" | "sof" => engineering::read(file, ext, cancel),
        "torrent" => torrent::read(file, cancel),
        "ai" | "cdr" | "eps" | "emf" | "wmf" | "cgm" => {
            artwork::vector::read(file, ext, cancel, strip)
        }
        "prt" | "drw" | "sat" | "sab" | "rvt" | "rfa" | "ipt" | "iam" | "idw" | "slddrw"
        | "par" | "asm" | "psm" | "dft" | "skp" | "f3d" | "f3z" | "dwf" | "dwfx" | "3dxml"
        | "catpart" | "catdrawing" | "catproduct" | "pln" | "pla" => {
            artwork::saved_model(file, ext, cancel)
        }
        "afphoto" | "afdesign" | "afpub" | "pxd" | "pxm" => design::read(file, ext, cancel),
        "dpx" | "drm" | "clip" | "sketch" | "idml" => artwork::read(file, ext, cancel),
        "vpk" => levels::read_vpk(file, cancel),
        "vmf" | "bsp" => levels::read(file, ext, cancel),
        "maxpat" | "sb3" | "blocks" => blocks::read(file, ext, cancel),
        "geotiff" | "srtm" | "arcgrid" | "gdal-hfa" | "gdal-gsag" | "gdal-gsbg" | "gdal-gs7bg"
        | "gdal-bt" => raster_gis::read(file, ext, strip, cancel),
        "lbrn" | "lbrn2" => lightburn::read(file, cancel, strip),
        "hdf" | "h4" | "hdf4" | "h5" | "hdf5" | "nc4" | "npy" | "npz" | "zarr" | "grib"
        | "grib2" | "grb" | "grb2" | "nc" | "mat" => arrays::read(file, ext, cancel),
        "nbt" | "mcr" | "schematic" | "schem" | "litematic" | "mcworld" | "mctemplate"
        | "mcpack" | "mcaddon" => voxel::read(file, ext, cancel),
        "apk" | "jar" | "war" | "ear" | "crx" | "xpi" | "iso" | "squashfs" | "sqfs" | "deb"
        | "rpm" | "pkg.tar.zst" | "pkg.tar.xz" | "appimage" => software::read(file, ext, cancel),
        "wad" | "pk3" | "pk4" => levels::read(file, ext, cancel),
        "ktx" | "ktx2" | "vtf" | "dds" | "icc" | "icm" | "psf" | "psfu" | "psf.gz" | "psfu.gz"
        | "pcf.gz" | "bdf" | "pcf" | "fon" | "fnt" | "afm" | "pfm" | "sysx" | "wt"
        | "vstpreset" | "vcvs" | "vcvm" => visual::read(file, ext, cancel),
        "ctb" | "photon" | "pws" | "pwma" => resin::read(file, ext, cancel),
        "djv" | "djvu" | "xps" | "oxps" | "lottie" | "heics" | "heifs" => {
            paging::read(file, ext, cancel)
        }
        _ => decode_report(file, ext, cancel),
    }
}

fn decode_report(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    let mut image = None;
    let report = match ext {
        "xmind" | "pd" | "tscn" | "tres" | "godot" => graph::read(file, ext)?,
        "safetensors" | "gguf" | "onnx" => models::read(file, ext, cancel)?,
        "fcstd" | "mscz" => packages::read(file, ext, &mut image)?,
        "parquet" | "arrow" | "feather" | "ddb" | "duckdb" => tables::read(file, ext, cancel)?,
        "fits" | "xisf" => astronomy::read(file, ext, &mut image, cancel)?,
        "als" | "rpp" | "dawproject" | "bwproject" | "aup" | "aup3" | "aup4" | "lscdaw" => {
            projects::read(file, ext, cancel)?
        }
        _ => decode_text(file, ext, cancel)?,
    };
    Ok(Inspection { report, image })
}

fn decode_text(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Report, String> {
    match ext {
        "dbc" => dbc(&bytes(file, 8 << 20)?, cancel),
        "pgn" | "ged" => games::read(&bytes(file, 4 << 20)?, ext, cancel),
        "bib" | "ris" => bibliography::read(&bytes(file, 16 << 20)?, ext),
        "har" | "mht" | "mhtml" | "mbox" => {
            correspondence::read(&bytes(file, 16 << 20)?, ext, cancel)
        }
        _ => Err("Unknown inspection format".into()),
    }
}

fn dbc(input: &[u8], cancel: &AtomicBool) -> Result<Report, String> {
    let db = little_clip_core::engineering::can::dbc::Database::parse(input, cancel)?;
    let count = db.message_count();
    let mut report = Report::new(format!(
        "CAN database · {}",
        counted(count as u64, "message")
    ));
    let mut fields = 0;
    let mut bits = Vec::new();
    'messages: for msg in db.messages() {
        let id = format!("{} · {} · {} B", msg.id, msg.name, msg.payload_bytes);
        if msg.signals.is_empty() && report.row(&id, "No signals", "") {
            bits.push(SignalLayout {
                payload_bytes: msg.payload_bytes,
                bits: Vec::new(),
            });
        }
        for field in &msg.signals {
            let detail = format!(
                "Physical value = raw × {} {:+} {}\nBit positions, least significant first · {:?}",
                field.factor,
                field.offset,
                field.unit,
                field.bits()
            );
            if !report.row(
                &id,
                format!(
                    "{} · {} bits  {}",
                    field.name,
                    field.bits().len(),
                    field.unit
                ),
                detail,
            ) {
                break 'messages;
            }
            fields += 1;
            bits.push(SignalLayout {
                payload_bytes: msg.payload_bytes,
                bits: field.bits().to_vec(),
            });
        }
    }
    report.summary = match fields {
        0 => "No signal definitions".to_owned(),
        1 => "1 field · highlighted bits show the signal position".to_owned(),
        _ => format!("{fields} fields · select a signal to highlight its bit positions"),
    };
    report.visual = Visual::Bits(bits);
    Ok(report)
}
