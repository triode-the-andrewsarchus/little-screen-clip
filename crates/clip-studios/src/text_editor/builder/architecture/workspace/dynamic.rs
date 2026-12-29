//! Dynamic view messages belong to the view, separate from the underlying
//! model relationships. The parser also identifies replies to earlier sends.
use super::*;
use index::Authored;

mod paint;

struct Step {
    span: Range<usize>,
    caption: Option<Range<usize>>,
    ends: [usize; 2],
    text: String,
    reply: bool,
    order: String,
    technology: Option<String>,
}

#[derive(Clone)]
struct Send {
    ends: [usize; 2],
    title: String,
    declaration: String,
    default_caption: String,
    technology: String,
    reply: bool,
}

pub(super) struct Sequence {
    steps: Vec<Step>,
    lanes: Vec<usize>,
    choices: Vec<Send>,
    choice: usize,
    message: String,
    pub selected: Option<usize>,
    pub pending: Option<usize>,
    draft: String,
    focus: bool,
    pub reveal: bool,
    explicit_order: bool,
    pub drag: Option<Pick>,
    notice: Option<&'static str>,
}

impl Step {
    fn read(
        s: &str,
        row: Authored,
        nodes: &[Element],
        edge: Connection,
        i: usize,
    ) -> Result<Self, String> {
        let tokens = &row.words;
        let op = tokens
            .iter()
            .position(|r| &s[r.clone()] == "->")
            .ok_or("Missing step arrow.")?;
        let protected = "Use Source for compact or nested dynamic steps.";
        if op == 0
            || tokens.len() < op + 2
            || tokens.len() > op + 4
            || s[tokens[op - 1].clone()] != edge.from
            || s[tokens[op + 1].clone()] != edge.to
        {
            return Err(protected.into());
        }
        let ends = [
            alias(nodes, &edge.from).ok_or(protected)?,
            alias(nodes, &edge.to).ok_or(protected)?,
        ];
        let caption = tokens.get(op + 2).cloned();
        if caption
            .as_ref()
            .is_some_and(|r| !s[r.clone()].starts_with('"'))
        {
            return Err(protected.into());
        }
        let order = if op == 1 {
            (i + 1).to_string()
        } else {
            s[row.span.start..tokens[op - 1].start]
                .trim()
                .trim_end_matches(':')
                .into()
        };
        Ok(Self {
            span: row.span,
            caption,
            ends,
            text: edge.caption,
            reply: edge.reply,
            technology: edge.technology,
            order,
        })
    }

    fn rename(&self, s: &str, draft: &str) -> String {
        if let Some(span) = &self.caption {
            replace(s, span.clone(), &format!("\"{draft}\""))
        } else {
            replace(s, self.span.end..self.span.end, &format!(" \"{draft}\""))
        }
    }

    fn line(&self, s: &str) -> Option<Range<usize>> {
        let range = drawing::entry_line(s, self.span.clone())?;
        let tail = s[self.span.end..range.end].trim();
        (tail.is_empty() || tail.starts_with("//") || tail.starts_with('#')).then_some(range)
    }
}

impl Send {
    fn new(
        nodes: &[Element],
        ends: [usize; 2],
        detail: &str,
        technology: &str,
        reply: bool,
    ) -> Self {
        let [a, b] = ends.map(|i| &nodes[i]);
        let mut title = format!("{} → {}", short(&a.name, 16), short(&b.name, 16));
        if reply {
            title.push_str("   ·   Reply");
        } else if !detail.is_empty() {
            title.push_str(&format!("   ·   {}", short(detail, 19)));
        }
        if !technology.is_empty() {
            title.push_str(&format!("   ·   {}", short(technology, 16)));
        }
        Self {
            ends,
            title,
            reply,
            default_caption: detail.into(),
            declaration: format!("{} -> {}", a.key(), b.key()),
            technology: technology.into(),
        }
    }

    fn statement(&self, label: &str) -> String {
        let mut text = self.declaration.clone();
        let label = match label.trim() {
            "" => &self.default_caption,
            entered => entered,
        };
        if !label.is_empty() || !self.technology.is_empty() {
            text.push_str(&format!(" \"{label}\""));
        }
        if !self.technology.is_empty() {
            text.push_str(&format!(" \"{}\"", self.technology));
        }
        text
    }
}

