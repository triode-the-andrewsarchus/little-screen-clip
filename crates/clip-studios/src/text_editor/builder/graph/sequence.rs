//! Lifelines and message operations. A drag cannot jump an activation,
//! comment, note or loop directive hidden by the simplified timeline.
use super::*;
use egui::{Color32, PointerButton, Pos2};

const STEP: f32 = 158.;
const GAP: f32 = 58.;
const FIRST: f32 = 84.;

#[derive(Default)]
pub(super) struct Lanes {
    activations: Vec<(usize, usize, usize)>,
    drag: Option<Drag>,
    actor: bool,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Drag {
    Participant(usize),
    Message(usize),
}
impl Lanes {
    pub fn read(g: &Graph, s: &str) -> Self {
        let mut active = vec![vec![]; g.nodes.len()];
        let mut result = Self::default();
        let mut row = 0;
        for (line, _, range) in statements(s) {
            if let Some(message) = g.links.get(row).filter(|e| e.range == range) {
                if message.activation == Some('+') {
                    active[message.to].push(row);
                }
                row += 1;
                if message.activation == Some('-') {
                    result.end(&mut active, message.from, row);
                }
                continue;
            }
            let Some((command, name)) = line.split_once(' ') else {
                continue;
            };
            if !matches!(command, "activate" | "deactivate") {
                continue;
            }
            if let Some(i) = g.nodes.iter().position(|n| n.id == name.trim()) {
                if command == "activate" {
                    active[i].push(row);
                } else {
                    result.end(&mut active, i, row);
                }
            }
        }
        for (i, lane) in active.into_iter().enumerate() {
            result
                .activations
                .extend(lane.into_iter().map(|a| (i, a, row)));
        }
        result
    }
    fn end(&mut self, active: &mut [Vec<usize>], i: usize, row: usize) {
        if let Some(first) = active[i].pop() {
            self.activations.push((i, first, row));
        }
    }
}

impl Graph {
    pub(in crate::text_editor::builder) fn show(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
    ) -> Option<String> {
        let edit = self.compose_message(ui, p, s);
        ui.separator();
        if self.nodes.is_empty() {
            ui.label("Add a participant to begin.");
            return edit;
        }
        let help = if let Some(i) = self.start {
            format!(
                "From {} · Choose a receiver or press Esc",
                self.nodes[i].name
            )
        } else {
            "Drag between headers to send · Drag a message to reorder · Click to inspect".into()
        };
        ui.small(help);
        let height = (ui.clip_rect().bottom() - ui.cursor().top() - 136.).max(152.);
        let gesture = egui::ScrollArea::both()
            .id_salt("timeline")
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| self.timeline(ui, s, p))
            .inner;
        if let Some(note) = &self.note {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        }
        self.details(ui, s, p).or(gesture).or(edit)
    }
    fn compose_message(&mut self, ui: &mut Ui, p: &AppPalette, s: &str) -> Option<String> {
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            field(ui, &mut self.name, "Participant", 154.);
            if action(
                ui,
                p,
                "Add participant",
                plain(&self.name) && self.nodes.len() < 64,
            ) {
                let at = self.links.first().map_or(self.end, |l| l.range.start);
                let mut statement = self.statement(s);
                if self.lanes.actor {
                    statement = statement.replacen("participant ", "actor ", 1);
                }
                edit = Some(insert(s, at, &statement));
            }
            if self.format != Format::Seqdiag {
                ui.checkbox(&mut self.lanes.actor, "Actor");
            }
        });
        ui.horizontal_wrapped(|ui| {
            field(ui, &mut self.message, "Message", 185.);
            ui.selectable_value(&mut self.reply, false, "Request");
            ui.selectable_value(&mut self.reply, true, "Reply");
            if !valid_text(&self.message) {
                ui.small("Enter a single message without syntax markers.");
            }
        });
        edit
    }
    fn message_at(&self, s: &str, from: usize, to: usize, at: usize) -> Option<String> {
        if !valid_text(&self.message) || self.links.len() >= 256 {
            return None;
        }
        let text = self.relation(&self.nodes[from].id, &self.nodes[to].id);
        Some(insert(s, at, &text))
    }

    fn timeline(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) -> Option<String> {
        let width = (self.nodes.len() as f32 * STEP)
            .max(ui.available_width())
            .max(STEP);
        let (r, response) = ui.allocate_exact_size(
            vec2(width, 65. + self.links.len() as f32 * GAP),
            Sense::click_and_drag(),
        );
        let paint = ui.painter_at(r);
        let accent = crate::hex_to_c32(&p.harmonies.base);
        let step = width / self.nodes.len() as f32;
        let pointer = response
            .interact_pointer_pos()
            .or_else(|| response.hover_pos())
            .filter(|pt| r.contains(*pt));
        let hover = pointer.and_then(|pt| self.lane_hit(r, step, pt));
        self.lifelines(ui, r, step, hover, accent);
        if hover.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        if let (Some(origin), Some(end)) = (ui.input(|i| i.pointer.press_origin()), pointer) {
            if response.drag_started_by(PointerButton::Primary) {
                self.lanes.drag = self.lane_hit(r, step, origin);
            }
            match self.lanes.drag {
                Some(Drag::Participant(_)) => {
                    paint.arrow(origin, end - origin, Stroke::new(2., accent));
                }
                Some(Drag::Message(_)) => {
                    paint.line_segment(
                        [pos2(r.left(), end.y), pos2(r.right(), end.y)],
                        Stroke::new(2., accent),
                    );
                }
                _ => {}
            }
        }
        self.lane_event(s, &response, hover)
    }
    fn lifelines(&self, ui: &Ui, r: Rect, step: f32, hover: Option<Drag>, accent: Color32) {
        let width = r.width();
        let paint = ui.painter_at(r);
        let fg = ui.visuals().text_color();
        let x = |i| r.left() + step * (i as f32 + 0.5);
        let y = |i| r.top() + FIRST + GAP * i as f32;
        paint.rect_filled(r, 5., ui.visuals().extreme_bg_color);
        for (i, node) in self.nodes.iter().enumerate() {
            let selected = self.start == Some(i) || hover == Some(Drag::Participant(i));
            let center = pos2(x(i), r.top() + 22.);
            let header = Rect::from_center_size(center, vec2(step.min(194.) - 10., 36.));
            let style = if selected {
                ui.visuals().widgets.active
            } else {
                ui.visuals().widgets.inactive
            };
            paint.extend(egui::Shape::dashed_line(
                &[center, pos2(x(i), r.bottom())],
                Stroke::new(1., fg.gamma_multiply(0.43)),
                5.,
                4.,
            ));
            paint.rect(
                header,
                6.,
                style.bg_fill,
                Stroke::new(
                    1.5,
                    if selected {
                        accent
                    } else {
                        style.bg_stroke.color
                    },
                ),
                StrokeKind::Inside,
            );
            paint.text(
                center,
                Align2::CENTER_CENTER,
                short(&node.name, 17),
                FontId::proportional(14.),
                fg,
            );
        }
        for &(i, first, end) in &self.lanes.activations {
            let a = pos2(x(i) - 5., y(first) - 27.);
            let b = pos2(x(i) + 5., (y(end) - 27.).min(r.bottom()).max(a.y + 4.));
            paint.rect(
                Rect::from_two_pos(a, b),
                2.,
                ui.visuals().widgets.inactive.bg_fill,
                Stroke::new(1., accent),
                StrokeKind::Inside,
            );
        }
        for (k, e) in self.links.iter().enumerate() {
            let row = Rect::from_min_size(pos2(r.left(), y(k) - 32.), vec2(width, GAP - 1.));
            if !ui.is_rect_visible(row) {
                continue;
            }
            if self.selected == Some(k) || hover == Some(Drag::Message(k)) {
                paint.rect_filled(row, 4., accent.gamma_multiply(0.15));
            }
            paint.text(
                row.left_center() + vec2(7., 0.),
                Align2::LEFT_CENTER,
                k + 1,
                FontId::monospace(11.),
                fg.gamma_multiply(0.66),
            );
            e.draw(
                &paint,
                pos2(x(e.from), y(k)),
                pos2(x(e.to), y(k)),
                accent,
                fg,
            );
        }
    }
    fn lane_hit(&self, r: Rect, step: f32, pt: Pos2) -> Option<Drag> {
        let delta = pt - r.min;
        if delta.y < 46. {
            let i = (delta.x / step) as usize;
            return (i < self.nodes.len()).then_some(Drag::Participant(i));
        }
        let i = ((delta.y - FIRST + 32.) / GAP) as usize;
        (i < self.links.len()).then_some(Drag::Message(i))
    }
    fn lane_event(
        &mut self,
        s: &str,
        response: &egui::Response,
        hover: Option<Drag>,
    ) -> Option<String> {
        if (self.lanes.drag.is_some() || self.start.is_some() || self.selected.is_some())
            && response
                .ctx
                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.lanes.drag = None;
            self.start = None;
            self.selected = None;
        }
        if response.drag_stopped_by(PointerButton::Primary) {
            self.start = None;
            return match (self.lanes.drag.take(), hover) {
                (Some(Drag::Participant(a)), Some(Drag::Participant(b))) => {
                    self.message_at(s, a, b, self.end)
                }
                (Some(Drag::Message(a)), Some(Drag::Message(b))) if a != b => {
                    let edit = self.reorder(s, a, b);
                    if edit.is_none() {
                        self.note =
                            Some("Move messages within the same uninterrupted block.".into());
                    }
                    edit
                }
                _ => None,
            };
        }
        if response.clicked() {
            self.note = None;
            self.selected = None;
            match hover {
                Some(Drag::Participant(i)) => {
                    if let Some(from) = self.start.take() {
                        return self.message_at(s, from, i, self.end);
                    }
                    self.start = Some(i);
                    self.rename = self.nodes[i].name.clone();
                }
                Some(Drag::Message(i)) => {
                    self.start = None;
                    self.select(i);
                }
                None => self.start = None,
            }
        }
        None
    }
    fn reorder(&self, s: &str, from: usize, to: usize) -> Option<String> {
        let (first, last) = (from.min(to), from.max(to));
        let block = self.links.get(first..=last)?;
        for i in first..last {
            Self::adjacent(&self.links, i, 1)?;
        }
        let mut statements: Vec<_> = block
            .iter()
            .map(|e| s[e.range.clone()].trim_end_matches(['\r', '\n']))
            .collect();
        let moved = statements.remove(from - first);
        statements.insert(to - first, moved);
        let mut next = s.to_owned();
        for (e, line) in block.iter().zip(statements).rev() {
            let end = e.range.start + s[e.range.clone()].trim_end_matches(['\r', '\n']).len();
            next.replace_range(e.range.start..end, line);
        }
        Some(next)
    }
}
impl Link {
    fn reply_control(&self, ui: &mut Ui, s: &str) -> Option<String> {
        let op = self.operator.clone()?;
        if self.activation.is_some() || !ui.selectable_label(self.reply, "Reply").clicked() {
            return None;
        }
        let token = &s[op.clone()];
        let toggle = if self.reply {
            token.replacen("--", "-", 1)
        } else {
            token.replacen('-', "--", 1)
        };
        Some(replace(s, op, &toggle))
    }
    fn draw(&self, paint: &egui::Painter, a: Pos2, b: Pos2, accent: Color32, fg: Color32) {
        let stroke = Stroke::new(2., accent);
        let (points, label) = if a == b {
            (
                vec![a, a + vec2(46., 0.), a + vec2(46., 18.), b + vec2(0., 18.)],
                a + vec2(18., 0.),
            )
        } else {
            (vec![a, b], a.lerp(b, 0.5))
        };
        let n = points.len();
        let dir = (points[n - 1] - points[n - 2]).normalized();
        if self.reply {
            paint.extend(egui::Shape::dashed_line(&points, stroke, 6., 4.));
        } else {
            paint.add(egui::Shape::line(points.clone(), stroke));
        }
        paint.arrow(points[n - 1] - dir * 13., dir * 13., stroke);
        paint.text(
            label - vec2(0., 5.),
            Align2::CENTER_BOTTOM,
            short(&self.label, if a == b { 13 } else { 24 }),
            FontId::proportional(13.),
            fg,
        );
    }
}

