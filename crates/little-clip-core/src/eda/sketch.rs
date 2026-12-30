//! Inspect saved SolveSpace coordinates and Grasshopper graph layouts.
//! No constraint solver, plugin, linked project, script or document code runs.
mod binary;
mod graph;
mod solvespace;
#[cfg(test)]
mod tests;

use super::{MAX_BYTES, check_cancelled, drawing::Drawing};
use flate2::read::DeflateDecoder;
use std::{io::Read, path::Path, sync::atomic::AtomicBool};

const CANCELLED: &str = "Sketch preview cancelled";
const SOLVESPACE: &[u8] = b"\xb1\xb2\xb3SolveSpaceREV";

/// Identify a SolveSpace save or Grasshopper definition from its archive header.
pub fn detect(path: &Path, prefix: &[u8]) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let prefix = &prefix[..prefix.len().min(8192)];
    match ext.as_str() {
        "slvs" if prefix.starts_with(SOLVESPACE) => Some("SolveSpace"),
        "ghx"
            if prefix.windows(20).any(|w| w == br#"<Archive name="Root""#)
                && prefix.windows(14).any(|w| w == b"ArchiveVersion") =>
        {
            Some("Grasshopper XML")
        }
        "gh" => {
            let mut head = [0; 32];
            DeflateDecoder::new(prefix).read_exact(&mut head).ok()?;
            (head.starts_with(b"\x04Root\xff\xff\xff\xff")
                && head[17..].starts_with(b"\x0eArchiveVersion"))
            .then_some("Grasshopper")
        }
        _ => None,
    }
}

/// Draw saved XY entities or linked component boxes from one snapshot.
///
/// # Errors
/// Rejects unsupported headers, malformed or excessive data and cancellation.
pub fn read(path: &Path, bytes: &[u8], cancel: &AtomicBool) -> Result<Drawing, String> {
    check_cancelled(cancel, CANCELLED)?;
    if bytes.len() > MAX_BYTES {
        return Err("Sketch input exceeds 32 MiB".into());
    }
    let label = detect(path, bytes).ok_or("Unrecognized sketch format")?;
    let title = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut drawing = Drawing::new(
        label,
        title,
        if label == "SolveSpace" { "mm" } else { "px" },
    );
    match label {
        "SolveSpace" => solvespace::draw(&mut drawing, &bytes[3..], cancel)?,
        "Grasshopper XML" => graph::xml(bytes, &mut drawing, cancel)?,
        _ => {
            let mut data = Vec::new();
            DeflateDecoder::new(bytes)
                .take(MAX_BYTES as u64 + 1)
                .read_to_end(&mut data)
                .map_err(|e| e.to_string())?;
            if data.len() > MAX_BYTES {
                return Err("Expanded Grasshopper data exceeds 32 MiB".into());
            }
            binary::parse(&data, cancel)?.draw(&mut drawing, cancel)?;
        }
    }
    if drawing.is_empty() {
        return Err("No supported saved objects in this sketch".into());
    }
    Ok(drawing)
}
