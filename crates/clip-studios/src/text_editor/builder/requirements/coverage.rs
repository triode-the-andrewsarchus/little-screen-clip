//! Direct evidence only. An incoming “verifies” link says which item is
//! responsible for verification, not that the verification has passed.
use super::*;
use clip_ui::ui_ext::{fitted_line, trace_ink};
use egui::Color32;
use forms::Form;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Verification,
    Design,
    HighRisk,
}

impl Filter {
    pub(super) fn matches(self, plan: &Plan, i: usize) -> bool {
        match self {
            Self::All => true,
            Self::Verification => plan.coverage(i, "verifies").next().is_none(),
            Self::Design => plan.coverage(i, "satisfies").next().is_none(),
            Self::HighRisk => plan.nodes[i].record.values[2] == "High",
        }
    }
}

impl Requirements {
    pub(super) fn evidence(&mut self, to: usize, verb: &'static str) {
        self.select(to.into());
        let candidate = (self.plan.requirements..self.plan.nodes.len())
            .map(|from| Relation { from, to, verb })
            .filter(|r| !self.plan.duplicate(None, *r))
            .min_by_key(|r| self.plan.suggest(r.from, to).verb != verb);
        if let Some(draft) = candidate {
            self.open(Form::Link { old: None, draft });
        } else {
            self.add_card(true, Some((verb, to)));
        }
    }

