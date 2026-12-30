//! Embedded Micro-Cap symbol library. Older files use eight-pixel grid
//! coordinates. Newer ones store both drawing and symbol positions in pixels.
use super::{CANCELLED, Drawing, check_cancelled};
use std::{collections::BTreeMap, f64::consts::TAU, sync::atomic::AtomicBool};

type Point = [f64; 2];
type Map<'a> = BTreeMap<&'a str, &'a str>;

fn field<'a>(block: &'a str, key: &str) -> Option<&'a str> {
    block
        .lines()
        .find_map(|s| s.strip_prefix(key))
        .map(str::trim)
}

fn pair(s: &str) -> Option<Point> {
    let (x, y) = s.split_once(',')?;
    Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
}

fn location(block: &str) -> Option<Point> {
    if let Some(p) = field(block, "Px=") {
        pair(p)
    } else {
        Some(pair(field(block, "Grid=")?)?.map(|v| v * 8.))
    }
}

fn ends(s: &str) -> Option<[Point; 2]> {
    let mut parts = s.splitn(4, ',').map(|s| s.trim().parse::<f64>().ok());
    Some([
        [parts.next()??, parts.next()??],
        [parts.next()??, parts.next()??],
    ])
}

fn cartesian([x, y]: Point) -> Point {
    [x, -y]
}

fn wire(out: &mut Drawing, block: &str) -> Option<()> {
    let (coords, scale) = if let Some(s) = field(block, "Pxs=") {
        (s, 1.)
    } else {
        (field(block, "Grids=")?, 8.)
    };
    let [a, b] = ends(coords)?.map(|p| cartesian(p.map(|v| v * scale)));
    out.line("Wires", a, b, 1.);
    Some(())
}

fn attribute(out: &mut Drawing, block: &str, [x, y]: Point) -> Option<()> {
    let row = field(block, "ONV=").or_else(|| field(block, "ON="))?;
    let mut cols = row.splitn(4, ',');
    let dx = cols.next()?.parse::<f64>().ok()?;
    let dy = cols.next()?.parse::<f64>().ok()?;
    let key = cols.next()?;
    if key != "PART" && field(block, "Style=") != Some("8192") {
        return None;
    }
    let val = cols.next().or_else(|| field(block, "V="))?;
    out.label(
        if key == "PART" { "Parts" } else { "Values" },
        cartesian([x + dx, y + dy]),
        val,
    );
    Some(())
}

#[derive(Clone, Copy)]
struct Pose {
    origin: Point,
    right: Point,
    down: Point,
}

impl Pose {
    fn offset(self, [x, y]: Point) -> Point {
        std::array::from_fn(|i| self.right[i] * x + self.down[i] * y)
    }
    fn apply(self, p: Point) -> Point {
        let delta = self.offset(p);
        std::array::from_fn(|i| self.origin[i] + delta[i])
    }
    fn child(self, p: Point, rot: u8) -> Self {
        // Rotation codes 4..7 reflect across the local X axis after turning.
        let turn = |[mut x, mut y]: Point| {
            for _ in 0..rot % 4 {
                (x, y) = (-y, x);
            }
            self.offset([x, if rot & 4 != 0 { -y } else { y }])
        };
        Self {
            origin: self.apply(p),
            right: turn([1., 0.]),
            down: turn([0., 1.]),
        }
    }
}
const WORLD: Pose = Pose {
    origin: [0., 0.],
    right: [1., 0.],
    down: [0., -1.],
};

fn curve(out: &mut Drawing, pose: Pose, value: &str) -> Option<()> {
    let mut cols = value.split(',');
    let mut next = || cols.next()?.trim().parse::<f64>().ok();
    let (x, y, u, v) = (next()?, next()?, next()?, next()?);
    let center = [(x + u) * 0.5, (y + v) * 0.5];
    let (rx, ry) = ((x - u).abs() * 0.5, (y - v).abs() * 0.5);
    if rx == 0. || ry == 0. {
        return None;
    }
    let angle = |px: f64, py: f64| ((center[1] - py) / ry).atan2((px - center[0]) / rx);
    let (start, sweep) = if let Some(px) = next() {
        let start = angle(px, next()?);
        (start, (angle(next()?, next()?) - start).rem_euclid(TAU))
    } else {
        (0., TAU)
    };
    let steps = (sweep * 5.).ceil().max(1.) as usize;
    let point = |t: f64| pose.apply([center[0] + rx * t.cos(), center[1] - ry * t.sin()]);
    let mut last = point(start);
    for i in 1..=steps {
        let p = point(start + sweep * i as f64 / steps as f64);
        out.line("Symbols", last, p, 1.);
        last = p;
    }
    Some(())
}

