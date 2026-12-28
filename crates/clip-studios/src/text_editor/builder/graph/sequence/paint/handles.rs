//! Visible controls use the same points for paint, press and release.
use super::*;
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

    pub(super) fn controls(&self, g: &Graph, clip: Rect, pt: Pos2) -> Option<Control> {
        let i = g.selected?;
        let row = self.message_rect(i)?;
        if pt.y < self.top || !row.contains(pt) || !clip.contains(pt) {
            return None;
        }
        if Self::plus(row, clip).distance(pt) < 11. && !g.insertion_choices(i).is_empty() {
            return Some(Control::Continue(i));
        }
        g.editable_ends_for_message(i)?;
        let side = self
            .grips([g.links[i].from, g.links[i].to], row)
            .iter()
            .position(|a| a.distance(pt) <= 9.)?;
        Some(Control::End(i, side))
    }
}

#[derive(Clone, Copy)]
pub(super) enum Control {
    Continue(usize),
    End(usize, usize),
}

impl Control {
    pub(super) fn hint(self, graph: &Graph) -> &'static str {
        match self {
            Self::Continue(i) if graph.lanes.messages[i].kind == Delivery::Call => {
                "Send from the receiver inside this call"
            }
            Self::Continue(_) => "Continue from the receiver after this message",
            Self::End(..) => "Drag to another participant column to reconnect",
        }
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
        if let Some(pt) = drawing::press(ui, response) {
            drawing::lock_arrows(ui, response.id);
            match grid.controls(self, ui.clip_rect(), pt) {
                Some(Control::Continue(i)) if response.clicked() => {
                    self.continue_at(i, v);
                    return None;
                }
                Some(Control::End(i, side)) if response.drag_started_by(Primary) => {
                    self.board.cancel();
                    self.lanes.handle = Some((i, side));
                    self.lanes.drag = None;
                }
                _ if response.drag_started_by(Primary) => self.lanes.drag = grid.pick(pt),
                _ => {}
            }
        }
        if self.lanes.handle.is_some() {
            if !response.drag_stopped_by(Primary) {
                return None;
            }
            let (i, side) = self.lanes.handle.take()?;
            let drop =
                drawing::drag_position(ui, response).filter(|p| ui.clip_rect().contains(*p))?;
            let target = grid.column(drop)?;
            let changed = self.redirect_message(s, i, side, target)?;
            v.focus = Some(Drag::Message(i).key());
            return Some(changed);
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
        if g.editable_ends_for_message(i).is_some() {
            for end in self.grid.grips(g.preview_ends(i, self.column), row) {
                self.paint.circle(end, 6., self.colors.raised, stroke);
            }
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
