use super::{Editor, MAX_STEPS, Selection};
use egui::{Pos2, Rect, Response, Ui};

pub(super) fn node_at(points: &[Pos2], pos: Pos2) -> Option<usize> {
    points.iter().rposition(|p| p.distance(pos) <= 18.)
}

impl Selection {
    pub(super) fn contains(self, index: usize) -> bool {
        match self {
            Self::Node(i) => i == index,
            Self::Group(mask) => mask & (1u64 << index) != 0,
            _ => false,
        }
    }
    fn inside(points: &[Pos2], rect: Rect) -> Self {
        // Graphs are bounded to 64 nodes, including imported graphs.
        let mut mask = 0u64;
        for (i, &point) in points.iter().enumerate() {
            if rect.contains(point) {
                mask |= 1 << i;
            }
        }
        match mask.count_ones() {
            0 => Self::None,
            1 => Self::Node(mask.trailing_zeros() as usize),
            _ => Self::Group(mask),
        }
    }
}

pub(super) enum Drag {
    Select(Pos2),
    Link(usize),
    Move {
        origin: Pos2,
        starts: Vec<(usize, Pos2)>,
        bounds: Rect,
    },
}

impl Editor {
    fn begin_drag(&mut self, origin: Pos2, points: &[Pos2], shift: bool) -> Drag {
        let Some(index) = node_at(points, origin) else {
            return Drag::Select(origin);
        };
        if !shift {
            self.select(Selection::Node(index));
            return Drag::Link(index);
        }
        if !self.selected.contains(index) {
            self.select(Selection::Node(index));
        }
        let mut bounds = Rect::NOTHING;
        let mut starts = Vec::new();
        for (i, &point) in points.iter().enumerate() {
            if self.selected.contains(i) {
                bounds.extend_with(point);
                starts.push((i, point));
            }
        }
        Drag::Move {
            origin,
            starts,
            bounds,
        }
    }

    fn update_drag(&mut self, area: Rect, points: &mut [Pos2], pos: Pos2) -> Option<Rect> {
        match self.drag.as_ref()? {
            Drag::Link(_) => None,
            Drag::Select(origin) => {
                let rect = Rect::from_two_pos(*origin, pos);
                let selection = Selection::inside(points, rect);
                if self.selected != selection {
                    self.select(selection);
                }
                Some(rect)
            }
            Drag::Move {
                origin,
                starts,
                bounds,
            } => {
                // Clamp the translation once so the whole group stops at the edge.
                let delta = (pos - *origin).clamp(area.min - bounds.min, area.max - bounds.max);
                for &(i, start) in starts {
                    points[i] = area.clamp(start + delta);
                    self.graph.nodes[i].pos = ((points[i] - area.min) / area.size()).into();
                }
                None
            }
        }
    }
    pub(super) fn drag_nodes(
        &mut self,
        r: &Response,
        area: Rect,
        points: &mut [Pos2],
    ) -> Option<Rect> {
        if r.drag_started_by(egui::PointerButton::Primary)
            && let Some(origin) = r.ctx.input(|i| i.pointer.press_origin())
        {
            self.drag = Some(self.begin_drag(origin, points, r.ctx.input(|i| i.modifiers.shift)));
        }
        let rect = r
            .interact_pointer_pos()
            .and_then(|pos| self.update_drag(area, points, pos));
        if r.drag_stopped_by(egui::PointerButton::Primary) {
            self.finish_link(points, r.ctx.input(|i| i.pointer.interact_pos()));
        }
        if !r.ctx.input(|i| i.pointer.primary_down()) {
            self.drag = None;
        }
        rect
    }

    fn finish_link(&mut self, points: &[Pos2], release: Option<Pos2>) {
        if let Some(Drag::Link(start)) = self.drag
            && let Some(end) = release.and_then(|pos| node_at(points, pos))
            && let Some(index) = self.graph.connect(start, end, self.steps)
        {
            self.select(Selection::Ramp(index));
        }
    }

