//! Horizontal working lanes stay in chronological order even for a vertical
//! output. A single geometry serves picking, navigation and drawing.
use super::*;
use egui::{Key, PointerButton::Primary};

mod paint;

const LABEL: f32 = 110.;
const STEP: f32 = 86.;
const ROW: f32 = 114.;

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Hit {
    Item(Pick),
    Add(usize),
    Lane(usize),
}

fn y(lane: usize) -> f32 {
    (lane as f32 + 0.5) * ROW
}

impl History {
    fn pitch(&self) -> f32 {
        // Spend horizontal space on more columns before shrinking the
        // complete graph. Retain a gutter for crossings in dense histories.
        (7. * STEP / self.commits.len().max(1) as f32).clamp(48., STEP)
    }

    fn label(&self, lane: usize) -> Rect {
        Rect::from_center_size(
            pos2(self.label_offset + LABEL * 0.5, y(lane)),
            vec2(LABEL - 8., 34.),
        )
    }

    fn pin_labels(&mut self, view: &View, r: Rect) {
        let left = view.world(r.left_center(), r).x;
        let right = view.world(r.right_center(), r).x;
        self.label_offset = if right - left >= 3. * LABEL && left <= self.width() - LABEL - 64. {
            left.max(0.)
        } else {
            0.
        };
    }

    fn width(&self) -> f32 {
        LABEL + self.commits.len().max(1) as f32 * self.pitch() + 64.
    }
    fn add(&self, lane: usize) -> Pos2 {
        pos2(self.width() - 25., y(lane))
    }
    fn node(&self, i: usize) -> Pos2 {
        pos2(
            LABEL + 10. + (i as f32 + 0.5) * self.pitch(),
            y(self.commits[i].lane),
        )
    }
    fn bounds(&self, pick: Pick) -> Rect {
        match pick {
            Pick::Link(i) => self.label(i).expand(8.),
            Pick::Port(p) => {
                Rect::from_center_size(self.node(p.node), vec2(self.pitch() - 10., ROW - 26.))
            }
        }
    }
    fn row_at(&self, pt: Pos2) -> Option<usize> {
        let i = (pt.y / ROW) as usize;
        (pt.y >= 0. && i < self.lanes.len() && (0. ..=self.width()).contains(&pt.x)).then_some(i)
    }
    fn hit(&self, pt: Pos2) -> Option<Hit> {
        let lane = self.row_at(pt)?;
        if self.add(lane).distance(pt) < 21. {
            return Some(Hit::Add(lane));
        }
        if self.label(lane).expand2(vec2(3., 16.)).contains(pt)
            || self.label_offset > 0. && pt.x < self.label_offset + LABEL
        {
            return Some(Hit::Item(Pick::Link(lane)));
        }
        let i = ((pt.x - LABEL - 10.) / self.pitch()) as usize;
        if i < self.commits.len() && self.bounds(i.into()).contains(pt) {
            return Some(Hit::Item(i.into()));
        }
        Some(Hit::Lane(lane))
    }

    fn navigate(&mut self, ui: &Ui) {
        let Some(key) = ui.input(|i| {
            [
                Key::ArrowLeft,
                Key::ArrowRight,
                Key::ArrowUp,
                Key::ArrowDown,
                Key::Home,
                Key::End,
            ]
            .into_iter()
            .find(|k| i.key_pressed(*k) && i.modifiers.is_none())
        }) else {
            return;
        };
        let lane = self.lane(self.selected);
        let here = match self.selected {
            Pick::Link(_) => self.lanes[lane].head.unwrap_or_default(),
            Pick::Port(p) => p.node,
        };
        let last = self.commits.len().saturating_sub(1);
        let pick = match key {
            Key::ArrowUp => Pick::Link(lane.saturating_sub(1)),
            Key::ArrowDown => Pick::Link((lane + 1).min(self.lanes.len() - 1)),
            _ if self.commits.is_empty() => return,
            Key::Home => 0.into(),
            Key::End => last.into(),
            Key::ArrowLeft => here.saturating_sub(1).into(),
            _ => (here + 1).min(last).into(),
        };
        self.select(pick);
        self.reveal = true;
    }

