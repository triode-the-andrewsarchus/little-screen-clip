//! Style edits retain keys and notation outside the property being edited.
use super::*;

pub(super) struct Paint {
    pub fill: Option<String>,
    pub outline: Option<String>,
    pub source: Style,
}

pub(super) enum Style {
    Bpmn(Attribute),
    Mx(Text),
    Ux(Panel),
}

impl Paint {
    pub fn bpmn(s: &str, n: Node) -> Self {
        let bio = "http://bpmn.io/schema/bpmn/biocolor/1.0";
        let omg = "https://www.omg.org/spec/BPMN/non-normative/color/1.0";
        let fill = n
            .attribute_node((bio, "fill"))
            .or_else(|| n.attribute_node((omg, "background-color")));
        let outline = n
            .attribute((bio, "stroke"))
            .or_else(|| n.attribute((omg, "border-color")));
        let property = if let Some(a) = fill {
            Attribute::Value(a.range_value())
        } else if let Some(ns) = n.lookup_prefix(bio) {
            Attribute::new(s, n, format!("{ns}:fill"))
        } else {
            let prefix = (0u32..)
                .map(|i| format!("clipPaint{i}"))
                .find(|ns| n.lookup_namespace_uri(Some(ns)).is_none())
                .unwrap();
            Attribute::new(s, n, format!("xmlns:{prefix}=\"{bio}\" {prefix}:fill"))
        };
        Self {
            fill: fill.map(|v| v.value().to_owned()),
            outline: outline.map(str::to_owned),
            source: Style::Bpmn(property),
        }
    }

    pub fn drawio(s: &str, n: Node) -> Self {
        let style = Text::attribute(s, n, "style");
        let get = |key| mx(&style.value, key).map(str::to_owned);
        Self {
            fill: get("fillColor"),
            outline: get("strokeColor"),
            source: Style::Mx(style),
        }
    }

    pub fn umlet(panel: Panel) -> Self {
        Self {
            fill: panel.value("bg"),
            outline: panel.value("fg"),
            source: Style::Ux(panel),
        }
    }

    pub fn fill(&self, s: &str, color: &str) -> Option<Patch> {
        match &self.source {
            Style::Bpmn(attr) => Some(attr.put(color)),
            Style::Mx(t) => mx_set(t, "fillColor", color),
            Style::Ux(p) => p.set(s, "bg", color),
        }
    }
}

pub(super) fn mx<'a>(style: &'a str, key: &str) -> Option<&'a str> {
    style
        .split(';')
        .rev()
        .filter_map(|part| part.split_once('='))
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v)
}

pub(super) fn mx_set(style: &Text, key: &str, value: &str) -> Option<Patch> {
    let mut parts = style
        .value
        .split_terminator(';')
        .filter(|p| !p.split_once('=').is_some_and(|(k, _)| k == key))
        .collect::<Vec<_>>();
    let entry = format!("{key}={value}");
    parts.push(&entry);
    Some(style.slot.as_ref()?.put(&format!("{};", parts.join(";"))))
}

pub(super) fn mx_shape(style: &Text, kind: Kind) -> Option<Patch> {
    let mut output = format!("{};", kind.mx_token());
    for item in style.value.split_terminator(';') {
        if item.contains('=')
            && !matches!(item.split_once('=')?.0, "shape" | "rounded" | "perimeter")
        {
            output.push_str(item);
            output.push(';');
        }
    }
    Some(style.slot.as_ref()?.put(&output))
}

/// XML text lines in a UMLet panel include both labels and instructions.
/// Use source ranges for replacement and decoded text for the inspector.
pub(super) struct Panel {
    pub lines: Vec<(String, Span)>,
    end: Option<Container>,
}

impl Panel {
    pub fn read(s: &str, n: Node) -> Self {
        let mut lines = vec![];
        let mut end = None;
        if let Some(panel) = child(n, "panel_attributes") {
            let slot = Container::read(s, panel);
            if !slot.span.is_empty() {
                end = Some(slot);
            } else if let Some(range) = inner(s, panel) {
                let raw = &s[range.clone()];
                let text = panel.text().unwrap_or("");
                if raw.lines().count() == text.lines().count() {
                    lines = statements(raw)
                        .zip(text.lines())
                        .map(|((_, start, r), label)| {
                            let at = range.start + start;
                            let len = raw[r].trim_end_matches(['\r', '\n']).len();
                            (label.to_owned(), at..at + len)
                        })
                        .collect();
                    end = Some(slot);
                }
            }
        }
        Self { lines, end }
    }

    pub fn label(&self, s: &str, relation: bool) -> Text {
        let line = self
            .lines
            .iter()
            .find(|(v, _)| !v.trim().is_empty() && !v.contains('=') && v != "--");
        if let Some((v, range)) = line
            && (relation || self.lines.first() == line)
        {
            return Text {
                value: v.clone(),
                slot: Some(Attribute::Value(range.clone())),
            };
        }
        let slot = self.end.as_ref().map(|body| {
            if let Some((_, first)) = self.lines.first().filter(|_| !relation) {
                Attribute::Insert(first.start..first.start, String::new(), newline(s).into())
            } else {
                let (span, text) = body.append("");
                let prefix = if !span.is_empty() {
                    ">"
                } else if self.lines.is_empty() {
                    ""
                } else {
                    newline(s)
                };
                Attribute::Insert(span, prefix.into(), text.trim_start_matches('>').into())
            }
        });
        Text {
            value: String::new(),
            slot,
        }
    }

    pub fn value(&self, key: &str) -> Option<String> {
        self.lines
            .iter()
            .filter_map(|(line, _)| line.split_once('='))
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.to_owned())
    }

    pub fn set(&self, s: &str, key: &str, value: &str) -> Option<Patch> {
        let line = format!("{key}={}", escape(value));
        if let Some((_, span)) = self
            .lines
            .iter()
            .find(|(line, _)| line.starts_with(&format!("{key}=")))
        {
            return Some((span.clone(), line));
        }
        let separator = if self.lines.is_empty() {
            ""
        } else {
            newline(s)
        };
        Some(self.end.as_ref()?.append(&format!("{separator}{line}")))
    }

    pub fn member(&self, s: &str, method: bool, name: &str) -> Option<Patch> {
        if name.trim().is_empty() || name.contains(['=', '\n', '\r']) || name.trim() == "--" {
            return None;
        }
        let member = escape(name.trim());
        let nl = newline(s);
        let mut section = 0;
        for (line, span) in &self.lines {
            if line == "--" {
                section += 1;
            }
            if section == 2 && !method || line.contains('=') {
                let missing = if section == 0 {
                    if method {
                        format!("--{nl}--{nl}")
                    } else {
                        format!("--{nl}")
                    }
                } else if section == 1 && method {
                    format!("--{nl}")
                } else {
                    String::new()
                };
                return Some((span.start..span.start, format!("{missing}{member}{nl}")));
            }
        }
        let missing = format!("--{nl}").repeat((1 + usize::from(method)).saturating_sub(section));
        Some(self.end.as_ref()?.append(&format!("{nl}{missing}{member}")))
    }
}
