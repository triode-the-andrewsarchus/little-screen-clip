//! Retain only the summary and pixels of self-contained layouts and fabrication files.
//! Files that can depend on sibling resources keep the scoped preview path.

mod easyeda;
#[cfg(test)]
mod tests;
use super::{EdaFormat, MAX_BYTES, check_cancelled, drawing::Drawing, fabrication, foreign};
use crate::{
    file_source::{FileSource, ReadCheck, read_held_snapshot},
    preview_cache::Cache,
};
use std::{
    ffi::OsString,
    os::unix::fs::FileExt,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

/// A self-contained board thumbnail without import geometry or file handles.
#[derive(Clone)]
pub struct BoardStrip {
    /// Compact description of the imported layers, parts and routing.
    pub summary: super::StripSummary,
    /// The saved overview, if the design has drawable geometry.
    pub image: Option<crate::ImageThumbnail>,
}

pub(super) const ROUTING: &str = "PCB routing";
static CACHE: Cache<(OsString, [u32; 2]), BoardStrip> = Cache::new(8 << 20);

/// A suffix hint only. The worker verifies the container and routing records.
pub fn has_routing_preview(path: &Path) -> bool {
    matches!(
        foreign::extension(path),
        Some("cpa" | "brd" | "json" | "zip" | "PcbDoc" | "CMPcbDoc" | "CSPcbDoc" | "SWPcbDoc")
    )
}

/// Try to show saved copper before starting the converter. These pixels must
/// never go into the finished board cache or replace the full import. A miss
/// (including a completed cache hit) takes the usual listing path immediately.
pub fn routing_preview(
    path: &Path,
    revision: u64,
    size: [u32; 2],
    cancel: &AtomicBool,
) -> Option<BoardStrip> {
    use crate::file_inventory::check_revision;
    check_cancelled(cancel, "Board preview cancelled").ok()?;
    if !has_routing_preview(path) {
        return None;
    }
    let (mut file, source) = ReadCheck::default().open(path, None, cancel).ok()?;
    let key = (path.file_name()?.to_owned(), size);
    if CACHE.loaded(&source, key).is_some() {
        return None;
    }
    check_revision(path, revision).ok()?;
    let strip = routing_strip(path, &mut file, size, cancel)?;
    check_cancelled(cancel, "Board preview cancelled").ok()?;
    source.check_file(&file).ok()?;
    check_revision(path, revision).ok()?;
    Some(strip)
}

fn routing_drawing(path: &Path, file: &mut std::fs::File, cancel: &AtomicBool) -> Option<Drawing> {
    // Use the same header check as full import before reading a snapshot.
    let family = board_header(file, path, false).ok().flatten()?;
    let limit = match family {
        "CADSTAR PCB archive" => 512 << 10,
        "Autodesk EAGLE PCB" | "EasyEDA Standard PCB" => 2 << 20,
        "Altium Designer PCB" | "CircuitMaker PCB" | "CircuitStudio PCB" | "SOLIDWORKS PCB" => {
            8 << 20
        }
        _ => return None,
    };
    let (bytes, _) = read_held_snapshot(file, limit).ok()?;
    let mut drawing = Drawing::new(ROUTING, family.into(), "mm");
    match family {
        "CADSTAR PCB archive" => super::cadstar::draw(&bytes, &mut drawing, cancel)?,
        "Autodesk EAGLE PCB" => {
            super::eagle::read(&mut drawing, std::str::from_utf8(&bytes).ok()?, cancel).ok()?
        }
        "EasyEDA Standard PCB" => easyeda::draw(&mut drawing, &bytes, limit, cancel)?,
        _ => super::altium::draw_routing(&bytes, &mut drawing, cancel).ok()?,
    }
    Some(drawing)
}

fn routing_strip(
    path: &Path,
    file: &mut std::fs::File,
    size: [u32; 2],
    cancel: &AtomicBool,
) -> Option<BoardStrip> {
    let mut drawing = routing_drawing(path, file, cancel)?;
    let has_copper = drawing
        .layers
        .keys()
        .any(|layer| layer.ends_with(" copper") || layer.ends_with(" pads"));
    if !has_copper {
        return None;
    }
    drawing.order_board_layers();
    let drawing = drawing.finish(&[]).ok()?;
    let image = drawing
        .render_fit(
            drawing.board_bounds.unwrap_or(drawing.bounds),
            size,
            &Default::default(),
            cancel,
        )
        .ok()?;
    Some(BoardStrip {
        summary: super::StripSummary {
            format: EdaFormat::KicadPcb,
            headline: drawing.title,
            specs: "Routing preview · Loading board…".into(),
            detail: "Partial view of saved copper while KiCad imports the layout.".into(),
        },
        image: Some(image),
    })
}

/// A signed sweep in Cartesian board coordinates. Keep the original
/// endpoints and never extrapolate unsupported turns from malformed angles.
pub(super) fn trace(
    out: &mut Drawing,
    layer: &str,
    a: [f64; 2],
    b: [f64; 2],
    width: f64,
    sweep: f64,
) {
    if sweep.abs() < 1e-6 {
        out.line(layer, a, b, width);
    } else if sweep.abs() < std::f64::consts::TAU {
        let h = 0.5 / (sweep * 0.5).tan();
        let center = [
            (a[0] + b[0]) * 0.5 - (b[1] - a[1]) * h,
            (a[1] + b[1]) * 0.5 + (b[0] - a[0]) * h,
        ];
        if let Some(path) = super::drawing::arc_path(center, a, b, sweep) {
            for segment in path.windows(2) {
                out.line(layer, segment[0], segment[1], width);
            }
        }
    }
}

/// Reuses only recognized, single-source board imports. Unrelated files with
/// an overlapping suffix still take the ordinary, companion-aware path.
///
/// # Errors
/// Propagates source changes, cancellation and import failures.
pub fn read_board_strip(
    path: &Path,
    size: [u32; 2],
    cancel: &AtomicBool,
) -> Result<Option<Arc<BoardStrip>>, String> {
    let standalone = matches!(
        EdaFormat::extension_hint(path),
        Some(
            EdaFormat::Gerber
                | EdaFormat::Excellon
                | EdaFormat::KicadPcb
                | EdaFormat::KicadFootprint
        )
    );
    let gbr = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gbr"));
    if !standalone && !gbr && !super::import_candidate(path) {
        return Ok(None);
    }
    check_cancelled(cancel, "EDA read cancelled")?;
    let (mut file, source) = ReadCheck::default().open(path, None, cancel)?;
    if !standalone
        && board_header(&file, path, gbr)
            .map_err(|e| e.to_string())?
            .is_none()
    {
        return Ok(None);
    }
    let key = (path.file_name().unwrap_or_default().to_owned(), size);
    let strip = CACHE.load(&source, key, cancel, || {
        let value = BoardStrip::from_file(path, &mut file, &source, size, cancel)?;
        let cost = value.retained_bytes();
        Ok((value, cost))
    })?;
    source.check_file(&file)?;
    Ok(Some(strip))
}

fn board_header(
    file: &std::fs::File,
    path: &Path,
    gbr: bool,
) -> std::io::Result<Option<&'static str>> {
    let mut prefix = [0; 8192];
    let n = file.read_at(&mut prefix, 0)?;
    let head = &prefix[..n];
    Ok(if gbr {
        super::is_gerber_gbr_bytes(head).then_some("Gerber")
    } else {
        foreign::detect(path, head).or_else(|| fabrication::detect(path, head))
    })
}

