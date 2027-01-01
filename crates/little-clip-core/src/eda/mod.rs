//! Bounded read-only EDA, PCB fabrication, centroid, and plotter parsers and rasterizers.

mod altium;
mod cadstar;
mod chip;
pub mod drawing;
mod eagle;
mod fabrication;
mod foreign;
pub use foreign::EasyEdaLayout;
mod imports;
mod inventory;
pub use inventory::{Inventory, inventory};
mod interchange;
mod layout;
mod legacy;
mod projects;
mod sheets;
mod simulation;
mod sketch;
mod strip;
pub use imports::{
    candidate as import_candidate, identified as is_import_path, identify_file,
    recognizes as recognizes_import,
};
pub use strip::{BoardStrip, has_routing_preview, read_board_strip, routing_preview};
pub mod comparison;
pub mod gerber;
pub mod hpgl;
pub mod kicad;
pub mod ltspice;
pub mod pick_place;
mod region;
pub mod source_compare;
pub use eda_view::vector::{Prim as ScenePrimitive, Scene as VectorScene};
pub use region::RasterRegion;
pub mod spice;

pub use spice::{is_spice_raw_bytes, is_spice_raw_path};

use crate::ImageThumbnail;
use crate::file_source::read_file_snapshot_with_source;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use tiny_skia::{Color, Pixmap, Transform};

/// Maximum source bytes read for EDA documents (32 MiB).
pub const MAX_BYTES: usize = 32 * 1024 * 1024;
/// Maximum source text retained for interactive source inspection in viewers.
pub const MAX_SOURCE_CHARS: usize = 2 * 1024 * 1024;
const SOURCE_TRUNCATION: &str = "\n… [source truncated for preview]";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdaFormat {
    Drawing(&'static str, &'static str),
    Gerber,
    Excellon,
    PickAndPlace,
    Hpgl,
    KicadPcb,
    KicadSchematic,
    KicadProject,
    KicadFootprint,
    KicadSymbolLib,
    GerberJob,
    SpiceNetlist,
    SpiceRaw,
    LtspicePlot,
    LtspiceSchematic,
}

const UNIFIED_EXT_MAP: &[(&str, EdaFormat)] = &[
    ("ger", EdaFormat::Gerber),
    ("pho", EdaFormat::Gerber),
    ("drl", EdaFormat::Excellon),
    ("xln", EdaFormat::Excellon),
    ("pos", EdaFormat::PickAndPlace),
    ("plt", EdaFormat::Hpgl),
    ("hpgl", EdaFormat::Hpgl),
    ("kicad_pcb", EdaFormat::KicadPcb),
    ("kicad_sch", EdaFormat::KicadSchematic),
    ("kicad_pro", EdaFormat::KicadProject),
    ("kicad_mod", EdaFormat::KicadFootprint),
    ("kicad_sym", EdaFormat::KicadSymbolLib),
    ("gbrjob", EdaFormat::GerberJob),
    ("cir", EdaFormat::SpiceNetlist),
    ("sp", EdaFormat::SpiceNetlist),
    ("spice", EdaFormat::SpiceNetlist),
];

/// Returns whether a filename extension unambiguously identifies an EDA file format.
///
/// `.gbr` (GIMP brush) and `.raw` (camera RAW) are excluded and disambiguated by content.
pub fn supports_extension(ext: &str) -> bool {
    EdaFormat::from_extension_str(ext).is_some()
}

impl EdaFormat {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Drawing(name, _) => name,
            Self::Gerber => "Gerber",
            Self::Excellon => "Excellon Drill",
            Self::PickAndPlace => "Pick & Place",
            Self::Hpgl => "HPGL Plot",
            Self::KicadPcb => "KiCad PCB",
            Self::KicadSchematic => "KiCad Schematic",
            Self::KicadProject => "KiCad Project",
            Self::KicadFootprint => "KiCad Footprint",
            Self::KicadSymbolLib => "KiCad Symbol Library",
            Self::GerberJob => "Gerber Job",
            Self::SpiceNetlist => "SPICE Netlist",
            Self::SpiceRaw => "SPICE Waveforms",
            Self::LtspicePlot => "LTspice Plot Settings",
            Self::LtspiceSchematic => "LTspice Schematic",
        }
    }

    pub fn from_extension_str(ext: &str) -> Option<Self> {
        UNIFIED_EXT_MAP
            .iter()
            .find(|(candidate, _)| ext.eq_ignore_ascii_case(candidate))
            .map(|(_, format)| *format)
    }

    pub fn extension_hint(path: &Path) -> Option<Self> {
        Self::from_extension_str(path.extension()?.to_str()?)
    }
}

