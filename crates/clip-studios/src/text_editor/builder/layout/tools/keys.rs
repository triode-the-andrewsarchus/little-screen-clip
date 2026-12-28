//! Keyboard interactions are scoped to the focused canvas. The connection
//! target changes independently of the selected source until Enter commits.
use super::*;

pub(in crate::text_editor::builder::layout) enum Prompt {
    Rename {
        row: Option<usize>,
        value: String,
        focus: bool,
    },
    Remove,
}

impl Prompt {
    pub(in crate::text_editor::builder::layout) fn row(index: usize, value: String) -> Self {
        Self::Rename {
            row: Some(index),
            value,
            focus: true,
        }
    }
}

impl Layout {
    pub(in crate::text_editor::builder::layout) fn jump(&mut self, pick: Pick) {
        self.select(Some(pick));
        self.tools.reveal = true;
    }

    pub(in crate::text_editor::builder::layout) fn selection_rect(&self) -> Option<Rect> {
        match self.selected? {
            Pick::Port(p) => Some(self.shapes[p.node].rect()),
            Pick::Link(i) => {
                let line = &self.links[i];
                let path = line.project(&self.shapes, None, line.base.clone());
                Some(
                    self.label_rect(line, &path)
                        .unwrap_or_else(|| Rect::from_points(&path)),
                )
            }
        }
    }

    fn cycle(&mut self, backwards: bool) {
        let n = self.shapes.len() + self.links.len();
        if n == 0 {
            return;
        }
        let current = match self.selected {
            Some(Pick::Port(port)) => port.node,
            Some(Pick::Link(i)) => self.shapes.len() + i,
            None if backwards => 0,
            None => n - 1,
        };
        let next = if backwards {
            (current + n - 1) % n
        } else {
            (current + 1) % n
        };
        self.jump(if next < self.shapes.len() {
            Pick::Port(next.into())
        } else {
            Pick::Link(next - self.shapes.len())
        });
    }

    fn shift(&mut self, delta: Vec2, s: &str) -> Option<String> {
        match self.selected? {
            Pick::Port(port) => {
                let shape = &self.shapes[port.node];
                self.move_checked(s, port.node, shape.rect().translate(delta))
            }
            Pick::Link(i) => {
                let j = self.tools.bend?;
                let line = &self.links[i];
                line.bend(s, j, Bend::Move(*line.base.get(j)? + delta))
            }
        }
    }

    fn target_key(&mut self, s: &str, key: Key, from: usize) -> Option<String> {
        if key == Key::C {
            self.cancel();
        } else if key == Key::Enter {
            let to = self.tools.target?;
            return self.join(s, from, Some(to));
        } else {
            let n = self.shapes.len();
            let current = self.tools.target.unwrap_or(from);
            let step = if matches!(key, Key::ArrowLeft | Key::ArrowUp | Key::PageUp) {
                n - 1
            } else {
                1
            };
            self.tools.target = (1..=n)
                .map(|i| (current + i * step) % n)
                .find(|&j| self.can_link(from, j));
            self.tools.notice = self
                .tools
                .target
                .is_none()
                .then_some("No compatible destination on this page.");
        }
        None
    }

    fn delete_key(&mut self, s: &str) -> Option<String> {
        let pick = self.selected?;
        if let (Pick::Link(i), Some(j)) = (pick, self.tools.bend) {
            return self.links[i].bend(s, j, Bend::Remove);
        }
        if self.removable(pick).is_empty() {
            self.tools.notice =
                Some("Keep at least one shape and resolve related references before removing.");
        } else {
            self.tools.prompt = Some(Prompt::Remove);
        }
        None
    }

    pub(super) fn rename_prompt(&mut self) {
        let Some(pick) = self.selected else { return };
        if self.label(pick).slot.is_some() {
            self.tools.prompt = Some(Prompt::Rename {
                row: None,
                value: self.label(pick).value.clone(),
                focus: true,
            });
        } else {
            self.tools.notice = Some("Edit split formatting or multiline labels in Source.");
        }
    }