impl BoardStrip {
    fn from_file(
        path: &Path,
        file: &mut std::fs::File,
        source: &FileSource,
        size: [u32; 2],
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let (bytes, _) = read_held_snapshot(file, MAX_BYTES).map_err(|e| e.to_string())?;
        source.check_file(file)?;
        check_cancelled(cancel, "EDA read cancelled")?;
        // Only these importers receive a private, fixed name and a complete
        // snapshot. Gerber, for example, infers layer roles from file names.
        static IMPORTS: Cache<(&str, &str, [u32; 2]), BoardStrip> = Cache::new(4 << 20);
        let draw = || Self::render(path, &bytes, size, cancel);
        if let Some(ext) = foreign::extension(path)
            && let Some(family) = foreign::detect(path, &bytes)
        {
            let imported = IMPORTS.render(&bytes, (family, ext, size), cancel, || {
                let strip = draw()?;
                let cost = strip.retained_bytes();
                Ok((strip, cost))
            })?;
            // Each source revision still owns its own published strip.
            Ok(Arc::unwrap_or_clone(imported))
        } else {
            draw()
        }
    }

    fn render(
        path: &Path,
        bytes: &[u8],
        size: [u32; 2],
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let doc = match foreign::overview(path, bytes, false, cancel)? {
            Some(board) => board,
            None => super::parse_bytes(path, bytes, cancel)?,
        };
        let summary = doc.strip_summary();
        let image = doc.render_thumbnail(size, cancel).ok();
        Ok(BoardStrip { summary, image })
    }

    fn retained_bytes(&self) -> usize {
        let Self { summary, image } = self;
        size_of::<BoardStrip>()
            + summary.headline.capacity()
            + summary.specs.capacity()
            + summary.detail.capacity()
            + image
                .as_ref()
                .map_or(0, |img| img.premultiplied_rgba.capacity())
    }
}

#[cfg(test)]
#[test]
#[ignore = "Set LSC_ROUTING_SAMPLE to a real supported board. Needs sandboxed KiCad."]
fn routing_does_not_replace_completed_layout_or_pollute_cache() {
    let path = std::path::PathBuf::from(std::env::var_os("LSC_ROUTING_SAMPLE").unwrap());
    let revision = crate::file_inventory::current_revision(&path).unwrap();
    let token = AtomicBool::new(false);
    let size = [240, 96];
    let initial = || routing_preview(&path, revision, size, &token);
    let start = std::time::Instant::now();
    let data = initial().unwrap();
    eprintln!(
        "Routing after {:?} · {}",
        start.elapsed(),
        data.summary.headline
    );
    assert!(data.image.is_some());
    assert!(initial().is_some());
    let complete = read_board_strip(&path, size, &token).unwrap().unwrap();
    eprintln!(
        "Imported after {:?} · {}",
        start.elapsed(),
        complete.summary.specs
    );
    assert!(complete.image.is_some());
    assert_ne!(data.summary.specs, complete.summary.specs);
    assert!(initial().is_none());
}
