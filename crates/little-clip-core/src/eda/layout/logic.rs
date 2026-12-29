//! PADS Logic / PowerLogic ASCII. Library vectors stay in local coordinates
//! until a part instance supplies its rotation, reflection and location.
use super::{CANCELLED, Drawing, Placement, Point, check_cancelled};
use std::{collections::BTreeMap, sync::atomic::AtomicBool};

struct Stroke {
    points: Vec<Point>,
    width: f64,
    circle: bool,
}

impl Stroke {
    fn draw(&self, drawing: &mut Drawing, layer: &str, pose: Placement) {
        if self.circle
            && let [a, b] = self.points.as_slice()
        {
            let [x, y] = pose.apply(*a);
            let [u, v] = pose.apply(*b);
            drawing.circle(
                layer,
                [(x + u) * 0.5, (y + v) * 0.5],
                (x - u).hypot(y - v) * 0.5,
                false,
            );
        } else {
            for pair in self.points.windows(2) {
                drawing.line(layer, pose.apply(pair[0]), pose.apply(pair[1]), self.width);
            }
        }
    }
}

const ZERO: Placement = Placement {
    origin: [0.; 2],
    angle: 0.,
    mirror: false,
};

fn point(words: &[&str], unit: f64) -> Option<Point> {
    let [x, y, ..] = words else { return None };
    Some([x.parse::<f64>().ok()? * unit, y.parse::<f64>().ok()? * unit])
}

fn stroke(remaining: &mut usize, rows: &[&str], n: &str, unit: f64, width: f64) -> Option<Stroke> {
    let count = n.parse::<usize>().ok()?;
    if !(2..=16_384).contains(&count) {
        return None;
    }
    *remaining = remaining.saturating_sub(count);
    if *remaining == 0 {
        return None;
    }
    let points = rows
        .get(..count)?
        .iter()
        .map(|row| {
            let mut values = row.split_ascii_whitespace();
            point(&[values.next()?, values.next()?], unit)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Stroke {
        points,
        width,
        circle: false,
    })
}

struct Sheet<'a> {
    symbols: BTreeMap<&'a str, Vec<Stroke>>,
    aliases: BTreeMap<&'a str, &'a str>,
    symbol: &'a str,
    section: &'a str,
    offset: Point,
    unit: f64,
    parts: usize,
    resolved: usize,
    signals: usize,
    remaining: usize,
}

impl<'a> Sheet<'a> {
    fn part(&mut self, drawing: &mut Drawing, words: &[&str]) -> Option<()> {
        if words.len() < 14 || words[0].starts_with('"') {
            return None;
        }
        let origin = point(&words[2..], self.unit)?;
        let angle = 90. * words[4].parse::<f64>().ok()?;
        let pose = Placement {
            origin,
            angle,
            mirror: words[5] == "1",
        };
        self.parts += 1;
        drawing.label("Parts", origin, words[0]);
        let id = words[1];
        let decal = self.aliases.get(id).copied().unwrap_or(id);
        for stroke in self.symbols.get(decal)? {
            self.remaining = self.remaining.saturating_sub(stroke.points.len());
            if self.remaining == 0 {
                return None;
            }
            stroke.draw(drawing, "Symbols", pose);
        }
        self.resolved += 1;
        Some(())
    }

