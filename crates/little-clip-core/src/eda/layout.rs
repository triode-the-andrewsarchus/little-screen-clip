//! Text-based pcb-rnd board and PADS Logic schematic imports.
mod lihata;
pub(super) use lihata::metrics as board_metrics;
mod logic;

use super::{MAX_BYTES, check_cancelled, drawing::Drawing, fabrication::Placement};
use std::{path::Path, sync::atomic::AtomicBool};

type Point = [f64; 2];
const CANCELLED: &str = "Design preview cancelled";

/// Distinguish Lihata boards from PCB configuration trees and PADS Logic
/// sheets from layout exports, LTspice drawings and generic text.
pub fn detect(path: &Path, prefix: &[u8]) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let prefix = &prefix[..prefix.len().min(8192)];
    let head = prefix
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(prefix)
        .trim_ascii_start();
    match ext.as_str() {
        "lht"
            if head
                .strip_prefix(b"ha:pcb-rnd-board-v")?
                .first()?
                .is_ascii_digit() =>
        {
            Some("pcb-rnd")
        }
        "asc" | "sch" | "txt" if head.starts_with(b"*PADS-LOGIC-V") => Some("PADS Logic"),
        "asc" | "sch" | "txt" if head.starts_with(b"*PADS-POWERLOGIC-V") => Some("PADS PowerLogic"),
        _ => None,
    }
}

/// Read one self-contained board or the first sheet of a schematic export.
///
/// # Errors
/// Returns an error for unsupported syntax, resource limits or cancellation.
pub fn read(path: &Path, bytes: &[u8], cancel: &AtomicBool) -> Result<Drawing, String> {
    check_cancelled(cancel, CANCELLED)?;
    let format = detect(path, bytes).ok_or("Unrecognized layout header")?;
    if bytes.len() > MAX_BYTES || bytes.contains(&0) {
        return Err("Expected a bounded text design".into());
    }
    let text = String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes));
    let title = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut drawing = Drawing::new(format, title, "mm");
    if format == "pcb-rnd" {
        lihata::read(&mut drawing, &text, cancel)?;
    } else {
        logic::read(&mut drawing, &text, cancel)?;
    }
    if drawing.is_empty() {
        return Err("No supported drawing objects in this design".into());
    }
    Ok(drawing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lihata_uses_declared_units_and_rejects_unbalanced_data() {
        let text=b"ha:pcb-rnd-board-v6 {ha:data {li:layers {ha:signal {li:objects {ha:line.1 {x1=0; y1=0; x2=1000mil; y2=500um; thickness=10mil;}}}}}}";
        let path = Path::new("board.lht");
        let cancel = AtomicBool::new(false);
        let drawing = read(path, text, &cancel).unwrap().finish(text).unwrap();
        assert_eq!(drawing.layers["signal"], 1);
        assert!((drawing.bounds[2] - 25.4).abs() < 1e-8);
        assert_eq!(drawing.bounds[3], 0.5);
        assert!(read(path, &text[..text.len() - 1], &cancel).is_err());
        assert!(detect(path, b"ha:pcb-rnd-conf-v1 { }").is_none());
    }

    #[test]
    fn logic_draws_local_decal_and_signals_without_joining_sheets() {
        let text=b"*PADS-LOGIC-V9.0* DESIGN EXPORT FILE\n*SCH*\nUNITS 0\n*SHT* 1 a\n*CAEDECAL*\nRES 0 0\nTIMESTAMP now\nOPEN 2 4 255\n-100 0\n100 0\n*PART*\nR1 RES 0 0 0 0 0 0 0 0 0 0 0 0\n*SIGNAL* NET1\nR1.1 R2.1 3 0\n100 0\n200 0\n200 100\n*SHT* 2 b\n*SIGNAL* NET2\nX Y 2 0\n0 0\n10 10\n";
        let path = Path::new("export.asc");
        let drawing = read(path, text, &AtomicBool::new(false)).unwrap();
        assert_eq!(drawing.layers["Signals"], 2);
        assert_eq!(drawing.layers["Parts"], 1);
        assert_eq!(drawing.layers["Symbols"], 1);
        assert!(detect(path, b"*PADS-LAYOUT-V9.0*").is_none());
        assert!(detect(path, b"Version 4\nSHEET 1 840 680\n").is_none());
        assert!(read(path, text, &AtomicBool::new(true)).is_err());
    }
}