impl Graph {
    fn details(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) -> Option<String> {
        if let Some(i) = self.selected {
            return self.message_details(ui, s, p, i);
        }
        if let Some(i) = self.start {
            let mut rename = false;
            let n = &self.nodes[i];
            let mut edit = None;
            ui.horizontal_wrapped(|ui| {
                ui.monospace(short(&n.id, 16));
                field(ui, &mut self.rename, "Participant", 165.);
                if action(
                    ui,
                    p,
                    "Rename",
                    plain(&self.rename) && self.rename != n.name,
                ) {
                    rename = true;
                }
                if self.format == Format::Mermaid
                    && ui
                        .add_enabled(
                            valid_text(&self.message),
                            ButtonRole::Secondary.button("Add note", p).compact(),
                        )
                        .on_hover_text("Add a note over this participant using the message text")
                        .clicked()
                {
                    edit = Some(insert(
                        s,
                        self.end,
                        &format!("    Note over {}: {}", n.id, self.message),
                    ));
                }
                if ui
                    .add(ButtonRole::Secondary.button("Cancel", p).compact())
                    .clicked()
                {
                    self.start = None;
                }
            });
            return if rename {
                self.participant_name(i, s)
            } else {
                edit
            };
        }
        ui.small("Select a participant to rename it or a message to edit its text and direction.");
        None
    }
    fn message_details(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        i: usize,
    ) -> Option<String> {
        let e = &self.links[i];
        let mut reply = false;
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!(
                "{} → {}",
                short(&self.nodes[e.from].name, 16),
                short(&self.nodes[e.to].name, 16)
            ));
            if let Some(span) = &e.span {
                field(ui, &mut self.rename, "Message", 165.);
                if action(
                    ui,
                    p,
                    "Apply",
                    valid_text(&self.rename) && self.rename != e.label,
                ) {
                    edit = Some(replace(s, span.clone(), &self.rename));
                }
            }
            if let Some(next) = e.reply_control(ui, s) {
                edit = Some(next);
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (label, step) in [("Earlier", -1), ("Later", 1)] {
                if let Some(ranges) = Self::adjacent(&self.links, i, step)
                    && ui
                        .add(ButtonRole::Secondary.button(label, p).compact())
                        .clicked()
                {
                    edit = Some(swap(s, ranges));
                }
            }
            if let Some(line) = &e.line {
                if ui
                    .add_enabled(
                        valid_text(&self.message) && self.links.len() < 256,
                        ButtonRole::Secondary.button("Insert reply", p).compact(),
                    )
                    .on_hover_text("Reply after this message using the text above")
                    .clicked()
                {
                    reply = true;
                }
                if ui
                    .add_enabled(
                        e.activation.is_none(),
                        ButtonRole::Destructive.button("Remove", p).compact(),
                    )
                    .on_disabled_hover_text(
                        "This message changes an activation. Edit it in Source.",
                    )
                    .clicked()
                {
                    edit = Some(replace(s, line.clone(), ""));
                }
            }
        });
        if reply {
            self.reply = true;
            return self.message_at(s, e.to, e.from, e.line.as_ref()?.end);
        }
        edit
    }
    fn participant_name(&self, i: usize, s: &str) -> Option<String> {
        let n = &self.nodes[i];
        if let Some(span) = &n.span {
            return Some(replace(s, span.clone(), &self.rename));
        }
        let text = self.declare(&n.id, &self.rename);
        if let Some(line) = &n.line {
            let raw = s[line.clone()].trim();
            let at = line.start + s[line.clone()].find(raw)?;
            let actor = raw.starts_with("actor ");
            let text = if actor {
                text.replacen("participant", "actor", 1)
            } else {
                text
            };
            return Some(replace(s, at..at + raw.len(), text.trim()));
        }
        let at = self.links.first().map_or(self.end, |l| l.range.start);
        Some(insert(s, at, &text))
    }
}

