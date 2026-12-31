//! The saved EAGLE board, without external parts, pours or generated clearances.
//! Traverse only the actual board and referenced package lands.
use super::{Drawing, Node, Placement, check_cancelled, xy};
use std::{collections::BTreeMap, sync::atomic::AtomicBool};

pub(super) fn draw(
    out: &mut Drawing,
    doc: &roxmltree::Document<'_>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let board = doc
        .root_element()
        .children()
        .find(|n| n.has_tag_name("drawing"))
        .and_then(|drawing| drawing.children().find(|n| n.has_tag_name("board")))
        .ok_or("Missing EAGLE board")?;
    for section in board.children().filter(|n| n.is_element()) {
        match section.tag_name().name() {
            "plain" => wires(out, section, cancel)?,
            "signals" => {
                for net in section.children().filter(|n| n.has_tag_name("signal")) {
                    wires(out, net, cancel)?;
                }
            }
            _ => {}
        }
    }
    contacts(out, board, cancel)
}

fn wires(out: &mut Drawing, parent: Node<'_, '_>, cancel: &AtomicBool) -> Result<(), String> {
    for n in parent.children().filter(|n| n.is_element()) {
        check_cancelled(cancel, "EAGLE routing cancelled")?;
        match n.tag_name().name() {
            "wire" => {
                wire(out, n);
            }
            "via" => {
                hole(out, n, Placement::default(), "Vias");
            }
            _ => {}
        }
    }
    Ok(())
}

fn wire(out: &mut Drawing, n: Node<'_, '_>) -> Option<()> {
    let layer = match n.attribute("layer")?.parse::<u8>().ok()? {
        1 => "Top copper",
        2..=15 => "Inner copper",
        16 => "Bottom copper",
        20 => "Board outline",
        _ => return None,
    };
    let a = xy(n, "x1", "y1")?;
    let b = xy(n, "x2", "y2")?;
    let width = n.attribute("width")?.parse().ok()?;
    let angle = n.attribute("curve").unwrap_or("0").parse::<f64>().ok()?;
    crate::eda::strip::trace(out, layer, a, b, width, angle.to_radians());
    Some(())
}

// Match the named collection and its immediate entries only. Metadata and
// nested descriptions must not shadow a referenced package.
fn members<'a, 'input>(
    node: Node<'a, 'input>,
    group: &'static str,
    item: &'static str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children()
        .filter(move |n| n.has_tag_name(group))
        .flat_map(|n| n.children())
        .filter(move |n| n.has_tag_name(item))
}

fn contacts(out: &mut Drawing, board: Node<'_, '_>, cancel: &AtomicBool) -> Result<(), String> {
    let mut packages = BTreeMap::new();
    for library in members(board, "libraries", "library") {
        let Some(lib) = library.attribute("name") else {
            continue;
        };
        for pkg in members(library, "packages", "package") {
            check_cancelled(cancel, "EAGLE routing cancelled")?;
            if let Some(name) = pkg.attribute("name") {
                packages.insert((lib, name), pkg);
            }
        }
    }
    // Repeated placements must not expand a single large package without bound.
    let mut budget = 100_000;
    for part in members(board, "elements", "element") {
        check_cancelled(cancel, "EAGLE routing cancelled")?;
        let (Some(lib), Some(name), Some(p)) = (
            part.attribute("library"),
            part.attribute("package"),
            Placement::from(part),
        ) else {
            continue;
        };
        let Some(pkg) = packages.get(&(lib, name)) else {
            continue;
        };
        for node in pkg.children() {
            if budget == 0 {
                return Ok(());
            }
            budget -= 1;
            match node.tag_name().name() {
                "smd" => {
                    smd(out, node, p);
                }
                "pad" => {
                    hole(out, node, p, "Through pads");
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn smd(out: &mut Drawing, n: Node<'_, '_>, part: Placement) -> Option<()> {
    let bottom = match n.attribute("layer")? {
        "1" => part.mirror,
        "16" => !part.mirror,
        _ => return None,
    };
    let land = Placement::from(n)?;
    let rotation = part.degrees + land.degrees;
    out.land(
        if bottom { "Bottom pads" } else { "Top pads" },
        part.map(land.at),
        xy(n, "dx", "dy")?,
        if part.mirror { -rotation } else { rotation },
        n.attribute("roundness") == Some("100"),
    );
    Some(())
}

fn hole(out: &mut Drawing, n: Node<'_, '_>, part: Placement, layer: &str) -> Option<()> {
    let at = part.map(xy(n, "x", "y")?);
    let drill = n.attribute("drill")?.parse::<f64>().ok()?;
    let diameter = n
        .attribute("diameter")
        .and_then(|d| d.parse().ok())
        .unwrap_or(drill);
    out.circle(layer, at, diameter * 0.5, true);
    if diameter > drill {
        out.circle("Drills", at, drill * 0.5, true);
    }
    Some(())
}
