//! Dragging a node creates a flow. Dragging a ribbon changes its quantity.
//! The two circular grips on a selected ribbon change individual endpoints.
use super::*;
use egui::{CursorIcon, PointerButton::Primary, Response};
mod paint;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Node(usize),
    Band(usize),
    Grip(usize, usize),
}

impl Plot {
    fn node(&self, point: Pos2) -> Option<usize> {
        self.bars
            .iter()
            .enumerate()
            .position(|(i, r)| r.expand(4.).contains(point) || self.title(i).contains(point))
    }

    fn hit(
        &self,
        point: Pos2,
        pick: Option<Pick>,
        tolerance: f32,
        badges: &[(usize, Rect)],
    ) -> Option<Hit> {
        if let Some(Pick::Link(i)) = pick {
            let band = &self.bands[i];
            for side in 0..=1 {
                if band.handle(side).distance(point) < tolerance * 1.6 {
                    return Some(Hit::Grip(i, side));
                }
            }
        }
        if let Some(node) = self.node(point) {
            return Some(Hit::Node(node));
        }
        // Test the actual amount tags visible on the preceding frame.
        // A thin flow may have a label several times wider than the band.
        if let Some(&(i, _)) = badges.iter().find(|(_, tag)| tag.contains(point)) {
            return Some(Hit::Band(i));
        }
        self.bands
            .iter()
            .enumerate()
            .filter_map(|(i, band)| {
                let d = band.distance(point)?;
                let allowance = (band.thickness * 0.5).max(tolerance);
                (d <= allowance).then_some((i, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| Hit::Band(i))
    }
}

impl Gesture {
    fn change(self, data: &Diagram, target: Option<usize>, amount: f64) -> Option<Change> {
        match self {
            Self::Scale { row, value, .. } => {
                (value != data.flows[row].value).then_some(Change::Value(row, value))
            }
            Self::Connect(i) => {
                let j = target?;
                (i != j).then(|| {
                    Change::Write(
                        None,
                        [i, j].map(|n| data.nodes[n].name.clone()),
                        amount.to_string(),
                    )
                })
            }
            Self::Rewire(i, side) => {
                let j = target?;
                let mut ends = data.ends(i);
                ends[side].clone_from(&data.nodes[j].name);
                Some(Change::Write(
                    Some(i),
                    ends,
                    data.flows[i].value.to_string(),
                ))
            }
        }
    }
}

impl Editor {
    fn begin(&mut self, hit: Hit, at: Pos2, response: &Response) {
        let (pick, gesture) = match hit {
            Hit::Node(i) => (Pick::from(i), Gesture::Connect(i)),
            Hit::Band(row) => (
                Pick::Link(row),
                Gesture::Scale {
                    row,
                    origin: at.y,
                    value: self.data.flows[row].value,
                },
            ),
            Hit::Grip(i, side) => (Pick::Link(i), Gesture::Rewire(i, side)),
        };
        self.select(pick);
        self.draft.focus = response.double_clicked();
        if response.drag_started_by(Primary) {
            self.drag = Some(Drag {
                gesture,
                point: at,
                target: None,
            });
        }
    }

    fn update(&mut self, point: Pos2, fine: bool) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        drag.point = point;
        drag.target = self.base.node(point);
        if let Gesture::Scale { row, origin, value } = &mut drag.gesture {
            let step =
                10f64.powf((3. / self.base.unit).log10().round()) * if fine { 0.1 } else { 1. };
            let delta = f64::from(*origin - point.y) / self.base.unit;
            let v = self.data.flows[*row].value + (delta / step).round() * step;
            *value = if v <= 5e-13 {
                0.
            } else {
                rounded(v.clamp(1e-12, 1e12))
            };
        }
    }

    fn pointer(
        &mut self,
        ui: &Ui,
        view: &View,
        response: &Response,
        tolerance: f32,
    ) -> Option<Change> {
        let r = response.rect;
        if (response.drag_started_by(Primary) || response.clicked())
            && let Some(start) = drawing::press(ui, response)
        {
            let at = view.world(start, r);
            if let Some(hit) = self.base.hit(at, self.selected(), tolerance, &self.badges) {
                self.begin(hit, at, response);
            }
        }
        if let Some(point) = response.interact_pointer_pos() {
            self.update(
                view.world(point, r),
                ui.input(|input| input.modifiers.shift),
            );
        }
        if !ui.input(|input| input.pointer.primary_down()) {
            let drag = self.drag.take()?;
            ui.ctx().request_repaint();
            return drag.gesture.change(&self.data, drag.target, self.amount);
        }
        None
    }

    fn keyboard(&mut self, ui: &Ui, response: &Response) -> Option<Change> {
        if self.draft.adding || !response.has_focus() {
            return None;
        }
        let arrows = egui::EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, arrows));
        let key = ui.input_mut(|input| {
            [
                Key::ArrowUp,
                Key::ArrowDown,
                Key::ArrowLeft,
                Key::ArrowRight,
                Key::Enter,
                Key::Delete,
                Key::N,
                Key::Plus,
                Key::Equals,
                Key::Minus,
            ]
            .into_iter()
            .find(|&k| input.consume_key(egui::Modifiers::NONE, k))
        })?;
        match (self.pick, key) {
            (_, Key::Enter) => self.draft.focus = true,
            (_, Key::N) => self.add(None),
            (Pick::Link(i), Key::Delete) => return Some(Change::Remove(i)),
            (Pick::Link(i), Key::Plus | Key::Equals | Key::Minus) => {
                let delta = if key == Key::Minus { -1. } else { 1. };
                return Some(Change::Value(
                    i,
                    rounded((self.data.flows[i].value + delta).max(0.)),
                ));
            }
            _ => {
                if let Some(pick) = self.neighbor(key) {
                    self.reveal(pick);
                }
            }
        }
        None
    }

