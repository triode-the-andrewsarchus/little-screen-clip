use super::{
    Drawing, OUTLINE, Pattern, Placement, Placements, Point, check_cancelled, detail, number,
    point, unit,
};
use std::{collections::BTreeMap, sync::atomic::AtomicBool};

#[derive(Default)]
struct Design<'a> {
    scale: f64,
    shape: &'a str,
    patterns: BTreeMap<&'a str, Pattern>,
    tracks: BTreeMap<&'a str, f64>,
    layer: &'a str,
    width: f64,
    reference: &'a str,
    origin: Option<Point>,
    rotation: f64,
    nets: usize,
    placements: Placements,
}

// Names and references may contain spaces. Geometry records use the first
// few tokens only, even when followed by a full text or device description.
fn tokens(mut line: &str) -> Vec<&str> {
    let mut result = Vec::new();
    while !line.is_empty() && result.len() < 12 {
        if let Some(quoted) = line.strip_prefix('"')
            && let Some((name, tail)) = quoted.split_once('"')
        {
            result.push(name);
            line = tail.trim_start();
        } else {
            let (word, tail) = line.split_at(line.find(char::is_whitespace).unwrap_or(line.len()));
            result.push(word);
            line = tail.trim_start();
        }
    }
    result
}

pub(super) fn parse(out: &mut Drawing, text: &str, cancel: &AtomicBool) -> Result<(), String> {
    let mut design = Design::default();
    let mut section = "";
    for (i, line) in text.lines().enumerate() {
        if i.is_multiple_of(256) {
            check_cancelled(cancel, "GenCAD import cancelled")?;
        }
        if i > 500_000 || line.len() > 1 << 20 {
            return Err("GenCAD exceeds record budget".into());
        }
        let line = line.trim();
        if line.starts_with('$') {
            section = line;
            continue;
        }
        if line.is_empty() {
            continue;
        }
        let fields = tokens(line);
        design.record(out, section, &fields)?;
    }
    if design.scale <= 0. {
        return Err("Missing GenCAD units".into());
    }
    design.placements.describe(out, design.nets);
    out.notes.push("GenCAD outlines, component pins and routes. Arc endpoints are joined by chords. Artwork and copper fills are omitted.".into());
    Ok(())
}

impl<'a> Design<'a> {
    fn record(
        &mut self,
        out: &mut Drawing,
        section: &str,
        fields: &[&'a str],
    ) -> Result<(), String> {
        match (section, fields) {
            ("$HEADER", ["UNITS", "USER", n, ..]) => {
                let denominator = number(n)?;
                if denominator <= 0. {
                    return Err("Invalid GenCAD unit scale".into());
                }
                self.scale = 25.4 / denominator;
            }
            ("$HEADER", ["UNITS", name, ..]) => self.scale = unit(name)?,
            ("$BOARD" | "$ROUTES", _) => self.route(out, section, fields)?,
            ("$TRACKS", ["TRACK", name, width, ..]) => {
                self.tracks.insert(name, number(width)? * self.scale);
            }
            ("$SHAPES", _) => self.pattern(fields)?,
            ("$COMPONENTS", _) => self.component(out, fields)?,
            ("$SIGNALS", ["SIGNAL", name, ..]) => {
                self.nets += 1;
                detail(out, "Signal", name);
            }
            _ => {}
        }
        Ok(())
    }

    fn pattern(&mut self, w: &[&'a str]) -> Result<(), String> {
        if let ["SHAPE", name, ..] = w {
            self.shape = name;
            return Ok(());
        }
        if self.shape.is_empty() {
            return Ok(());
        }
        let item = self.patterns.entry(self.shape).or_default();
        match w[0] {
            "PIN" => item.pins.push((point(w, 3, self.scale)?, 0.24)),
            "LINE" | "ARC" => item
                .edges
                .push((point(w, 1, self.scale)?, point(w, 3, self.scale)?)),
            _ => {}
        }
        Ok(())
    }

    fn component(&mut self, out: &mut Drawing, w: &[&'a str]) -> Result<(), String> {
        match w {
            ["COMPONENT", name, ..] => {
                self.reference = name;
                self.rotation = 0.;
                self.origin = None;
                self.layer = "TOP";
            }
            ["PLACE", ..] => self.origin = Some(point(w, 1, self.scale)?),
            ["ROTATION", angle, ..] => self.rotation = number(angle)?,
            ["LAYER", name, ..] => self.layer = name,
            ["SHAPE", name, flags @ ..] => {
                let Some(origin) = self.origin else {
                    return Ok(());
                };
                let part = Placement {
                    reference: self.reference,
                    origin,
                    angle: self.rotation,
                    mirrored: flags.contains(&"MIRRORX"),
                    back: self.layer == "BOTTOM",
                };
                self.placements.place(out, part, self.patterns.get(name))?;
                detail(out, self.reference, name);
            }
            _ => {}
        }
        Ok(())
    }

    fn route(&mut self, out: &mut Drawing, section: &str, w: &[&'a str]) -> Result<(), String> {
        let layer = if section == "$BOARD" {
            OUTLINE
        } else if self.layer.is_empty() {
            "Routes"
        } else {
            self.layer
        };
        match w {
            ["TRACK", id, ..] => self.width = self.tracks.get(id).copied().unwrap_or_default(),
            ["LAYER", name, ..] => self.layer = name,
            ["VIA", _, _, _, _, diameter, ..] => out.circle(
                "Vias",
                point(w, 2, self.scale)?,
                number(diameter)? * self.scale * 0.5,
                true,
            ),
            ["LINE" | "ARC", ..] => out.line(
                layer,
                point(w, 1, self.scale)?,
                point(w, 3, self.scale)?,
                self.width,
            ),
            ["CIRCLE", _, _, r, ..] => out.circle(
                layer,
                point(w, 1, self.scale)?,
                number(r)? * self.scale,
                false,
            ),
            ["RECTANGLE", ..] => {
                let [x, y] = point(w, 1, self.scale)?;
                let [dx, dy] = point(w, 3, self.scale)?;
                out.rect(layer, [x, y], [x + dx, y + dy]);
            }
            _ => {}
        }
        Ok(())
    }
}
