use super::*;
use clip_ui::{
    ui_appearance::WorkbenchColors,
    ui_ext::{fitted_line, trace_ink},
};
use egui::{Painter, Pos2};

const HEADER: f32 = 76.;
const ROW: f32 = 68.;

struct Stage<'a> {
    paint: Painter,
    colors: WorkbenchColors,
    actors: &'a [usize],
    rect: Rect,
    width: f32,
    top: f32,
}

impl Stage<'_> {
    fn x(&self, slot: usize) -> f32 {
        self.rect.left() + 28. + (slot as f32 + 0.5) * self.width
    }

    fn header(&self, slot: usize) -> Rect {
        Rect::from_center_size(
            pos2(self.x(slot), self.top + HEADER * 0.5),
            vec2((self.width - 16.).min(212.), 50.),
        )
    }

    fn row(&self, i: usize) -> Rect {
        let y = self.rect.top() + HEADER + i as f32 * ROW;
        Rect::from_min_size(pos2(self.rect.left(), y), vec2(self.rect.width(), ROW))
    }

    fn hit(&self, pt: Pos2, count: usize) -> Option<Pick> {
        if !self.rect.contains(pt) {
            return None;
        }
        if pt.y < self.top + HEADER {
            let slot = (0..self.actors.len()).find(|&j| self.header(j).contains(pt))?;
            return Some(self.actors[slot].into());
        }
        let i = ((pt.y - self.rect.top() - HEADER) / ROW) as usize;
        (i < count).then_some(Pick::Link(i))
    }

    fn lanes(&self, p: &AppPalette, nodes: &[Element], hover: Option<Pick>, drag: Option<Pick>) {
        let c = &self.colors;
        self.paint
            .rect_filled(self.rect.with_max_y(self.top + HEADER), 4., c.recessed);
        for (slot, &i) in self.actors.iter().enumerate() {
            let rect = self.header(slot);
            let node = &nodes[i];
            let active = hover == Some(i.into()) || drag == Some(i.into());
            let color = node.ink(p);
            let bg = c
                .raised
                .lerp_to_gamma(color, if active { 0.25 } else { 0.10 });
            let stroke = Stroke::new(if active { 2. } else { 1. }, trace_ink(bg, color));
            let actor = node.kind == "person";
            let shape = if actor { Shape::Actor } else { Shape::Round };
            shape.paint(&self.paint, rect, bg, stroke, 1.);
            let text = rect
                .shrink(6.)
                .with_min_x(rect.left() + if actor { 32. } else { 6. });
            fitted_line(
                Align2::CENTER_CENTER,
                &self.paint,
                text,
                &node.name,
                15.,
                c.text_primary,
            );
        }
    }

    fn lifelines(&self) {
        for slot in 0..self.actors.len() {
            let x = self.x(slot);
            self.paint.line_segment(
                [
                    pos2(x, self.top + HEADER),
                    pos2(x, self.rect.bottom() - 12.),
                ],
                Stroke::new(1., self.colors.border),
            );
        }
    }

    fn message(&self, p: &AppPalette, i: usize, step: &Step, selected: bool, hover: bool) {
        let row = self.row(i).shrink2(vec2(5., 3.));
        if !self.paint.clip_rect().intersects(row) {
            return;
        }
        let c = &self.colors;
        let bg = c.recessed.lerp_to_gamma(
            c.accent,
            if selected {
                0.18
            } else if hover {
                0.1
            } else {
                0.
            },
        );
        if selected || hover {
            self.paint.rect_filled(row, 5., bg);
        }
        let ink = trace_ink(bg, drawing::series(p, if step.reply { 2 } else { 0 }));
        let start = pos2(row.left() + 20., row.center().y);
        self.paint
            .circle_filled(start, 13., bg.lerp_to_gamma(ink, 0.14));
        self.paint.text(
            start,
            Align2::CENTER_CENTER,
            short(&step.order, 4),
            FontId::proportional(13.),
            ink,
        );
        let [a, b] = step
            .ends
            .map(|n| self.actors.iter().position(|&j| j == n).unwrap());
        let mut from = pos2(self.x(a), row.bottom() - 13.);
        let to = pos2(self.x(b), from.y);
        let stroke = Stroke::new(1.7, ink);
        if a == b {
            from += vec2(44., 0.);
            let peak = from - vec2(0., 13.);
            self.paint.line_segment([peak, from], stroke);
            self.paint.line_segment([pos2(to.x, peak.y), peak], stroke);
        } else {
            self.paint.circle_filled(from, 3.6, ink);
        }
        let left = (from.x + to.x) * 0.5;
        let width = if a == b {
            self.width - 10.
        } else {
            (from.x - to.x).abs() - 14.
        };
        let text = Rect::from_center_size(pos2(left, row.top() + 16.), vec2(width, 23.));
        self.paint.rect_filled(text, 4., bg);
        fitted_line(
            Align2::CENTER_CENTER,
            &self.paint,
            text,
            &step.text,
            15.,
            c.text_primary,
        );
        if let Some(tech) = &step.technology
            && a != b
        {
            let line = text.translate(vec2(0., 17.));
            fitted_line(
                Align2::CENTER_CENTER,
                &self.paint,
                line,
                tech,
                11.,
                c.text_secondary,
            );
        }
        if step.reply {
            let head = to - (to - from).normalized() * 38.;
            self.paint
                .extend(egui::Shape::dashed_line(&[from, head], stroke, 7., 5.));
            self.paint.arrow(head, to - head, stroke);
        } else {
            drag_arrow(&self.paint, from, to, stroke);
        }
    }
}

