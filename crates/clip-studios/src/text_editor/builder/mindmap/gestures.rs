//! Only a focused map consumes tree shortcuts. A text field, popup or
//! neighboring editor retains the normal typing and traversal keys.
use super::*;
use egui::{CursorIcon, EventFilter, Modifiers, PointerButton, Response};
use layout::Handle;

impl Tree {
    pub(super) fn canvas(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        let plan = Plan::new(&self.topics, self.root);
        let (r, response) = drawing::canvas(ui, view);
        if std::mem::take(&mut self.refit) {
            view.reset();
        }
        view.update_rect(ui, &response, plan.bounds);
        if std::mem::take(&mut self.reveal) {
            view.reveal(plan.rects[self.selected].expand(14.), r);
            if self.editor.is_none() {
                response.request_focus();
            }
        }
        let point = drawing::drag_position(ui, &response)
            .or_else(|| response.hover_pos())
            .filter(|&pt| r.contains(pt));
        let hover = point.and_then(|pt| plan.hit(view.world(pt, r)));
        let controls = plan.controls(self, &view.scene(ui, r, p));
        let handle = point.and_then(|pt| controls.hit(pt));
        let edit = if self.editor.is_none() {
            self.pointer(ui, view, &response, &plan, handle);
            self.keys(ui, &response, &plan)
                .and_then(|change| self.submit(s, view, change))
        } else {
            None
        };
        let scene = view.scene(ui, r, p);
        plan.draw(&scene, self, p, hover);
        if let Some(from) = self.drag {
            if response.drag_stopped_by(PointerButton::Primary) {
                self.drag = None;
                return self.submit(
                    s,
                    view,
                    Change::Move {
                        from,
                        parent: hover?,
                    },
                );
            }
            if let Some(pt) = point {
                plan.feedback(&scene, self, p, from, pt, hover);
            }
            return None;
        }
        if self.editor.is_some() {
            let anchor = scene.rect(plan.rects[self.selected]);
            return self.popup(ui, s, p, view, anchor);
        }
        plan.controls(self, &scene)
            .paint(&scene, self.topics[self.selected].folded, handle);
        self.hint(response, handle, hover);
        edit
    }

    fn pointer(
        &mut self,
        ui: &Ui,
        view: &mut View,
        response: &Response,
        plan: &Plan,
        handle: Option<Handle>,
    ) {
        if let Some(position) = drawing::press(ui, response) {
            let hit = plan.hit(view.world(position, response.rect));
            if response.drag_started_by(PointerButton::Primary) {
                self.drag = hit.filter(|&i| i != 0 && i != self.root);
                if let Some(from) = self.drag {
                    self.select(from);
                }
            } else if response.clicked_by(PointerButton::Primary) {
                match handle {
                    Some(Handle::Child) => self.open(Intent::Child),
                    Some(Handle::Fold) => self.fold(self.selected),
                    None => {
                        if let Some(i) = hit {
                            self.select(i);
                            if response.double_clicked() {
                                self.open(Intent::Rename);
                            }
                        }
                    }
                }
            }
        }
        if self.drag.is_none() && response.dragged_by(PointerButton::Primary) {
            view.pan(response.drag_delta());
        }
    }

    fn hint(&self, response: Response, handle: Option<Handle>, hover: Option<usize>) {
        let tip = match handle {
            Some(Handle::Child) => "Add child  ·  Tab",
            Some(Handle::Fold) if self.topics[self.selected].folded => "Expand branch  ·  Space",
            Some(Handle::Fold) => "Fold branch  ·  Space",
            None => {
                if let Some(i) = hover {
                    let topic = &self.topics[i];
                    let verb = if topic.text.is_some() {
                        "Double-click to rename"
                    } else {
                        "Edit this label in Source"
                    };
                    response
                        .on_hover_cursor(CursorIcon::Grab)
                        .on_hover_text(format!(
                            "{}\n{verb}   ·   F to focus branch",
                            short(&topic.name, 120)
                        ));
                }
                return;
            }
        };
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(tip);
    }

    fn keys(&mut self, ui: &Ui, response: &Response, plan: &Plan) -> Option<Change<'static>> {
        if !response.has_focus() || !ui.is_enabled() || self.editor.is_some() || self.drag.is_some()
        {
            return None;
        }
        let command = ui.input_mut(|input| {
            [
                Key::ArrowUp,
                Key::ArrowDown,
                Key::ArrowLeft,
                Key::ArrowRight,
            ]
            .into_iter()
            .find(|&k| input.consume_key(Modifiers::COMMAND, k))
            .or_else(|| {
                input
                    .consume_key(Modifiers::SHIFT, Key::Tab)
                    .then_some(Key::ArrowLeft)
            })
        });
        let extra = [
            Key::Tab,
            Key::Enter,
            Key::F2,
            Key::Space,
            Key::F,
            Key::Home,
            Key::End,
            Key::Delete,
        ];
        let key = drawing::focus_key(ui, response, &extra);
        // Tab is a first-class map gesture. Lock it here only, after
        // focus_key has set the shared arrow filter.
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                response.id,
                EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    ..Default::default()
                },
            )
        });
        if let Some(key) = command {
            return self.change_level(key);
        }
        let i = self.selected;
        match key? {
            Key::Tab => self.open(Intent::Child),
            Key::Enter if i == 0 => self.open(Intent::Child),
            Key::Enter => self.open(Intent::Sibling),
            Key::F2 => self.open(Intent::Rename),
            Key::Delete => self.open(Intent::Remove),
            Key::Space => self.fold(i),
            Key::F => self.isolate(i),
            Key::Home => {
                self.select(0);
                self.refit = true;
                self.reveal = false;
            }
            direction => {
                let dest = self.navigate(plan, direction)?;
                self.jump(dest);
            }
        }
        None
    }

    fn change_level(&mut self, key: Key) -> Option<Change<'static>> {
        Some(match key {
            Key::ArrowUp => Change::Reorder(false),
            Key::ArrowDown => Change::Reorder(true),
            Key::ArrowLeft => Change::Promote,
            Key::ArrowRight => {
                let Some(parent) = self.neighbor(false) else {
                    self.note =
                        Some("Indent needs an earlier sibling to become the parent.".into());
                    return None;
                };
                Change::Move {
                    from: self.selected,
                    parent,
                }
            }
            _ => return None,
        })
    }

    /// Vertical movement follows outline order. Horizontal movement
    /// follows the line towards the center or the first child on that wing.
    pub(super) fn navigate(&mut self, plan: &Plan, key: Key) -> Option<usize> {
        let i = self.selected;
        let visible = |&index: &usize| plan.rects[index].is_finite();
        match key {
            Key::ArrowUp => (0..i).rev().find(visible),
            Key::ArrowDown => (i + 1..self.topics.len()).find(visible),
            Key::End => (0..self.topics.len()).rev().find(visible),
            Key::ArrowLeft | Key::ArrowRight => {
                let left = key == Key::ArrowLeft;
                let on_wing = |j: usize| (plan.rects[j].center().x < 0.) == left;
                let topic = &mut self.topics[i];
                if i != self.root && !on_wing(i) {
                    return topic.parent;
                }
                if topic.folded {
                    topic.folded = false;
                    return Some(i);
                }
                topic.children.iter().copied().find(|&child| on_wing(child))
            }
            _ => None,
        }
    }
}