/// Distinguish schematic exports from board layouts with the same suffix.
/// Use only after identifying the source as an electronics document.
pub fn is_sheet_header(path: &Path, prefix: &[u8]) -> bool {
    match crate::file_format::lowercase_extension(path).as_deref() {
        Some("asc" | "txt") => {
            layout::detect(path, prefix).is_some() || ltspice::is_schematic_bytes(prefix)
        }
        Some("dsn") => projects::detect(path, prefix).is_some(),
        _ => false,
    }
}

/// Decoded EDA document across fabrication, KiCad, and simulation formats.
#[derive(Debug, Clone)]
pub enum Document {
    Drawing(Box<drawing::Drawing>),
    Gerber(Box<gerber::GerberDocument>),
    PickAndPlace(pick_place::PickAndPlaceDocument),
    Hpgl(hpgl::HpglDocument),
    KicadPcb(Box<kicad::KicadPcbDocument>),
    KicadSchematic(Box<kicad::KicadSchematicDocument>),
    KicadProject(Box<kicad::KicadProjectDocument>),
    KicadFootprint(Box<kicad::KicadFootprintDocument>),
    KicadSymbolLib(Box<kicad::KicadSymbolLibDocument>),
    GerberJob(Box<kicad::GerberJobDocument>),
    SpiceNetlist(Box<spice::SpiceNetlistDocument>),
    SpiceRaw(Box<spice::SpiceRawDocument>),
    LtspicePlot(Box<spice::LtspicePlotDocument>),
    LtspiceSchematic(Box<ltspice::Schematic>),
}

impl Document {
    pub fn format(&self) -> EdaFormat {
        match self {
            Self::Drawing(doc) => doc.format(),
            Self::Gerber(doc) if doc.is_excellon => EdaFormat::Excellon,
            Self::Gerber(_) => EdaFormat::Gerber,
            Self::PickAndPlace(_) => EdaFormat::PickAndPlace,
            Self::Hpgl(_) => EdaFormat::Hpgl,
            Self::KicadPcb(_) => EdaFormat::KicadPcb,
            Self::KicadSchematic(_) => EdaFormat::KicadSchematic,
            Self::KicadProject(_) => EdaFormat::KicadProject,
            Self::KicadFootprint(_) => EdaFormat::KicadFootprint,
            Self::KicadSymbolLib(_) => EdaFormat::KicadSymbolLib,
            Self::GerberJob(_) => EdaFormat::GerberJob,
            Self::SpiceNetlist(_) => EdaFormat::SpiceNetlist,
            Self::SpiceRaw(_) => EdaFormat::SpiceRaw,
            Self::LtspicePlot(_) => EdaFormat::LtspicePlot,
            Self::LtspiceSchematic(_) => EdaFormat::LtspiceSchematic,
        }
    }

    /// Compact single-line summary for list strips and metadata headers.
    pub fn summary_line(&self) -> String {
        match self {
            Self::Drawing(doc) => doc.summary_line(),
            Self::Gerber(doc) => doc.summary_line(),
            Self::PickAndPlace(doc) => doc.summary_line(),
            Self::Hpgl(doc) => doc.summary_line(),
            Self::KicadPcb(doc) => doc.summary_line(),
            Self::KicadSchematic(doc) => doc.summary_line(),
            Self::KicadProject(doc) => doc.summary_line(),
            Self::KicadFootprint(doc) => doc.summary_line(),
            Self::KicadSymbolLib(doc) => doc.summary_line(),
            Self::GerberJob(doc) => doc.summary_line(),
            Self::SpiceNetlist(doc) => doc.summary_line(),
            Self::SpiceRaw(doc) => doc.summary_line(),
            Self::LtspicePlot(doc) => doc.summary_line(),
            Self::LtspiceSchematic(doc) => doc.summary_line(),
        }
    }

