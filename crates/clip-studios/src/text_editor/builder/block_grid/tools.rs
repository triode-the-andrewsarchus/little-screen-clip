use super::*;
use edit::{Command, New, Place};
use egui::{CursorIcon, PointerButton::Primary};

mod keys;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Drag {
    Move(usize),
    Resize(usize),
    Wire(usize),
    Palette,
}

#[derive(Clone, Copy)]
pub(super) enum Form {
    Label(Pick),
    Add(Place, New),
    Remove(Pick),
}

#[derive(Default)]
pub(super) struct Tools {
    pub selected: Option<Pick>,
    pub reveal: bool,
    pub drag: Option<Drag>,
    pub adding: Option<New>,
    pub connect: bool,
    pub from: Option<usize>,
    pub form: Option<Form>,
    pub draft: String,
    pub edit: String,
    pub span: usize,
    pub fresh: bool,
    pub split: bool,
    pub note: Option<&'static str>,
}

impl Tools {
    pub(super) fn clear(&mut self) {
        self.drag = None;
        self.connect = false;
        self.from = None;
        self.adding = None;
        self.form = None;
        self.note = None;
    }
    pub(super) fn arm(&mut self, new: New, drag: bool) {
        let was = self.adding;
        self.clear();
        self.drag = drag.then_some(Drag::Palette);
        self.adding = (drag || was != Some(new)).then_some(new);
    }

    pub(super) fn node(&self) -> Option<usize> {
        let Pick::Port(port) = self.selected? else {
            return None;
        };
        Some(port.node)
    }
}

impl Blocks {
    pub(super) fn select(&mut self, s: &str, pick: Option<Pick>, reveal: bool) {
        self.tools.selected = pick;
        self.tools.draft = pick.map_or_else(String::new, |p| self.grid.text(s, p).into());
        self.tools.reveal = reveal;
        self.tools.note = None;
    }
    pub(super) fn restore(&mut self, s: &str, view: &mut View) {
        if let Some(name) = view.focus.take() {
            let pick = self
                .grid
                .items
                .iter()
                .enumerate()
                .skip(1)
                .find(|(_, i)| i.data.id == name)
                .map(|(i, _)| i.into());
            self.select(s, pick, view.manual)
        } else if let Some(p) = view
            .field_focus
            .take()
            .filter(|p| p.node < self.grid.links.len())
        {
            self.select(s, Some(Pick::Link(p.node)), view.manual)
        }
    }

    pub(super) fn open_form(&mut self, form: Form) {
        self.cancel();
        let input = match form {
            Form::Add(_, kind) => kind.title().to_owned(),
            Form::Label(_) => self.tools.draft.clone(),
            Form::Remove(_) => String::new(),
        };
        self.tools.form = Some(form);
        self.tools.edit = input;
        self.tools.fresh = true;
        self.tools.span = 1;
        self.tools.split = true;
    }