impl Sequence {
    pub(super) fn paint(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        nodes: &[Element],
        height: f32,
    ) -> Option<Gesture> {
        let n = self.lanes.len() as f32;
        let w = (n * 127. + 40.).max(ui.available_width());
        let h = (HEADER + ROW * self.steps.len() as f32 + 18.).max(height - 1.);
        let (rect, response) = ui.allocate_exact_size(vec2(w, h), Sense::click_and_drag());
        let stage = Stage {
            paint: ui.painter_at(rect),
            colors: WorkbenchColors::from_palette(p),
            actors: &self.lanes,
            rect,
            width: (w - 40.) / n,
            top: ui.clip_rect().top().max(rect.top()),
        };
        let hit = |pt| {
            ui.clip_rect()
                .contains(pt)
                .then(|| stage.hit(pt, self.steps.len()))
                .flatten()
        };
        let cursor = drawing::drag_position(ui, &response).or_else(|| response.hover_pos());
        let hover = cursor.and_then(hit);
        stage.paint.rect_filled(rect, 5., stage.colors.recessed);
        stage.lifelines();
        for (i, step) in self.steps.iter().enumerate() {
            stage.message(
                p,
                i,
                step,
                self.selected == Some(i),
                hover == Some(Pick::Link(i)),
            );
        }
        stage.lanes(p, nodes, hover, self.drag);
        if std::mem::take(&mut self.reveal)
            && let Some(i) = self.selected
        {
            ui.scroll_to_rect(stage.row(i).with_min_y(stage.row(i).top() - HEADER), None);
        }
        if response.drag_started() {
            self.drag = drawing::press(ui, &response).and_then(hit);
        }
        if response.dragged()
            && let Some(pt) = cursor
        {
            drawing::scroll_edges(ui, &response);
            stage.guide(self.drag, hover, pt);
        }
        if response.drag_stopped() {
            return match (self.drag.take(), hover) {
                (Some(Pick::Port(a)), Some(Pick::Port(b))) => Some(Gesture::Join(a, b)),
                (Some(Pick::Link(i)), Some(Pick::Link(j))) => {
                    Some(Gesture::Move(i, Vec2::ZERO, Some(j)))
                }
                _ => None,
            };
        }
        if response.clicked() {
            response.request_focus();
            self.select(match hover {
                Some(Pick::Link(i)) => Some(i),
                _ => None,
            });
            self.focus = response.double_clicked();
        }
        None
    }
}

impl Stage<'_> {
    fn guide(&self, drag: Option<Pick>, hover: Option<Pick>, cursor: Pos2) {
        let stroke = Stroke::new(2., self.colors.accent);
        match (drag, hover) {
            (Some(Pick::Port(a)), _) => {
                if let Some(j) = self.actors.iter().position(|&i| i == a.node) {
                    drag_arrow(&self.paint, self.header(j).center(), cursor, stroke);
                }
            }
            (Some(Pick::Link(i)), Some(Pick::Link(j))) if i != j => {
                let row = self.row(j);
                let y = if i < j { row.bottom() } else { row.top() };
                self.paint.hline(row.x_range(), y, stroke);
            }
            _ => {}
        }
    }
}
