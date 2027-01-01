//! NI Electronics Workbench compressed XML. Each block owns a separate
//! PKWare DCL stream with an advertised compressed and expanded length.
use super::{AtomicBool, Drawing, Read, check_cancelled, count, take, xml};
use roxmltree::Node;
pub(super) const MSM: &[u8] = b"MSMCompressedElectronicsWorkbenchXML";
pub(super) const ULTI: &[u8] = b"CompressedElectronicsWorkbenchXML";

fn decode(data: &[u8], limit: u64, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
    let mut src = data
        .strip_prefix(MSM)
        .or_else(|| data.strip_prefix(ULTI))
        .ok_or("Bad NI header")?;
    let size = u64::from_le_bytes(take(&mut src, 8)?.try_into().unwrap());
    if !(1..=limit).contains(&size) {
        return Err("NI XML exceeds preview limit".into());
    }
    let mut out = Vec::new();
    for _ in 0..512 {
        check_cancelled(cancel, "NI project cancelled")?;
        let length = count(&mut src)?;
        let packed = count(&mut src)?;
        let end = out.len().checked_add(length).ok_or("NI length overflow")?;
        if length == 0 || end > size as usize {
            return Err("Invalid NI block length".into());
        }
        let block = take(&mut src, packed)?;
        expand(block, &mut out, end, cancel)?;
        if end == size as usize {
            return Ok(out);
        }
    }
    Err("Exceeded NI block budget".into())
}

fn expand(block: &[u8], out: &mut Vec<u8>, end: usize, cancel: &AtomicBool) -> Result<(), String> {
    let mut reader = explode::ExplodeReader::new(block);
    let mut buf = [0; 32768];
    loop {
        check_cancelled(cancel, "NI project cancelled")?;
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        if n > end - out.len() {
            return Err("NI XML exceeded block length".into());
        }
        out.extend_from_slice(&buf[..n]);
    }
    if out.len() != end {
        return Err("Incomplete NI block".into());
    }
    Ok(())
}

fn text(node: Node<'_, '_>, key: &str) -> String {
    let s = node.attribute(key).unwrap_or_default();
    s.strip_prefix("&ASC")
        .or_else(|| s.strip_prefix("&UNI"))
        .unwrap_or(s)
        .chars()
        .take(128)
        .collect()
}
fn pos(node: Node<'_, '_>, x: &str, y: &str) -> Option<[f64; 2]> {
    Some([
        node.attribute(x)?.parse().ok()?,
        -node.attribute(y)?.parse::<f64>().ok()?,
    ])
}

fn link(node: Node<'_, '_>, out: &mut Drawing) {
    let Some(points) = node.children().find(|n| n.has_tag_name("Points")) else {
        return;
    };
    let mut last = None;
    for p in points.children().filter_map(|n| pos(n, "X", "Y")) {
        if let Some(from) = last {
            out.line("Wires", from, p, 0.)
        }
        last = Some(p);
    }
}

fn project_node<'a>(doc: &'a roxmltree::Document<'_>) -> Result<Node<'a, 'a>, String> {
    doc.descendants()
        .find(|n| n.has_tag_name("Project"))
        .ok_or_else(|| "Missing NI Project".into())
}

pub(in crate::eda) fn metrics(
    data: &[u8],
    out: &mut crate::eda::Inventory,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let bytes = decode(data, 4 << 20, cancel)?;
    let doc = xml(&bytes)?;
    let project = project_node(&doc)?;
    out.title = text(project, "Name");
    out.version = text(project, "ProgramVersion");
    let count = |tag: &str| {
        project
            .descendants()
            .filter(|n| n.has_tag_name(tag))
            .count()
    };
    if data.starts_with(ULTI) {
        out.layers = Some(count("LayerInfo"));
    } else {
        out.components = Some(count("CIITSymbolComp"));
        out.wires = Some(count("CIITLinkComp"));
    }
    Ok(())
}

pub(super) fn project(data: &[u8], out: &mut Drawing, cancel: &AtomicBool) -> Result<(), String> {
    let bytes = decode(data, 16 << 20, cancel)?;
    let doc = xml(&bytes)?;
    let project = project_node(&doc)?;
    let title = text(project, "Name");
    if !title.is_empty() {
        out.title = title
    }
    for key in ["AppName", "ProgramVersion", "ProjectID"] {
        let value = text(project, key);
        if !value.is_empty() {
            out.details.push((key.into(), value))
        }
    }
    schematic(project, out, data.starts_with(ULTI), cancel)
}

fn schematic(
    project: Node<'_, '_>,
    out: &mut Drawing,
    ultiboard: bool,
    cancel: &AtomicBool,
) -> Result<(), String> {
    out.units = "units";
    let mut origin = None;
    let mut reference = String::new();
    for node in project.descendants().filter(|n| n.is_element()) {
        check_cancelled(cancel, "Electronics Workbench cancelled")?;
        match node.tag_name().name() {
            "CIITLinkComp" if node.attribute("Hidden") != Some("1") => link(node, out),
            "CIITSymbolComp" => {
                origin = pos(node, "Transformer-M20", "Transformer-M21");
                reference.clear()
            }
            "CIITSymTextCompName" => {
                reference = text(node, "Output");
                if let Some(at) = origin {
                    out.label("Parts", at, &reference)
                }
            }
            "CIITSymTextCompValue" if !reference.is_empty() && out.details.len() < 4096 => {
                out.details.push((reference.clone(), text(node, "Output")));
            }
            "LayerInfo" if ultiboard && out.details.len() < 1024 => {
                out.details.push(("Layer".into(), text(node, "Name")));
            }
            _ => {}
        }
    }
    if !out.is_empty() {
        out.notes.push("Schematic wire paths and component origins only. Multiple sheets can overlap. Symbol artwork and simulation are omitted.".into())
    }
    Ok(())
}