    /// Bounded premultiplied RGBA raster thumbnail for cards and strips.
    pub fn render_thumbnail(
        &self,
        max_size: [u32; 2],
        cancelled: &AtomicBool,
    ) -> Result<ImageThumbnail, String> {
        match self {
            Self::Drawing(doc) => doc.render_fit(
                doc.board_bounds.unwrap_or(doc.bounds),
                max_size,
                &Default::default(),
                cancelled,
            ),
            Self::Gerber(doc) => doc.render_thumbnail(max_size, cancelled),
            Self::PickAndPlace(doc) => doc.render_thumbnail(max_size, cancelled),
            Self::Hpgl(doc) => doc.render_thumbnail(max_size, cancelled),
            Self::KicadPcb(doc) => doc.render_thumbnail(max_size, cancelled),
            Self::KicadSchematic(doc) => doc.render_thumbnail(max_size, cancelled),
            Self::KicadProject(doc) => doc.render_thumbnail(max_size, cancelled),
            Self::KicadFootprint(doc) => doc.render_thumbnail(max_size, cancelled),
            Self::KicadSymbolLib(doc) => doc.render_thumbnail(max_size, cancelled),
            Self::GerberJob(doc) => doc.render_thumbnail(max_size, cancelled),
            Self::SpiceNetlist(doc) => doc.render_thumbnail(max_size, cancelled),
            Self::SpiceRaw(doc) => doc.render_thumbnail(max_size, cancelled),
            Self::LtspicePlot(doc) => doc.render_thumbnail(max_size, cancelled),
            Self::LtspiceSchematic(doc) => doc.render_thumbnail(max_size, cancelled),
        }
    }

    /// Lightweight metadata summary stored in file-list preview caches.
    pub fn strip_summary(&self) -> StripSummary {
        match self {
            Self::Drawing(doc) => doc.strip_summary(),
            Self::Gerber(doc) => gerber_strip_summary(doc, self.format(), self.summary_line()),
            Self::PickAndPlace(doc) => {
                pick_place_strip_summary(doc, self.format(), self.summary_line())
            }
            Self::Hpgl(doc) => hpgl_strip_summary(doc, self.format(), self.summary_line()),
            Self::KicadPcb(doc) => doc.strip_summary(),
            Self::KicadSchematic(doc) => doc.strip_summary(),
            Self::KicadProject(doc) => doc.strip_summary(),
            Self::KicadFootprint(doc) => doc.strip_summary(),
            Self::KicadSymbolLib(doc) => doc.strip_summary(),
            Self::GerberJob(doc) => doc.strip_summary(),
            Self::SpiceNetlist(doc) => doc.strip_summary(),
            Self::SpiceRaw(doc) => doc.strip_summary(),
            Self::LtspicePlot(doc) => doc.strip_summary(),
            Self::LtspiceSchematic(doc) => doc.strip_summary(),
        }
    }
}

fn gerber_strip_summary(
    doc: &gerber::GerberDocument,
    format: EdaFormat,
    detail: String,
) -> StripSummary {
    let w = (doc.bounds_mm[2] - doc.bounds_mm[0]).max(0.0);
    let h = (doc.bounds_mm[3] - doc.bounds_mm[1]).max(0.0);
    if doc.is_excellon {
        return StripSummary {
            format,
            headline: format!(
                "{} · {} tools · {} holes",
                doc.layer_type,
                doc.tools.len(),
                doc.hole_count
            ),
            specs: format!(
                "{} · {} routed paths · {} arcs · {:.1}×{:.1} mm",
                doc.coordinate_format, doc.route_count, doc.arc_count, w, h
            ),
            detail,
        };
    }
    let mut parts = vec![
        doc.coordinate_format.clone(),
        doc.units.clone(),
        doc.polarity.clone(),
    ];
    if let Some(cu) = &doc.copper_thickness {
        parts.push(format!("Cu {cu}"));
    }
    parts.push(format!("{} apertures", doc.aperture_count));
    StripSummary {
        format,
        headline: format!("Gerber · {}", doc.layer_type),
        specs: parts.join(" · "),
        detail,
    }
}

fn pick_place_strip_summary(
    doc: &pick_place::PickAndPlaceDocument,
    format: EdaFormat,
    detail: String,
) -> StripSummary {
    let w = (doc.bounds_mm[2] - doc.bounds_mm[0]).max(0.0);
    let h = (doc.bounds_mm[3] - doc.bounds_mm[1]).max(0.0);
    StripSummary {
        format,
        headline: format!(
            "Pick & Place · {} parts ({} Top / {} Bottom)",
            doc.placements.len(),
            doc.top_count,
            doc.bottom_count
        ),
        specs: format!(
            "{} · {} packages · {:.1}×{:.1} mm",
            doc.units, doc.unique_packages, w, h
        ),
        detail,
    }
}

