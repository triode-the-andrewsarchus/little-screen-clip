//! IPC-2581 board geometry. Expand local primitives only, with a shared
//! visit bound even if many pads reuse a complex user-defined symbol.
use super::{CANCELLED, Drawing, Placement, Point, arc, check_cancelled};
use roxmltree::{Document, Node, ParsingOptions};
use std::{collections::HashMap, sync::atomic::AtomicBool};

fn document(bytes: &[u8]) -> Result<Document<'_>, String> {
    let xml = std::str::from_utf8(bytes).map_err(|_| "Invalid IPC-2581 UTF-8")?;
    let doc = Document::parse_with_options(
        xml,
        ParsingOptions {
            nodes_limit: 450_000,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let root = doc.root_element();
    if !root.has_tag_name("IPC-2581") {
        return Err("Expected an IPC-2581 root".into());
    }
    Ok(doc)
}

pub(super) fn metrics(bytes: &[u8], out: &mut crate::eda::Inventory) -> Result<(), String> {
    let doc = document(bytes)?;
    let elements = |tag: &'static str| doc.descendants().filter(move |n| n.has_tag_name(tag));
    out.layers = Some(elements("Layer").count());
    out.copper = Some(
        elements("Layer")
            .filter(|n| n.attribute("layerFunction") == Some("CONDUCTOR"))
            .count(),
    );
    out.boards = Some(elements("Step").count());
    out.version = doc
        .root_element()
        .attribute("revision")
        .unwrap_or_default()
        .into();
    out.units = elements("CadHeader")
        .next()
        .and_then(|n| n.attribute("units"))
        .unwrap_or_default()
        .into();
    if let Some(step) = elements("Step").next() {
        out.title = step.attribute("name").unwrap_or_default().into();
        out.components = Some(
            step.descendants()
                .filter(|n| n.has_tag_name("Component"))
                .count(),
        );
        out.nets = Some(
            step.descendants()
                .filter(|n| n.has_tag_name("LogicalNet"))
                .count(),
        );
    }
    Ok(())
}

pub(super) fn read(bytes: &[u8], cancel: &AtomicBool) -> Result<Drawing, String> {
    let doc = document(bytes)?;
    let unit = doc
        .descendants()
        .find(|n| n.has_tag_name("CadHeader"))
        .and_then(|n| n.attribute("units"))
        .and_then(units)
        .ok_or("Unsupported IPC-2581 units")?;
    let mut steps = doc.descendants().filter(|n| n.has_tag_name("Step"));
    let step = steps.next().ok_or("No IPC-2581 board step")?;
    let name = step
        .attribute("name")
        .unwrap_or("PCB")
        .chars()
        .take(120)
        .collect();
    let mut board = Board {
        drawing: Drawing::new("IPC-2581", name, "mm"),
        dictionary: HashMap::new(),
        unit,
        remaining: 500_000,
    };
    if steps.next().is_some() {
        board
            .drawing
            .notes
            .push("First board step only. Panel repeats are not expanded.".into());
    }
    for entry in doc.descendants().filter(|e| {
        matches!(
            e.tag_name().name(),
            "EntryStandard" | "EntryUser" | "EntryLineDesc"
        )
    }) {
        let Some(id) = entry.attribute("id") else {
            continue;
        };
        if board.dictionary.insert(id, entry).is_some() {
            return Err("Duplicate IPC-2581 primitive ID".into());
        }
    }
    board.drawing.details.push((
        "Revision".into(),
        doc.root_element()
            .attribute("revision")
            .unwrap_or("Unspecified")
            .chars()
            .take(32)
            .collect(),
    ));
    board.step(step, cancel)?;
    board.drawing.notes.push("Board profile, contour edges, traces, pads, holes and placements. Rounded and oval pads use rectangular bounds. No negative compositing or package art.".into());
    if board.drawing.is_empty() {
        return Err("No supported IPC-2581 artwork".into());
    }
    Ok(board.drawing)
}

fn units(name: &str) -> Option<f64> {
    match name {
        "MILLIMETER" | "MM" => Some(1.),
        "INCH" => Some(25.4),
        "MICRON" => Some(0.001),
        _ => None,
    }
}

struct Board<'a, 'input> {
    drawing: Drawing,
    dictionary: HashMap<&'a str, Node<'a, 'input>>,
    unit: f64,
    remaining: usize,
}

fn number(n: Node<'_, '_>, key: &str) -> Option<f64> {
    n.attribute(key)?
        .parse()
        .ok()
        .filter(|v: &f64| v.is_finite())
}
fn point(n: Node<'_, '_>, keys: [&str; 2], unit: f64) -> Option<Point> {
    Some([number(n, keys[0])? * unit, number(n, keys[1])? * unit])
}
fn location(n: Node<'_, '_>, unit: f64) -> Placement {
    let origin = n
        .children()
        .find(|e| e.has_tag_name("Location"))
        .and_then(|e| point(e, ["x", "y"], unit))
        .unwrap_or([0., 0.]);
    let xf = n.children().find(|e| e.has_tag_name("Xform"));
    Placement {
        origin,
        angle: xf.and_then(|e| number(e, "rotation")).unwrap_or(0.),
        mirror: xf.is_some_and(|e| e.attribute("mirror") == Some("true")),
    }
}

impl<'a, 'input> Board<'a, 'input> {
    fn step(&mut self, step: Node<'a, 'input>, cancel: &AtomicBool) -> Result<(), String> {
        let mut components = 0;
        for item in step.children().filter(Node::is_element) {
            check_cancelled(cancel, CANCELLED)?;
            match item.tag_name().name() {
                "Profile" => self.artwork("Board profile", item, self.unit, cancel)?,
                "Component" => {
                    components += 1;
                    if let (Some(name), Some(at)) = (
                        item.attribute("refDes"),
                        item.children().find(|n| n.has_tag_name("Location")),
                    ) && let Some(p) = point(at, ["x", "y"], self.unit)
                    {
                        self.drawing.label("Components", p, name);
                    }
                }
                "LayerFeature" => {
                    let layer = item.attribute("layerRef").unwrap_or("Features");
                    for feature in item
                        .children()
                        .filter(|n| n.has_tag_name("Set"))
                        .flat_map(|set| set.children())
                        .filter(Node::is_element)
                    {
                        self.artwork(layer, feature, self.unit, cancel)?;
                    }
                }
                _ => {}
            }
        }
        self.drawing
            .details
            .push(("Components".into(), components.to_string()));
        Ok(())
    }

    fn charge(&mut self, count: usize) -> Result<(), String> {
        self.remaining = self
            .remaining
            .checked_sub(count)
            .ok_or("IPC-2581 symbol expansion limit exceeded")?;
        Ok(())
    }

    fn artwork(
        &mut self,
        layer: &str,
        feature: Node<'a, 'input>,
        unit: f64,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let pose = location(feature, unit);
        for n in feature.descendants().filter(Node::is_element) {
            check_cancelled(cancel, CANCELLED)?;
            self.charge(1)?;
            if matches!(
                n.tag_name().name(),
                "StandardPrimitiveRef" | "UserPrimitiveRef"
            ) {
                if let Some(entry) = n
                    .attribute("id")
                    .and_then(|id| self.dictionary.get(id))
                    .copied()
                {
                    let scale = entry
                        .parent()
                        .and_then(|p| p.attribute("units"))
                        .and_then(units)
                        .unwrap_or(unit);
                    for primitive in entry.descendants().filter(Node::is_element) {
                        self.charge(1)?;
                        self.draw(layer, primitive, pose, scale);
                    }
                }
            } else {
                self.draw(layer, n, pose, unit);
            }
        }
        Ok(())
    }

    fn width(&self, n: Node<'a, 'input>, unit: f64) -> f64 {
        n.children()
            .find_map(|e| match e.tag_name().name() {
                "LineDesc" => Some(number(e, "lineWidth")? * unit),
                "LineDescRef" => {
                    let entry = *self.dictionary.get(e.attribute("id")?)?;
                    let scale = entry
                        .parent()?
                        .attribute("units")
                        .and_then(units)
                        .unwrap_or(unit);
                    Some(number(entry.first_element_child()?, "lineWidth")? * scale)
                }
                _ => None,
            })
            .unwrap_or(0.)
    }

    fn draw(&mut self, layer: &str, n: Node<'a, 'input>, pose: Placement, unit: f64) -> Option<()> {
        let local = |keys| point(n, keys, unit).map(|p| pose.apply(p));
        match n.tag_name().name() {
            "Line" | "Arc" => {
                let a = local(["startX", "startY"])?;
                let b = local(["endX", "endY"])?;
                let width = self.width(n, unit);
                if n.has_tag_name("Arc") {
                    let c = local(["centerX", "centerY"])?;
                    let cw = n.attribute("clockwise") == Some("true");
                    arc(&mut self.drawing, layer, [a, b, c], cw ^ pose.mirror, width);
                } else {
                    self.drawing.line(layer, a, b, width);
                }
            }
            "Polygon" | "Polyline" => self.contour(layer, n, pose, unit),
            "Circle" => {
                self.drawing
                    .circle(layer, pose.origin, number(n, "diameter")? * unit / 2., true)
            }
            "Hole" => self.drawing.circle(
                layer,
                local(["x", "y"])?,
                number(n, "diameter")? * unit / 2.,
                false,
            ),
            "RectCenter" | "RectRound" | "Oval" => pose.rectangle(
                &mut self.drawing,
                layer,
                number(n, "width")? * unit,
                number(n, "height")? * unit,
            ),
            _ => {}
        }
        Some(())
    }

    fn contour(&mut self, layer: &str, n: Node<'a, 'input>, pose: Placement, unit: f64) {
        let mut last = None;
        let mut first = None;
        let width = self.width(n, unit);
        for step in n.children().filter(Node::is_element) {
            let Some(to) = point(step, ["x", "y"], unit).map(|p| pose.apply(p)) else {
                continue;
            };
            if let Some(from) = last {
                if let Some(center) = point(step, ["centerX", "centerY"], unit) {
                    let cw = step.attribute("clockwise") == Some("true");
                    arc(
                        &mut self.drawing,
                        layer,
                        [from, to, pose.apply(center)],
                        cw ^ pose.mirror,
                        width,
                    );
                } else {
                    self.drawing.line(layer, from, to, width);
                }
            } else {
                first = Some(to);
            }
            last = Some(to);
        }
        if n.has_tag_name("Polygon")
            && let (Some(a), Some(b)) = (first, last)
            && a != b
        {
            self.drawing.line(layer, a, b, width);
        }
    }
}