    pub(super) fn ramp_gestures(
        &mut self,
        ui: &Ui,
        r: &Response,
        area: Rect,
        positions: &mut Vec<Pos2>,
    ) -> Option<usize> {
        let hit = r
            .hover_pos()
            .filter(|_| self.drag.is_none())
            .and_then(|pos| self.ramp_at(positions, pos));
        let ramp = if r.secondary_clicked()
            && let Some((i, t)) = hit
            && let Some(id) = self.promote(i, t)
        {
            positions.push(area.min + egui::Vec2::from(self.graph.nodes[id].pos) * area.size());
            None
        } else {
            hit.map(|(i, _)| i)
        };
        self.scroll_ramp(ui, ramp);
        ramp
    }

    fn ramp_at(&self, points: &[Pos2], pos: Pos2) -> Option<(usize, f32)> {
        if node_at(points, pos).is_some() {
            return None;
        }
        self.graph
            .ramps
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, r)| {
                let a = points[r.a];
                let ab = points[r.b] - a;
                let t = ((pos - a).dot(ab) / ab.length_sq().max(1e-5)).clamp(0., 1.);
                ((a + ab * t).distance(pos) <= 11.).then_some((i, t))
            })
    }

    fn scroll_ramp(&mut self, ui: &Ui, hover: Option<usize>) {
        if self.wheel_target != hover {
            ui.ctx().request_repaint();
            self.wheel_target = hover;
            self.wheel_lines = 0.;
        }
        let Some(index) = hover else { return };
        let dy = clip_ui::ui_ext::wheel_delta_including_start(ui.ctx()).y;
        ui.input_mut(|i| i.smooth_scroll_delta.y = 0.);
        let line = ui
            .ctx()
            .options(|o| o.input_options.line_scroll_speed)
            .max(1.);
        self.wheel_lines += dy / line;
        // Some backends report both halves of a wheel click together.
        // Limit the change to one shade per frame for precise adjustments.
        let steps = self.wheel_lines.trunc().clamp(-1., 1.) as i32;
        self.wheel_lines = self.wheel_lines.fract();
        if steps == 0 {
            return;
        }
        ui.ctx().request_repaint();
        let ramp = &mut self.graph.ramps[index];
        ramp.steps = (i32::from(ramp.steps) + steps).clamp(0, i32::from(MAX_STEPS)) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Vec2, pos2};
    #[test]
    fn plain_drag_connects_only_distinct_nodes_without_moving_them() {
        let mut e = Editor::default();
        let old = e.graph.clone();
        let area = Rect::from_min_size(Pos2::ZERO, Vec2::splat(300.));
        let mut points: Vec<_> = old
            .nodes
            .iter()
            .map(|n| area.min + Vec2::from(n.pos) * area.size())
            .collect();
        let start = points[1];
        let end = points[4];
        e.drag = Some(e.begin_drag(start, &points, false));
        e.update_drag(area, &mut points, end);
        e.finish_link(&points, Some(area.center()));
        e.finish_link(&points, Some(start));
        assert_eq!(e.graph, old);
        e.finish_link(&points, Some(end));
        assert_eq!(e.graph.nodes, old.nodes);
        assert_eq!(e.graph.ramps.len(), old.ramps.len() + 1);
        let link = e.graph.ramps.last().unwrap();
        assert_eq!((link.a, link.b, link.steps), (1, 4, e.steps));
        e.drag = Some(e.begin_drag(end, &points, false));
        e.finish_link(&points, Some(start));
        assert_eq!(e.graph.ramps.len(), old.ramps.len() + 1);
    }
    #[test]
    fn box_selection_moves_rigidly_even_past_the_edge_and_deletes_together() {
        let mut e = Editor::default();
        let area = Rect::from_min_max(Pos2::ZERO, pos2(100., 100.));
        let mut points: Vec<_> = e
            .graph
            .nodes
            .iter()
            .map(|n| area.min + Vec2::from(n.pos) * area.size())
            .collect();
        e.drag = Some(e.begin_drag(pos2(93., 29.), &points, false));
        e.update_drag(area, &mut points, pos2(15., 0.));
        assert!(e.selected == Selection::Group(6));
        e.drag = Some(e.begin_drag(points[1], &points, true));
        e.update_drag(area, &mut points, pos2(150., 120.));
        assert_eq!(points[1], pos2(71., 100.));
        assert_eq!(points[2], pos2(100., 100.));
        e.delete();
        assert_eq!(e.graph.nodes.len(), 4);
        assert_eq!(e.graph.ramps.len(), 3);
    }
}
