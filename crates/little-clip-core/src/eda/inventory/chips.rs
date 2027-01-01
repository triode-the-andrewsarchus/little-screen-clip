//! Read mask library declarations without launching KLayout, resolving
//! macros, expanding repetitions or looking for a neighboring technology file.
use super::*;

pub(super) fn read(data: &[u8], out: &mut Inventory, cancel: &AtomicBool) -> Result {
    match out.format {
        "GDSII" => gds(data, out, cancel)?,
        "OASIS" => {
            // OASIS START followed by a short version string. Cells may
            // live in compressed blocks, so scanning for CELL tags is unsafe.
            // https://github.com/heitzmann/gdstk/blob/main/src/library.cpp
            if let Some(header) = data.strip_prefix(b"%SEMI-OASIS\r\n\x01")
                && let Some((&n, start)) = header.split_first()
                && n <= 32
                && let Some(v) = start.get(..usize::from(n))
            {
                out.version = String::from_utf8_lossy(v).into_owned();
            }
        }
        "Caltech CIF" => caltech(&String::from_utf8_lossy(data), out),
        _ => exchange(&String::from_utf8_lossy(data), out),
    }
    Ok(())
}

// Record numbers https://github.com/heitzmann/gdstk/blob/main/include/gdstk/gdsii.hpp
fn gds(mut data: &[u8], out: &mut Inventory, cancel: &AtomicBool) -> Result {
    let mut cells = 0;
    let mut layers = HashSet::new();
    while let [hi, lo, tag, kind, ..] = data {
        check_cancelled(cancel, "GDS inventory cancelled")?;
        let len = usize::from(u16::from_be_bytes([*hi, *lo]));
        if len < 4 || len > data.len() || !len.is_multiple_of(2) {
            return Err("Invalid GDS record length".into());
        }
        match (*tag, *kind, &data[4..len]) {
            (0, 2, [a, b]) => out.version = u16::from_be_bytes([*a, *b]).to_string(),
            (2, 6, text) => out.title = String::from_utf8_lossy(text).trim_end_matches('\0').into(),
            (5, 2, _) => cells += 1,
            (13, 2, [a, b]) => {
                layers.insert(u16::from_be_bytes([*a, *b]));
            }
            (4, 0, []) => {
                out.cells = Some(cells);
                out.layers = Some(layers.len());
                return Ok(());
            }
            _ => {}
        }
        data = &data[len..];
    }
    Err("Missing GDS ENDLIB record".into())
}

fn caltech(text: &str, out: &mut Inventory) {
    let mut cells = 0;
    let mut layers = HashSet::new();
    // A comment may span records. Skip it instead of treating commented
    // symbol definitions and layer changes as live declarations.
    let mut depth = 0usize;
    let mut command = String::new();
    for c in text.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth > 0 => {}
            ';' => {
                let token = command.trim();
                if token.starts_with("DS") {
                    cells += 1;
                }
                if let Some(layer) = token.strip_prefix('L') {
                    layers.insert(layer.trim().to_owned());
                }
                command.clear();
            }
            _ => command.push(c),
        }
    }
    out.cells = Some(cells);
    out.layers = Some(layers.len());
}

fn exchange(text: &str, out: &mut Inventory) {
    let mut macros = 0;
    let mut layers = HashSet::new();
    for line in text.lines() {
        let code = line.split('#').next().unwrap_or_default();
        let mut words = code.split_ascii_whitespace();
        let (Some(key), Some(value)) = (words.next(), words.next()) else {
            continue;
        };
        let value = value.trim_end_matches(';');
        match key.to_ascii_uppercase().as_str() {
            "VERSION" => out.version = value.into(),
            "DESIGN" => out.title = value.into(),
            "MACRO" => macros += 1,
            "LAYER" => {
                layers.insert(value);
            }
            "COMPONENTS" => out.components = value.parse().ok(),
            "NETS" => out.nets = value.parse().ok(),
            "PINS" => out.pins = value.parse().ok(),
            "VIAS" => out.vias = value.parse().ok(),
            _ => {}
        }
    }
    if out.format == "LEF" {
        out.cells = Some(macros);
    }
    if !layers.is_empty() {
        out.layers = Some(layers.len());
    }
}
