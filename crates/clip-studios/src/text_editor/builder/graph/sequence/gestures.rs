//! Selection is read-only. Sending requires a header drag, explicit send
//! tool, or a keyboard command. These all honor the same insertion point.
use super::*;
use egui::Key;

impl From<Event> for Drag {
    fn from(value: Event) -> Self {
        match value {
            Event::Message(i) => Self::Message(i),
            Event::Band(i) => Self::Band(i),
        }
    }
}

impl Graph {
    pub(super) fn lane_event(
        &mut self,
        s: &str,
        v: &mut View,
        response: &egui::Response,
        hover: Option<Drag>,
    ) -> Option<String> {
        let dropped = response.drag_stopped_by(egui::PointerButton::Primary);
        if dropped {
            let source = self.lanes.drag.take()?;
            self.note = None;
            return match (source, hover?) {
                (Drag::Participant(i), Drag::Participant(j)) if v.moving => {
                    self.move_header(s, v, i, j)
                }
                (Drag::Participant(i), Drag::Participant(j)) => self.send(s, v, i, j),
                (Drag::Message(i), Drag::Message(j)) if i != j => self.move_message(s, v, i, j),
                _ => None,
            };
        }
        if !response.clicked() {
            return None;
        }
        if let (Some(source), Some(Drag::Participant(to))) = (self.board.connect, hover) {
            return self.send(s, v, source.node, to);
        }
        self.pick_event(s, hover);
        if response.double_clicked() {
            self.edit_selection();
        }
        None
    }

    /// An unscoped call shares a pair of source tokens with its return.
    /// Project both arrows onto the pending destination while dragging.
    pub(super) fn preview_ends(&self, i: usize, column: Option<usize>) -> [usize; 2] {
        let link = &self.links[i];
        let mut ends = [link.from, link.to];
        if let (Some(edited), Some(side), Some(to)) = (self.selected, self.lanes.handle, column) {
            if i == edited {
                ends[side] = to;
            } else if self.lanes.messages[i].mate == Some(edited) {
                ends[1 - side] = to;
            }
        }
        ends
    }

    pub(super) fn send_control(&mut self, ui: &mut Ui, i: usize, v: &mut View) {
        let armed = self.board.connect.is_some_and(|p| p.node == i);
        if ui
            .selectable_label(
                armed,
                if armed {
                    "Sending…"
                } else {
                    "Send from here"
                },
            )
            .on_hover_text("Choose the receiving participant on the timeline")
            .clicked()
        {
            if armed {
                self.board.cancel()
            } else {
                self.arm(i, v);
            }
        }
    }

    fn arm(&mut self, from: usize, v: &mut View) {
        self.note = None;
        self.board.connect = Some(Port::from(from));
        v.moving = false;
    }

    pub(super) fn continue_at(&mut self, i: usize, v: &mut View) {
        let options = self.insertion_choices(i);
        let position = if self.lanes.messages[i].kind == Delivery::Call {
            options
                .into_iter()
                .find(|p| matches!(p, Position::Inside(_)))
        } else {
            options
                .into_iter()
                .find(|p| matches!(p, Position::After(_)))
        };
        if let Some(position) = position {
            self.lanes.insertion = position;
            self.arm(self.links[i].to, v);
        } else {
            self.note = Some("Use Source to insert into a shared chain.".into());
        }
    }

    fn edit_selection(&mut self) {
        if let Some(i) = self.lanes.selected_band
            && self.lanes.bands[i].body.is_none()
        {
            self.note = Some("This boundary has no editable caption.".into());
            return;
        }
        self.native.rename_focus = self.board.selected.is_some();
        self.native.name_focus = self.board.selected.is_none();
    }

    pub(super) fn lane_key(&mut self, s: &str, v: &mut View, key: Key) -> Option<String> {
        match key {
            Key::C => {
                let receiver = self.selected.map(|i| self.links[i].to);
                self.arm(
                    self.selected_node
                        .or(receiver)
                        .unwrap_or(self.lanes.order[0]),
                    v,
                );
            }
            Key::Insert => self.continue_at(self.selected?, v),
            Key::Enter if self.board.connect.is_some() => {
                let source = self.board.connect?;
                return self.send(s, v, source.node, self.selected_node.unwrap_or(source.node));
            }
            Key::F2 | Key::Enter => self.edit_selection(),
            Key::Delete => return self.remove_event(s, v),
            _ => {
                let target = self.timeline_neighbor(key)?;
                let armed = self.board.connect;
                self.pick_event(s, Some(target));
                self.lanes.reveal = Some(target);
                if matches!(target, Drag::Participant(_)) {
                    self.board.connect = armed;
                }
            }
        }
        None
    }

    fn remove_event(&mut self, s: &str, v: &mut View) -> Option<String> {
        let range = if let Some(i) = self.selected {
            let e = &self.links[i];
            if e.activation.is_some() {
                None
            } else {
                e.line.clone().or_else(|| self.pair_range(s, i))
            }
        } else {
            self.lanes
                .selected_band
                .and_then(|i| self.lanes.bands[i].line.clone())
        };
        if let Some(span) = range {
            v.focus = Some(String::new());
            Some(replace(s, span, ""))
        } else {
            self.note=Some("Remove only independent messages, simple pairs or notes. Use Source for structural edits.".into());
            None
        }
    }

    fn timeline_neighbor(&self, key: Key) -> Option<Drag> {
        let events = &self.lanes.events;
        match key {
            Key::Home => Some(Drag::Participant(self.lanes.order[0])),
            Key::End => events.last().copied().map(Drag::from),
            Key::ArrowLeft | Key::ArrowRight => self.horizontal_target(key == Key::ArrowRight),
            Key::P => Some(Drag::Message(self.lanes.messages[self.selected?].mate?)),
            Key::ArrowDown | Key::ArrowUp if self.board.connect.is_some() => {
                self.horizontal_target(key == Key::ArrowDown)
            }
            Key::ArrowDown | Key::ArrowUp => self.vertical_target(key == Key::ArrowDown),
            _ => None,
        }
    }

    fn horizontal_target(&self, right: bool) -> Option<Drag> {
        if self.board.connect.is_none()
            && let Some(i) = self.selected
        {
            let edge = &self.links[i];
            return Some(Drag::Participant(if right { edge.to } else { edge.from }));
        }
        let order = &self.lanes.order;
        let current = self.selected_node.or(self.board.connect.map(|p| p.node));
        let slot = match current.and_then(|item| order.iter().position(|&p| p == item)) {
            Some(i) if right => i + 1,
            Some(i) => i.checked_sub(1)?,
            None => 0,
        };
        order.get(slot).copied().map(Drag::Participant)
    }

    fn vertical_target(&self, down: bool) -> Option<Drag> {
        let events = &self.lanes.events;
        let old = self
            .selected
            .map(Drag::Message)
            .or_else(|| self.lanes.selected_band.map(Drag::Band));
        let slot = events.iter().position(|&row| Some(Drag::from(row)) == old);
        let next = match slot {
            Some(i) if down => i + 1,
            None if down => 0,
            None | Some(0) => return Some(Drag::Participant(self.lanes.order[0])),
            Some(i) => i - 1,
        };
        events.get(next).copied().map(Drag::from)
    }
}
