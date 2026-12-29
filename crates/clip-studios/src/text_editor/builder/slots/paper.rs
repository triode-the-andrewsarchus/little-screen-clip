//! Pick in world coordinates. Drag previews only describe a plan. Releasing
//! over a valid target hands one draft to the normal validation worker.
use super::*;
use egui::{CursorIcon, PointerButton::Primary, Response};
use grid::{Board, Grid};
mod feedback;
mod grid;
mod paint;

#[derive(Clone, Copy)]
pub(super) enum Drag {
    Pan,
    Move(usize, usize),
    Resize(usize, Edge),
    Range(usize, usize),
}

#[derive(Clone, Copy)]
enum Hit {
    Empty(usize, usize),
    Item(usize, usize),
    Handle(usize, Edge),
    Heading(usize),
    Outside,
}

impl Slots {
    fn hit(&self, board: &Board, pt: Pos2, scale: f32) -> Hit {
        if let Some(Target::Item(i, _)) = self.selected
            && let Some(edge) = board.handle(&self.book.items[i], pt, scale)
        {
            return Hit::Handle(i, edge);
        }
        if let Some((k, at)) = board.cell(pt) {
            return if let Some(i) = self.book.find(k, at) {
                Hit::Item(i, at - self.book.items[i].place.first)
            } else {
                Hit::Empty(k, at)
            };
        }
        if let Some(k) = board.heading(pt) {
            Hit::Heading(k)
        } else {
            Hit::Outside
        }
    }

    fn click(&mut self, s: &str, hit: Hit) -> Option<Draft> {
        match hit {
            Hit::Heading(k) => self.select(s, Some(Target::Settings(k))),
            Hit::Item(i, offset) => {
                let cell = if self.book.items[i].series() {
                    offset
                } else {
                    0
                };
                self.select(s, Some(Target::Item(i, cell)))
            }
            Hit::Handle(..) => {}
            Hit::Empty(k, n) => {
                let first = if self.book.stream() {
                    self.book.extent(0)
                } else {
                    n
                };
                let pos = Place {
                    track: k,
                    first,
                    size: self.form.place.size.max(1),
                };
                match self.selected {
                    Some(Target::New) => {
                        self.form.place = pos;
                        if !self.form.name.trim().is_empty() {
                            return Some(
                                self.book
                                    .insert_at(pos)
                                    .and_then(|p| self.book.commit(s, p, Some((&self.form, 0)))),
                            );
                        }
                    }
                    Some(Target::Item(i, _)) if !self.book.stream() => {
                        let target = Place {
                            size: self.book.items[i].place.size,
                            ..pos
                        };
                        return Some(
                            self.book
                                .place(i, target)
                                .and_then(|p| self.book.commit(s, p, None)),
                        );
                    }
                    _ => {
                        self.select(s, Some(Target::New));
                        self.form.place = Place { size: 1, ..pos };
                    }
                }
            }
            Hit::Outside => self.select(s, None),
        }
        None
    }

    fn begin(&mut self, s: &str, hit: Hit) {
        self.note = None;
        self.drag = Some(match hit {
            Hit::Handle(i, edge) => Drag::Resize(i, edge),
            Hit::Item(i, offset) => {
                self.click(s, hit);
                Drag::Move(i, offset)
            }
            Hit::Empty(k, at) if !self.book.stream() => {
                if self.selected != Some(Target::New) {
                    self.select(s, Some(Target::New))
                }
                Drag::Range(k, at)
            }
            _ => Drag::Pan,
        });
    }

    fn drop_plan(&self, drag: Drag, k: usize, n: usize) -> Change<Plan> {
        let home = |i: usize| self.book.items[i].place.track == k;
        match drag {
            Drag::Resize(i, edge) if home(i) => self.book.resize(i, edge, n),
            Drag::Move(i, offset) => self.book.move_to(i, offset, k, n),
            Drag::Range(track, at) if k == track => self.book.insert_at(Place {
                track,
                first: n.min(at),
                size: n.abs_diff(at) + 1,
            }),
            _ => Err("Keep both ends in one rack or grid."),
        }
    }

