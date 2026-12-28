use super::*;
use clip_ui::buttons::selection_button;
use egui::{CursorIcon, Key, PointerButton::Primary};

impl Activity {
    pub(super) fn toolbar(&mut self, ui: &mut Ui, p: &AppPalette, view: &mut View) {
        ui.horizontal_wrapped(|ui| {
            for (kind, icon) in [
                (Action, Icon::ShapeRect),
                (Decision, Icon::ShapeDiamond),
                (Fork, Icon::NodeTree),
                (While, Icon::Repeat),
            ] {
                let on = self.tools.place == Some(kind);
                let button =
                    selection_button(Some(icon), kind.name(), on, p).sense(Sense::click_and_drag());
                let response = ui
                    .add(button)
                    .on_hover_text("Drag onto an arrow, or click and choose an insertion point");
                if response.clicked() || response.drag_started_by(Primary) {
                    self.cancel();
                    self.tools.dragging_tool = response.drag_started_by(Primary);
                    self.tools.place = (self.tools.dragging_tool || !on).then_some(kind);
                }
            }
            let more = ui.add(ButtonRole::Secondary.button("More…", p).compact());
            egui::Popup::menu(&more).show(|ui| {
                for kind in [Repeat, Switch, Split, Group, Start, Stop, End] {
                    let available = self
                        .map
                        .slots
                        .iter()
                        .any(|slot| self.flow.accepts(slot.gap, kind));
                    if ui
                        .add_enabled(
                            available,
                            ButtonRole::Secondary.button(kind.name(), p).compact(),
                        )
                        .clicked()
                    {
                        self.cancel();
                        self.tools.place = Some(kind);
                        ui.close();
                    }
                }
            });
            ui.separator();
            view.controls(ui, p);
        });
    }

    pub(super) fn accepts(&self, gap: Gap) -> bool {
        match self.tools.drag {
            Some(Target::Path(_)) => false,
            Some(Target::Step(i)) => self.flow.can_move(i, gap),
            None => self
                .tools
                .place
                .is_none_or(|kind| self.flow.accepts(gap, kind)),
        }
    }

    pub(super) fn open(&mut self, form: Form) {
        self.cancel();
        if matches!(form, Form::Edit(_)) {
            self.tools.before_popup = Some(self.tools.draft.clone());
        }
        self.tools.popup = Some(form);
        self.tools.fresh = true;
        self.tools.new_step = edit::NewStep::default();
    }

    pub(super) fn canvas(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
        response: egui::Response,
    ) -> Option<String> {
        let r = response.rect;
        view.update_rect(ui, &response, self.map.bounds);
        if std::mem::take(&mut self.tools.reveal)
            && let Some(rect) = self
                .tools
                .selected
                .and_then(|target| self.map.focus(target))
        {
            view.reveal(rect, r);
        }
        let mut edit = None;
        let mouse = ui
            .input(|i| clip_ui::ui_ext::primary_release(i).or_else(|| i.pointer.interact_pos()))
            .filter(|&pt| r.contains(pt));
        if view.manual
            && (self.tools.drag.is_some() || self.tools.dragging_tool)
            && let Some(mouse) = mouse
        {
            let inner = r.shrink(28f32.min(r.size().min_elem() * 0.25));
            let delta = inner.clamp(mouse) - mouse;
            if delta.length_sq() > 0. {
                view.pan(delta * ui.input(|i| i.stable_dt.min(0.06)) * 12.);
                ui.ctx().request_repaint();
            }
        }
        let world = mouse.map(|pt| view.world(pt, r));
        if self.tools.popup.is_none() && ui.is_enabled() {
            edit = self.pointer(ui, s, &response, view, world);
        }
        let hover = world.and_then(|pt| self.map.hit(pt));
        let gap = world.and_then(|pt| self.gap(pt));
        let env = paint::Paint {
            scene: view.scene(ui, r, p),
            palette: p,
            source: s,
            hover,
            gap,
        };
        self.paint(&env);
        if self.tools.popup.is_some() {
            return self.popup(ui, s, p, view, r).or(edit);
        }
        self.hints(response, s, hover, gap);
        edit
    }

    fn draggable(&self, target: Target) -> bool {
        match target {
            Target::Step(i) => self.flow.movable(i),
            Target::Path(j) => self.flow.paths[j].owner.is_some_and(|owner| {
                self.flow.steps[owner]
                    .arms
                    .iter()
                    .any(|&k| self.flow.can_exchange(j, k))
            }),
        }
    }