    pub(in crate::text_editor::builder::layout) fn keys(
        &mut self,
        ui: &Ui,
        r: &Response,
        s: &str,
        view: &mut View,
    ) -> Option<String> {
        if self.tools.drag.is_some() || self.tools.prompt.is_some() {
            return None;
        }
        let key = drawing::focus_key(
            ui,
            r,
            &[
                Key::Enter,
                Key::F2,
                Key::C,
                Key::Home,
                Key::PageUp,
                Key::PageDown,
                Key::Delete,
            ],
        )?;
        self.tools.notice = None;
        if let Some(from) = self.tools.connect {
            return self.target_key(s, key, from);
        }
        let d = if self.tools.snap != ui.input(|i| i.modifiers.shift) {
            self.tools.step
        } else {
            1.
        };
        match key {
            Key::Enter | Key::F2 => self.rename_prompt(),
            Key::Home => view.reset(),
            Key::PageUp | Key::PageDown => self.cycle(key == Key::PageUp),
            Key::Delete => return self.delete_key(s),
            Key::C => {
                if let Some(Pick::Port(port)) = self.selected
                    && self.can_start(port.node)
                {
                    self.tools.connect = Some(port.node);
                    self.tools.place = None;
                    return self.target_key(s, Key::ArrowRight, port.node);
                }
            }
            Key::ArrowUp => return self.shift(vec2(0., -d), s),
            Key::ArrowDown => return self.shift(vec2(0., d), s),
            Key::ArrowLeft => return self.shift(vec2(-d, 0.), s),
            Key::ArrowRight => return self.shift(vec2(d, 0.), s),
            _ => (),
        }
        None
    }

    pub(in crate::text_editor::builder::layout) fn prompt(
        &mut self,
        ui: &Ui,
        r: &Response,
        anchor: Rect,
        s: &str,
        p: &AppPalette,
    ) -> Option<String> {
        let pick = self.selected?;
        let mut prompt = self.tools.prompt.take()?;
        let mut open = true;
        let mut accept = false;
        let mut cancel = false;
        drawing::edit_popup(ui, anchor, &mut open).show(|ui| {
            ui.set_width(264.);
            ui.spacing_mut().item_spacing.y = 7.;
            match &mut prompt {
                Prompt::Rename { row, value, focus } => {
                    ui.strong(if row.is_some() {
                        "Edit line"
                    } else {
                        "Edit label"
                    });
                    let enter = text_field(ui, value, "Label", focus, 254., 512);
                    let valid = if row.is_some() {
                        uml::valid_line(value)
                    } else {
                        self.label(pick).value != *value
                    };
                    ui.horizontal(|ui| {
                        accept = action(ui, p, "Apply", valid) || enter && valid;
                        cancel = ui
                            .add(ButtonRole::Secondary.button("Cancel", p).compact())
                            .clicked();
                    });
                }
                Prompt::Remove => {
                    let name = short(&self.label(pick).value, 44);
                    let label = if name.is_empty() {
                        "Remove selection?".into()
                    } else {
                        format!("Remove “{name}”?")
                    };
                    ui.strong(label);
                    ui.horizontal(|ui| {
                        accept = ui
                            .add(ButtonRole::Destructive.button("Remove", p).compact())
                            .clicked();
                        cancel = ui
                            .add(ButtonRole::Secondary.button("Cancel", p).compact())
                            .clicked();
                    });
                }
            }
        });
        if !open || cancel {
            r.request_focus();
        } else if accept {
            r.request_focus();
            return match prompt {
                Prompt::Rename {
                    row: Some(index),
                    value,
                    ..
                } => self.update_row(s, index, &value),
                Prompt::Rename { value, .. } => self.rename(s, pick, &value),
                Prompt::Remove => self.remove(s, pick),
            };
        } else {
            self.tools.prompt = Some(prompt);
        }
        None
    }
}
