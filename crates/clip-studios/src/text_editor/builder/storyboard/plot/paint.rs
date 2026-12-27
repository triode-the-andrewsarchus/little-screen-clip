use super::*;
use egui::{Painter, epaint::QuadraticBezierShape};

pub(super) struct Scene<'a> {
    pub board: &'a Board,
    pub layout: &'a Layout,
    pub paint: Painter,
    pub palette: &'a AppPalette,
    pub colors: WorkbenchColors,
    pub hover: Option<Pick>,
}

impl Scene<'_> {
    pub fn paint(&self, target: Option<Place>, pt: Option<Pos2>) {
        self.paint
            .rect_filled(self.layout.rect, 6., self.colors.recessed);
        for (i, &rect) in self.layout.sections.iter().enumerate() {
            if rect.intersects(self.paint.clip_rect()) {
                self.section(i, rect);
            }
        }
        match self.board.kind {
            Kind::Journey => self.path(),
            Kind::Timeline => self.timeline(),
            Kind::Kanban => {}
        }
        if let Some(place) = target
            && let Some(pt) = pt
        {
            self.placement(place, pt);
        }
    }

    fn surface(&self, r: Rect, pick: Pick, fill: Color32) {
        let c = &self.colors;
        let border = if self.board.selected == pick {
            Stroke::new(2., c.accent)
        } else if self.hover == Some(pick) {
            Stroke::new(1., c.focus)
        } else {
            Stroke::new(1., c.border_subtle)
        };
        self.paint.rect(r, 6., fill, border, StrokeKind::Inside);
    }

    fn section(&self, i: usize, r: Rect) {
        let p = &self.paint;
        let c = &self.colors;
        let color = drawing::series(self.palette, i);
        let group = &self.board.groups[i];
        let header = Rect::from_min_size(r.min, vec2(r.width(), HEADER - 7.));
        p.rect_filled(
            r,
            6.,
            color.gamma_multiply(if self.layout.stacked { 0.065 } else { 0.038 }),
        );
        self.surface(header, Pick::Link(i), color.gamma_multiply(0.1));
        p.rect_filled(
            Rect::from_min_size(r.min + vec2(9., 10.), vec2(5., 18.)),
            2.,
            color,
        );
        p.text(
            header.left_center() + vec2(23., 0.),
            Align2::LEFT_CENTER,
            short(self.board.heading(i), ((r.width() - 66.) / 8.5) as usize),
            FontId::proportional(15.),
            c.text_primary,
        );
        p.text(
            header.right_center() - vec2(12., 0.),
            Align2::RIGHT_CENTER,
            group.items.len().to_string(),
            FontId::monospace(13.),
            c.text_secondary,
        );
        if group.items.is_empty() {
            let pos = header.center_bottom() + vec2(0., 53.);
            p.text(
                pos,
                Align2::CENTER_CENTER,
                "Drop here",
                FontId::proportional(14.),
                c.text_secondary,
            );
        }
        for j in group.items.clone() {
            self.card(j);
        }
    }

    fn card(&self, i: usize) {
        let r = self.layout.cards[i];
        let p = &self.paint;
        let c = &self.colors;
        let item = &self.board.items[i];
        self.surface(r, Pick::from(i), c.raised);
        let text = short(&item.head.label.text, ((r.width() - 21.) / 8.) as usize);
        p.text(
            r.min + vec2(12., 13.),
            Align2::LEFT_TOP,
            text,
            FontId::proportional(15.),
            c.text_primary,
        );
        match &item.body {
            Details::Card(data) => self.metadata(r, data),
            Details::Step(step) => self.people(r, step),
            Details::Period(events) => {
                p.text(
                    r.left_bottom() + vec2(12., -13.),
                    Align2::LEFT_BOTTOM,
                    units(events.len(), "event"),
                    FontId::proportional(13.),
                    c.text_secondary,
                );
            }
        }
    }

    fn metadata(&self, r: Rect, meta: &Metadata) {
        let p = &self.paint;
        let c = &self.colors;
        let priority = match meta.priority.as_str() {
            "Very High" => c.danger,
            "High" => c.warning,
            "Low" | "Very Low" => c.success,
            _ => c.text_secondary,
        };
        if !meta.priority.is_empty() {
            let pt = r.left_top() + vec2(13., 42.);
            p.circle_filled(pt, 3.4, priority);
            p.text(
                pt + vec2(9., 0.),
                Align2::LEFT_CENTER,
                short(&meta.priority, 13),
                FontId::proportional(12.),
                c.text_secondary,
            );
        }
        let foot = r.bottom() - 16.;
        if !meta.ticket.is_empty() {
            p.text(
                pos2(r.left() + 12., foot),
                Align2::LEFT_CENTER,
                short(&meta.ticket, 10),
                FontId::monospace(12.),
                c.accent,
            );
        }
        if !meta.assigned.is_empty() {
            let icon = pos2(r.right() - 18., foot);
            let color = drawing::series(self.palette, meta.assigned.bytes().map(usize::from).sum());
            let initial = meta
                .assigned
                .chars()
                .next()
                .unwrap_or_default()
                .to_uppercase()
                .to_string();
            p.circle_filled(icon, 10., color);
            let ink = clip_ui::ui_ext::contrast_text_c32(color, None, self.palette);
            p.text(
                icon,
                Align2::CENTER_CENTER,
                initial,
                FontId::proportional(12.),
                ink,
            );
            let width = if meta.ticket.is_empty() {
                r.width() - 49.
            } else {
                r.width() - 128.
            };
            p.text(
                icon - vec2(16., 0.),
                Align2::RIGHT_CENTER,
                short(&meta.assigned, (width / 7.) as usize),
                FontId::proportional(13.),
                c.text_secondary,
            );
        }
    }

    fn people(&self, r: Rect, step: &Feeling) {
        for (j, name) in step.actors.iter().take(2).enumerate() {
            let index = self
                .board
                .actors
                .iter()
                .position(|v| v == name)
                .unwrap_or(0);
            let point = r.min + vec2(16., 44. + j as f32 * 18.);
            self.paint
                .circle_filled(point, 4., drawing::series(self.palette, index));
            self.paint.text(
                point + vec2(10., 0.),
                Align2::LEFT_CENTER,
                short(name, ((r.width() - 61.) / 7.) as usize),
                FontId::proportional(13.),
                self.colors.text_secondary,
            );
        }
        if step.actors.len() > 2 {
            self.paint.text(
                r.right_bottom() - vec2(12., 12.),
                Align2::RIGHT_BOTTOM,
                format!("+{}", step.actors.len() - 2),
                FontId::monospace(12.),
                self.colors.text_secondary,
            );
        }
    }

    fn path(&self) {
        let p = &self.paint;
        let c = &self.colors;
        let r = self.layout.scores;
        for n in 0..=5 {
            let y = self.layout.score_y(n);
            p.hline(r.x_range(), y, Stroke::new(1., c.border_subtle));
            p.text(
                pos2(r.left() - 12., y),
                Align2::RIGHT_CENTER,
                n.to_string(),
                FontId::monospace(13.),
                c.text_secondary,
            );
        }
        let steps: Vec<_> = self
            .board
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                let Details::Step(step) = &item.body else {
                    return None;
                };
                let n = self.board.shown_score(i, step);
                Some((
                    n,
                    pos2(self.layout.cards[i].center().x, self.layout.score_y(n)),
                ))
            })
            .collect();
        for pair in steps.windows(2) {
            p.line_segment([pair[0].1, pair[1].1], Stroke::new(2., c.text_muted));
        }
        for (i, (n, pt)) in steps.into_iter().enumerate() {
            let active = self.board.selected == Pick::from(i) || self.hover == Some(Pick::from(i));
            self.face(pt, n, active);
        }
    }

    fn face(&self, pt: Pos2, n: u8, active: bool) {
        let p = &self.paint;
        let c = &self.colors;
        let color = match n {
            0 | 1 => c.danger,
            2 => c.warning,
            3 => c.text_secondary,
            _ => c.success,
        };
        let ink = clip_ui::ui_ext::contrast_text_c32(color, None, self.palette);
        p.circle_filled(pt, 18., c.recessed);
        if active {
            p.circle_stroke(pt, 18., Stroke::new(2., c.accent));
        }
        p.circle_filled(pt, 14., color);
        for x in [-5., 5.] {
            p.circle_filled(pt + vec2(x, -4.), 1.8, ink);
        }
        let dy = (n as f32 - 3.) * 2.6;
        let edge = 4. - dy * 0.42;
        let control = 4. + dy;
        p.add(QuadraticBezierShape::from_points_stroke(
            [
                pt + vec2(-6., edge),
                pt + vec2(0., control),
                pt + vec2(6., edge),
            ],
            false,
            Color32::TRANSPARENT,
            Stroke::new(1.8, ink),
        ));
    }

    fn timeline(&self) {
        let p = &self.paint;
        let c = &self.colors;
        let y = self.layout.rect.top() + GUTTER + HEADER + CARD + 7.;
        p.hline(
            self.layout.rect.shrink(17.).x_range(),
            y,
            Stroke::new(2., c.border),
        );
        for (i, list) in self.layout.events.iter().enumerate() {
            let color = drawing::series(self.palette, self.board.group(i));
            let pt = pos2(self.layout.cards[i].left() + 5., y);
            p.circle_filled(pt, 5., color);
            if let Some(last) = list.last() {
                p.vline(pt.x, pt.y..=last.center().y, Stroke::new(1., color));
            }
            for (j, &box_rect) in list.iter().enumerate() {
                let anchor = pos2(pt.x, box_rect.center().y);
                p.line_segment([anchor, box_rect.left_center()], Stroke::new(1., color));
                p.circle_filled(anchor, 2.5, color);
                self.surface(box_rect, event(i, j), c.panel);
                p.text(
                    box_rect.left_center() + vec2(10., 0.),
                    Align2::LEFT_CENTER,
                    short(
                        &self.board.items[i].events()[j].text,
                        ((box_rect.width() - 21.) / 8.) as usize,
                    ),
                    FontId::proportional(14.),
                    c.text_primary,
                );
            }
        }
    }

    fn marker(&self, target: Place) -> [Pos2; 2] {
        match target {
            Place::Section(g) => {
                let r = self.layout.sections[g];
                let x = if matches!(self.board.drag,Some(Drag::Group(from)) if from<g) {
                    r.right() + 4.
                } else {
                    r.left() - 4.
                };
                [pos2(x, r.top()), pos2(x, r.bottom())]
            }
            Place::Event(i, j) => {
                let r = self.layout.cards[i];
                let y = r.bottom() + 29. + j as f32 * EVENT;
                [pos2(r.left() + 14., y), pos2(r.right(), y)]
            }
            Place::Item { group, slot } => {
                let r = self.layout.sections[group];
                let n = (slot - self.board.groups[group].items.start) as f32;
                if self.layout.stacked {
                    let y = r.top() + HEADER - 4. + n * CARD;
                    [pos2(r.left() + 8., y), pos2(r.right() - 8., y)]
                } else {
                    let x = r.left()
                        + n * r.width() / self.board.groups[group].items.len().max(1) as f32;
                    [pos2(x, r.top() + HEADER), pos2(x, r.bottom())]
                }
            }
        }
    }

    fn placement(&self, target: Place, pt: Pos2) {
        let p = &self.paint;
        let c = &self.colors;
        let ends = self.marker(target);
        p.line_segment(ends, Stroke::new(3., c.accent));
        for point in ends {
            p.circle_filled(point, 4., c.accent);
        }
        let Some(label) = self
            .board
            .drag
            .and_then(|drag| self.board.label(drag.pick()))
        else {
            return;
        };
        let text = p.layout_no_wrap(
            short(&label.text, 21),
            FontId::proportional(14.),
            c.text_primary,
        );
        let size = text.size() + vec2(26., 16.);
        let corner = pt + vec2(15., 14.);
        let pos = corner.min(p.clip_rect().max - size);
        let r = Rect::from_min_size(pos, size);
        p.rect(
            r,
            6.,
            c.raised,
            Stroke::new(1., c.accent),
            StrokeKind::Inside,
        );
        p.galley(r.min + vec2(13., 8.), text, c.text_primary);
    }
}