    fn release(&mut self, s: &str, plan: Change<Plan>) -> Option<Draft> {
        let plan = match plan {
            Ok(plan) => plan,
            Err(msg) => {
                self.note = Some(msg);
                return None;
            }
        };
        if let Plan::Insert(p) = plan {
            self.form.place = p;
            if self.form.name.trim().is_empty() {
                return None;
            }
            return Some(self.book.commit(s, plan, Some((&self.form, 0))));
        }
        Some(self.book.commit(s, plan, None))
    }

    fn navigation(&mut self, ui: &Ui, s: &str, r: &Response) -> Option<Draft> {
        use egui::Key;
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.select(s, None);
            return None;
        }
        if !r.has_focus() {
            return None;
        }
        let Some(Target::Item(i, offset)) = self.selected else {
            return None;
        };
        if ui.input(|i| i.key_pressed(Key::Delete)) {
            if self.book.items[i].series() {
                return Some(self.book.adjust_run(s, i, offset, false));
            }
            return Some(self.book.remove(s, i));
        }
        let p = self.book.items[i].place;
        let reverse = self.book.tracks[p.track].reverse;
        let (back, next) = if self.book.rack() {
            (Key::ArrowDown, Key::ArrowUp)
        } else {
            (Key::ArrowLeft, Key::ArrowRight)
        };
        let change = ui.input(|state| {
            isize::from(state.key_pressed(next)) - isize::from(state.key_pressed(back))
        });
        if change == 0 {
            return None;
        }
        let d = if reverse { -change } else { change };
        let plan = if self.book.stream() {
            let j = i
                .checked_add_signed(d)
                .filter(|j| *j < self.book.items.len())?;
            self.book.swap_items(i, j)
        } else {
            let first = p.first.checked_add_signed(d)?;
            self.book.place(i, Place { first, ..p })
        };
        Some(plan.and_then(|p| self.book.commit(s, p, None)))
    }

    fn reveal_selection(&mut self, board: &Board, view: &mut View, r: Rect) {
        if !std::mem::take(&mut self.reveal) {
            return;
        }
        let bounds = match self.selected {
            Some(Target::Item(i, offset)) => {
                let p = self.book.items[i].place;
                board.grids[p.track].cell(p.first + offset)
            }
            Some(Target::Settings(k)) => board.grids[k].title(),
            _ => return,
        };
        view.reveal(bounds, r)
    }

    pub fn canvas(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<Draft> {
        if let Some(draft) = self.toolbar(ui, s, p, view) {
            return Some(draft);
        }
        let board = Board::new(&self.book);
        let h = drawing::height(ui, view);
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click_and_drag());
        view.update_rect(ui, &response, board.bounds);
        self.reveal_selection(&board, view, r);
        let scale = view.scene(ui, r, p).scale();
        if let Some(change) = self.navigation(ui, s, &response) {
            return Some(change);
        }
        if (response.clicked_by(Primary) || response.drag_started_by(Primary))
            && let Some(origin) = drawing::press(ui, &response)
        {
            let hit = self.hit(&board, view.world(origin, r), scale);
            if response.drag_started_by(Primary) {
                self.begin(s, hit)
            } else if let Some(draft) = self.click(s, hit) {
                return Some(draft);
            }
        }
        if matches!(self.drag, Some(Drag::Pan)) {
            view.pan(response.drag_delta());
        }
        let sc = view.scene(ui, r, p);
        sc.background();
        for grid in &board.grids {
            grid.surface(&sc, &self.book, s)
        }
        for item in &self.book.items {
            board.grids[item.place.track].item(&sc, s, item)
        }
        let pt = clip_ui::ui_ext::drag_position(ui, &response)
            .or_else(|| response.hover_pos())
            .filter(|p| r.contains(*p))
            .map(|p| view.world(p, r));
        let plan = self.feedback(ui, &sc, &board, pt);
        if response.drag_stopped_by(Primary) && self.drag.take().is_some() {
            return self.release(s, plan?);
        }
        None
    }
}

impl Book {
    fn move_to(&self, i: usize, offset: usize, k: usize, n: usize) -> Change<Plan> {
        let item = &self.items[i];
        if let Some(j) = self.find(k, n) {
            if j != i {
                return self.swap_items(i, j);
            }
            if item.series() {
                return Ok(Plan::Cells(i, offset, n - item.place.first));
            }
        }
        let first = n
            .checked_sub(offset)
            .ok_or("The start is outside the layout.")?;
        self.place(
            i,
            Place {
                track: k,
                first,
                size: item.place.size,
            },
        )
    }
}
