//! Read just the foreground in a FontForge source. Components refer to
//! source glyph IDs, which need not be sequential or in Unicode order.
use super::{MAX_COMMANDS, MAX_GLYPHS, Outlines};
use kurbo::{Affine, PathEl, Point, QuadBez};
use read_fonts::model::glyph::outline::PathElement;
use std::{collections::HashMap, str::Lines};

pub(super) fn read(text: &str) -> Option<Vec<u8>> {
    let mut lines = text.lines();
    let version = lines.next()?.strip_prefix("SplineFontDB:")?.trim();
    if !matches!(version, "1.0" | "2.0" | "3.0") {
        return None;
    }
    let mut font = Font::default();
    let mut info = HashMap::new();
    let mut quadratic = false;
    while let Some(row) = lines.next() {
        let Some((key, value)) = row.trim().split_once(": ") else {
            continue;
        };
        match key {
            "Layer" if value.starts_with("1 ") => {
                quadratic = value.split_whitespace().nth(1)? == "1";
            }
            "StartChar" => {
                let order2 = quadratic || info.get("Order2") == Some(&"1");
                let glyph = Glyph::read(&mut lines, value, font.glyphs.len(), order2)?;
                font.insert(glyph)?;
            }
            "Order2" | "Ascent" | "Descent" | "FamilyName" | "FullName" | "Weight" | "FontName"
            | "Version" | "Copyright" => {
                info.insert(key, value);
            }
            _ => (),
        }
    }
    let get = |key| info.get(key).copied();
    let asc = get("Ascent").unwrap_or("800").parse().ok()?;
    let desc = get("Descent").unwrap_or("200").parse().ok()?;
    font.outlines()?.build(asc, desc, [
        (0, get("Copyright")),
        (1, get("FamilyName")),
        (2, get("Weight")),
        (4, get("FullName")),
        (5, get("Version")),
        (6, get("FontName")),
        (10, Some("FontForge foreground outlines and components. Other layers, hints, anchors, kerning and layout rules are omitted.")),
    ])
}

#[derive(Default)]
struct Glyph<'a> {
    id: usize,
    name: &'a str,
    code: Option<char>,
    width: u16,
    path: Vec<PathEl>,
    components: Vec<(usize, Affine)>,
}

impl<'a> Glyph<'a> {
    fn read(lines: &mut Lines<'a>, name: &'a str, id: usize, quadratic: bool) -> Option<Self> {
        let mut glyph = Self {
            name,
            id,
            ..Self::default()
        };
        let mut foreground = true;
        while let Some(row) = lines.next() {
            let mut fields = row.split_whitespace();
            match fields.next().unwrap_or("") {
                "EndChar" => return Some(glyph),
                "StartChar:" => return None,
                "Encoding:" => glyph.encoding(fields)?,
                "Width:" => glyph.width = fields.next()?.parse().ok()?,
                "Back" | "Fore" | "Layer:" => {
                    foreground = matches!(row.trim(), "Fore" | "Layer: 1")
                }
                _ if !foreground => (),
                "Refer:" => glyph.components.push(component(fields)?),
                "SplineSet" => glyph.contours(lines.by_ref(), quadratic)?,
                // Version 1 omits the SplineSet label and starts with a move.
                _ if !row.contains(':') && fields.nth(1) == Some("m") => {
                    glyph.contours(std::iter::once(row).chain(lines.by_ref()), quadratic)?;
                }
                _ => (),
            }
        }
        None
    }

    fn encoding(&mut self, mut fields: std::str::SplitWhitespace<'_>) -> Option<()> {
        let slot = fields.next()?;
        let code = fields.next()?.parse::<i32>().ok()?;
        self.id = fields.next().unwrap_or(slot).parse().ok()?;
        self.code = if code >= 0 {
            Some(char::from_u32(code as u32)?)
        } else {
            None
        };
        Some(())
    }

    fn contours(&mut self, lines: impl Iterator<Item = &'a str>, quadratic: bool) -> Option<()> {
        let mut previous = None;
        for row in lines.map(str::trim).filter(|s| !s.is_empty()) {
            if self.path.len() > MAX_COMMANDS {
                return None;
            }
            if row == "EndSplineSet" {
                if previous.is_some() {
                    self.path.push(PathEl::ClosePath);
                }
                return Some(());
            }
            let segment = segment(row, previous, quadratic)?;
            if matches!(segment, PathEl::MoveTo(_)) && previous.is_some() {
                self.path.push(PathEl::ClosePath);
            }
            previous = segment.end_point();
            self.path.push(segment);
        }
        None
    }
}

