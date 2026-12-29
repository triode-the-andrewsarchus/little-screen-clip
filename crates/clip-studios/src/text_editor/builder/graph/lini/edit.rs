//! Every change is relative to the indexed revision. Keep the source's
//! classes, nesting, endpoint side suffixes, comments and newline style.
use super::*;
use drawing::plane::decimal;

pub(super) fn whole_line(s: &str, item: &Item) -> Range<usize> {
    let r = item.statement.clone();
    drawing::entry_line(s, r.clone())
        .filter(|full| matches!(s[r.end..full.end].trim(), "" | ";"))
        .unwrap_or(r)
}

pub(super) fn quote(text: &str) -> String {
    serde_json::to_string(text.trim()).expect("string label")
}

pub(super) fn rename(s: &str, item: &Item, text: &str) -> String {
    let label = if text.trim().is_empty() {
        String::new()
    } else if item.label.is_empty() {
        format!(" {}", quote(text))
    } else {
        quote(text)
    };
    replace(s, item.label.clone(), &label)
}

pub(super) struct Props<'a> {
    pub s: &'a str,
    pub style: &'a Style,
    pub root: bool,
}

impl<'a> Props<'a> {
    pub fn item(s: &'a str, node: &'a Item) -> Self {
        Self {
            s,
            style: &node.style,
            root: false,
        }
    }
    pub fn get(&self, name: &str) -> Option<&'a str> {
        self.style.value(self.s, name).map(|r| &self.s[r])
    }
    fn insertion(&self, values: &str) -> (Range<usize>, String) {
        let span = &self.style.span;
        if span.is_empty() {
            let text = if self.root {
                format!("{{ {values} }}{}", newline(self.s))
            } else {
                format!(" {{ {values} }}")
            };
            return (span.clone(), text);
        }
        let start = span.start + 1;
        (start..start, format!(" {values};"))
    }
    pub fn set(&self, fields: &[(&str, &str)]) -> Option<String> {
        let mut edits = vec![];
        let mut add = vec![];
        for &(name, value) in fields {
            // A flow direction and a grid track list are mutually exclusive.
            // Reuse their slots so comments and mixed style blocks survive.
            let prior = match name {
                "columns" => "direction",
                "direction" => "columns",
                other => other,
            };
            if let Some((key, range)) = self
                .style
                .declaration(self.s, name)
                .or_else(|| self.style.declaration(self.s, prior))
            {
                if &self.s[key.clone()] != name {
                    edits.push((key, name.into()));
                }
                let current = &self.s[range.clone()];
                if current.contains("//") {
                    return None;
                }
                if current != value {
                    edits.push((range, value.into()));
                }
            } else {
                add.push(format!("{name}: {value}"));
            }
        }
        if !add.is_empty() {
            edits.push(self.insertion(&add.join("; ")));
        }
        (!edits.is_empty()).then(|| patches(self.s, edits))
    }
    pub fn offset(&self) -> Option<Vec2> {
        let raw = self.get("translate").unwrap_or("0 0");
        let mut parts = raw.split_whitespace();
        let xy = vec2(parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        (parts.next().is_none() && xy.is_finite()).then_some(xy)
    }
    pub fn translate(&self, v: Vec2) -> Option<String> {
        self.offset()?;
        self.set(&[("translate", &format!("{} {}", decimal(v.x), decimal(v.y)))])
    }
}

fn append(s: &str, parent: Option<&Item>, text: &str) -> Option<String> {
    let Some(parent) = parent else {
        return Some(insert(s, s.len(), text));
    };
    let end = parent.body.as_ref()?.end;
    let line = &s[..end];
    let indent = line.rsplit('\n').next()?;
    if indent.trim().is_empty() {
        return Some(insert(
            s,
            end - indent.len(),
            &format!("{indent}    {text}"),
        ));
    }
    let head = s[..parent.statement.start].rsplit('\n').next()?;
    let indent = &head[..head.len() - head.trim_start().len()];
    let nl = newline(s);
    Some(replace(
        s,
        end..end,
        &format!("{nl}{indent}    {text}{nl}{indent}"),
    ))
}

impl Editor {
    pub(super) fn add(&self, s: &str, view: &mut View, parent: Option<&Item>) -> Option<String> {
        let shape = panel::SHAPES[self.shape].1;
        let id = self.next_id.clone();
        let body = if shape == "group" {
            " { direction: row; gap: 24; padding: 18 } []"
        } else {
            ""
        };
        let entry = format!("|{shape}#{id}| {}{body}", quote(&self.name));
        let draft = append(s, parent, &entry)?;
        view.focus = Some(match parent.and_then(Item::address) {
            Some(path) => format!("{path}.{id}"),
            None => id,
        });
        view.reset();
        Some(draft)
    }
    pub(super) fn declare(&self, s: &str, item: &Item, view: &mut View) -> Option<String> {
        let id = item.address()?;
        let name = id.rsplit('.').next()?;
        if s[item.mark.clone()].starts_with('|') || s[item.mark.clone()].contains('.') {
            return None;
        }
        let draft = append(
            s,
            self.scope(item),
            &format!("|box#{name}| {}", quote(name)),
        )?;
        view.focus = Some(id.into());
        Some(draft)
    }
    pub(super) fn can_remove(&self, s: &str, item: &Item) -> bool {
        if item.implicit()
            || item
                .body
                .as_ref()
                .is_some_and(|r| !s[r.clone()].trim().is_empty())
        {
            return false;
        }
        match &item.kind {
            Kind::Link { shared, .. } => !shared,
            Kind::Node { path, .. } => {
                let id = path.rsplit('.').next().unwrap_or(path);
                id.starts_with('@') || surface::unreferenced(s, id, &item.statement)
            }
        }
    }
    pub(super) fn connect(
        &mut self,
        s: &str,
        view: &mut View,
        from: usize,
        to: usize,
    ) -> Option<String> {
        let address = |i: usize| self.scene.items[i].address();
        let (Some(a), Some(b)) = (address(from), address(to)) else {
            self.input.note = Some("Give both nodes and their groups IDs before connecting.");
            return None;
        };
        if a == b || self.links.len() >= 256 {
            self.input.note = Some("Choose different endpoints within the 256-link limit.");
            return None;
        }
        let op = panel::ARROWS[self.operator].1;
        let mut statement = format!("{a} {op} {b}");
        if !self.name.trim().is_empty() {
            statement.push(' ');
            statement.push_str(&quote(&self.name));
        }
        view.focus = Some(self.scene.items.len().to_string());
        view.reset();
        Some(insert(s, s.len(), &statement))
    }

    pub(super) fn swap_nodes(
        &self,
        s: &str,
        view: &mut View,
        i: usize,
        j: usize,
    ) -> Option<String> {
        let a = &self.scene.items[i];
        let b = &self.scene.items[j];
        if i == j || a.implicit() || b.implicit() || a.parent != b.parent || a.trace() || b.trace()
        {
            return None;
        }
        let mut pair = [whole_line(s, a), whole_line(s, b)];
        pair.sort_by_key(|r| r.start);
        if pair[0].end > pair[1].start {
            return None;
        }
        view.focus = a.address().map(String::from);
        Some(swap(s, pair))
    }
}
