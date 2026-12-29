//! File-local sheet exchange records. No network images, model paths or actions.
use super::{Drawing, Point, check_cancelled, mark};
use std::sync::atomic::AtomicBool;

pub(super) fn easy(title: String, text: &str, cancel: &AtomicBool) -> Result<Drawing, String> {
    let root: serde_json::Value =
        serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    let first = &root["schematics"][0];
    let data = if first.is_null() {
        &root
    } else {
        &first["dataStr"]
    };
    let decoded;
    let sheet = if let Some(s) = data.as_str() {
        decoded = serde_json::from_str::<serde_json::Value>(s).map_err(|e| e.to_string())?;
        &decoded
    } else {
        data
    };
    let title = first["title"]
        .as_str()
        .map(|t| t.chars().take(132).collect())
        .unwrap_or(title);
    let mut d = Drawing::new("EasyEDA schematic", title, "sheet units");
    let shapes = sheet["shape"].as_array().ok_or("Missing EasyEDA objects")?;
    for record in shapes.iter().filter_map(serde_json::Value::as_str) {
        for item in record.split("#@$") {
            check_cancelled(cancel, "EasyEDA cancelled")?;
            draw(&mut d, item);
        }
    }
    d.notes.push("First sheet · embedded symbol strokes, pins, junctions and wires. Curves, remote pictures and script directives are omitted.".into());
    Ok(d)
}

fn path(d: &mut Drawing, kind: &str, coords: &str, width: f64) -> Option<()> {
    let mut fields = coords.split_ascii_whitespace();
    let mut pts = Vec::new();
    while let (Some(x), Some(y)) = (fields.next(), fields.next()) {
        if pts.len() == 65536 {
            d.notes.push("A path exceeded the vertex budget".into());
            break;
        }
        pts.push([x.parse().ok()?, -y.parse::<f64>().ok()?]);
    }
    if kind == "PG" {
        d.polygon("Symbols", &pts)
    } else {
        for ab in pts.windows(2) {
            d.line(
                match kind {
                    "W" => "Nets",
                    "B" => "Buses",
                    _ => "Symbols",
                },
                ab[0],
                ab[1],
                width,
            );
        }
    }
    Some(())
}

fn draw(d: &mut Drawing, item: &str) -> Option<()> {
    let f: Vec<_> = item.split('~').take(18).collect();
    let at = |i| super::point(&f, i, true);
    match *f.first()? {
        kind @ ("W" | "PL" | "PG" | "B") => {
            path(
                d,
                kind,
                f.get(1)?,
                f.get(3).and_then(|s| s.parse().ok()).unwrap_or(1.),
            )?;
        }
        "R" => rectangle(d, at(1)?, &f)?,

        kind @ ("E" | "J") => {
            let junction = kind == "J";
            d.circle(
                if junction { "Junctions" } else { "Symbols" },
                at(1)?,
                f.get(3)?.parse().ok()?,
                junction,
            )
        }
        "P" => d.circle("Pins", at(4)?, 1.8, false),
        "T" | "F" => label(d, &f, item, at(2)?)?,
        _ => (),
    }
    Some(())
}

fn rectangle(d: &mut Drawing, [x, y]: Point, f: &[&str]) -> Option<()> {
    let w = f.get(5)?.parse::<f64>().ok()?;
    let h = f.get(6)?.parse::<f64>().ok()?;
    d.rect("Symbols", [x, y], [x + w, y - h]);
    Some(())
}
fn label(d: &mut Drawing, f: &[&str], item: &str, p: Point) -> Option<()> {
    if f[0] == "F" {
        d.label("Names", p, item.split("^^").nth(2)?.split('~').next()?)
    } else if f.get(13) != Some(&"0") {
        d.label("Text", p, f.get(12)?);
    }
    Some(())
}

use eda_view::kicad::sexp::{SExp, parse};
fn xy(pt: &SExp) -> Option<Point> {
    Some([pt.float_at(0)? / 100_000., pt.float_at(1)? / 100_000.])
}
pub(super) fn cadstar(title: String, text: &str, cancel: &AtomicBool) -> Result<Drawing, String> {
    let root = parse(text).map_err(|e| e.to_string())?;
    let design = root.get("SCHEMATIC").ok_or("No CADSTAR drawing")?;
    let header = root.get("HEADER").ok_or("Missing CADSTAR header")?;
    let resolution = header.get("RESOLUTION").and_then(|r| r.get("METRIC"));
    if resolution.and_then(|r| r.string_at(0)) != Some("HUNDREDTH")
        || resolution.and_then(|r| r.string_at(1)) != Some("MICRON")
    {
        return Err("Unsupported CADSTAR resolution".into());
    }

    let mut d = Drawing::new("CADSTAR schematic", title, "mm");
    let first = design.get("SYMBOL").and_then(|s| s.string_at(2));
    for node in &design.children {
        check_cancelled(cancel, "CADSTAR import cancelled")?;
        if node.has_tag("SYMBOL")
            && node.string_at(2) == first
            && let Some(at) = node.get("PT").and_then(xy)
        {
            let id = node.get("COMP").and_then(|c| c.string_at(0)).unwrap_or("?");
            mark(&mut d, at, 0.9, id, node.string_at(1).unwrap_or("Symbol"));
        } else if node.has_tag("NET") {
            cadstar_net(&mut d, node, first);
        }
    }
    d.notes.push(
        "First symbol sheet · terminal paths and component origins. Symbols use reference markers."
            .into(),
    );
    Ok(d)
}

fn cadstar_net(d: &mut Drawing, node: &SExp, first: Option<&str>) {
    let name = node
        .get("SIGNAME")
        .and_then(|s| s.string_at(0))
        .unwrap_or("");
    for conn in node
        .children
        .iter()
        .filter(|c| c.has_tag("CONN") && c.string_at(3) == first)
    {
        let Some(path) = conn.get("PATH") else {
            continue;
        };
        let mut last = None;
        for pt in path
            .children
            .iter()
            .filter(|n| n.has_tag("PT"))
            .filter_map(xy)
        {
            if let Some(prev) = last {
                d.line("Wires", prev, pt, 0.18);
            }
            last = Some(pt);
        }
        if let Some(pt) = last {
            d.label("Nets", pt, name)
        }
    }
}
