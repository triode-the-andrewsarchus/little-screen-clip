//! A command patches one immutable revision. Named references are never
//! inferred from display labels. Only layout edits ask for a separated grid.
use super::*;

mod structure;

pub(super) struct Stencil {
    pub key: &'static str,
    pub label: &'static str,
    delimiters: (&'static str, &'static str),
}

pub(super) const STENCILS: &[Stencil] = &[
    Stencil {
        key: "square",
        label: "Block",
        delimiters: ("[", "]"),
    },
    Stencil {
        key: "round",
        label: "Rounded",
        delimiters: ("(", ")"),
    },
    Stencil {
        key: "diamond",
        label: "Decision",
        delimiters: ("{", "}"),
    },
    Stencil {
        key: "cylinder",
        label: "Database",
        delimiters: ("[(", ")]"),
    },
    Stencil {
        key: "stadium",
        label: "Capsule",
        delimiters: ("([", "])"),
    },
    Stencil {
        key: "circle",
        label: "Circle",
        delimiters: ("((", "))"),
    },
    Stencil {
        key: "doublecircle",
        label: "Double ring",
        delimiters: ("(((", ")))"),
    },
    Stencil {
        key: "hexagon",
        label: "Hexagon",
        delimiters: ("{{", "}}"),
    },
    Stencil {
        key: "subroutine",
        label: "Process",
        delimiters: ("[[", "]]"),
    },
    Stencil {
        key: "lean_right",
        label: "Input",
        delimiters: ("[/", "/]"),
    },
    Stencil {
        key: "lean_left",
        label: "Output",
        delimiters: ("[\\", "\\]"),
    },
    Stencil {
        key: "trapezoid",
        label: "Trapezoid",
        delimiters: ("[/", "\\]"),
    },
    Stencil {
        key: "inv_trapezoid",
        label: "Inverted",
        delimiters: ("[\\", "/]"),
    },
    Stencil {
        key: "rect_left_inv_arrow",
        label: "Flag",
        delimiters: (">", "]"),
    },
    Stencil {
        key: "block_arrow",
        label: "Arrow",
        delimiters: ("<[", "]>(right)"),
    },
];
impl Stencil {
    fn markup(&self, label: &str) -> String {
        let (a, b) = self.delimiters;
        format!("{a}\"{label}\"{b}")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Place {
    Gap(usize, usize),
    Tail(usize, usize),
    Beside(usize, bool),
    Swap(usize),
}

impl Place {
    pub fn parent(self, g: &Grid) -> usize {
        match self {
            Self::Tail(p, _) => p,
            Self::Gap(i, _) | Self::Beside(i, _) | Self::Swap(i) => g.items[i].parent,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum New {
    Shape(usize),
    Group,
    Gap,
}
impl New {
    pub fn title(self) -> &'static str {
        match self {
            Self::Shape(i) => STENCILS[i].label,
            Self::Group => "Group",
            Self::Gap => "Gap",
        }
    }
}

pub(super) enum Command {
    Add(Place, New, String, usize, Option<usize>),
    Label(Pick, String),
    Shape(usize, usize),
    Fill(usize, String),
    Direction(usize, &'static str),
    Columns(usize, Option<usize>),
    Span(usize, usize),
    Move(usize, Place),
    Duplicate(usize),
    Group(usize),
    Unpack(usize),
    Delete(Pick),
    Connect(usize, usize),
    Marker(usize, &'static str),
    Reverse(usize),
}

pub(super) fn valid(label: &str) -> bool {
    label.len() <= 512 && !label.contains(['"', '\r', '\n', '\0']) && !label.trim().is_empty()
}

impl Grid {
    fn fresh(&self, base: &str) -> String {
        (1..)
            .map(|i| format!("{base}{i}"))
            .find(|id| !self.items.iter().any(|item| item.data.id == *id))
            .expect("more numeric IDs than items")
    }

    pub(super) fn text<'a>(&'a self, s: &'a str, pick: Pick) -> &'a str {
        match pick {
            Pick::Port(port) => {
                let item = &self.items[port.node];
                item.visible()
                    .label
                    .as_ref()
                    .map_or_else(|| item.caption(), |r| &s[r.clone()])
            }
            Pick::Link(i) => self.links[i].label.as_ref().map_or("", |r| &s[r.clone()]),
        }
    }

    fn label(&self, s: &str, i: usize, value: &str) -> String {
        let item = &self.items[i];
        let token = item.visible();
        if let Some(r) = &token.label {
            return replace(s, r.clone(), value);
        }
        let prefix = if item.named() {
            String::new()
        } else {
            format!(":{}", self.fresh("group"))
        };
        replace(s, token.shape.clone(), &format!("{prefix}[\"{value}\"]"))
    }

    fn connection(&self, s: &str, i: usize, text: &str, marker: &str) -> String {
        let link = &self.links[i];
        let style = if text.is_empty() {
            marker.to_owned()
        } else {
            format!("-- \"{text}\" {marker}")
        };
        let span = link.tokens[0].end..link.tokens[1].start;
        replace(s, span, &format!(" {style} "))
    }

    fn fill(&self, s: &str, i: usize, color: &str) -> String {
        let id = &self.items[i].data.id;
        let style = self.directives.iter().rev().find_map(|rule| {
            let body = rule.style.clone()?;
            (&s[rule.targets.first()?.clone()] == id).then_some(body)
        });
        let Some(body) = style else {
            return insert(
                s,
                s.len(),
                &format!("{}style {id} fill:{color}", self.indent(s, 0)),
            );
        };
        let values = s[body.clone()].trim_end_matches(';');
        let mut at = body.start;
        let mut fill = None;
        for value in values.split(',') {
            if let Some((name, _)) = value.split_once(':')
                && name.trim() == "fill"
            {
                fill = Some(trimmed(s, at + name.len() + 1..at + value.len()));
            }
            at += value.len() + 1;
        }
        if let Some(span) = fill {
            return replace(s, span, color);
        }
        let end = body.start + values.len();
        replace(s, end..end, &format!(",fill:{color}"))
    }

    fn columns(&self, s: &str, i: usize, amount: Option<usize>) -> String {
        let item = &self.items[i];
        let value = amount.map_or_else(|| "auto".into(), |n| n.to_string());
        if let Some(span) = &item.columns {
            return replace(s, span.clone(), &value);
        }
        let after = item.token.whole.end;
        structure::after(s, after, &self.indent(s, i), &format!("columns {value}"))
    }
}

impl Blocks {
    pub(super) fn execute(&mut self, s: &str, view: &mut View, command: Command) -> Option<String> {
        use Command::*;
        let grid = &self.grid;
        let mut target = self.tools.selected;
        let draft = match command {
            Label(Pick::Port(p), v) => grid.label(s, p.node, v.trim()),
            Label(Pick::Link(i), v) => {
                let link = &grid.links[i];
                if let Some(r) = &link.label
                    && !v.trim().is_empty()
                {
                    replace(s, r.clone(), v.trim())
                } else {
                    grid.connection(s, i, v.trim(), link.marker(s))
                }
            }
            Fill(i, color) => grid.fill(s, i, &color),
            Shape(i, k) => {
                let token = grid.items[i].visible();
                let value = grid.text(s, i.into());
                let label = if s[token.shape.clone()].contains("\"\x60") {
                    format!("\x60{value}\x60")
                } else {
                    value.to_owned()
                };
                replace(s, token.shape.clone(), &STENCILS[k].markup(&label))
            }
            Direction(i, d) => {
                let span = grid.items[i].visible().shape.clone();
                let start = span.start + s[span.clone()].rfind('(')? + 1;
                replace(s, start..span.end - 1, d)
            }
            Columns(i, n) => grid.columns(s, i, n),
            Connect(a, b) => {
                if !grid.connectable(a, b) {
                    return None;
                }
                target = Some(Pick::Link(grid.links.len()));
                let edge = format!(
                    "{}{} --> {}",
                    grid.indent(s, 0),
                    grid.items[a].data.id,
                    grid.items[b].data.id
                );
                insert(s, s.len(), &edge)
            }
            Marker(i, value) => grid.connection(s, i, grid.text(s, Pick::Link(i)), value),
            Reverse(i) => {
                let (clean, s) = self.structural(s);
                swap(s, clean.links[i].tokens.clone())
            }
            Delete(Pick::Link(i)) => {
                target = None;
                grid.remove_link(s, i)
            }
            cmd => return self.arrange(s, view, cmd),
        };
        self.finish(s, view, draft, target)
    }

    fn finish(
        &mut self,
        s: &str,
        view: &mut View,
        draft: String,
        focus: Option<Pick>,
    ) -> Option<String> {
        self.cancel();
        if s == draft {
            return None;
        }
        match focus {
            Some(Pick::Port(p)) => view.focus = Some(self.grid.items[p.node].data.id.clone()),
            Some(Pick::Link(i)) => view.field_focus = Some(i.into()),
            None => {}
        }
        Some(draft)
    }
}

impl Grid {
    pub(super) fn connectable(&self, a: usize, b: usize) -> bool {
        a != b
            && self.items[a].named()
            && self.items[b].named()
            && !self.links.iter().any(|l| l.ends == [a, b])
    }
}
impl Link {
    pub(super) fn marker<'a>(&self, s: &'a str) -> &'a str {
        let code = &s[self.marker.clone()];
        code.rsplit('"').next().unwrap_or(code).trim()
    }
}
