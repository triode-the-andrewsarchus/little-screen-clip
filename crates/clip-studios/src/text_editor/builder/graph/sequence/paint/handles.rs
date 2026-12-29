//! Visible controls use the same points for paint, press and release.
use super::*;
use canvas::{HandleGesture, Handles};
use egui::{Key, PointerButton::Primary};

impl Grid {
    fn message_rect(&self, i: usize) -> Option<Rect> {
        self.rows
            .iter()
            .find(|row| row.hit == Drag::Message(i))
            .map(|r| r.rect)
    }

    pub(super) fn grips(&self, [from, to]: [usize; 2], row: Rect) -> [Pos2; 2] {
        let y = row.top() + 34. * self.scale;
        let end = if from == to { y + 17. * self.scale } else { y };
        [pos2(self.xs[from], y), pos2(self.xs[to], end)]
    }

    pub(super) fn column(&self, pt: Pos2) -> Option<usize> {
        if !self.rect.contains(pt) {
            return None;
        }
        self.xs
            .iter()
            .position(|x| (x - pt.x).abs() <= self.step * 0.5)
    }

    fn plus(row: Rect, clip: Rect) -> Pos2 {
        pos2(clip.right().min(row.right()) - 20., row.center().y)
    }

    pub(super) fn plus_at(&self, g: &Graph, clip: Rect, pt: Pos2) -> Option<usize> {
        let i = g.selected?;
        let row = self.message_rect(i)?;
        (pt.y >= self.top
            && row.contains(pt)
            && clip.contains(pt)
            && Self::plus(row, clip).distance(pt) < 11.
            && !g.insertion_choices(i).is_empty())
        .then_some(i)
    }

    fn handles(&self, g: &Graph, column: Option<usize>) -> Option<Handles> {
        let edge = g.selected?;
        g.editable_ends_for_message(edge)?;
        let row = self.message_rect(edge)?;
        let ends = self.grips(g.preview_ends(edge, column), row);
        // A sticky header must not intercept an off-screen grip.
        let enabled = ends.map(|p| p.y > self.top + 5.);
        Some(Handles {
            edge,
            ends,
            enabled,
        })
    }
}

impl Graph {
    pub(super) fn interact_timeline(
        &mut self,
        ui: &Ui,
        s: &str,
        v: &mut View,
        grid: &Grid,
        response: &egui::Response,
        hover: Option<Drag>,
    ) -> Option<String> {
        if let Some(handles) = grid.handles(self, None)
            && let Some(action) = handles.interact(ui, response, &mut self.lanes.handle)
        {
            self.lanes.drag = None;
            self.board.cancel();
            let HandleGesture::Released(side) = action else {
                return None;
            };
            let drop =
                drawing::drag_position(ui, response).filter(|p| ui.clip_rect().contains(*p))?;
            let changed = self.redirect_message(s, handles.edge, side, grid.column(drop)?)?;
            v.focus = Some(Drag::Message(handles.edge).key());
            return Some(changed);
        }
        if let Some(pt) = drawing::press(ui, response) {
            drawing::lock_arrows(ui, response.id);
            if response.clicked()
                && let Some(i) = grid.plus_at(self, ui.clip_rect(), pt)
            {
                self.continue_at(i, v);
                return None;
            }
            if response.drag_started_by(Primary) {
                self.lanes.drag = grid.pick(pt);
            }
        }
        let keys = [
            Key::C,
            Key::P,
            Key::F2,
            Key::Enter,
            Key::Delete,
            Key::Home,
            Key::End,
            Key::Insert,
        ];
        if let Some(key) = drawing::focus_key(ui, response, &keys) {
            return self.lane_key(s, v, key);
        }
        self.lane_event(s, v, response, hover)
    }
}

impl Stage<'_> {
    pub(super) fn row_controls(&self) {
        let g = self.graph;
        let Some(i) = g.selected else { return };
        let Some(row) = self.grid.message_rect(i) else {
            return;
        };
        if !self.paint.clip_rect().intersects(row) {
            return;
        }
        let accent = self.colors.accent;
        let stroke = Stroke::new(1.8, accent);
        if let Some(handles) = self.grid.handles(g, self.column) {
            // The timeline projects the complete call and return onto the
            // hovered column, so the grips need no extra freehand arrow.
            let at = self
                .paint
                .ctx()
                .pointer_hover_pos()
                .filter(|p| self.paint.clip_rect().contains(*p));
            handles.paint(&self.paint, accent, self.colors.raised, at, None);
        }
        if !g.insertion_choices(i).is_empty() {
            let at = Grid::plus(row, self.paint.clip_rect());
            self.paint.circle(at, 9., self.colors.raised, stroke);
            self.paint.hline(at.x - 4.5..=at.x + 4.5, at.y, stroke);
            self.paint.vline(at.x, at.y - 4.5..=at.y + 4.5, stroke);
        }
    }

    pub(super) fn timing_marker(&self) {
        let at = self.graph.lanes.insertion;
        let (i, below) = match at {
            Position::End => return,
            Position::Before(i) | Position::Inside(i) => (i, false),
            Position::After(i) => (i, true),
        };
        let Some(row) = self.grid.message_rect(i) else {
            return;
        };
        let y = if below { row.bottom() } else { row.top() };
        let c = self.colors.accent;
        self.paint.hline(row.x_range(), y, Stroke::new(2., c));
        self.paint
            .circle_filled(pos2(self.paint.clip_rect().left() + 6., y), 4., c);
    }

    pub(super) fn rewire(&self, i: usize) {
        let Some(to) = self.column else { return };
        let Some(row) = self.grid.message_rect(i) else {
            return;
        };
        let head = self.grid.header(to);
        let stroke = Stroke::new(2., self.colors.accent);
        self.paint
            .rect_stroke(head.expand(2.), 4., stroke, StrokeKind::Outside);
        let guide = Stroke::new(2., self.colors.accent.gamma_multiply(0.55));
        self.paint
            .vline(head.center().x, self.grid.top..=row.bottom(), guide);
    }
}