fn hpgl_strip_summary(doc: &hpgl::HpglDocument, format: EdaFormat, detail: String) -> StripSummary {
    let w = (doc.bounds_mm[2] - doc.bounds_mm[0]).max(0.0);
    let h = (doc.bounds_mm[3] - doc.bounds_mm[1]).max(0.0);
    StripSummary {
        format,
        headline: format!(
            "{} · {} pens · {} strokes",
            if doc.preview_notes.is_empty() {
                "HPGL Plot"
            } else {
                "Partial HPGL Plot"
            },
            doc.pens_used.len().max(1),
            doc.draw_count
        ),
        specs: format!(
            "Draw {:.1} mm · {} moves · {} labels · {:.1}×{:.1} mm",
            doc.draw_length_mm,
            doc.move_count,
            doc.labels.len(),
            w,
            h
        ),
        detail,
    }
}

/// Compact metadata summary retained for list rows without holding full geometry in memory.
#[derive(Debug, Clone)]
pub struct StripSummary {
    pub format: EdaFormat,
    pub headline: String,
    pub specs: String,
    pub detail: String,
}

/// Returns whether a `.gbr` byte slice is a Gerber fabrication file rather than a GIMP brush.
pub fn is_gerber_gbr_bytes(bytes: &[u8]) -> bool {
    !crate::brushes::is_gimp_gbr_header(bytes) && gerber::looks_like_gerber(bytes)
}

/// Returns whether a `.gbr` path holds a Gerber fabrication file rather than a GIMP brush.
pub fn is_gerber_gbr_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gbr"))
        && crate::file_source::read_file_bytes(path, 8192, false, true)
            .is_ok_and(|bytes| is_gerber_gbr_bytes(&bytes))
}

/// Reads and parses an EDA file through core's guarded `FileSource` snapshot helper.
pub fn read_document(path: &Path, cancelled: &AtomicBool) -> Result<Document, String> {
    read_document_with_source(path, cancelled).map(|(document, _)| document)
}

/// Controls access to files related to the admitted EDA source.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CompanionScope {
    SourceOnly,
    Local,
}

/// Reads an EDA preview with an explicit companion access policy.
pub fn read_document_scoped(
    path: &Path,
    scope: CompanionScope,
    cancelled: &AtomicBool,
) -> Result<Document, String> {
    read_for(path, Purpose::Preview, scope, cancelled).map(|(document, _)| document)
}

/// Returns the parsed document and the identity of the guarded snapshot it came from.
pub fn read_document_with_source(
    path: &Path,
    cancelled: &AtomicBool,
) -> Result<(Document, crate::file_source::FileSource), String> {
    read_for(path, Purpose::Document, CompanionScope::Local, cancelled)
}

/// Loads a guarded document with artwork curves prepared for a zoomable viewer.
pub fn read_viewer_document(
    path: &Path,
    cancelled: &AtomicBool,
) -> Result<(Document, crate::file_source::FileSource), String> {
    read_viewer_document_scoped(path, CompanionScope::Local, cancelled)
}

/// Loads viewer geometry with an explicit companion access policy.
pub fn read_viewer_document_scoped(
    path: &Path,
    scope: CompanionScope,
    cancelled: &AtomicBool,
) -> Result<(Document, crate::file_source::FileSource), String> {
    read_for(path, Purpose::Viewer, scope, cancelled)
}

enum Purpose {
    Preview,
    Document,
    Viewer,
}

fn read_for(
    path: &Path,
    purpose: Purpose,
    scope: CompanionScope,
    cancelled: &AtomicBool,
) -> Result<(Document, crate::file_source::FileSource), String> {
    read_snapshot(path, cancelled, |bytes, source| {
        if matches!(purpose, Purpose::Preview)
            && let Some(project) = foreign::overview(path, bytes, false, cancelled)?
        {
            return Ok(project);
        }
        let chord_mm = match purpose {
            Purpose::Viewer => comparison::CHORD_MM,
            _ => gerber::ARC_TOLERANCE_MM,
        };
        let directory = if scope == CompanionScope::Local {
            source.path().parent()
        } else {
            None
        };
        parse_with_companions(path, bytes, directory, chord_mm, cancelled)
    })
}

