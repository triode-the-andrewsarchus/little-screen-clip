//! File-local EAGLE boards, libraries and schematics. Boards use embedded
//! package lands. Schematic gates use symbols in the original library.
mod board;
use super::{check_cancelled, drawing::Drawing};
use roxmltree::Node;
use std::{collections::BTreeMap, sync::atomic::AtomicBool};

type Point = [f64; 2];

#[derive(Clone, Copy, Default)]
struct Placement {
    at: Point,
    degrees: f64,
    mirror: bool,
}
impl Placement {
    fn map(self, [x, y]: Point) -> Point {
        let (s, c) = self.degrees.to_radians().sin_cos();
        let dx = x * c - y * s;
        [
            self.at[0] + if self.mirror { -dx } else { dx },
            self.at[1] + x * s + y * c,
        ]
    }
    fn from(n: Node<'_, '_>) -> Option<Self> {
        let rotation = n.attribute("rot").unwrap_or("R0");
        Some(Self {
            at: xy(n, "x", "y")?,
            degrees: rotation.split_once('R')?.1.parse().ok()?,
            mirror: rotation.contains('M'),
        })
    }
}

fn xy(n: Node<'_, '_>, x: &str, y: &str) -> Option<Point> {
    Some([n.attribute(x)?.parse().ok()?, n.attribute(y)?.parse().ok()?])
}

fn pin(d: &mut Drawing, n: Node<'_, '_>, p: Placement, at: Point) -> Option<()> {
    let pin = Placement::from(n)?;
    let length = match n.attribute("length") {
        Some("point") => 0.,
        Some("short") => 2.54,
        Some("middle") => 5.08,
        _ => 7.62,
    };
    d.line("Pins", at, p.map(pin.map([length, 0.])), 0.18);
    d.circle("Pins", at, 0.21, false);
    Some(())
}

fn annotation(d: &mut Drawing, n: Node<'_, '_>, at: Point) -> Option<()> {
    match n.tag_name().name() {
        "text" if !n.text()?.starts_with('>') => d.label("Notes", at, n.text()?),
        "label" => d.label(
            "Names",
            at,
            n.parent_element()?.parent_element()?.attribute("name")?,
        ),
        _ => (),
    }
    Some(())
}

fn shape(d: &mut Drawing, n: Node<'_, '_>, p: Placement, layer: &str) -> Option<()> {
    let loc = || xy(n, "x", "y").map(|pt| p.map(pt));
    match n.tag_name().name() {
        "wire" | "rectangle" => edge(d, n, p, layer)?,
        "circle" => d.circle(layer, loc()?, n.attribute("radius")?.parse().ok()?, false),
        "junction" => d.circle("Junctions", loc()?, 0.45, true),
        "pin" => pin(d, n, p, loc()?)?,
        "text" | "label" => annotation(d, n, loc()?)?,
        "polygon" => {
            let points = n
                .children()
                .filter_map(|v| xy(v, "x", "y"))
                .take(8192)
                .map(|v| p.map(v))
                .collect::<Vec<_>>();
            d.polygon(layer, &points);
        }
        _ => (),
    }
    Some(())
}

fn library(
    d: &mut Drawing,
    doc: &roxmltree::Document<'_>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    d.notes.push(
        "Library symbols · each cell is scaled independently. Package geometry is omitted.".into(),
    );
    for (i, n) in doc
        .descendants()
        .filter(|n| n.has_tag_name("symbol"))
        .take(257)
        .enumerate()
    {
        check_cancelled(cancel, "Library cancelled")?;
        if i == 256 {
            d.notes.push("First 256 symbols only".into());
            break;
        }
        let name = n.attribute("name").unwrap_or("Symbol");
        let mut tile = Drawing::new(d.name, name.into(), "mm");
        for e in n.children() {
            shape(&mut tile, e, Placement::default(), "Symbol");
        }
        d.details.push((
            name.chars().take(128).collect(),
            format!(
                "{} pins",
                n.children().filter(|e| e.has_tag_name("pin")).count()
            ),
        ));
        if !tile.is_empty() {
            d.append_tile(tile, i, 6)?
        }
    }
    Ok(())
}

fn source(text: &str) -> String {
    text.replacen(r#"<!DOCTYPE eagle SYSTEM "eagle.dtd">"#, "", 1)
}

fn document(text: &str) -> Result<roxmltree::Document<'_>, String> {
    let doc = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            nodes_limit: 400_000,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    if !doc.root_element().has_tag_name("eagle") {
        return Err("Expected EAGLE XML".into());
    }
    Ok(doc)
}

pub(super) fn metrics(ext: &str, bytes: &[u8], out: &mut super::Inventory) -> Result<(), String> {
    let text = source(std::str::from_utf8(bytes).map_err(|e| e.to_string())?);
    let doc = document(&text)?;
    out.version = doc
        .root_element()
        .attribute("version")
        .unwrap_or_default()
        .into();
    let nodes = |tag: &'static str| doc.descendants().filter(move |n| n.has_tag_name(tag));
    match ext {
        "brd" => {
            let board = nodes("board").next().ok_or("Missing EAGLE board")?;
            let items =
                |tag: &'static str| board.descendants().filter(move |n| n.has_tag_name(tag));
            out.components = Some(items("element").count());
            out.vias = Some(items("via").count());
            out.nets = Some(items("signal").count());
            let layers = nodes("layer")
                .filter(|n| n.attribute("active") == Some("yes"))
                .filter_map(|n| n.attribute("number")?.parse::<u8>().ok())
                .filter(|n| (1..=16).contains(n))
                .count();
            out.copper = (layers > 0).then_some(layers);
            let edges = items("plain")
                .flat_map(|n| n.children())
                .filter(|n| n.has_tag_name("wire") && n.attribute("layer") == Some("20"));
            out.outline(
                edges
                    .flat_map(|n| [xy(n, "x1", "y1"), xy(n, "x2", "y2")])
                    .flatten(),
            );
        }
        "lbr" => {
            out.footprints = Some(nodes("package").count());
            out.symbols = Some(nodes("symbol").count());
            out.pads = Some(nodes("pad").count() + nodes("smd").count());
            out.pins = Some(nodes("pin").count());
        }
        _ => {
            out.components = Some(nodes("part").count());
            out.sheets = Some(nodes("sheet").count());
            out.nets = Some(
                nodes("net")
                    .filter_map(|n| n.attribute("name"))
                    .collect::<std::collections::HashSet<_>>()
                    .len(),
            );
            out.wires = Some(
                nodes("segment")
                    .flat_map(|n| n.children())
                    .filter(|n| n.has_tag_name("wire"))
                    .count(),
            );
        }
    }
    Ok(())
}