fn valid_text(text: &str) -> bool {
    !text.trim().is_empty() && !text.contains(['\n', '\r', ';', '"', '\\']) && !text.contains("%%")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_moves_all_intervening_messages_and_preserves_crlf_and_final_newline() {
        let s = "sequenceDiagram\r\n  A->>B: First\r\n  B->>B: Think\r\n  B-->>A: Done";
        let graph = Graph::parse(Format::Mermaid, s).unwrap();
        let next = graph.reorder(s, 0, 2).unwrap();
        assert_eq!(
            next,
            "sequenceDiagram\r\n  B->>B: Think\r\n  B-->>A: Done\r\n  A->>B: First"
        );
        assert_eq!(
            Graph::parse(Format::Mermaid, &next)
                .unwrap()
                .reorder(&next, 2, 0)
                .unwrap(),
            s
        );
        super::super::super::tests::render(Format::Mermaid, &next);
    }
    #[test]
    fn activations_and_groups_are_barriers() {
        let s = "sequenceDiagram\nA->>+B: Go\nB->>B: Step\nB-->>-A: OK\nloop Poll\nA->>B: Status\nend\n";
        let g = Graph::parse(Format::Mermaid, s).unwrap();
        assert_eq!(g.lanes.activations, vec![(1, 0, 3)]);
        assert!(g.reorder(s, 1, 0).is_none());
        assert!(g.reorder(s, 1, 3).is_none());
        super::super::super::tests::render(Format::Mermaid, s);
    }
    #[test]
    fn alias_changes_keep_the_original_participant_identity() {
        let s = "sequenceDiagram\n  actor A\n  participant B as App\n  A->>B: Open";
        let mut g = Graph::parse(Format::Mermaid, s).unwrap();
        g.rename = "John".into();
        assert_eq!(
            g.participant_name(0, s).unwrap(),
            s.replace("actor A", "actor A as John")
        );
        assert_eq!(
            g.participant_name(1, s).unwrap(),
            s.replace("as App", "as John")
        );
    }
}
