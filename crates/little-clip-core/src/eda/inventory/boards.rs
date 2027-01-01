use super::*;

pub(super) fn kicad(bytes: &[u8], out: &mut Inventory, cancel: &AtomicBool) -> Result {
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let root = eda_view::kicad::sexp::parse(text).map_err(|e| e.to_string())?;
    out.title = root
        .get("title_block")
        .and_then(|n| n.child_str("title"))
        .unwrap_or_default()
        .into();
    out.version = root
        .get("version")
        .and_then(|v| v.int_at(0))
        .map(|v| v.to_string())
        .unwrap_or_default();
    match root.tag() {
        Some("kicad_pcb") => kicad::pcb::metrics(&root, out, cancel)?,
        Some("kicad_sch") => {
            out.symbols = Some(root.children_named("symbol").count());
            out.components = Some(
                root.children_named("symbol")
                    .filter(|n| {
                        !n.child_str("lib_id")
                            .unwrap_or_default()
                            .starts_with("power:")
                    })
                    .count(),
            );
            out.wires = Some(root.children_named("wire").count());
            out.sheets = Some(1 + root.children_named("sheet").count());
        }
        Some("footprint" | "module") => {
            out.title = root.string_at(0).unwrap_or_default().into();
            out.footprints = Some(1);
            out.pads = Some(root.children_named("pad").count());
        }
        Some("kicad_symbol_lib") => {
            out.symbols = Some(root.children_named("symbol").count());
            out.pins = Some(
                root.children_named("symbol")
                    .flat_map(|s| s.children_named("symbol"))
                    .map(|unit| unit.children_named("pin").count())
                    .sum(),
            );
        }
        _ => return Err("Unrecognized KiCad document".into()),
    }
    Ok(())
}

pub(super) fn other(ext: &str, bytes: &[u8], out: &mut Inventory, cancel: &AtomicBool) -> Result {
    match out.format {
        "PADS binary PCB" => projects::pad_metrics(bytes, out)?,
        "Binary EAGLE schematic" => projects::eagle_metrics(bytes, out)?,
        "OrCAD Capture" | "OrCAD library" => projects::orcad_metrics(bytes, out, cancel)?,
        "NI Ultiboard" | "NI Multisim" => projects::ni_metrics(bytes, out, cancel)?,
        "Sprint Layout 6" => {
            let (n, name, _) = projects::sprint_header(&mut &bytes[..])?;
            out.boards = Some(n);
            out.title = name;
        }
        "Autodesk EAGLE PCB" | "EAGLE library" | "EAGLE schematic" => {
            super::super::eagle::metrics(ext, bytes, out)?
        }
        "LTspice Schematic" => ltspice(&spice::decode_ltspice_drawing(bytes), out),
        _ => legacy(ext, bytes, out, cancel)?,
    }
    Ok(())
}

fn ltspice(text: &str, out: &mut Inventory) {
    let mut parts = 0;
    let mut wires = 0;
    for line in text.lines() {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("Version") => out.version = words.next().unwrap_or_default().into(),
            Some("SYMBOL") => parts += 1,
            Some("WIRE") => wires += 1,
            _ => {}
        }
    }
    out.components = Some(parts);
    out.wires = Some(wires);
}

