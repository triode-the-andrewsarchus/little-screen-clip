//! Local patches keep comments and formatting outside the edited tokens.
//! Pinning an implicit chain first names and places all nodes, then writes
//! its connections after both endpoints so the renderer can resolve them.
use super::*;
use source::span;
mod route;

pub(super) fn quoted(label: &str) -> String {
    let body = label.replace('\\', r"\\").replace('"', r#"\""#);
    format!("\"{body}\"")
}

impl Item {
    pub fn suffix(&self, s: &str, value: &str) -> String {
        let at = self.statement.end;
        replace(s, at..at, &format!(" {value}"))
    }
    pub fn rename(&self, s: &str, n: usize, text: &str) -> String {
        let label = quoted(text);
        if let Some(r) = self.labels().nth(n) {
            return replace(s, r, &label);
        }
        let pos = if self.line() { " above" } else { "" };
        self.suffix(s, &format!("{label}{pos}"))
    }
    pub fn change_class(&self, s: &str, kind: Class) -> String {
        let keyword = kind.name();
        if s[self.key.clone()].starts_with('"') {
            return replace(s, self.key.start..self.key.start, &format!("{keyword} "));
        }
        replace(s, self.key.clone(), keyword)
    }
    pub fn moved(&self, s: &str, center: Vec2) -> Option<String> {
        if self.auto() {
            return Some(self.suffix(s, &format!("at {}", coord(center))));
        }
        let mut edits = Vec::new();
        self.anchor(s)?.changes(center, &mut edits);
        Some(patches(s, edits))
    }
    pub fn resizable(&self) -> bool {
        !self.line()
            && !matches!(self.class, Class::Dot | Class::Text)
            && self.keyword(&[Kw::With, Kw::Same]).is_none()
    }
    fn sizes(&self, size: Vec2) -> Vec<(Kw, f32)> {
        if self.class == Class::Circle {
            let d = size.max_elem();
            for key in [Kw::Diameter, Kw::Radius, Kw::Height] {
                if self.keyword(&[key]).is_some() {
                    return vec![(key, if key == Kw::Radius { d * 0.5 } else { d })];
                }
            }
            vec![(Kw::Width, d)]
        } else {
            vec![(Kw::Width, size.x), (Kw::Height, size.y)]
        }
    }
    pub fn resized(&self, s: &str, size: Vec2) -> Option<String> {
        if !self.resizable() || size.min_elem() < 0.05 || size.max_elem() > 100. {
            return None;
        }
        let mut edits = Vec::new();
        let mut extra = String::new();
        if let Some(i) = self.keyword(&[Kw::Fit]) {
            edits.push((span(&self.attrs[i]), String::new()));
        }
        for (kw, v) in self.sizes(size) {
            if let Some(i) = self.keyword(&[kw]) {
                edits.extend(self.dimension(s, i)?.change(v));
            } else {
                let label = if kw == Kw::Width { "width" } else { "height" };
                extra.push_str(&format!(" {label} {}", decimal(v)));
            }
        }
        let at = self.statement.end;
        if !extra.is_empty() {
            edits.push((at..at, extra));
        }
        (!edits.is_empty()).then(|| patches(s, edits))
    }

    pub fn color(&self, kw: Kw) -> Option<String> {
        let next = self.keyword(&[kw])? + 1;
        let n = match &self.attrs.get(next)? {
            Token::Num(value, _) => *value,
            Token::Placename(name) => engine::lookup_color(&name.text),
            _ => return None,
        };
        (self.boundary(next + 1) && (0.0..=16777215.).contains(&n))
            .then(|| format!("#{:06x}", n as u32))
    }
    pub fn recolor(&self, s: &str, kw: Kw, color: &str) -> Option<String> {
        let paint = format!("0x{}", color.strip_prefix('#')?);
        if let Some(i) = self.keyword(&[kw]) {
            self.color(kw)?;
            return Some(replace(s, span(&self.attrs[i + 1]), &paint));
        }
        let key = if kw == Kw::Fill { "fill" } else { "color" };
        Some(self.suffix(s, &format!("{key} {paint}")))
    }
    pub fn pattern(&self, s: &str, pattern: &str) -> Option<String> {
        let Some(i) = self.keyword(&[Kw::Solid, Kw::Dashed, Kw::Dotted]) else {
            return Some(self.suffix(s, pattern));
        };
        let mut r = span(&self.attrs[i]);
        if !self.boundary(i + 1) {
            self.dimension(s, i)?;
            if pattern == "solid" {
                r.end = span(&self.attrs[i + 1]).end;
            }
        }
        Some(replace(s, r, pattern))
    }

    fn name_change(&self, id: &str) -> Option<(Range<usize>, String)> {
        let at = self.statement.start;
        self.name.is_none().then(|| (at..at, format!("{id}: ")))
    }
    fn removal(&self, s: &str) -> Range<usize> {
        let mut r = self.statement.clone();
        let rest = &s[r.end..];
        if rest.starts_with(';') {
            r.end += 1;
            r.end += s[r.end..].len() - s[r.end..].trim_start_matches([' ', '\t']).len();
        } else if let Some(line) = drawing::entry_line(s, r.clone())
            && s[r.end..line.end].trim().is_empty()
        {
            return line;
        }
        r
    }
}

impl Figure {
    pub fn pinned_index(&self, i: usize) -> usize {
        if i.is_multiple_of(2) {
            i / 2
        } else {
            self.items.len().div_ceil(2) + i / 2
        }
    }
    pub fn pin(&self, s: &str, motion: Option<(usize, Vec2)>) -> Option<String> {
        if !self.flow {
            return None;
        }
        let mut edits = vec![];
        let mut links = vec![];
        for (i, item) in self.items.iter().enumerate() {
            if item.line() {
                let link = &s[item.statement.clone()];
                links.push(format!(
                    "{link} from {} to {} chop",
                    self.names[i - 1],
                    self.names[i + 1]
                ));
                edits.push((item.removal(s), String::new()));
                continue;
            }
            edits.extend(item.name_change(&self.names[i]));
            let center = item.bounds?.center().to_vec2();
            let pos = motion.filter(|(n, _)| i == *n).map_or(center, |(_, v)| v);
            let at = item.statement.end;
            edits.push((at..at, format!(" at {}", coord(pos))));
        }
        let source = patches(s, edits);
        Some(if links.is_empty() {
            source
        } else {
            insert(&source, source.len(), &links.join(newline(s)))
        })
    }

    pub fn relocate(&self, s: &str, i: usize, to: Vec2, view: &mut View) -> Option<String> {
        if self.flow {
            let next = self.pin(s, Some((i, to)))?;
            view.focus = Some(self.pinned_index(i).to_string());
            return Some(next);
        }
        self.items[i].moved(s, to)
    }

    pub fn reorder(&self, s: &str, i: usize, j: usize) -> String {
        swap(
            s,
            [
                self.items[i.min(j)].statement.clone(),
                self.items[i.max(j)].statement.clone(),
            ],
        )
    }

    pub fn delete(&self, s: &str, i: usize) -> Option<String> {
        let item = &self.items[i];
        if item.protected || self.items.len() < 2 || self.flow && item.line() {
            return None;
        }
        let mut edits = vec![(item.removal(s), String::new())];
        if self.flow {
            let link = if i == 0 { 1 } else { i - 1 };
            edits.push((self.items[link].removal(s), String::new()));
        }
        Some(patches(s, edits))
    }

    pub fn add_object(&self, s: &str, position: Option<Vec2>) -> Option<String> {
        let body = self.add.body();
        let Some(pt) = position else {
            return self
                .flow
                .then(|| insert(s, s.len(), &format!("arrow; {body}")));
        };
        let name = self.names.last()?;
        self.place(s, &format!("{name}: {body} at {}", coord(pt)))
    }

    pub fn place(&self, s: &str, body: &str) -> Option<String> {
        let base = if self.flow {
            self.pin(s, None)?
        } else {
            s.to_owned()
        };
        Some(insert(&base, base.len(), body))
    }
}