impl Sequence {
    pub(super) fn read(
        s: &str,
        page: &mut Page,
        nodes: &[Element],
        links: &[Relation],
        binding: Binding,
    ) -> Result<Self, String> {
        if page.steps.len() != binding.links.len() {
            return Err("Use Source to edit parallel or wrapped steps.".into());
        }
        let mut lanes = Vec::new();
        let mut steps = Vec::new();
        let mut explicit_order = false;
        for (i, (row, edge)) in std::mem::take(&mut page.steps)
            .into_iter()
            .zip(binding.links)
            .enumerate()
        {
            explicit_order |= row.words.get(1).is_none_or(|r| &s[r.clone()] != "->");
            let step = Step::read(s, row, nodes, edge, i)?;
            for id in step.ends {
                if !lanes.contains(&id) {
                    lanes.push(id);
                }
            }
            steps.push(step);
        }
        let choices = sends(s, page.scope, nodes, links, &steps);
        Ok(Self {
            steps,
            lanes,
            choices,
            choice: 0,
            message: String::new(),
            selected: None,
            pending: None,
            draft: String::new(),
            focus: false,
            reveal: false,
            explicit_order,
            drag: None,
            notice: None,
        })
    }

    pub(super) fn select(&mut self, index: Option<usize>) {
        self.selected = index.filter(|&i| i < self.steps.len());
        self.draft = self
            .selected
            .map(|i| self.steps[i].text.clone())
            .unwrap_or_default();
        self.notice = None;
    }

    fn reorder(&self, s: &str, from: usize, to: usize) -> Option<String> {
        if from == to || self.explicit_order {
            return None;
        }
        let line = self.steps[from].line(s)?;
        let other = self.steps[to].line(s)?;
        let at = if from < to { other.end } else { other.start };
        drawing::move_lines(s, line, at, "", "").ok()
    }

    // Multiple model relationships may share endpoints. A matching
    // selection in the composer takes precedence over declaration order.
    fn route(&self, ends: [usize; 2]) -> Option<usize> {
        if self
            .choices
            .get(self.choice)
            .is_some_and(|c| c.ends == ends)
        {
            Some(self.choice)
        } else {
            self.choices.iter().position(|c| c.ends == ends)
        }
    }

    fn send(&self, s: &str, body: &Range<usize>) -> Option<String> {
        if !self.allowed() {
            return None;
        }
        let next = self.choices.get(self.choice)?.statement(&self.message);
        Some(Site::block(s, body).insert(s, &next))
    }

    fn allowed(&self) -> bool {
        self.steps.len() < 256 && (self.message.trim().is_empty() || edit::literal(&self.message))
    }

    fn composer(&mut self, ui: &mut Ui, p: &AppPalette) -> bool {
        let Some(choice) = self.choices.get(self.choice).map(|c| c.title.clone()) else {
            ui.weak("Create a relationship in the model first.");
            return false;
        };
        ui.horizontal_wrapped(|ui| {
            let width = (ui.available_width() - 355.).clamp(228., 326.);
            egui::ComboBox::from_id_salt("step_relationship")
                .width(width)
                .selected_text(&choice)
                .show_ui(ui, |ui| {
                    for (i, candidate) in self.choices.iter().enumerate() {
                        ui.selectable_value(&mut self.choice, i, &candidate.title);
                    }
                })
                .response
                .on_hover_text(&choice);
            let enter = text_field(ui, &mut self.message, "Message", &mut false, 185., 120);
            let button = if self.choices[self.choice].reply {
                "Reply"
            } else {
                "Send"
            };
            action(ui, p, button, self.allowed()) || enter && self.allowed()
        })
        .inner
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        view: &mut View,
        s: &str,
        body: &Range<usize>,
        nodes: &[Element],
    ) -> Option<String> {
        let send = self.composer(ui, p);
        let h = drawing::height(ui, view);
        let gesture = if self.steps.is_empty() {
            ui.label("Choose a relationship and send a message.");
            None
        } else {
            egui::ScrollArea::both()
                .id_salt(("workspace_steps", body.start))
                .max_height(h)
                .auto_shrink([false, false])
                .show(ui, |ui| self.paint(ui, p, nodes, h))
                .inner
        };
        if let Some(msg) = self.notice {
            ui.colored_label(ui.visuals().warn_fg_color, msg);
        } else if self.explicit_order {
            ui.small("Explicit order  ·  Edit numbering in Source");
        } else {
            ui.small("Drag between headers to send  ·  Drag a step to reorder  ·  Double-click to rename");
        }
        match gesture {
            Some(Gesture::Move(i, _, Some(j))) => {
                let proposal = self.reorder(s, i, j);
                if proposal.is_some() {
                    self.pending = Some(j);
                } else if i != j {
                    self.notice =
                        Some("Only standalone steps without explicit numbering can move.");
                }
                return proposal;
            }
            Some(Gesture::Join(a, b)) => {
                let Some(i) = self.route([a.node, b.node]) else {
                    self.notice = Some("Add this relationship to the model before sending.");
                    return None;
                };
                self.choice = i;
            }
            _ if !send => return None,
            _ => {}
        }
        let proposal = self.send(s, body)?;
        self.pending = Some(self.steps.len());
        Some(proposal)
    }