    pub(super) fn hint(&self) -> &'static str {
        let t = &self.tools;
        if let Some(note) = t.note {
            return note;
        }
        if t.connect {
            return if t.from.is_some() {
                "Choose the destination block   ·   Esc to cancel"
            } else {
                "Choose two blocks, or drag from one block to the next"
            };
        }
        if t.adding.is_some() {
            return "Place in a free cell or beside a block   ·   Esc to cancel";
        }
        match t.drag {
            Some(Drag::Resize(_)) => "Drag horizontally to change the span",
            Some(Drag::Move(_)) => "Drop in the center to exchange   ·   Drop at an edge to insert",
            Some(Drag::Wire(_)) => "Release on another block to connect",
            _ if t.selected.is_some() => {
                "Enter to edit   ·   Arrows to navigate   ·   Alt + arrow to move   ·   Insert to add"
            }
            _ => "Click + to add   ·   Drag blocks to move   ·   Double-click to rename",
        }
    }

    pub(super) fn socket(&self, pt: Pos2) -> Option<usize> {
        (1..self.grid.items.len())
            .rev()
            .find(|&i| self.grid.items[i].named() && self.map.tiles[i].socket().distance(pt) < 11.)
    }
    fn handle(&self, pt: Pos2) -> Option<usize> {
        let i = self.tools.node()?;
        (!self.grid.items[i].gap() && self.map.tiles[i].resize().distance(pt) < 14.).then_some(i)
    }

    pub(super) fn placement(&self, pt: Pos2) -> Option<Place> {
        let moving = match self.tools.drag {
            Some(Drag::Move(i)) => Some(i),
            _ => None,
        };
        if moving.is_none() && self.tools.adding.is_none() {
            return None;
        }
        let place = if let Some(slot) = self.map.plus(pt) {
            slot.place
        } else {
            let i = self.map.body(&self.grid, pt)?;
            let r = self.map.tiles[i].rect;
            let edge = (r.width() * 0.2).min(35.);
            if moving.is_some() && pt.x > r.left() + edge && pt.x < r.right() - edge {
                Place::Swap(i)
            } else {
                Place::Beside(i, pt.x >= r.center().x)
            }
        };
        moving
            .is_none_or(|i| self.grid.fits(i, place))
            .then_some(place)
    }

    pub(super) fn width_at(&self, i: usize, pt: Pos2) -> usize {
        let tile = &self.map.tiles[i];
        let item = &self.grid.items[i];
        let width = item.span as f32
            + ((pt.x - tile.resize().x) / self.map.tiles[item.parent].pitch).round();
        (width as usize).clamp(1, self.span_limit(i))
    }

    pub(super) fn span_limit(&self, i: usize) -> usize {
        let item = &self.grid.items[i];
        self.grid.items[item.parent].cols.unwrap_or(MAX_COLUMNS)
    }

    fn attach(&mut self, s: &str, pt: Pos2, dragging: bool) -> Option<Command> {
        let i = self.socket(pt).or_else(|| self.map.body(&self.grid, pt))?;
        if !self.grid.items[i].named() {
            return None;
        }
        if let Some(a) = self.tools.from {
            if self.grid.connectable(a, i) {
                return Some(Command::Connect(a, i));
            }
            self.tools.note =
                Some("Choose a different block without an existing link in that direction.");
            return None;
        }
        self.select(s, Some(i.into()), false);
        self.tools.connect = true;
        self.tools.from = Some(i);
        self.tools.drag = dragging.then_some(Drag::Wire(i));
        None
    }

    fn press(&mut self, s: &str, pt: Pos2, response: &egui::Response) -> Option<Command> {
        let dragging = response.drag_started_by(Primary);
        if let Some(kind) = self.tools.adding {
            if dragging {
                self.tools.drag = Some(Drag::Palette)
            } else if let Some(place) = self.placement(pt) {
                self.open_form(Form::Add(place, kind))
            }
            return None;
        }
        if self.tools.connect || self.socket(pt).is_some() {
            return self.attach(s, pt, dragging);
        }
        if dragging && let Some(i) = self.handle(pt) {
            self.tools.drag = Some(Drag::Resize(i));
            return None;
        }
        if !dragging
            && let Some(slot) = self.map.plus(pt)
            && slot.accepts_click(pt)
        {
            self.open_form(Form::Add(slot.place, New::Shape(0)));
            return None;
        }
        let pick = self.map.hit(&self.grid, pt);
        self.select(s, pick, false);
        if response.double_clicked() {
            self.edit_selected()
        }
        if dragging && let Some(i) = self.tools.node().filter(|&i| !self.grid.items[i].gap()) {
            self.tools.drag = Some(Drag::Move(i))
        }
        None
    }

    fn drop_at(&mut self, pt: Option<Pos2>) -> Option<Command> {
        let place = pt.and_then(|p| self.placement(p));
        match self.tools.drag.take()? {
            Drag::Move(i) => Some(Command::Move(i, place?)),
            Drag::Resize(i) => Some(Command::Span(i, self.width_at(i, pt?))),
            Drag::Wire(i) => {
                self.cancel();
                let to = self.map.body(&self.grid, pt?)?;
                Some(Command::Connect(i, to))
            }
            Drag::Palette => {
                if let Some(at) = place {
                    self.open_form(Form::Add(at, self.tools.adding?))
                } else {
                    self.cancel()
                }
                None
            }
        }
    }

    pub(super) fn pointer(
        &mut self,
        ui: &Ui,
        s: &str,
        response: &egui::Response,
        view: &mut View,
        pt: Option<Pos2>,
    ) -> Option<Command> {
        if let Some(screen) = drawing::press(ui, response)
            && let Some(command) = self.press(s, view.world(screen, response.rect), response)
        {
            return Some(command);
        }
        if response.dragged_by(Primary) && self.tools.drag.is_none() {
            view.pan(response.drag_delta())
        }
        if response.drag_stopped_by(Primary)
            || self.tools.drag == Some(Drag::Palette) && ui.input(|i| i.pointer.primary_released())
        {
            return self.drop_at(pt);
        }
        if response.has_focus() {
            drawing::lock_arrows(ui, response.id);
            return self.keys(ui, s);
        }
        None
    }

    pub(super) fn feedback(&self, response: egui::Response, pt: Pos2, hover: Option<Pick>) {
        let hand = if matches!(self.tools.drag, Some(Drag::Resize(_))) || self.handle(pt).is_some()
        {
            CursorIcon::ResizeHorizontal
        } else if self.tools.connect || self.socket(pt).is_some() {
            CursorIcon::Crosshair
        } else if self.tools.drag.is_some() {
            CursorIcon::Grabbing
        } else if self.map.plus(pt).is_some() || self.tools.adding.is_some() {
            CursorIcon::PointingHand
        } else if hover.is_some() {
            CursorIcon::Grab
        } else {
            CursorIcon::Default
        };
        let response = response.on_hover_cursor(hand);
        if self.tools.drag.is_some() {
            return;
        }
        if self.handle(pt).is_some() {
            response.on_hover_text("Drag to change the column span");
        } else if self.socket(pt).is_some() {
            response.on_hover_text("Drag to another block to connect");
        } else if let Some(Pick::Port(port)) = hover {
            let item = &self.grid.items[port.node];
            if item.named() {
                response.on_hover_text_at_pointer(format!(
                    "{}   ·   {}\nDrag to move or double-click to edit",
                    item.data.id,
                    short(item.caption(), 90)
                ));
            }
        }
    }
}
