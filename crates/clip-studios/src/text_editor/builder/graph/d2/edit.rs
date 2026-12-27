use super::*;
use clip_ui::buttons::{ButtonRole::Destructive, toggle};

impl Arrow {
    fn token(self) -> &'static str {
        match self {
            Self::Forward => "->",
            Self::Reverse => "<-",
            Self::Both => "<->",
            Self::Line => "--",
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Forward => "Forward",
            Self::Reverse => "Reverse",
            Self::Both => "Two-way",
            Self::Line => "Line",
        }
    }

    fn choose(&mut self, ui: &mut Ui, salt: &str) {
        egui::ComboBox::from_id_salt(salt)
            .width(94.)
            .selected_text(self.name())
            .show_ui(ui, |ui| {
                for mode in [Self::Forward, Self::Reverse, Self::Both, Self::Line] {
                    ui.selectable_value(self, mode, format!("{}    {}", mode.name(), mode.token()));
                }
            });
    }
}

fn quoted(s: &str, span: &Range<usize>, value: &str) -> String {
    let old = &s[span.clone()];
    let text = if old.starts_with('"') {
        format!("\"{value}\"")
    } else if old.starts_with('\'') {
        format!("'{value}'")
    } else {
        value.into()
    };
    replace(s, span.clone(), &text)
}

impl Edge {
    pub(super) fn dashed(&self, s: &str) -> bool {
        self.dashed.as_ref().is_some_and(|span| {
            s[span.clone()]
                .trim_matches('"')
                .parse::<f32>()
                .is_ok_and(|v| v > 0.)
        })
    }

    pub(super) fn toggle(&self, s: &str, link: &Link) -> String {
        if let Some(at) = &self.dashed {
            return quoted(s, at, if self.dashed(s) { "0" } else { "4" });
        }
        self.insert_style(s, link, "style.stroke-dash: 4")
    }

    pub(super) fn stroke(&self, s: &str, link: &Link, color: &str) -> String {
        let value = format!("\"{color}\"");
        if let Some(at) = &link.props.stroke {
            return replace(s, at.clone(), &value);
        }
        self.insert_style(s, link, &format!("style.stroke: {value}"))
    }

    fn insert_style(&self, s: &str, link: &Link, style: &str) -> String {
        if let Some(r) = &self.block {
            let at = r.start + 1;
            let sep = if s[at..r.end - 1].trim().is_empty() {
                ""
            } else {
                ";"
            };
            return replace(s, at..at, &format!(" {style}{sep}"));
        }
        let colon = if link.span.is_some() { "" } else { ":" };
        let at = link.range.end;
        replace(s, at..at, &format!("{colon} {{ {style} }}"))
    }

    pub(super) fn label(&self, s: &str, link: &Link, name: &str) -> String {
        if let Some(span) = &link.span {
            return quoted(s, span, name);
        }
        let (at, text) = match &self.block {
            Some(r) => (r.start, format!("\"{name}\" ")),
            None => (self.label_at, format!(": \"{name}\"")),
        };
        replace(s, at..at, &text)
    }
}

impl Node {
    pub(in crate::text_editor::builder::graph) fn d2_color(
        &self,
        s: &str,
        key: &str,
        span: &Option<Range<usize>>,
        color: &str,
    ) -> String {
        if let Some(r) = span {
            replace(s, r.clone(), &format!("\"{color}\""))
        } else {
            insert(s, s.len(), &format!("{}.style.{key}: \"{color}\"", self.id))
        }
    }
    pub(in crate::text_editor::builder::graph) fn d2_label(
        &self,
        s: &str,
        name: &str,
    ) -> Option<String> {
        if self.fixed_label {
            return None;
        }
        Some(match &self.span {
            Some(span) => quoted(s, span, name),
            None => insert(s, s.len(), &format!("{}.label: \"{name}\"", self.id)),
        })
    }
}

impl Tools {
    pub(in crate::text_editor::builder::graph) fn relation(
        &self,
        a: &str,
        b: &str,
        label: &str,
    ) -> String {
        let mut text = format!("{a} {} {b}", self.arrow.token());
        if !label.is_empty() || self.dashed {
            text.push(':');
        }
        if !label.is_empty() {
            text.push_str(&format!(" \"{label}\""));
        }
        if self.dashed {
            text.push_str(" { style.stroke-dash: 4 }");
        }
        text
    }

    pub(in crate::text_editor::builder::graph) fn header(
        &mut self,
        ui: &mut Ui,
        message: &mut String,
    ) {
        ui.label("New link");
        self.arrow.choose(ui, "graph_d2_arrow");
        field(ui, message, "Optional label", 155.);
        toggle(ui, &mut self.dashed, "Dashed");
        if !message.is_empty() && !plain(message) {
            ui.weak("Use plain text for the label.");
        }
    }
}

impl Graph {
    pub(in crate::text_editor::builder::graph) fn d2_edge(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        i: usize,
        view: &mut View,
    ) -> Option<String> {
        let link = &self.links[i];
        let edge = &self.d2.edges[i];
        let mut edit = None;
        if edge.shared {
            ui.weak("Label and style apply to the chain. Direction changes just this segment.");
        }
        if edge.fixed {
            ui.weak("Edit this formatted label in Source.");
        } else {
            ui.horizontal_wrapped(|ui| {
                if super::super::surface::commit_label(ui, p, &mut self.rename, &link.label) {
                    edit = Some(edge.label(s, link, self.rename.trim()));
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            let mut arrow = edge.arrow;
            arrow.choose(ui, "graph_d2_segment");
            if arrow != edge.arrow
                && let Some(r) = &link.operator
            {
                edit = Some(replace(s, r.clone(), arrow.token()));
            }
            if ui.selectable_label(edge.dashed(s), "Dashed").clicked() {
                edit = Some(edge.toggle(s, link));
            }
        });
        if let Some(color) = link.props.stroke_picker(ui, s, "Line") {
            edit = Some(edge.stroke(s, link, &color));
        }
        if let Some(r) = &link.line
            && ui
                .add(Destructive.button("Remove link", p).compact())
                .clicked()
        {
            return Some(replace(s, r.clone(), ""));
        }
        if edit.is_some() {
            view.focus = Some(format!("#link{i}"));
        }
        edit
    }

    pub(in crate::text_editor::builder::graph) fn add_inside(
        &self,
        s: &str,
        i: usize,
    ) -> (String, String) {
        let id = format!("{}.{}", self.nodes[i].id, self.next_id(s));
        let draft = insert(s, self.end, &self.declare(&id, self.name.trim()));
        (id, draft)
    }

    pub(in crate::text_editor::builder::graph) fn d2_removal(
        &self,
        s: &str,
        i: usize,
    ) -> Option<Range<usize>> {
        let item = &self.nodes[i];
        if self.nodes.iter().any(|n| n.parent == Some(i))
            || !item.members.is_empty()
            || self.d2.omitted > 0
        {
            return None;
        }
        let line = standalone(s, item.line.as_ref()?)?;
        super::super::surface::unreferenced(s, &item.key, &line).then_some(line)
    }
}