    pub(super) fn table(&mut self, ui: &mut Ui, p: &AppPalette, height: f32) {
        self.board.cancel();
        let start = ui.cursor().top();
        let c = WorkbenchColors::from_palette(p);
        self.metrics(ui, &c);
        ui.horizontal_wrapped(|ui| {
            for (f, label) in [
                (Filter::All, "All"),
                (Filter::Verification, "No verification"),
                (Filter::Design, "No design"),
                (Filter::HighRisk, "High risk"),
            ] {
                if ui
                    .add(selection_button(None, label, self.filter == f, p))
                    .clicked()
                {
                    self.filter = f;
                }
            }
        });
        let height = (height - (ui.cursor().top() - start)).max(78.);
        egui::ScrollArea::both()
            .id_salt("direct_coverage")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.rows(ui, &c);
                self.unlinked(ui, p);
            });
        ui.small("Incoming links only   ·   Use + to attach evidence   ·   Matrix shows every relationship");
    }

    fn metrics(&self, ui: &mut Ui, c: &WorkbenchColors) {
        let n = self.plan.requirements;
        let w = (ui.available_width() - 8.) / 2.;
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.), Sense::hover());
        for (column, role, caption, ink) in [
            (0, "verifies", "Verification linked", c.success),
            (1, "satisfies", "Design linked", c.accent),
        ] {
            let count = (0..n)
                .filter(|&i| self.plan.coverage(i, role).next().is_some())
                .count();
            let r =
                Rect::from_min_size(area.min + vec2(column as f32 * (w + 8.), 3.), vec2(w, 52.));
            let paint = ui.painter_at(r);
            paint.rect_filled(r, 6., c.recessed);
            let left = Rect::from_min_max(
                r.left_top() + vec2(12., 8.),
                r.right_top() + vec2(-86., 28.),
            );
            fitted_line(
                Align2::LEFT_CENTER,
                &paint,
                left,
                caption,
                14.,
                c.text_primary,
            );
            paint.text(
                r.right_top() + vec2(-12., 8.),
                Align2::RIGHT_TOP,
                format!("{count} / {n}"),
                FontId::monospace(14.),
                c.text_primary,
            );
            let mut bar = Rect::from_min_max(
                r.left_bottom() + vec2(12., -16.),
                r.right_bottom() - vec2(12., 10.),
            );
            paint.rect_filled(bar, 3., c.border);
            if count > 0 {
                bar.max.x = bar.left() + bar.width() * count as f32 / n as f32;
                paint.rect_filled(bar, 3., ink);
            }
        }
    }

    fn rows(&mut self, ui: &mut Ui, c: &WorkbenchColors) {
        let w = ui.available_width().max(584.);
        let widths = [w * 0.31, w * 0.19, w * 0.25, w * 0.25];
        let (r, _) = ui.allocate_exact_size(vec2(w, 23.), Sense::hover());
        let mut x = r.left() + 8.;
        for (i, label) in [
            "Requirement",
            "Risk / method",
            "Verified by",
            "Satisfied by",
        ]
        .iter()
        .enumerate()
        {
            ui.painter().text(
                pos2(x, r.center().y),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(13.),
                c.text_secondary,
            );
            x += widths[i];
        }
        let mut empty = true;
        for i in 0..self.plan.requirements {
            if !self.filter.matches(&self.plan, i) {
                continue;
            }
            empty = false;
            let lines = self
                .plan
                .coverage(i, "verifies")
                .count()
                .max(self.plan.coverage(i, "satisfies").count())
                .max(1);
            let (r, _) = ui
                .allocate_exact_size(vec2(w, (lines as f32 * 30. + 10.).max(63.)), Sense::hover());
            if self.board.reveal && self.port().is_some_and(|p| p.node == i) {
                ui.scroll_to_rect(r, None);
                self.board.reveal = false;
            }
            if !ui.is_rect_visible(r) {
                continue;
            }
            let split = r.center().x;
            let record = Rect::from_min_max(r.min, pos2(split, r.bottom()));
            self.row(ui, c, i, record, widths[0]);
            for (index, verb) in ["verifies", "satisfies"].into_iter().enumerate() {
                let min = pos2(split + index as f32 * widths[2], r.top());
                self.chips(
                    ui,
                    c,
                    i,
                    verb,
                    Rect::from_min_size(min, vec2(widths[2], r.height())),
                );
            }
        }
        if empty {
            ui.add_space(10.);
            ui.label(if self.plan.requirements == 0 {
                "Add a requirement to track its coverage."
            } else {
                "No requirements match this filter."
            });
        }
    }

    fn row(&mut self, ui: &mut Ui, c: &WorkbenchColors, i: usize, rect: Rect, width: f32) {
        let selected = self.port().is_some_and(|p| p.node == i);
        let r = &self.plan.nodes[i].record;
        let response = ui
            .interact(rect, ui.scope_id().with(("coverage", i)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!("{}\n{}", r.name, r.values[1]));
        let fill = if response.hovered() {
            c.hover
        } else {
            c.raised
        };
        let paint = ui.painter_at(rect);
        paint.rect_filled(rect, 5., fill);
        if selected {
            paint.rect_stroke(rect, 5., Stroke::new(1.5, c.accent), StrokeKind::Inside);
        }
        let label = [r.values[0].as_str(), r.values[1].as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("   ");
        let left = Rect::from_min_size(rect.min, vec2(width, rect.height()));
        let right = Rect::from_min_max(left.right_top(), rect.max);
        pair(ui, left, &r.name, &label, c.text_primary, c.text_secondary);
        let ink = match r.values[2].as_str() {
            "High" => c.danger,
            "Medium" => c.warning,
            _ => c.text_primary,
        };
        pair(
            ui,
            right,
            &r.values[2],
            &r.values[3],
            trace_ink(fill, ink),
            c.text_secondary,
        );
        if response.double_clicked() {
            self.edit(i.into());
        } else if response.clicked() {
            self.select(i.into());
        }
    }

    fn chips(
        &mut self,
        ui: &mut Ui,
        c: &WorkbenchColors,
        i: usize,
        verb: &'static str,
        area: Rect,
    ) {
        let links = self.plan.coverage(i, verb).collect::<Vec<_>>();
        let empty = links.is_empty();
        let mut x = area.left() + 5.;
        let y = area.center().y;
        let accent = if verb == "verifies" {
            c.success
        } else {
            c.accent
        };
        let n = links.len();
        for (row, k) in links.into_iter().enumerate() {
            let offset = (row as f32 - (n - 1) as f32 / 2.) * 30.;
            let r = Rect::from_min_size(pos2(x, y + offset - 14.), vec2(area.width() - 52., 28.));
            let relation = self.plan.links[k].relation;
            let on = self.selected() == Some(Pick::Link(k));
            let hit = ui
                .interact(r, ui.scope_id().with(("trace_link", k)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(self.plan.caption(relation));
            let paint = ui.painter_at(r);
            let fill = if hit.hovered() {
                c.hover
            } else {
                accent.gamma_multiply(0.12)
            };
            paint.rect_filled(r, 5., fill);
            fitted_line(
                Align2::CENTER_CENTER,
                &paint,
                r.shrink(5.),
                self.plan.name(relation.from),
                13.,
                c.text_primary,
            );
            if on {
                paint.rect_stroke(r, 5., Stroke::new(1.5, accent), StrokeKind::Inside);
            }
            if hit.double_clicked() {
                self.edit(Pick::Link(k));
            } else if hit.clicked() {
                self.select(Pick::Link(k));
            }
        }
        if !empty {
            x = area.right() - 43.;
        }
        let r = Rect::from_min_max(pos2(x, y - 13.), pos2(area.right() - 3., y + 13.));
        let title = if !empty {
            ""
        } else if verb == "verifies" {
            "Verification"
        } else {
            "Design"
        };
        if ui
            .place(
                r,
                selection_button(
                    Some(Icon::Plus),
                    title,
                    false,
                    clip_ui::ui_appearance::palette_for_ui(ui),
                )
                .min_size(r.size()),
            )
            .on_hover_text(format!("Add a {verb} relationship"))
            .clicked()
        {
            self.evidence(i, verb);
        }
    }

    fn unlinked(&mut self, ui: &mut Ui, p: &AppPalette) {
        let first = self.plan.requirements;
        let unused: Vec<_> = (first..self.plan.nodes.len())
            .filter(|&i| self.plan.nodes[i].connected().next().is_none())
            .collect();
        if unused.is_empty() {
            return;
        }
        ui.add_space(8.);
        ui.separator();
        ui.label("Elements without relationships");
        ui.horizontal_wrapped(|ui| {
            for i in unused {
                if ui
                    .add(selection_button(
                        Some(Icon::Layers),
                        short(self.plan.name(i), 28),
                        self.selected() == Some(i.into()),
                        p,
                    ))
                    .clicked()
                {
                    self.select(i.into());
                }
            }
        });
    }
}

fn pair(ui: &Ui, r: Rect, title: &str, sub: &str, color: Color32, muted: Color32) {
    let band = Rect::from_center_size(r.center(), vec2(r.width() - 16., 20.));
    for (text, dy, size, ink) in [(title, -10., 14., color), (sub, 10., 12., muted)] {
        let text = if text.is_empty() { "—" } else { text };
        fitted_line(
            Align2::LEFT_CENTER,
            ui.painter(),
            band.translate(vec2(0., dy)),
            &text.replace(['\r', '\n'], " "),
            size,
            ink,
        );
    }
}