fn read_snapshot<T>(
    path: &Path,
    cancelled: &AtomicBool,
    decode: impl FnOnce(&[u8], &crate::file_source::FileSource) -> Result<T, String>,
) -> Result<(T, crate::file_source::FileSource), String> {
    check_cancelled(cancelled, "EDA read cancelled")?;
    let (bytes, source) =
        read_file_snapshot_with_source(path, MAX_BYTES).map_err(|error| error.to_string())?;
    check_cancelled(cancelled, "EDA read cancelled")?;
    let doc = decode(&bytes, &source)?;
    source.check()?;
    check_cancelled(cancelled, "EDA read cancelled")?;
    Ok((doc, source))
}

/// Parses an in-memory buffer according to path extension and content disambiguation.
pub fn parse_bytes(path: &Path, bytes: &[u8], cancelled: &AtomicBool) -> Result<Document, String> {
    parse_with_companions(path, bytes, None, gerber::ARC_TOLERANCE_MM, cancelled)
}

fn parse_with_companions(
    path: &Path,
    bytes: &[u8],
    companion_dir: Option<&Path>,
    chord_mm: f64,
    cancelled: &AtomicBool,
) -> Result<Document, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if import_candidate(path) && recognizes_import(path, bytes) {
        return imports::parse(path, bytes, cancelled);
    }
    match ext.as_str() {
        "gbr" if crate::brushes::is_gimp_gbr_header(bytes) => {
            Err("File is a GIMP binary brush, not a Gerber layer".into())
        }
        "gbr" | "ger" | "pho" => {
            gerber::GerberDocument::parse_gerber_with_tolerance(path, bytes, chord_mm, cancelled)
                .map(|doc| Document::Gerber(Box::new(doc)))
        }
        "drl" | "xln" => {
            gerber::GerberDocument::parse_excellon_with_tolerance(path, bytes, chord_mm, cancelled)
                .map(|doc| Document::Gerber(Box::new(doc)))
        }
        "pos" => {
            pick_place::PickAndPlaceDocument::parse(bytes, cancelled).map(Document::PickAndPlace)
        }
        "plt" => {
            if spice::looks_like_ltspice_plt(bytes) {
                spice::LtspicePlotDocument::parse(bytes, cancelled)
                    .map(|doc| Document::LtspicePlot(Box::new(doc)))
            } else {
                hpgl::HpglDocument::parse(bytes, cancelled).map(Document::Hpgl)
            }
        }
        "hpgl" => hpgl::HpglDocument::parse(bytes, cancelled).map(Document::Hpgl),
        "cir" | "sp" | "spice" => spice::SpiceNetlistDocument::parse(path, bytes, cancelled)
            .map(|doc| Document::SpiceNetlist(Box::new(doc))),
        "asc" => ltspice::Schematic::parse(bytes, companion_dir, cancelled)
            .map(|doc| Document::LtspiceSchematic(Box::new(doc))),
        "raw" => spice::SpiceRawDocument::parse(bytes, cancelled)
            .map(|doc| Document::SpiceRaw(Box::new(doc))),
        ext @ ("kicad_pcb" | "kicad_mod" | "kicad_sch" | "kicad_sym" | "kicad_pro" | "gbrjob") => {
            kicad::parse_kicad(ext, path, bytes, cancelled)
        }
        _ => Err("Unsupported EDA file format".into()),
    }
}

/// Renders a bounded thumbnail directly from an on-disk ordinary file.
pub fn render_thumbnail(
    path: &Path,
    max_size: [u32; 2],
    cancelled: &AtomicBool,
) -> Result<ImageThumbnail, String> {
    let doc = read_document(path, cancelled)?;
    doc.render_thumbnail(max_size, cancelled)
}

pub(crate) fn check_cancelled(cancelled: &AtomicBool, message: &str) -> Result<(), String> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(message.into());
    }
    Ok(())
}

pub(crate) fn bounded_source_text(bytes: &[u8]) -> String {
    bounded_source_excerpt(&String::from_utf8_lossy(bytes))
}

fn bounded_source_excerpt(text: &str) -> String {
    if text.len() <= MAX_SOURCE_CHARS {
        text.to_owned()
    } else {
        let end = text.floor_char_boundary(MAX_SOURCE_CHARS);
        let mut out = String::with_capacity(end + 64);
        out.push_str(&text[..end]);
        out.push_str(SOURCE_TRUNCATION);
        out
    }
}

pub(crate) fn allocate_canvas(
    bounds: [f64; 4],
    max_size: [u32; 2],
    bg: Color,
) -> Option<(Pixmap, Transform, f32)> {
    allocate_canvas_with_y_flip(bounds, max_size, bg, false)
}