    fn neighbor(&self, key: Key) -> Option<Pick> {
        let direction = |i: usize, max: usize| {
            if key == Key::ArrowUp {
                i.saturating_sub(1)
            } else {
                (i + 1).min(max - 1)
            }
        };
        let forward = key == Key::ArrowRight;
        match (self.pick, key) {
            (Pick::Link(i), Key::ArrowDown | Key::ArrowUp) => {
                Some(Pick::Link(direction(i, self.data.flows.len())))
            }
            (Pick::Port(p), Key::ArrowDown | Key::ArrowUp) => {
                Some(direction(p.node, self.data.nodes.len()).into())
            }
            (Pick::Link(i), Key::ArrowLeft | Key::ArrowRight) => {
                Some(self.data.flows[i].ends[usize::from(forward)].into())
            }
            (Pick::Port(p), Key::ArrowLeft | Key::ArrowRight) => {
                let n = &self.data.nodes[p.node];
                let list = if forward { &n.outgoing } else { &n.incoming };
                list.first().copied().map(Pick::Link)
            }
            _ => None,
        }
    }

    fn hover(&self, response: Response, hit: Hit) {
        let (cursor, tip) = match hit {
            Hit::Node(i) => (
                CursorIcon::Grab,
                format!(
                    "{}    ·    Drag to another node to add a flow",
                    self.data.nodes[i].name
                ),
            ),
            Hit::Grip(_, side) => (
                CursorIcon::Grab,
                if side == 0 {
                    "Drag to change the source".into()
                } else {
                    "Drag to change the destination".into()
                },
            ),
            Hit::Band(i) => (
                CursorIcon::ResizeVertical,
                format!(
                    "{}\nDrag up to increase the amount. Hold Shift for finer adjustments.",
                    self.description(i)
                ),
            ),
        };
        response.on_hover_cursor(cursor).on_hover_text(tip);
    }

    pub(super) fn chart(&mut self, ui: &mut Ui, p: &AppPalette, view: &mut View) -> Option<Change> {
        let (area, response) = drawing::canvas(ui, view);
        view.update_rect(ui, &response, self.base.bounds.expand(10.));
        let tolerance = (6. / view.scene(ui, area, p).scale()).clamp(3., 16.);
        let change = self.pointer(ui, view, &response, tolerance);
        view.moving = self.drag.is_some();
        let change = if !view.moving && change.is_none() {
            self.keyboard(ui, &response)
        } else {
            change
        };
        if std::mem::take(&mut self.reveal) {
            view.reveal(self.base.item(self.pick), area);
        }
        let hover = response.hover_pos().and_then(|pt| {
            self.base.hit(
                view.world(pt, area),
                self.selected(),
                tolerance,
                &self.badges,
            )
        });
        let scene = view.scene(ui, area, p);
        self.badges = self.paint(&scene, p, hover);
        if let Some(drag) = self.drag {
            // Hover text describes committed amounts. While moving a flow
            // the preview and inspector already show the proposed values.
            ui.ctx().set_cursor_icon(match drag.gesture {
                Gesture::Scale { .. } => CursorIcon::ResizeVertical,
                _ => CursorIcon::Grabbing,
            });
        } else if let Some(hit) = hover {
            self.hover(response, hit);
        }
        self.hint(ui);
        change
    }

    fn hint(&self, ui: &mut Ui) {
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().warn_fg_color, error);
            return;
        }
        let tip = match self.drag.map(|drag| drag.gesture) {
            Some(Gesture::Scale { row, value, .. }) => {
                let original = self.data.flows[row].value;
                format!(
                    "Amount    {}  →  {}      ·      Shift for finer steps   ·   Esc to cancel",
                    rounded(original),
                    rounded(value)
                )
            }
            Some(Gesture::Connect(_)) => format!(
                "Drop on a node to send {}    ·    Esc to cancel",
                self.amount
            ),
            Some(Gesture::Rewire(..)) => {
                "Drop on a node to move this endpoint    ·    Esc to cancel".into()
            }
            None if matches!(self.pick, Pick::Link(_)) => {
                "Drag a flow up or down to resize it    ·    Drag its end circles to rewire".into()
            }
            None => {
                "Drag between nodes to add a flow    ·    Drag a flow up or down to resize".into()
            }
        };
        ui.small(tip);
    }
}