fn point(fields: &mut std::str::SplitWhitespace<'_>) -> Option<Point> {
    let p = Point::new(fields.next()?.parse().ok()?, fields.next()?.parse().ok()?);
    p.is_finite().then_some(p)
}

fn segment(row: &str, previous: Option<Point>, quadratic: bool) -> Option<PathEl> {
    let mut fields = row.split_whitespace();
    let a = point(&mut fields)?;
    let op = fields.clone().next()?;
    if op == "m" {
        return Some(PathEl::MoveTo(a));
    }
    let start = previous?;
    if op == "l" {
        return Some(PathEl::LineTo(a));
    }
    let b = point(&mut fields)?;
    let end = point(&mut fields)?;
    if fields.next()? != "c" {
        return None;
    }
    if quadratic {
        let curve = QuadBez::new(start, a, end).raise();
        Some(PathEl::CurveTo(curve.p1, curve.p2, end))
    } else {
        Some(PathEl::CurveTo(a, b, end))
    }
}

fn component(mut fields: std::str::SplitWhitespace<'_>) -> Option<(usize, Affine)> {
    let id = fields.next()?.parse().ok()?;
    let mut matrix = [0.; 6];
    fields.nth(1)?; // skip the Unicode value and selection flag
    for n in &mut matrix {
        *n = fields.next()?.parse().ok()?;
    }
    Some((id, Affine::new(matrix)))
}

#[derive(Default)]
struct Font<'a> {
    glyphs: Vec<Glyph<'a>>,
    ids: HashMap<usize, usize>,
}

impl<'a> Font<'a> {
    fn insert(&mut self, glyph: Glyph<'a>) -> Option<()> {
        let index = self.glyphs.len();
        if index >= MAX_GLYPHS || self.ids.insert(glyph.id, index).is_some() {
            return None;
        }
        self.glyphs.push(glyph);
        Some(())
    }

    fn outlines(&self) -> Option<Outlines> {
        let mut out = Outlines::default();
        let mut path = Vec::new();
        let mut stack = Vec::new();
        let mut budget = MAX_COMMANDS;
        for (index, glyph) in self.glyphs.iter().enumerate() {
            path.clear();
            self.draw(glyph, Affine::IDENTITY, &mut path, &mut stack, &mut budget)?;
            out.add(index as u32, glyph.name, glyph.code, glyph.width, &path)?;
        }
        Some(out)
    }

    fn draw(
        &self,
        glyph: &Glyph,
        transform: Affine,
        path: &mut Vec<PathElement>,
        stack: &mut Vec<usize>,
        budget: &mut usize,
    ) -> Option<()> {
        if stack.len() >= 24 || stack.contains(&glyph.id) || !transform.is_finite() {
            return None;
        }
        // Empty and repeated components cost at least one visit, even if
        // their expansion would never append a single drawing command.
        *budget = budget.checked_sub(1 + glyph.path.len())?;
        stack.push(glyph.id);
        for &command in &glyph.path {
            path.push(element(transform * command)?);
        }
        for (target, matrix) in &glyph.components {
            let child = &self.glyphs[*self.ids.get(target)?];
            self.draw(child, transform * *matrix, path, stack, budget)?;
        }
        stack.pop();
        Some(())
    }
}

fn element(command: PathEl) -> Option<PathElement> {
    // Keep double precision through all transforms and OpenType rounding.
    let round = |v: f64| (v + 0.5).floor() as f32;
    Some(match command {
        PathEl::MoveTo(p) => PathElement::MoveTo {
            x: round(p.x),
            y: round(p.y),
        },
        PathEl::LineTo(p) => PathElement::LineTo {
            x: round(p.x),
            y: round(p.y),
        },
        PathEl::CurveTo(a, b, p) => PathElement::CurveTo {
            cx0: round(a.x),
            cy0: round(a.y),
            cx1: round(b.x),
            cy1: round(b.y),
            x: round(p.x),
            y: round(p.y),
        },
        PathEl::ClosePath => PathElement::Close,
        PathEl::QuadTo(..) => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_repeated_components_also_consume_the_expansion_budget() {
        let mut font = Font::default();
        font.insert(Glyph {
            id: 1,
            ..Glyph::default()
        })
        .unwrap();
        let parent = Glyph {
            components: vec![(1, Affine::IDENTITY); 4],
            ..Glyph::default()
        };
        let mut path = Vec::new();
        let mut stack = Vec::new();
        let mut budget = 4;
        assert!(
            font.draw(
                &parent,
                Affine::IDENTITY,
                &mut path,
                &mut stack,
                &mut budget
            )
            .is_none()
        );
        assert!(path.is_empty());
        assert_eq!(budget, 0);
    }
}