    fn begin(&mut self, hit: Hit, drag: bool, shift: bool) -> Option<usize> {
        let pick = match hit {
            Hit::Item(pick) => pick,
            Hit::Lane(lane) if !drag => Pick::Link(lane),
            Hit::Add(lane) if !drag && self.commits.len() < MAX_COMMITS => return Some(lane),
            _ => return None,
        };
        if self.selected != pick {
            self.select(pick);
        }
        if drag {
            self.drag = Some(match pick {
                Pick::Link(i) if shift => Drag::Order(i),
                _ => Drag::Join(pick),
            });
        }
        None
    }

    fn gesture(
        &mut self,
        ui: &Ui,
        s: &str,
        view: &mut View,
        response: &egui::Response,
    ) -> Option<String> {
        let r = response.rect;
        let drag = response.drag_started_by(Primary);
        if (drag || response.clicked())
            && let Some(pt) = drawing::press(ui, response)
        {
            self.note = None;
            if let Some(hit) = self.hit(view.world(pt, r))
                && let Some(lane) = self.begin(hit, drag, ui.input(|i| i.modifiers.shift))
            {
                view.field_focus = Some(self.commits.len().into());
                return Some(self.commit(s, lane));
            }
        }
        let pt = response.interact_pointer_pos().filter(|&pt| r.contains(pt));
        if response.drag_stopped_by(Primary) {
            let point = pt.map(|p| view.world(p, r));
            return self.finish(s, view, point);
        }
        if response.dragged_by(Primary) {
            if self.drag.is_none() {
                view.pan(response.drag_delta());
            } else if let Some(pt) = pt {
                let delta = r.shrink(20.).clamp(pt) - pt;
                if delta.length_sq() > 0. {
                    view.pan(delta * 0.4);
                    ui.ctx().request_repaint();
                }
            }
        }
        None
    }

    fn finish(&mut self, s: &str, view: &mut View, pt: Option<Pos2>) -> Option<String> {
        let drag = self.drag.take()?;
        let onto = self.row_at(pt?)?;
        if let Err(reason) = self.can_drop(drag, onto) {
            self.note = Some(reason);
            return None;
        }
        match drag {
            Drag::Order(i) => {
                view.focus = Some(self.lanes[i].name.clone());
                self.reorder(s, i, onto)
            }
            Drag::Join(pick) => {
                view.field_focus = Some(self.commits.len().into());
                self.join(s, pick, onto).ok()
            }
        }
    }

    fn tooltip(&self, hit: Hit) -> String {
        match hit {
            Hit::Add(i) => format!("Commit on {}", self.lanes[i].name),
            Hit::Lane(i) => format!("Inspect {}", self.lanes[i].name),
            Hit::Item(Pick::Link(i)) => {
                format!(
                    "{} · Drag to merge · Shift-drag to move this lane",
                    self.lanes[i].name
                )
            }
            Hit::Item(Pick::Port(p)) => {
                let c = &self.commits[p.node];
                let mut text = format!("{} {} · {}", c.kind(), c.caption(), c.data.branch);
                if !c.data.message.is_empty() && c.data.message != c.caption() {
                    text.push_str(&format!("\n{}", short(&c.data.message, 150)));
                }
                if !c.data.tags.is_empty() {
                    text.push_str(&format!("\n{}", short(&c.data.tags.join(" · "), 150)));
                }
                if c.data.commit_type != PICK {
                    text.push_str("\nDrag to another lane to cherry-pick");
                }
                text
            }
        }
    }

    fn follow(&self, ui: &Ui, view: &mut View, r: Rect, p: &AppPalette, world: Rect) {
        let mut focus = self.bounds(self.selected);
        if matches!(self.selected, Pick::Port(_)) {
            focus.min.x -= LABEL;
        }
        view.reveal(focus, r);
        if !view.manual {
            return;
        }
        // Home, End and parent jumps should retain as much history as
        // possible instead of centering a far corner in empty space.
        let frame = view.scene(ui, r, p).rect(world);
        let safe = r.shrink(15.);
        let constrain = |start: f32, end: f32| {
            if start < end {
                (start + end) * 0.5
            } else {
                0_f32.clamp(end, start)
            }
        };
        let delta = vec2(
            constrain(safe.left() - frame.left(), safe.right() - frame.right()),
            constrain(safe.top() - frame.top(), safe.bottom() - frame.bottom()),
        );
        view.pan(delta);
    }