fn legacy(ext: &str, bytes: &[u8], out: &mut Inventory, cancel: &AtomicBool) -> Result {
    if bytes.contains(&0) {
        return Ok(());
    }
    let text = String::from_utf8_lossy(bytes);
    let count = |s: &str| {
        text.lines()
            .filter(|l| l.trim_start().starts_with(s))
            .count()
    };
    match out.format {
        "BoardView" => board_view(&text, out),
        "pcb-rnd" => crate::eda::layout::board_metrics(&text, out, cancel)?,
        "CADSTAR PCB archive" | "CADSTAR schematic" => crate::eda::cadstar::metrics(&text, out)?,
        "gEDA / Lepton PCB" => {
            out.components = Some(count("Element[") + count("Element("));
            out.vias = Some(count("Via[") + count("Via("));
            out.nets = Some(count("Net(") + count("Net["));
        }
        "Legacy KiCad PCB" => {
            out.copper = text
                .lines()
                .find_map(|l| l.strip_prefix("LayerCount ")?.trim().parse().ok());
            out.components = Some(count("$MODULE "));
            out.nets = Some(count("$EQUIPOT"));
        }
        "Legacy KiCad schematic" => {
            out.components = Some(count("$Comp"));
            out.wires = Some(count("Wire Wire Line"));
            out.sheets = text.lines().find_map(|line| {
                line.strip_prefix("Sheet ")?
                    .split_whitespace()
                    .nth(1)?
                    .parse()
                    .ok()
            });
        }
        "gEDA / Lepton" if ext == "sym" => {
            out.symbols = Some(1);
            out.pins = Some(count("P "));
        }
        "gEDA / Lepton" => {
            out.components = Some(count("C "));
            out.wires = Some(count("N "));
        }
        "Qucs / Qucs-S" => qucs(&text, out),
        "PADS Layout" | "PADS PowerLogic" | "PADS Logic" => pads(&text, out, cancel)?,
        _ => {}
    }
    Ok(())
}

fn board_view(text: &str, out: &mut Inventory) {
    let mut nets = HashSet::new();
    let mut parts = HashSet::new();
    for row in text.lines().map(str::trim) {
        let Some((key, value)) = row.split_once(char::is_whitespace) else {
            continue;
        };
        let value = value.trim();
        match key {
            "PIN_NET" if !value.is_empty() && value != "0" => {
                nets.insert(value);
            }
            "PART_NAME" if !value.is_empty() => {
                parts.insert(value);
            }
            "NETS:" => out.nets = value.parse().ok(),
            "PARTS:" => out.components = value.parse().ok(),
            "PINS:" => out.pins = value.parse().ok(),
            "PIN_ID" => *out.pins.get_or_insert(0) += 1,
            _ => {}
        }
    }
    if !parts.is_empty() {
        out.components = Some(parts.len());
    }
    if !nets.is_empty() {
        out.nets = Some(nets.len());
    }
}

fn qucs(text: &str, out: &mut Inventory) {
    let mut group = "";
    let mut parts = 0;
    let mut wires = 0;
    for line in text.lines().map(str::trim) {
        match line {
            "<Components>" | "<Wires>" => group = line,
            line if line.starts_with("</") => group = "",
            line if line.starts_with('<') => {
                parts += usize::from(group == "<Components>");
                wires += usize::from(group == "<Wires>");
            }
            _ => {}
        }
    }
    out.components = Some(parts);
    out.wires = Some(wires);
}

fn placement(mut words: std::str::SplitAsciiWhitespace<'_>, board: bool) -> bool {
    if board {
        return matches!(words.nth(4), Some("G" | "U")) && matches!(words.next(), Some("M" | "N"));
    }
    words.clone().count() >= 13
        && words.nth(1).and_then(|s| s.parse::<f64>().ok()).is_some()
        && words.next().and_then(|s| s.parse::<f64>().ok()).is_some()
}

fn pads(text: &str, out: &mut Inventory, cancel: &AtomicBool) -> Result {
    let mut nets = HashSet::new();
    let mut parts = false;
    let mut placements = 0;
    for (i, line) in text.lines().enumerate() {
        if i.is_multiple_of(4096) {
            check_cancelled(cancel, "PADS inventory cancelled")?
        }
        let mut words = line.split_ascii_whitespace();
        match words.next() {
            Some("*SHT*") => *out.sheets.get_or_insert(0) += 1,
            Some("*SIGNAL*") => {
                if let Some(name) = words.next() {
                    nets.insert(name);
                }
            }
            Some("MAXIMUMLAYER") => out.copper = words.next().and_then(|s| s.parse().ok()),
            Some("*PART*") => parts = true,
            Some("*REMARK*") => {}
            Some(section) if section.starts_with('*') => parts = false,
            // Placement rows contain part type, x/y, angle, glue and mirror
            // flags. Attribute and label records follow in the same section.
            Some(_) if parts && placement(words, out.format == "PADS Layout") => placements += 1,
            _ => {}
        }
    }
    out.components = (placements > 0).then_some(placements);
    out.nets = (!nets.is_empty()).then_some(nets.len());
    Ok(())
}
