//! A UXF panel mixes visible content, compartment rules and instructions.
//! Edit a single visible line while preserving the surrounding source bytes.
use super::*;

pub(super) fn element_id<'a, 'i>(node: Node<'a, 'i>) -> Option<&'a str> {
    let current = child(node, "id").and_then(|id| id.text());
    let legacy = child(node, "type").and_then(|kind| kind.text());
    match (current, legacy) {
        (Some(id), None) => Some(id),
        (None, Some(kind)) => {
            let (package, name) = kind.rsplit_once('.')?;
            match package {
                "com.umlet.element"
                | "com.umlet.element.base"
                | "com.umlet.element.allinone"
                | "com.baselet.element.old.element"
                | "com.baselet.element.old.allinone" => Some(name),
                "com.umlet.element.custom"
                    if matches!(
                        name,
                        "InitialState"
                            | "InteractionFrame"
                            | "SeqObjectActive"
                            | "State"
                            | "Systemborder"
                            | "Text"
                    ) =>
                {
                    Some(name)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

pub(super) struct Row<'a> {
    pub index: usize,
    pub text: &'a str,
    pub y: f32,
    pub section: usize,
}

impl Panel {
    pub fn rows(&self) -> impl Iterator<Item = Row<'_>> {
        let mut y = 14.;
        let mut section = 0;
        self.lines
            .iter()
            .enumerate()
            .filter_map(move |(index, (text, _))| {
                if text.contains('=') {
                    return None;
                }
                let row = Row {
                    index,
                    text,
                    section,
                    y,
                };
                if text == "--" {
                    y += 5.;
                    section += 1;
                } else {
                    y += 16.;
                }
                Some(row)
            })
    }

    pub fn editable(&self, index: usize) -> bool {
        index > 0
            && self
                .lines
                .get(index)
                .is_some_and(|(v, _)| v != "--" && !v.trim().is_empty() && !v.contains('='))
    }

    pub fn change_line(&self, index: usize, text: &str) -> Option<Patch> {
        if !self.editable(index) || !valid_line(text) {
            return None;
        }
        let (old, span) = &self.lines[index];
        (old != text).then(|| (span.clone(), escape(text)))
    }

    pub fn move_line(&self, s: &str, index: usize, up: bool) -> Option<String> {
        let next = if up { index.checked_sub(1)? } else { index + 1 };
        if !self.editable(index) || !self.editable(next) {
            return None;
        }
        let before = index.min(next);
        Some(swap(
            s,
            [
                self.lines[before].1.clone(),
                self.lines[before + 1].1.clone(),
            ],
        ))
    }

    pub fn delete_line(&self, s: &str, index: usize) -> Option<Patch> {
        let mut span = self.lines.get(index)?.1.clone();
        if let Some((_, next)) = self.lines.get(index + 1) {
            span.end = next.start;
        } else if index > 0 {
            span.start = self.lines[index - 1].1.end;
        }
        s.get(span.clone())?;
        Some((span, String::new()))
    }

    pub fn add_note_line(&self, s: &str, text: &str) -> Option<Patch> {
        if !valid_line(text) {
            return None;
        }
        let stop = self.lines.iter().find(|(v, _)| v.contains('='));
        let nl = newline(s);
        let line = escape(text);
        if let Some((_, rule)) = stop {
            Some((rule.start..rule.start, format!("{line}{nl}")))
        } else if let Some((_, last)) = self.lines.last() {
            Some((last.end..last.end, format!("{nl}{line}")))
        } else {
            Some(self.label(s, false).slot?.put(text))
        }
    }
}

pub(super) fn valid_line(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && text != "--" && !text.contains(['=', '\n', '\r'])
}

impl Layout {
    pub(super) fn row_at(&self, pt: Pos2) -> Option<(usize, String)> {
        let Pick::Port(port) = self.selected? else {
            return None;
        };
        let shape = &self.shapes[port.node];
        if !matches!(shape.kind, Kind::Class | Kind::Note) {
            return None;
        }
        let Style::Ux(panel) = &shape.paint.source else {
            return None;
        };
        let y = (pt.y - shape.rect().top()) * 10. / self.tools.step;
        let row = panel
            .rows()
            .find(|row| panel.editable(row.index) && (y - row.y).abs() <= 7.)?;
        Some((row.index, row.text.to_owned()))
    }

    pub(super) fn update_row(&self, s: &str, index: usize, value: &str) -> Option<String> {
        let Pick::Port(port) = self.selected? else {
            return None;
        };
        let Style::Ux(panel) = &self.shapes[port.node].paint.source else {
            return None;
        };
        Some(patches(s, vec![panel.change_line(index, value)?]))
    }
}