    fn step_order(&mut self, ui: &mut Ui, panel: &Inspector<'_>, i: usize) -> Option<String> {
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            for (label, to) in [
                ("Earlier", i.checked_sub(1)),
                ("Later", (i + 1 < self.steps.len()).then_some(i + 1)),
            ] {
                if ui
                    .add_enabled(
                        !self.explicit_order && to.is_some(),
                        ButtonRole::Secondary.button(label, panel.palette).compact(),
                    )
                    .clicked()
                {
                    next = to;
                }
            }
        });
        if let Some(j) = next {
            let proposal = self.reorder(panel.source, i, j)?;
            self.pending = Some(j);
            return Some(proposal);
        }
        None
    }

    pub(super) fn properties(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        body: &Range<usize>,
        nodes: &[Element],
    ) -> Option<String> {
        ui.horizontal(|ui| {
            ui.strong("Interactions");
            ui.small(units(self.steps.len(), "step"));
        });
        let Some(i) = self.selected else {
            let mut pick = None;
            for (i, step) in self.steps.iter().enumerate() {
                if ui
                    .selectable_label(
                        false,
                        format!("{}    {}", step.order, short(&step.text, 32)),
                    )
                    .clicked()
                {
                    pick = Some(i);
                }
            }
            if let Some(i) = pick {
                self.select(Some(i));
                self.reveal = true;
            }
            return None;
        };
        let step = &self.steps[i];
        let [a, b] = step.ends;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!(
                "{}   {} → {}",
                step.order,
                short(&nodes[a].name, 13),
                short(&nodes[b].name, 13)
            ));
            if step.reply {
                ui.small("Reply");
            }
            panel.line(ui, step.span.clone());
        });
        let s = panel.source;
        if ui
            .horizontal_wrapped(|ui| {
                let enter = text_field(ui, &mut self.draft, "Message", &mut self.focus, 180., 120);
                let valid = self.draft != step.text && edit::literal(&self.draft);
                action(ui, panel.palette, "Apply", valid) || enter && valid
            })
            .inner
        {
            return Some(step.rename(s, &self.draft));
        }
        let button = if step.reply { "Follow up" } else { "Add reply" };
        if let Some(edit) = self.step_order(ui, panel, i) {
            return Some(edit);
        }
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            if let Some(j) = self.route([b, a])
                && action(ui, panel.palette, button, self.allowed())
            {
                self.choice = j;
                edit = self.send(s, body);
                self.pending = Some(self.steps.len());
            }
            let line = edit::alone(s, &self.steps[i].span, &None);
            if ui
                .add_enabled(
                    line.is_some(),
                    ButtonRole::Destructive
                        .button("Remove", panel.palette)
                        .compact(),
                )
                .on_disabled_hover_text("Keep shared lines and comments in Source")
                .clicked()
            {
                edit = line.map(|r| replace(s, r, ""));
                self.selected = None;
            }
        });
        edit
    }
}