    fn hints(&self, response: egui::Response, s: &str, hover: Option<Target>, gap: Option<Gap>) {
        if self.tools.drag.is_some() || self.tools.dragging_tool {
            response.on_hover_cursor(CursorIcon::Grabbing);
        } else if gap.is_some() || self.tools.place.is_some() {
            response.on_hover_cursor(CursorIcon::PointingHand);
        } else if let Some(target) = hover {
            let draggable = self.draggable(target);
            let mut hint = short(self.flow.label(s, target), 160);
            if draggable {
                hint.push_str(match target {
                    Target::Path(_) => "\nDrag to exchange path contents",
                    Target::Step(_) => "\nDrag to move",
                });
            }
            if !self.flow.fields(target).is_empty() {
                hint.push_str("\nDouble-click to edit");
            }
            let cursor = if draggable {
                CursorIcon::Grab
            } else {
                CursorIcon::PointingHand
            };
            response
                .on_hover_cursor(cursor)
                .on_hover_text_at_pointer(hint);
        }
    }

    fn gap(&self, pt: Pos2) -> Option<Gap> {
        let dragging = self.tools.drag.is_some() || self.tools.place.is_some();
        if !dragging && self.map.hit(pt).is_some() {
            return None;
        }
        self.map
            .closest(pt, dragging)
            .map(|slot| slot.gap)
            .filter(|&gap| self.accepts(gap))
    }

    fn pointer(
        &mut self,
        ui: &Ui,
        s: &str,
        response: &egui::Response,
        view: &mut View,
        pt: Option<Pos2>,
    ) -> Option<String> {
        if let Some(screen) = drawing::press(ui, response) {
            let pos = view.world(screen, response.rect);
            if response.clicked()
                && let Some(gap) = self.gap(pos)
            {
                self.open(Form::Add(gap, self.tools.place.unwrap_or(Action)));
            } else if self.tools.place.is_none() {
                let hit = self.map.hit(pos);
                self.select(s, hit);
                self.press(response, hit);
            }
        }
        if self.tools.drag.is_none() && response.dragged_by(Primary) {
            view.pan(response.drag_delta());
        }
        let dropped = response.drag_stopped_by(Primary)
            || self.tools.dragging_tool && ui.input(|i| i.pointer.primary_released());
        if dropped {
            return self.release(s, view, pt);
        }
        if response.has_focus() {
            drawing::lock_arrows(ui, response.id);
            return self.keys(ui, s, view);
        }
        None
    }

    fn release(&mut self, s: &str, view: &mut View, pt: Option<Pos2>) -> Option<String> {
        let dest = pt.and_then(|pos| self.gap(pos));
        self.tools.dragging_tool = false;
        match self.tools.drag.take() {
            Some(Target::Step(i)) => self.apply(view, self.flow.relocate(s, i, dest?)),
            Some(Target::Path(a)) => {
                let Target::Path(b) = self.map.hit(pt?)? else {
                    return None;
                };
                self.apply(view, self.flow.exchange(s, a, b))
            }
            None => {
                if let Some(kind) = self.tools.place.take() {
                    self.open(Form::Add(dest?, kind));
                }
                None
            }
        }
    }

    fn press(&mut self, response: &egui::Response, hit: Option<Target>) {
        if response.double_clicked()
            && let Some(target) = hit.filter(|&t| !self.flow.fields(t).is_empty())
        {
            self.open(Form::Edit(target));
        }
        if response.drag_started_by(Primary) {
            self.tools.drag = hit.filter(|&target| self.draggable(target));
        }
    }

    fn keys(&mut self, ui: &Ui, s: &str, view: &mut View) -> Option<String> {
        let target = self.tools.selected?;
        if ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::F2))
            && !self.flow.fields(target).is_empty()
        {
            self.open(Form::Edit(target));
        }
        let Target::Step(i) = target else {
            return None;
        };
        // A modifier may be released in the same input batch as the key.
        // Read the event's modifiers, most specific shortcuts first.
        let pressed = |modifiers, key| ui.input_mut(|input| input.consume_key(modifiers, key));
        if pressed(egui::Modifiers::COMMAND, Key::D) {
            return self.apply(view, self.flow.duplicate(s, i));
        }
        if pressed(egui::Modifiers::NONE, Key::Delete) {
            return self.delete(s, view, i);
        }
        for (key, delta) in [(Key::ArrowUp, -1), (Key::ArrowDown, 1)] {
            if pressed(egui::Modifiers::ALT, key) {
                return self.adjacent(s, view, i, delta);
            }
            if pressed(egui::Modifiers::NONE, key)
                && let Some(j) = i
                    .checked_add_signed(delta)
                    .filter(|&j| j < self.flow.steps.len())
            {
                self.select(s, Some(Target::Step(j)));
                self.tools.reveal = true;
            }
        }
        None
    }

    pub(super) fn adjacent(
        &mut self,
        s: &str,
        view: &mut View,
        i: usize,
        delta: isize,
    ) -> Option<String> {
        let gap = self.flow.adjacent(i, delta)?;
        self.apply(view, self.flow.relocate(s, i, gap))
    }

    pub(super) fn delete(&mut self, s: &str, view: &mut View, i: usize) -> Option<String> {
        let step = &self.flow.steps[i];
        if step.span != step.head && !self.tools.confirm {
            self.tools.confirm = true;
            return None;
        }
        self.apply(view, self.flow.remove(s, i))
    }
}