pub(crate) fn allocate_canvas_with_y_flip(
    bounds: [f64; 4],
    max_size: [u32; 2],
    bg: Color,
    y_down: bool,
) -> Option<(Pixmap, Transform, f32)> {
    let [pw, ph] = raster_size(bounds, max_size)?;
    let transform = raster_transform(bounds, [pw, ph], y_down)?;
    let mut pixmap = Pixmap::new(pw, ph)?;
    pixmap.fill(bg);
    Some((pixmap, transform, transform.sx))
}

/// Returns the fitted raster dimensions without allocating an image.
pub fn raster_size(bounds: [f64; 4], max_size: [u32; 2]) -> Option<[u32; 2]> {
    let max_w = max_size[0].clamp(16, 2048);
    let max_h = max_size[1].clamp(16, 2048);
    let (span_x, span_y) = canvas_spans(bounds)?;
    let aspect = span_x / span_y;
    let target_aspect = f64::from(max_w) / f64::from(max_h);
    let (pw, ph) = if aspect >= target_aspect {
        (
            max_w,
            ((f64::from(max_w) / aspect).round() as u32).clamp(16, max_h),
        )
    } else {
        (
            ((f64::from(max_h) * aspect).round() as u32).clamp(16, max_w),
            max_h,
        )
    };
    Some([pw, ph])
}

/// Returns the world-to-pixel transform used by EDA geometry renders at the actual raster size.
pub fn raster_transform(bounds: [f64; 4], size: [u32; 2], y_down: bool) -> Option<Transform> {
    let [pw, ph] = size;
    let (span_x, span_y) = canvas_spans(bounds)?;
    let pad = (pw.min(ph) as f64 * 0.08).clamp(3.0, 18.0);
    let avail_w = (f64::from(pw) - 2.0 * pad).max(1.0);
    let avail_h = (f64::from(ph) - 2.0 * pad).max(1.0);
    let scale = (avail_w / span_x).min(avail_h / span_y);
    let cx = (bounds[0] + bounds[2]) * 0.5;
    let cy = (bounds[1] + bounds[3]) * 0.5;
    let tx = (f64::from(pw) * 0.5 - cx * scale) as f32;
    let (sy, ty) = if y_down {
        (scale as f32, (f64::from(ph) * 0.5 - cy * scale) as f32)
    } else {
        (-(scale as f32), (f64::from(ph) * 0.5 + cy * scale) as f32)
    };
    let transform = Transform::from_row(scale as f32, 0.0, 0.0, sy, tx, ty);
    transform.is_valid().then_some(transform)
}

fn canvas_spans([left, top, right, bottom]: [f64; 4]) -> Option<(f64, f64)> {
    let width = right - left;
    let height = bottom - top;
    if !width.is_finite() || !height.is_finite() || width < 0.0 || height < 0.0 {
        return None;
    }
    Some(if width < 1e-6 && height < 1e-6 {
        (10.0, 10.0)
    } else {
        (width.max(0.01), height.max(0.01))
    })
}

pub(crate) fn pixmap_to_thumbnail(pixmap: Pixmap) -> ImageThumbnail {
    ImageThumbnail {
        width: pixmap.width(),
        height: pixmap.height(),
        premultiplied_rgba: pixmap.take(),
    }
}

pub(crate) fn update_bounds(bounds: &mut Option<[f64; 4]>, x: f64, y: f64) {
    if !x.is_finite() || !y.is_finite() {
        return;
    }
    match bounds {
        Some(b) => {
            b[0] = b[0].min(x);
            b[1] = b[1].min(y);
            b[2] = b[2].max(x);
            b[3] = b[3].max(y);
        }
        None => *bounds = Some([x, y, x, y]),
    }
}

// Arc endpoints and any cardinal extrema visited by the unwrapped sweep.
pub(crate) fn extend_arc_bounds(
    bounds: &mut Option<[f64; 4]>,
    center: [f64; 2],
    radius: f64,
    start: f64,
    end: f64,
) {
    use std::f64::consts::{FRAC_PI_2, TAU};
    let lo = start.min(end);
    let hi = start.max(end);
    let extremes = (0..4)
        .map(|quarter| f64::from(quarter) * FRAC_PI_2)
        .filter(|&angle| (angle - lo).rem_euclid(TAU) <= hi - lo);
    for angle in [lo, hi].into_iter().chain(extremes) {
        update_bounds(
            bounds,
            center[0] + radius * angle.cos(),
            center[1] + radius * angle.sin(),
        );
    }
}
