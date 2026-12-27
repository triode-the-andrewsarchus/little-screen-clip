use super::*;
use egui::{Key, Modifiers};

impl Blocks {
    pub(in super::super) fn edit_selected(&mut self) {
        if let Some(i) = self.tools.node()
            && self.grid.items[i].gap()
        {
            self.open_form(Form::Add(Place::Gap(i, 0), New::Shape(0)))
        } else if let Some(pick) = self.tools.selected {
            self.open_form(Form::Label(pick))
        }
    }

    pub(in super::super) fn delete_selected(&mut self) -> Option<Command> {
        let pick = self.tools.selected?;
        if let Some(i) = self.tools.node()
            && (self.grid.items[i].group() || self.grid.links.iter().any(|l| l.ends.contains(&i)))
        {
            self.open_form(Form::Remove(pick));
            None
        } else {
            Some(Command::Delete(pick))
        }
    }

    fn neighbor(&self, i: usize, direction: Vec2) -> Option<usize> {
        let source = &self.grid.items[i];
        let at = self.map.tiles[i].rect.center();
        let projection = |j: usize| self.map.tiles[j].rect.center() - at;
        self.grid.items[source.parent]
            .children
            .iter()
            .copied()
            .filter(|&j| projection(j).dot(direction) > 1.)
            .min_by_key(|&j| {
                let d = projection(j);
                (d.dot(direction) + d.dot(direction.rot90()).abs() * 2.).round() as i32
            })
    }

    fn arrows(&mut self, ui: &Ui, s: &str, i: usize) -> Option<Command> {
        let pressed = |mods, key| ui.input_mut(|input| input.consume_key(mods, key));
        for (key, direction) in [
            (Key::ArrowLeft, -Vec2::X),
            (Key::ArrowRight, Vec2::X),
            (Key::ArrowUp, -Vec2::Y),
            (Key::ArrowDown, Vec2::Y),
        ] {
            if direction.x != 0. && pressed(Modifiers::SHIFT, key) {
                let width = self.grid.items[i]
                    .span
                    .saturating_add_signed(direction.x as isize);
                return Some(Command::Span(i, width.clamp(1, self.span_limit(i))));
            }
            let swap = pressed(Modifiers::ALT, key);
            if swap || pressed(Modifiers::NONE, key) {
                let j = self.neighbor(i, direction)?;
                if swap {
                    let dest = if self.grid.items[j].gap() {
                        Place::Gap(j, 0)
                    } else {
                        Place::Swap(j)
                    };
                    return Some(Command::Move(i, dest));
                }
                self.select(s, Some(j.into()), true);
                break;
            }
        }
        None
    }

    pub(super) fn keys(&mut self, ui: &Ui, s: &str) -> Option<Command> {
        let pressed = |mods, key| ui.input_mut(|input| input.consume_key(mods, key));
        if pressed(Modifiers::NONE, Key::Delete) {
            return self.delete_selected();
        }
        if pressed(Modifiers::NONE, Key::Insert) {
            let place = match self.tools.node() {
                Some(i) if self.grid.items[i].gap() => Place::Gap(i, 0),
                Some(i) => Place::Beside(i, true),
                None => Place::Tail(0, 0),
            };
            self.open_form(Form::Add(place, New::Shape(0)));
            return None;
        }
        if pressed(Modifiers::NONE, Key::Enter) || pressed(Modifiers::NONE, Key::F2) {
            if let (Some(a), Some(b)) = (self.tools.from, self.tools.node()) {
                return Some(Command::Connect(a, b));
            }
            self.edit_selected();
            return None;
        }
        let i = self.tools.node()?;
        let item = &self.grid.items[i];
        if !item.group() && !item.gap() {
            if pressed(Modifiers::COMMAND, Key::D) {
                return Some(Command::Duplicate(i));
            }
            if pressed(Modifiers::COMMAND, Key::G) {
                return Some(Command::Group(i));
            }
        }
        if pressed(Modifiers::NONE, Key::C) && item.named() {
            self.tools.connect = true;
            self.tools.from = Some(i);
        }
        self.arrows(ui, s, i)
    }
}
