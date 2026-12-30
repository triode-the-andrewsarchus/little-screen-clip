//! Convert a selected foreign board to a transient KiCad drawing. The importer
//! receives a snapshot in a private namespace, never its source path or project.
mod easyeda;
mod pro;
pub use pro::EasyEdaLayout;
pub(super) use pro::overview;
#[cfg(test)]
mod tests;

use super::{Document, MAX_BYTES, check_cancelled, kicad::pcb, source_compare::Drawing};
pub(super) use easyeda::easyeda_kind;
use std::{
    ffi::OsString,
    os::unix::fs::FileExt,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

const PREFIX: usize = 8192;
const COMPOUND: &[u8] = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1";

fn extension(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?;
    [
        "brd", "pcb", "asc", "cpa", "fab", "txt", "json", "epro", "zip", "PcbDoc", "CMPcbDoc",
        "CSPcbDoc", "SWPcbDoc",
    ]
    .into_iter()
    .find(|key| key.eq_ignore_ascii_case(ext))
}

/// Cheap candidate filter. Many of these suffixes also denote unrelated data.
pub fn candidate(path: &Path) -> bool {
    extension(path).is_some()
}

/// A self-contained board thumbnail without import geometry or file handles.
pub struct BoardStrip {
    /// Compact description of the imported layers, parts and routing.
    pub summary: super::StripSummary,
    /// The saved overview, if the design has drawable geometry.
    pub image: Option<crate::ImageThumbnail>,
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
    use crate::{
        file_source::{ReadCheck, read_held_snapshot},
        preview_cache::Cache,
    };
    static CACHE: Cache<(OsString, [u32; 2]), BoardStrip> = Cache::new(8 << 20);
    if !candidate(path) {
        return Ok(None);
    }
    check_cancelled(cancel, "EDA read cancelled")?;
    let (mut file, source) = ReadCheck::default().open(path, None, cancel)?;
    let mut prefix = [0; PREFIX];
    let n = file.read_at(&mut prefix, 0).map_err(|e| e.to_string())?;
    if detect(path, &prefix[..n]).is_none() {
        return Ok(None);
    }
    let key = (path.file_name().unwrap_or_default().to_owned(), size);
    let strip = CACHE.load(&source, key, cancel, || {
        let (bytes, _) = read_held_snapshot(&mut file, MAX_BYTES).map_err(|e| e.to_string())?;
        source.check_file(&file)?;
        check_cancelled(cancel, "EDA read cancelled")?;
        BoardStrip::render(path, &bytes, size, cancel)
    })?;
    source.check_file(&file)?;
    Ok(Some(strip))
}

impl BoardStrip {
    fn render(
        path: &Path,
        bytes: &[u8],
        size: [u32; 2],
        cancel: &AtomicBool,
    ) -> Result<(Self, usize), String> {
        let doc = match overview(path, bytes, false, cancel)? {
            Some(board) => board,
            None => read(path, bytes, cancel)?,
        };
        let summary = doc.strip_summary();
        let image = doc.render_thumbnail(size, cancel).ok();
        let cost = size_of::<BoardStrip>()
            + summary.headline.capacity()
            + summary.specs.capacity()
            + summary.detail.capacity()
            + image
                .as_ref()
                .map_or(0, |img| img.premultiplied_rgba.capacity());
        Ok((BoardStrip { summary, image }, cost))
    }
}

/// Identify a supported layout from its suffix and at most eight KiB of header.
pub fn detect(path: &Path, prefix: &[u8]) -> Option<&'static str> {
    let bytes = &prefix[..prefix.len().min(PREFIX)];
    let ext = extension(path)?;
    if bytes.starts_with(COMPOUND) {
        return match ext {
            "PcbDoc" => Some("Altium Designer PCB"),
            "CMPcbDoc" => Some("CircuitMaker PCB"),
            "CSPcbDoc" => Some("CircuitStudio PCB"),
            "SWPcbDoc" => Some("SOLIDWORKS PCB"),
            _ => None,
        };
    }
    let head = bytes
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(bytes)
        .trim_ascii_start();
    match ext {
        "brd" => brd(bytes, head),
        "pcb" | "asc" if pads_layout(head) => Some("PADS Layout"),
        "pcb" => pcb_ascii(head),
        "cpa" if head.starts_with(b"(CADSTARPCB") => Some("CADSTAR PCB archive"),
        "fab" | "txt" if fabmaster(head) => Some("Fabmaster PCB"),
        "json" if easyeda_kind(head) == Some(3) => Some("EasyEDA Standard PCB"),
        "epro" | "zip" => easyeda::archive_label(path, bytes),
        _ => None,
    }
}

fn brd(bytes: &[u8], head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"PCBNEW-BOARD Version ") {
        return Some("Legacy KiCad PCB");
    }
    // Allegro normally includes "all" at offset 0xf8. Database repairs and
    // newer releases can replace this string. Check the family word and marker.
    if (bytes.get(0xf8..0xfb) == Some(b"all") && bytes[..32].contains(&0))
        || (matches!(bytes.get(2..4), Some([0x13..=0x15, 0]))
            && bytes.get(24..28) == Some(b"\n\r\n\0"))
    {
        return Some("Cadence Allegro PCB");
    }
    // A long EAGLE layer table often pushes <board> beyond the probe budget.
    let text = String::from_utf8_lossy(head);
    (head.starts_with(b"<") && text.contains("<eagle ") && text.contains("<drawing>"))
        .then_some("Autodesk EAGLE PCB")
}