struct Library<'a> {
    parts: Map<'a>,
    shapes: Map<'a>,
    remaining: usize,
    missing: usize,
}

impl<'a> Library<'a> {
    fn register(&mut self, kind: &str, block: &'a str) -> Option<()> {
        let name = field(block, "Name=")?;
        if kind == "shapedef" {
            self.shapes.insert(name, block);
        } else {
            self.parts.insert(name, field(block, "Shape=")?);
        }
        Some(())
    }

    fn draw(
        &mut self,
        out: &mut Drawing,
        name: &str,
        pose: Pose,
        depth: usize,
    ) -> Result<(), String> {
        if depth > 8 {
            return Err("Micro-Cap recursive symbol reference".into());
        }
        let Some(body) = self.shapes.get(name).copied() else {
            self.missing += 1;
            out.label("Unresolved symbols", pose.origin, name);
            return Ok(());
        };
        self.remaining = self
            .remaining
            .checked_sub(body.len())
            .ok_or("Micro-Cap symbol expansion limit exceeded")?;
        let mut previous = None;
        let mut start = None;
        let mut close = false;
        for line in body.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key {
                "Root" => {
                    if let Some((child, delta, rot)) = root(value) {
                        self.draw(out, child, pose.child(delta, rot), depth + 1)?;
                    }
                }
                "PolyOpen" | "PolyClosed" => {
                    previous = None;
                    start = None;
                    close = key == "PolyClosed";
                }
                "PolyLine" => {
                    if let Some(p) = pair(value).map(|p| pose.apply(p)) {
                        start.get_or_insert(p);
                        if let Some(a) = previous {
                            out.line("Symbols", a, p, 1.);
                        }
                        previous = Some(p);
                    }
                }
                _ => primitive(out, pose, key, value),
            }
        }
        if let (true, Some(a), Some(b)) = (close, previous, start) {
            out.line("Symbols", a, b, 1.);
        }
        Ok(())
    }
}

fn primitive(out: &mut Drawing, pose: Pose, key: &str, value: &str) {
    match key {
        "Line" | "Rectangle" => {
            if let Some([a, b]) = ends(value) {
                if key == "Line" {
                    out.line("Symbols", pose.apply(a), pose.apply(b), 1.);
                } else {
                    out.rect("Symbols", pose.apply(a), pose.apply(b));
                }
            }
        }
        "Ellipse" | "Arc" => {
            curve(out, pose, value);
        }
        _ => {}
    }
}

fn root(data: &str) -> Option<(&str, Point, u8)> {
    let (name, rest) = data.strip_prefix('"')?.split_once("\",")?;
    let (offset, rotation) = rest.rsplit_once(',')?;
    Some((name, pair(offset)?, rotation.trim().parse().ok()?))
}

pub(super) fn read(out: &mut Drawing, text: &str, cancel: &AtomicBool) -> Result<(), String> {
    let mut library = Library {
        parts: Map::new(),
        shapes: Map::new(),
        remaining: 2_000_000,
        missing: 0,
    };
    let mut current = None;
    let mut placed = 0;
    let mut wires = 0;
    for (i, section) in text.split("\n[").skip(1).enumerate() {
        if i % 256 == 0 {
            check_cancelled(cancel, CANCELLED)?;
        }
        if i > 200_000 || section.len() > 512 * 1024 {
            return Err("Micro-Cap section limit exceeded".into());
        }
        let Some((kind, block)) = section.split_once(']') else {
            continue;
        };
        match kind {
            "Schematic" => break,
            "shapedef" | "compdef" => {
                library.register(kind, block);
            }
            "Comp" => {
                current = location(block);
                if let (Some(p), Some(name)) = (current, field(block, "Name=")) {
                    let rot = field(block, "Rot=")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    let shape = library.parts.get(name).copied().unwrap_or(name);
                    library.draw(out, shape, WORLD.child(p, rot), 0)?;
                    placed += 1;
                }
            }
            "Attr" => {
                if let Some(p) = current {
                    attribute(out, block, p);
                }
            }
            "Wire" => {
                if wire(out, block).is_some() {
                    wires += 1;
                }
            }
            "Grid Text" => {
                if let (Some(p), Some(label)) = (location(block), field(block, "Text=")) {
                    out.label("Nets", cartesian(p), label.trim_matches('"'));
                }
            }
            _ => {}
        }
    }
    out.details.extend([
        ("Components".into(), placed.to_string()),
        ("Wires".into(), wires.to_string()),
        ("Unresolved symbols".into(), library.missing.to_string()),
    ]);
    out.notes.push("Embedded symbols, wires, names and values in drawing pixels. Fonts, fill patterns and page separation are approximate. Simulation settings are inactive.".into());
    Ok(())
}