fn sends(
    s: &str,
    scope: Scope,
    nodes: &[Element],
    links: &[Relation],
    steps: &[Step],
) -> Vec<Send> {
    let mut result = Vec::new();
    for edge in links
        .iter()
        .filter(|l| scope.allows(nodes, l.from) && scope.allows(nodes, l.to))
    {
        let technology = edge.fields.read(s, edge.fields.technology);
        result.push(Send::new(
            nodes,
            [edge.from, edge.to],
            &edge.name,
            technology,
            false,
        ));
    }
    for step in steps.iter().filter(|step| !step.reply) {
        let [a, b] = step.ends;
        // A scope can expose an implied model relationship without an
        // explicit declaration at that level. Keep it available for reuse.
        if !result.iter().any(|c| c.ends == [a, b]) {
            result.push(Send::new(
                nodes,
                step.ends,
                &step.text,
                step.technology.as_deref().unwrap_or(""),
                false,
            ));
        }
        if !result.iter().any(|c| c.ends == [b, a]) {
            result.push(Send::new(nodes, [b, a], "", "", true));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text_editor::builder::tests::render;
    const SOURCE: &str =
        include_str!("../../../../../../../docs/examples/diagrams/requests.structurizr");

    fn read(s: &str) -> (Range<usize>, Sequence) {
        let mut book = Diagram::read(Workspace, s).unwrap().book.unwrap();
        assert_eq!(book.active, Some(0), "{:?}", book.problem);
        let page = book.pages.remove(0);
        let Scene::Sequence(seq) = page.scene else {
            panic!()
        };
        (page.body, seq)
    }

    #[test]
    fn requests_and_replies_edit_view_messages_without_changing_the_model() {
        let (body, mut seq) = read(SOURCE);
        assert_eq!(seq.steps[0].text, "Open a file");
        assert!(seq.steps[1].reply);
        assert_eq!(seq.steps[1].ends, [1, 0]);
        let edit = seq.steps[1].rename(SOURCE, "Return result");
        assert_eq!(edit, SOURCE.replace("Show preview", "Return result"));
        seq.message = "Again".into();
        let added = seq.send(SOURCE, &body).unwrap();
        assert!(added.contains("user -> app \"Again\" \"Desktop\""));
        let (_, new_seq) = read(&added);
        assert_eq!(new_seq.steps.len(), 3);
        render(Format::Structurizr, &added);
    }

    #[test]
    fn dragging_respects_the_selected_relationship_and_technology() {
        let source = SOURCE.replace(
            r#"user -> app "Browses" "Desktop""#,
            "user -> app \"Browses\" \"Desktop\"\n        user -> app \"Exports\" \"HTTPS\"",
        );
        let (body, mut seq) = read(&source);
        seq.choice = 1;
        assert_eq!(seq.route([0, 1]), Some(1));
        assert_eq!(seq.route([1, 0]), Some(2));
        let sent = seq.send(&source, &body).unwrap();
        assert!(sent.contains("            user -> app \"Exports\" \"HTTPS\""));
        let (_, seq) = read(&sent);
        assert_eq!(seq.steps[2].technology.as_deref(), Some("HTTPS"));
        render(Format::Structurizr, &sent);
    }

    #[test]
    fn moving_one_message_carries_its_trailing_comment_and_preserves_crlf() {
        let source = SOURCE
            .replace(
                "Show preview\"",
                "Show preview\"  // note\"\n            user -> app \"Retry\"",
            )
            .replace('\n', "\r\n");
        let (_, seq) = read(&source);
        let edited = seq.reorder(&source, 2, 1).unwrap();
        assert!(edited.contains(
            "user -> app \"Retry\"\r\n            app -> user \"Show preview\"  // note\"\r\n"
        ));
        render(Format::Structurizr, &edited);
    }

    #[test]
    fn invalid_reply_positions_are_rejected_by_native_resolution() {
        let (_, seq) = read(SOURCE);
        let edited = seq.reorder(SOURCE, 1, 0).unwrap();
        let model = Diagram::read(Workspace, &edited).unwrap();
        assert!(model.book.unwrap().problem.is_some());
        assert!(
            clip_diagrams::diagram::render_fixture(Format::Structurizr, &edited, None).is_err()
        );
    }
}