fn pcb_ascii(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"ACCEL_ASCII") {
        return Some("P-CAD PCB");
    }
    head.split(|ch| *ch == b'\n')
        .take(20)
        .any(|line| {
            let line = line.trim_ascii_start();
            line.starts_with(b"PCB[") || line.starts_with(b"PCB(")
        })
        .then_some("gEDA / Lepton PCB")
}

fn pads_layout(head: &[u8]) -> bool {
    let Some(header) = head.strip_prefix(b"!PADS-") else {
        return false;
    };
    // PADS Logic and LTspice also write .asc files.
    header.starts_with(b"POWERPCB-")
        || header.starts_with(b"PCB-")
        || header.starts_with(b"LAYOUT-")
}

fn fabmaster(bytes: &[u8]) -> bool {
    bytes.split(|ch| *ch == b'\n').take(100).any(|line| {
        let Some(columns) = line.strip_prefix(b"A!") else {
            return false;
        };
        columns
            .split(|ch| *ch == b'!')
            .filter(|field| {
                matches!(
                    *field,
                    b"REFDES"
                        | b"COMP_CLASS"
                        | b"NET_NAME"
                        | b"PIN_NUMBER"
                        | b"COMP_PART_NUMBER"
                        | b"SYM_NAME"
                        | b"CLASS"
                        | b"SUBCLASS"
                )
            })
            .take(2)
            .count()
            == 2
    })
}

struct Converted {
    family: &'static str,
    bytes: Vec<u8>,
}

fn convert(path: &Path, bytes: &[u8], cancel: &AtomicBool) -> Result<Converted, String> {
    check_cancelled(cancel, "Board import cancelled")?;
    if bytes.len() > MAX_BYTES {
        return Err("PCB exceeds the 32 MiB import limit".into());
    }
    let family = detect(path, bytes).ok_or("Unrecognized PCB header")?;
    let ext = extension(path).ok_or("Unknown PCB extension")?;
    let (ext, snapshot) = match ext {
        "epro" | "zip" => easyeda::project(bytes)?,
        // KiCad selects the ASCII importer by the temporary file extension.
        "pcb" if family == "PADS Layout" => ("asc", bytes.to_vec()),
        _ => (ext, bytes.to_vec()),
    };
    import_snapshot(family, ext, snapshot, cancel)
}

fn import_snapshot(
    family: &'static str,
    ext: &str,
    snapshot: Vec<u8>,
    cancel: &AtomicBool,
) -> Result<Converted, String> {
    check_cancelled(cancel, "Board import cancelled")?;
    let input = format!("/board.{ext}");
    let output = crate::model3d::conversion_sandbox("/tmp")?
        .max_output_bytes(MAX_BYTES)
        .args([
            "--ro-bind",
            "/usr/bin/kicad-cli",
            "/usr/bin/kicad-cli",
            "--ro-bind-try",
            "/usr/bin/_pcbnew.kiface",
            "/usr/bin/_pcbnew.kiface",
            "--ro-bind-try",
            "/usr/share/kicad/schemas",
            "/usr/share/kicad/schemas",
            "--ro-bind-data",
            "0",
            &input,
            "--",
            "/shell",
            "-ec",
            r#"/usr/bin/kicad-cli pcb import "$1" --output /tmp/board.kicad_pcb >&2
exec /print /tmp/board.kicad_pcb"#,
            "/shell",
            &input,
        ])
        .stdin_bytes(snapshot)
        .run_cancellable(cancel)
        .map_err(|e| format!("{family} needs KiCad 10 or later and bubblewrap ({e})"))?;
    check_cancelled(cancel, "Board import cancelled")?;
    if output.stdout_truncated {
        return Err("Converted layout exceeds 32 MiB".into());
    }
    if !output.status.success() || !output.stdout.starts_with(b"(kicad_pcb") {
        return Err(format!(
            "Could not import {family} with kicad-cli (KiCad 10+ required). {}",
            output.stderr_lossy().trim()
        ));
    }
    Ok(Converted {
        family,
        bytes: output.stdout,
    })
}

/// Import a single layout for inspection with the existing layer and net tools.
///
/// # Errors
/// Reports missing tools, unsupported files, conversion limits or cancellation.
pub fn read(path: &Path, bytes: &[u8], cancel: &AtomicBool) -> Result<Document, String> {
    if let Some(project) = pro::overview(path, bytes, true, cancel)? {
        return Ok(project);
    }
    let converted = convert(path, bytes, cancel)?;
    board(converted, cancel)
}

fn board(converted: Converted, cancel: &AtomicBool) -> Result<Document, String> {
    let mut board = pcb::KicadPcbDocument::parse(&converted.bytes, cancel)?;
    board.imported_from = Some(converted.family);
    board.source_excerpt.insert_str(
        0,
        &format!(
            "; {} · KiCad conversion for inspection. Some objects and rules may be omitted.\n",
            converted.family
        ),
    );
    Ok(Document::KicadPcb(Box::new(board)))
}

pub(super) fn comparison(
    path: &Path,
    bytes: &[u8],
    cancel: &AtomicBool,
) -> Result<Drawing, String> {
    let converted = convert(path, bytes, cancel)?;
    let mut drawing = pcb::comparison_drawing(&converted.bytes, cancel)?;
    drawing.warnings.push(format!(
        "{} · Comparing imported KiCad geometry. Conversion can omit or approximate objects.",
        converted.family
    ));
    Ok(drawing)
}
