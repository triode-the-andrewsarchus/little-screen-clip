//! Saved device descriptions only. Keep includes and external bindings as labels.
pub(super) mod dtb;
mod dts;
mod svd;
#[cfg(test)]
mod tests;
mod tree;

use super::{AtomicBool, File, Inspection, MAX_ROWS, Ordering, Report, bytes, graph::Diagram};

/// Row-aligned register layout. Width zero indicates a row with no bit map.
/// A register has empty bits, its fields carry their selected positions.
pub struct RegisterLayout {
    pub width: u16,
    pub bits: Vec<u16>,
}

const MAGIC: [u8; 4] = 0xd00dfeed_u32.to_be_bytes();

/// Distinguish textual device trees from DTS audio using the pinned prefix.
pub fn recognizes(ext: &str, header: &[u8]) -> bool {
    if ext == "dtb" {
        return header.starts_with(&MAGIC);
    }
    if header
        .iter()
        .any(|b| b.is_ascii_control() && !b.is_ascii_whitespace())
    {
        return false;
    }
    let text = match std::str::from_utf8(header) {
        Ok(s) => s,
        Err(e) if e.error_len().is_none() => {
            std::str::from_utf8(&header[..e.valid_up_to()]).unwrap_or_default()
        }
        Err(_) => return false,
    }
    .trim_start_matches('\u{feff}')
    .trim_start();
    match ext {
        "dts" => {
            text.contains("/dts-v1/")
                || text.lines().any(|line| {
                    line.trim_start()
                        .strip_prefix('/')
                        .is_some_and(|s| s.trim_start().starts_with('{'))
                })
        }
        "dtsi" => text.contains('{') || text.starts_with(['/', '#', '&']),
        "svd" => text.starts_with('<'),
        _ => false,
    }
}

pub(super) fn read(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    check(cancel)?;
    let input = bytes(file, 8 << 20)?;
    if !recognizes(ext, &input) {
        return Err("Unrecognized hardware description".into());
    }
    let mut report = match ext {
        "dtb" => dtb::parse(&input, cancel)?,
        "dts" | "dtsi" => dts::parse(
            std::str::from_utf8(&input).map_err(|e| e.to_string())?,
            ext,
            cancel,
        )?,
        "svd" => svd::parse(&input, cancel)?,
        _ => return Err("Unknown hardware format".into()),
    };
    if let super::Visual::Graph(g) = &report.visual {
        report.branches = outline(g);
    }
    Ok(Inspection {
        report,
        image: None,
    })
}

/// A subtree occupies consecutive rows because both readers walk in preorder.
pub struct Branch {
    pub depth: usize,
    pub end: usize,
}

fn outline(g: &super::graph::Graph) -> Vec<Branch> {
    let mut spans: Vec<Branch> = Vec::with_capacity(g.nodes.len());
    for (i, node) in g.nodes.iter().enumerate() {
        let depth = node.parent.map_or(0, |p| spans[p].depth + 1);
        spans.push(Branch { depth, end: i + 1 });
    }
    for (i, node) in g.nodes.iter().enumerate().rev() {
        if let Some(parent) = node.parent {
            spans[parent].end = spans[parent].end.max(spans[i].end);
        }
    }
    spans
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Hardware preview cancelled".into());
    }
    Ok(())
}

fn number(text: &str) -> Option<u64> {
    if let Some(s) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        u64::from_str_radix(s, 16).ok()
    } else if let Some(s) = text.strip_prefix('#').or_else(|| text.strip_prefix("0b")) {
        u64::from_str_radix(s, 2).ok()
    } else {
        text.parse().ok()
    }
}
