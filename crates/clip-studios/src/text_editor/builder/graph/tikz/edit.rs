use super::*;
use options::Setting;

pub(super) use drawing::plane::{coord, decimal};

pub(super) fn literal(text: &str) -> bool {
    // A balanced inline formula is also a usable label. Leave arbitrary
    // TeX programs in Source, even when they resemble a single caption.
    let mut braces = 0;
    let mut formula = false;
    for c in text.chars() {
        match c {
            '$' => formula = !formula,
            '{' if formula => braces += 1,
            '}' if braces > 0 && formula => braces -= 1,
            c if c.is_alphanumeric() || " .,:!?+=~-*/()<>[]".contains(c) => {}
            '^' | '_' if formula => {}
            _ => return false,
        }
    }
    braces == 0 && !formula && text.len() <= 512
}

impl Item {
    pub fn shifted(&self, s: &str, delta: Vec2, only: Option<usize>) -> Option<String> {
        if self.mapping.is_none() || !delta.is_finite() {
            return None;
        }
        let mut edits = Vec::new();
        for (i, point) in self.points.iter().enumerate() {
            if only.is_some_and(|which| which != i) {
                continue;
            }
            let cm = point.value() + delta;
            if cm.abs().max_elem() > 1000. {
                return None;
            }
            point.changes(cm, &mut edits);
        }
        (!edits.is_empty()).then(|| patches(s, edits))
    }
    pub fn caption(&self, s: &str, value: &str) -> Option<String> {
        if !literal(value) {
            return None;
        }
        if let Some(r) = &self.label {
            return Some(replace(s, r.clone(), value));
        }
        let at = self.label_at?;
        Some(replace(s, at..at, &format!(" node[above] {{{value}}}")))
    }
    pub fn bend(&self, s: &str, angle: f32) -> Option<String> {
        let route = self.route.clone()?;
        let side = if angle >= 0. { "left" } else { "right" };
        let value = format!("bend {side}={}", decimal(angle.abs()));
        let style = self.options.patch(s, Setting::Bend, &value);
        let mut edits = vec![style];
        if !matches!(&s[route.clone()], "to" | "edge") {
            edits.push((route, "to".into()));
        }
        Some(patches(s, edits))
    }
    pub fn removable(&self, s: &str) -> Option<Range<usize>> {
        let owned = drawing::entry_line(s, self.range.clone())
            .filter(|r| s[self.range.end..r.end].trim().is_empty())
            .unwrap_or_else(|| self.range.clone());
        if let Some(id) = self.name() {
            let key = format!("({id}");
            if !super::super::surface::unreferenced(s, &key, &owned) {
                return None;
            }
            let before = &s[..owned.start];
            let after = &s[owned.end..];
            if [before, after].iter().any(|rest| {
                rest.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
                    .any(|part| part == id)
            }) {
                return None;
            }
        }
        Some(owned)
    }
}

impl Picture {
    pub fn append(&self, s: &str, view: &mut View, cmd: &str) -> Option<String> {
        let at = self.end?;
        view.focus = Some(self.items.len().to_string());
        Some(insert(s, at, &format!("  {cmd};")))
    }

    pub fn connect(
        &self,
        s: &str,
        view: &mut View,
        from: usize,
        to: usize,
        bend: f32,
    ) -> Option<String> {
        let a = self.items.get(from)?.name()?;
        let b = self.items.get(to)?.name()?;
        if a == b || !literal(self.name.trim()) {
            return None;
        }
        let label = if self.name.trim().is_empty() {
            String::new()
        } else {
            format!(" node[above] {{{}}}", self.name.trim())
        };
        let arrow = self.new_arrow.tikz();
        let path = if bend == 0. {
            "--".into()
        } else {
            let side = if bend > 0. { "left" } else { "right" };
            format!("to[bend {side}={}]", decimal(bend.abs()))
        };
        self.append(
            s,
            view,
            &format!(r"\draw[{arrow}] ({a}) {path}{label} ({b})"),
        )
    }

    fn object(&self, a: Vec2, b: Vec2) -> Option<String> {
        if !a.is_finite() || !b.is_finite() || a.abs().max_elem().max(b.abs().max_elem()) > 1000. {
            return None;
        }
        let (start, end) = (coord(a), coord(b));
        let color = "draw={rgb,255:red,41;green,95;blue,152}";
        let fill = "fill={rgb,255:red,208;green,235;blue,255}";
        let arrow = self.new_arrow.tikz();
        let style = format!("{color},{fill}");
        Some(match self.input.tool {
            Tool::Node if literal(self.name.trim()) => {
                let id = &self.new_id;
                let name = if self.name.trim().is_empty() {
                    "Node"
                } else {
                    self.name.trim()
                };
                format!(
                    r"\node[{style},{},inner sep=6pt] ({id}) at {start} {{{name}}}",
                    self.shape.key()
                )
            }
            Tool::Line => format!(r"\draw[{arrow},{color}] {start} -- {end}"),
            Tool::Rectangle => format!(r"\draw[{style}] {start} rectangle {end}"),
            Tool::Circle => format!(
                r"\draw[{style}] {start} circle ({})",
                decimal((b - a).length())
            ),
            Tool::Ellipse => {
                let r = (b - a).abs();
                if r.min_elem() < 0.03 {
                    return None;
                }
                format!(
                    r"\draw[{style}] {start} ellipse[x radius={},y radius={}]",
                    decimal(r.x),
                    decimal(r.y)
                )
            }
            Tool::Curve => {
                let d = b - a;
                let offset = vec2(-d.y, d.x) * 0.33;
                let c = coord(a + d * 0.33 + offset);
                let e = coord(b - d * 0.33 + offset);
                format!(r"\draw[{arrow},{color}] {start} .. controls {c} and {e} .. {end}")
            }
            _ => return None,
        })
    }

    pub fn place(&self, s: &str, view: &mut View, start: Vec2, end: Vec2) -> Option<String> {
        if self.input.tool != Tool::Node && (end - start).length() < 0.03 {
            return None;
        }
        self.append(s, view, &self.object(start, end)?)
    }
}