    pub(super) fn plot(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        let size = vec2(ui.available_width(), drawing::height(ui, view));
        let (r, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let world = Rect::from_min_size(
            Pos2::ZERO,
            vec2(self.width(), self.lanes.len() as f32 * ROW),
        );
        view.update_rect(ui, &response, world.expand(8.));
        if response.has_focus() && self.drag.is_none() {
            self.navigate(ui);
        }
        if std::mem::take(&mut self.reveal) {
            self.follow(ui, view, r, p, world);
        }
        let edit = self.gesture(ui, s, view, &response);
        self.pin_labels(view, r);
        let pt = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos())
            .filter(|pt| r.contains(*pt));
        let hover = pt.and_then(|pt| self.hit(view.world(pt, r)));
        let target = pt.and_then(|pt| self.row_at(view.world(pt, r)));
        let scene = view.scene(ui, r, p);
        self.paint(&scene, p, hover, target, pt);
        let hint = if let Some(from) = self.drag {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            self.drop_hint(from, target)
        } else {
            if let Some(hit) = hover {
                let cursor = match hit {
                    Hit::Item(_) => egui::CursorIcon::Grab,
                    _ => egui::CursorIcon::PointingHand,
                };
                response
                    .on_hover_cursor(cursor)
                    .on_hover_text(self.tooltip(hit));
            }
            self.note
                .unwrap_or(
                    "Drag a branch name to merge · Drag a commit to cherry-pick · + adds a commit",
                )
                .to_owned()
        };
        ui.small(hint);
        edit
    }

    fn drop_hint(&self, from: Drag, target: Option<usize>) -> String {
        let Some(onto) = target else {
            return "Drop on a branch to apply · Esc to cancel".into();
        };
        if let Err(reason) = self.can_drop(from, onto) {
            return reason.into();
        }
        let target = &self.lanes[onto].name;
        match from {
            Drag::Order(i) => format!("Move {} to lane {}", self.lanes[i].name, onto + 1),
            Drag::Join(Pick::Link(i)) => format!("Merge {} into {target}", self.lanes[i].name),
            Drag::Join(Pick::Port(p)) => format!(
                "Cherry-pick {} onto {target}",
                self.commits[p.node].caption()
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dense_columns_and_pinned_branch_names_hit_the_objects_that_are_drawn() {
        let s = format!("gitGraph\ncommit\nbranch work\n{}", "commit\n".repeat(20));
        let mut h = History::read(&s).unwrap();
        for i in 0..h.commits.len() {
            assert_eq!(h.hit(h.node(i)), Some(Hit::Item(i.into())));
        }
        h.label_offset = h.node(8).x - LABEL * 0.5;
        let pin = h.label(1).center();
        assert_eq!(h.hit(pin), Some(Hit::Item(Pick::Link(1))));
        assert_eq!(h.hit(h.add(1)), Some(Hit::Add(1)));
        assert_eq!(h.row_at(pos2(50., -1.)), None);
        assert_eq!(h.row_at(pos2(50., ROW * 2.)), None);
    }

    #[test]
    fn dropped_outside_or_cancelled_does_not_apply_a_gesture() {
        let s = "gitGraph\ncommit\nbranch work\ncommit\ncheckout main\ncommit\n";
        let mut h = History::read(s).unwrap();
        let mut view = View::default();
        let origin = h.hit(h.label(1).center()).unwrap();
        h.begin(origin, true, false);
        h.cancel();
        assert!(h.finish(s, &mut view, Some(h.node(0))).is_none());
        h.begin(origin, true, false);
        assert!(h.finish(s, &mut view, None).is_none());
        assert!(h.drag.is_none());
        h.begin(origin, true, false);
        assert_eq!(
            h.finish(s, &mut view, Some(h.node(0))).unwrap(),
            format!("{s}merge work\n")
        );
    }
}
