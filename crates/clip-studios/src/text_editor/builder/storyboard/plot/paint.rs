use super::*;
use clip_ui::ui_ext::{CanvasBadge, fitted_line, paint_fitted_line};
use egui::{Painter, epaint::QuadraticBezierShape};

pub(super) struct Scene<'a> {
    pub board: &'a Board,
    pub layout: &'a Layout,
    pub paint: Painter,
    pub palette: &'a AppPalette,
    pub colors: WorkbenchColors,
    pub hover: Option<Drag>,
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
        if let Some(drag) = self.board.drag
            && let Some(pt) = pt
        {
            self.placement(drag, target, pt);
        }
    }

    fn surface(&self, r: Rect, pick: Pick, fill: Color32) {
        let c = &self.colors;
        let border = if self.board.selected == pick {
            Stroke::new(2., c.accent)
        } else if self.hover.map(Drag::pick) == Some(pick) {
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
        let header = self.layout.header(i, p.clip_rect());
        p.rect_filled(
            r,
            6.,
            color.gamma_multiply(if self.layout.stacked { 0.065 } else { 0.038 }),
        );
        self.surface(header, Pick::Link(i), color.gamma_multiply(0.1));
        p.rect_filled(
            Rect::from_min_size(header.min + vec2(9., 10.), vec2(5., 18.)),
            2.,
            color,
        );
        let end = if self.layout.stacked || self.board.drag.is_some() {
            12.
        } else {
            86.
        };
        let count = header.right_center() - vec2(end, 0.);
        fitted_line(
            Align2::LEFT_CENTER,
            p,
            Rect::from_min_max(header.min + vec2(23., 0.), header.max - vec2(end + 25., 0.)),
            self.board.heading(i),
            15.,
            c.text_primary,
        );
        p.text(
            count,
            Align2::RIGHT_CENTER,
            group.items.len().to_string(),
            FontId::monospace(13.),
            c.text_secondary,
        );
        if group.items.is_empty() {
            p.text(
                header.center_bottom() + vec2(0., 64.),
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

    fn label(&self, r: Rect, text: &str, size: f32) {
        let color = self.colors.text_primary;
        let mut job = egui::text::LayoutJob::simple(
            short(text, 180),
            FontId::proportional(size),
            color,
            r.width(),
        );
        job.wrap.max_rows = 2;
        let galley = self.paint.layout_job(job);
        let pos = Align2::LEFT_CENTER
            .align_size_within_rect(galley.size(), r)
            .min;
        self.paint.galley(pos, galley, color);
    }

    fn card(&self, i: usize) {
        let r = self.layout.cards[i];
        let p = &self.paint;
        if !p.clip_rect().intersects(r) {
            return;
        }
        let c = &self.colors;
        let item = &self.board.items[i];
        self.surface(r, Pick::from(i), c.raised);
        self.label(
            Rect::from_min_size(r.min + vec2(11., 5.), vec2(r.width() - 22., 36.)),
            &item.head.label.text,
            14.,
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
            let pt = r.left_top() + vec2(14., 48.);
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
        let right = r.right() - if meta.assigned.is_empty() { 12. } else { 39. };
        let left = r.left() + 11.;
        let width = paint_fitted_line(
            Align2::LEFT_CENTER,
            p,
            Rect::from_min_max(pos2(left, foot - 8.), pos2(right, foot + 8.)),
            &meta.ticket,
            FontId::monospace(12.),
            c.accent,
        );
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
            let start = if width > 0. { left + width + 11. } else { left };
            if right - start > 30. {
                fitted_line(
                    Align2::RIGHT_CENTER,
                    p,
                    Rect::from_min_max(pos2(start, foot - 8.), pos2(right, foot + 8.)),
                    &meta.assigned,
                    13.,
                    c.text_secondary,
                );
            }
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
            let point = r.min + vec2(16., 48. + j as f32 * 17.);
            self.paint
                .circle_filled(point, 4., drawing::series(self.palette, index));
            fitted_line(
                Align2::LEFT_CENTER,
                &self.paint,
                Rect::from_min_max(point + vec2(10., -8.), pos2(r.right() - 32., point.y + 8.)),
                name,
                13.,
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
            p.hline(
                r.x_range(),
                self.layout.score_y(n),
                Stroke::new(1., c.border_subtle),
            );
        }
        let guide = self.board.drag.or(self.hover);
        if let Some(Drag::Score(i, n, _)) = guide {
            let card = self.layout.cards[i];
            let at = pos2(card.center().x, self.layout.score_y(n));
            p.hline(card.x_range(), at.y, Stroke::new(2., c.accent));
            p.circle_stroke(at, 15., Stroke::new(2., c.accent));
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
            let active = self.board.selected == Pick::from(i)
                || self.hover.map(Drag::pick) == Some(Pick::from(i));
            self.face(pt, n, active);
        }
        self.axis();
        if let Some(Drag::Score(i, n, _)) = guide {
            let at = pos2(self.layout.cards[i].center().x, self.layout.score_y(n));
            let (dx, align) = if at.x + 94. > p.clip_rect().right() {
                (-24., Align2::RIGHT_CENTER)
            } else {
                (24., Align2::LEFT_CENTER)
            };
            CanvasBadge {
                heading: &format!("Score {n}"),
                value: None,
                accent: None,
            }
            .paint(
                p,
                at + vec2(dx, 0.),
                align,
                self.layout.rect,
                78.,
                self.palette,
            );
        }
    }

    // A scrolled journey still needs a visible rating scale.
    fn axis(&self) {
        let p = &self.paint;
        let x = self.layout.axis.left();
        p.rect_filled(self.layout.axis, 0., self.colors.recessed);
        for n in 0..=5 {
            p.text(
                pos2(x + 23., self.layout.score_y(n)),
                Align2::RIGHT_CENTER,
                n.to_string(),
                FontId::monospace(13.),
                self.colors.text_secondary,
            );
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
            let r = self.layout.cards[i];
            if r.right() < p.clip_rect().left() || r.left() > p.clip_rect().right() {
                continue;
            }
            let color = drawing::series(self.palette, self.board.group(i));
            let pt = pos2(self.layout.cards[i].left() + 5., y);
            p.circle_filled(pt, 5., color);
            if let Some(last) = list.last() {
                p.vline(pt.x, pt.y..=last.center().y, Stroke::new(1., color));
            }
            for (j, &box_rect) in list.iter().enumerate() {
                if !p.clip_rect().intersects(box_rect) {
                    continue;
                }
                let anchor = pos2(pt.x, box_rect.center().y);
                p.line_segment([anchor, box_rect.left_center()], Stroke::new(1., color));
                p.circle_filled(anchor, 2.5, color);
                self.surface(box_rect, event(i, j), c.panel);
                self.label(
                    box_rect.shrink2(vec2(10., 2.)),
                    &self.board.items[i].events()[j].text,
                    14.,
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

    fn destination(&self, drag: Drag, target: Place) -> (Rect, String) {
        let b = self.board;
        match target {
            Place::Section(i) => {
                let after = matches!(drag, Drag::Group(from) if from < i);
                let prefix = if after { "After" } else { "Before" };
                (
                    self.layout.sections[i],
                    format!("{prefix} {}", short(b.heading(i), 24)),
                )
            }
            Place::Event(i, j) => {
                let earlier = matches!(drag, Drag::Event(item,k) if item == i && k < j);
                let n = j + 1 - usize::from(earlier);
                (
                    self.layout.cards[i],
                    format!("{} · event {n}", short(&b.items[i].head.label.text, 20)),
                )
            }
            Place::Item { group, slot } => {
                let items = &b.groups[group].items;
                let earlier = matches!(drag, Drag::Item(i) if items.contains(&i) && i < slot);
                let n = slot - items.start + 1 - usize::from(earlier);
                (
                    self.layout.sections[group],
                    format!("{} · position {n}", short(b.heading(group), 20)),
                )
            }
        }
    }

    fn placement(&self, drag: Drag, target: Option<Place>, pt: Pos2) {
        let Some(label) = self.board.label(drag.pick()) else {
            return;
        };
        if matches!(drag, Drag::Score(..)) {
            return;
        }
        let p = &self.paint;
        let c = &self.colors;
        let caption = if let Some(place) = target {
            let (r, caption) = self.destination(drag, place);
            p.rect_stroke(r, 6., Stroke::new(1.5, c.accent), StrokeKind::Inside);
            let ends = self.marker(place);
            p.line_segment(ends, Stroke::new(3., c.accent));
            for point in ends {
                p.circle_filled(point, 4., c.accent);
            }
            caption
        } else {
            "No move".into()
        };
        CanvasBadge {
            heading: &short(&label.text, 29),
            value: Some(&caption),
            accent: Some(if target.is_some() {
                c.accent
            } else {
                c.text_muted
            }),
        }
        .paint(
            p,
            pt + vec2(15., 16.),
            Align2::LEFT_TOP,
            self.layout.rect,
            260.,
            self.palette,
        );
    }
}