    fn graphic(&mut self, drawing: &mut Drawing, w: &[&'a str], next: &[&str]) -> Option<()> {
        if w.get(1) == Some(&"LINES") {
            self.offset = point(w.get(2..)?, self.unit)?;
            return Some(());
        }
        if !matches!(w[0], "OPEN" | "CLOSED" | "CIRCLE") {
            return None;
        }
        let mut path = stroke(
            &mut self.remaining,
            next,
            w.get(1)?,
            self.unit,
            w.get(2)?.parse::<f64>().ok()? * self.unit,
        )?;
        path.circle = w[0] == "CIRCLE";
        if self.section == "*CAEDECAL*" {
            self.symbols.entry(self.symbol).or_default().push(path);
        } else {
            path.draw(
                drawing,
                "Graphics",
                Placement {
                    origin: self.offset,
                    ..ZERO
                },
            );
        }
        Some(())
    }

    fn connection(&mut self, drawing: &mut Drawing, w: &[&str], next: &[&str]) -> Option<()> {
        if w.len() < 3 {
            return None;
        }
        let bus = self.section == "*BUSSES*";
        let path = stroke(&mut self.remaining, next, w[2], self.unit, 0.)?;
        path.draw(drawing, if bus { "Buses" } else { "Signals" }, ZERO);
        if bus {
            drawing.label("Buses", path.points[0], w[1]);
        }
        Some(())
    }

    fn finish(self, drawing: &mut Drawing) {
        if drawing.is_empty()
            && let Some((name, paths)) = self.symbols.first_key_value()
        {
            for path in paths {
                path.draw(drawing, "Symbols", ZERO);
            }
            drawing
                .notes
                .push(format!("No placed drawing. Showing local decal {name}."));
        }
        drawing.details.extend([
            ("Parts".into(), self.parts.to_string()),
            ("Resolved symbols".into(), self.resolved.to_string()),
            ("Signals".into(), self.signals.to_string()),
        ]);
        drawing.notes.push("ASCII connections, buses, labels and local decal strokes. Parts without a resolved decal show their designator. Multi-gate variants and pin graphics are partial.".into());
    }
    fn record(&mut self, drawing: &mut Drawing, prev: &'a str, w: &[&'a str], next: &[&'a str]) {
        match self.section {
            "*SCH*" if w[0] == "UNITS" && w.get(1) == Some(&"1") => self.unit = 1.,
            "*CAEDECAL*" | "*PARTTYPE*" if w[0] == "TIMESTAMP" => {
                self.symbol = prev.split_ascii_whitespace().next().unwrap_or_default();
            }
            "*PARTTYPE*" if w[0] == "GATE" => {
                if let Some(id) = next.first() {
                    self.aliases.entry(self.symbol).or_insert(id);
                }
            }
            "*CAEDECAL*" | "*LINES*" => {
                self.graphic(drawing, w, next);
            }
            "*PART*" => {
                self.part(drawing, w);
            }
            "*SIGNAL*" | "*BUSSES*" => {
                self.connection(drawing, w, next);
            }
            "*TIEDOTS*" if w.len() >= 3 => {
                if let Some(position) = point(&w[1..], self.unit) {
                    drawing.circle("Junctions", position, 0.35, true);
                }
            }
            "*TEXT*" if w.len() >= 6 => {
                if let (Some(pos), Some(text)) = (point(w, self.unit), next.first()) {
                    drawing.label("Notes", pos, text);
                }
            }
            _ => {}
        }
    }
}

pub(super) fn read(drawing: &mut Drawing, text: &str, cancel: &AtomicBool) -> Result<(), String> {
    let rows: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .take(400_001)
        .collect();
    if rows.len() > 400_000 {
        return Err("PADS Logic line limit exceeded".into());
    }
    let mut sheet = Sheet {
        symbols: BTreeMap::new(),
        aliases: BTreeMap::new(),
        symbol: "",
        section: "",
        offset: [0.; 2],
        unit: 0.0254,
        parts: 0,
        resolved: 0,
        signals: 0,
        remaining: 500_000,
    };
    let mut started = false;
    for (i, line) in rows.iter().enumerate() {
        if i % 512 == 0 {
            check_cancelled(cancel, CANCELLED)?;
        }
        let fields: Vec<_> = line.split_ascii_whitespace().take(18).collect();
        let Some(&tag) = fields.first() else { continue };
        if tag.len() > 2 && tag.starts_with('*') && tag.ends_with('*') {
            if tag == "*END*" {
                break;
            }
            if tag == "*SHT*" {
                if started {
                    drawing.notes.push("Showing the first sheet.".into());
                    break;
                }
                started = true;
            }
            if tag == "*SIGNAL*" {
                sheet.signals += 1;
            }
            if tag != "*REMARK*" {
                sheet.section = tag;
            }
        } else {
            sheet.record(drawing, rows[i.saturating_sub(1)], &fields, &rows[i + 1..]);
        }
        if sheet.remaining == 0 {
            return Err("PADS drawing point limit exceeded".into());
        }
    }
    sheet.finish(drawing);
    Ok(())
}