pub(super) fn read(d: &mut Drawing, text: &str, cancel: &AtomicBool) -> Result<(), String> {
    let text = source(text);
    let doc = document(&text)?;
    if d.name == super::strip::ROUTING {
        return board::draw(d, &doc, cancel);
    }
    if d.units == "cells" {
        return library(d, &doc, cancel);
    }
    schematic(d, &doc, cancel)
}

fn edge(d: &mut Drawing, n: Node<'_, '_>, p: Placement, layer: &str) -> Option<()> {
    let a = p.map(xy(n, "x1", "y1")?);
    let b = p.map(xy(n, "x2", "y2")?);
    if n.has_tag_name("wire") {
        d.line(layer, a, b, n.attribute("width")?.parse().ok()?);
    } else {
        d.rect(layer, a, b);
    }
    Some(())
}

fn schematic(
    d: &mut Drawing,
    doc: &roxmltree::Document<'_>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let nodes = |tag: &'static str| doc.descendants().filter(move |n| n.has_tag_name(tag));
    let sheet = nodes("sheet").next().ok_or("No EAGLE sheet")?;
    let mut symbols = BTreeMap::new();
    let mut gates = BTreeMap::new();
    for n in nodes("symbol") {
        if let Some(lib) = n.ancestors().nth(2).filter(|p| p.has_tag_name("library")) {
            symbols.insert((lib.attribute("name"), n.attribute("name")), n);
        }
    }
    for gate in nodes("gate") {
        let Some(set) = gate
            .ancestors()
            .nth(2)
            .filter(|p| p.has_tag_name("deviceset"))
        else {
            continue;
        };
        let Some(lib) = set.ancestors().nth(2).filter(|p| p.has_tag_name("library")) else {
            continue;
        };
        let key = (
            lib.attribute("name"),
            set.attribute("name"),
            gate.attribute("name"),
        );
        if let Some(symbol) = symbols.get(&(lib.attribute("name"), gate.attribute("symbol"))) {
            gates.insert(key, *symbol);
        }
    }
    let parts: BTreeMap<_, _> = nodes("part")
        .filter_map(|p| Some((p.attribute("name")?, p)))
        .collect();
    d.notes.push(format!(
        "Sheet 1 of {} · curved wires use straight chords. External libraries stay unopened.",
        nodes("sheet").count()
    ));
    let mut remaining = 350_000usize;
    for n in sheet.descendants().filter(|n| n.is_element()) {
        check_cancelled(cancel, "EAGLE cancelled")?;
        match n.tag_name().name() {
            "instance" => {
                let Some(part) = n.attribute("part").and_then(|id| parts.get(id)) else {
                    continue;
                };
                let key = (
                    part.attribute("library"),
                    part.attribute("deviceset"),
                    n.attribute("gate"),
                );
                instance(d, n, *part, gates.get(&key).copied(), &mut remaining)?;
            }
            "net" if d.details.len() < 4096 => {
                let name = n
                    .attribute("name")
                    .unwrap_or_default()
                    .chars()
                    .take(160)
                    .collect::<String>();
                let pins = n
                    .children()
                    .filter(|s| s.has_tag_name("segment"))
                    .flat_map(|s| s.children())
                    .filter(|p| p.has_tag_name("pinref"))
                    .count();
                d.details
                    .push((format!("Net {name}"), format!("{pins} pins")));
            }
            _ => {
                shape(
                    d,
                    n,
                    Placement::default(),
                    match n.attribute("layer") {
                        Some("91") => "Nets",
                        Some("92") => "Buses",
                        _ => "Sheet",
                    },
                );
            }
        }
    }
    Ok(())
}

fn instance(
    d: &mut Drawing,
    n: Node<'_, '_>,
    part: Node<'_, '_>,
    symbol: Option<Node<'_, '_>>,
    remaining: &mut usize,
) -> Result<(), String> {
    let Some(pos) = Placement::from(n) else {
        return Ok(());
    };
    let id = n
        .attribute("part")
        .unwrap_or("?")
        .chars()
        .take(96)
        .collect::<String>();
    if let Some(symbol) = symbol {
        for e in symbol.children() {
            *remaining = remaining
                .checked_sub(1)
                .ok_or("Too many expanded EAGLE symbol elements")?;
            shape(d, e, pos, "Symbols");
        }
    } else {
        d.circle("Unresolved symbols", pos.at, 1., false);
    }
    d.label("References", [pos.at[0], pos.at[1] + 1.8], &id);
    if d.details.len() < 4096 {
        let value = part
            .attribute("value")
            .or(part.attribute("deviceset"))
            .unwrap_or("");
        d.details.push((id, value.chars().take(192).collect()));
    }
    Ok(())
}
