use super::*;
use crate::tools::image_view::Viewport;
use egui::{CursorIcon, PointerButton, Response, Sense};
mod draw;
mod gesture;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Surface {
    view: Viewport,
    metal: shade::Shade,
    drag: Option<Pt>,
    last: Option<Pt>,
}

pub(super) enum Gesture {
    Play(Pt),
    Choke,
}

#[derive(Clone, Copy)]
struct Map {
    rect: Rect,
    radius: f32,
    modes: bool,
}

impl Map {
    fn point(self, p: Pos2) -> Pt {
        let delta = (p - self.rect.center()) / self.radius;
        Pt::new(delta.x, delta.y)
    }
    fn screen(self, q: Pt) -> Pos2 {
        self.rect.center() + vec2(q.x, q.y) * self.radius
    }
}

struct View<'a> {
    sheet: &'a Arc<Sheet>,
    solution: Option<&'a Solution>,
    piece: Piece,
    pointer: Vec2,
    last: f64,
}

impl Surface {
    pub fn cancel(&mut self) {
        self.drag = None;
        self.last = None;
    }
    pub fn fit(&mut self) {
        self.view.fit();
    }
    pub fn stop(&mut self) {
        self.cancel();
        self.metal.stop();
    }
}

impl Editor {
    pub(super) fn choose(&mut self, tool: Tool) {
        self.surface.cancel();
        self.tool = tool;
        match tool {
            Tool::Move => self.page = Page::Holes,
            Tool::Punch => {
                self.page = Page::Holes;
                self.focus = Selection::None;
            }
            Tool::Hammer => self.page = Page::Finish,
            Tool::Erase | Tool::Strike => {}
        }
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (t, name, help) in [
                (
                    Tool::Strike,
                    "Strike",
                    "Click to hit the plate. Right-click to choke.",
                ),
                (
                    Tool::Move,
                    "Move",
                    "Select a cut to change its size or drag to move it independently.",
                ),
                (
                    Tool::Punch,
                    "Punch",
                    "Place individual openings with the selected cutter.",
                ),
                (
                    Tool::Hammer,
                    "Hammer",
                    "Click for one impression or drag to paint.",
                ),
                (
                    Tool::Erase,
                    "Erase",
                    "Remove holes and hand-painted impressions.",
                ),
            ] {
                if ui
                    .selectable_label(self.tool == t, name)
                    .on_hover_text(help)
                    .clicked()
                {
                    self.choose(t);
                }
            }
            ui.separator();
            if ui.button("Fit").clicked() {
                self.surface.fit();
            }
            ui.weak(format!("{:.0}%", self.surface.view.zoom * 100.))
                .on_hover_text("Wheel to zoom · Middle-drag to pan");
        });
        ui.separator();
    }

    pub(super) fn work_area(
        &mut self,
        ui: &mut Ui,
        face: &mut Face,
        mut p: Piece,
        solution: Option<&Solution>,
        pointer: Vec2,
        last: f64,
    ) -> Option<Gesture> {
        let area = ui.available_rect_before_wrap();
        let width = (area.width() * 0.29)
            .clamp(340., 475.)
            .min(area.width() * 0.48);
        let x = area.right() - width - 12.;
        let pane = |ui: &mut Ui, id: &str, r: Rect| {
            let mut child = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(r));
            child.set_clip_rect(ui.clip_rect().intersect(r.expand(1.)));
            child
        };
        let mut work = pane(ui, "design-work", area.with_max_x(x - 12.));
        let mut detail = pane(ui, "design-tools", area.with_min_x(x + 12.));
        ui.painter().vline(
            x,
            area.y_range(),
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
        let sheet = self.resolve(face, p);
        self.tools(&mut detail, &sheet, face, solution);
        let auto_dual =
            work.available_width() > (1.84 * (work.available_height() - 110.)).max(1220.);
        let dual =
            self.view == CraftView::DualModes || (self.view == CraftView::Metal && auto_dual);
        if dual {
            work.columns(2, |cols| {
                self.toolbar(&mut cols[0]);
                self.modes.strip(&mut cols[1], solution, self.bottom);
            });
        } else {
            self.toolbar(&mut work);
        }
        // Contact tests must use the post-control geometry, including the
        // new layer if a pattern was inserted on this frame.
        let sheet = self.resolve(face, p);
        p.plate = face.profile(p.plate);
        let scene = View {
            sheet: &sheet,
            solution,
            piece: p,
            pointer,
            last,
        };
        let result = self.canvas(&mut work, face, &scene, dual);
        self.footer(&mut work, &scene);
        result
    }

    fn canvas(
        &mut self,
        ui: &mut Ui,
        face: &mut Face,
        view: &View<'_>,
        dual: bool,
    ) -> Option<Gesture> {
        let size = vec2(
            ui.available_width(),
            (ui.available_height() - 66.).max(150.),
        );
        let (area, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let cursor = response
            .interact_pointer_pos()
            .or_else(|| response.hover_pos());
        let center = area.center().x;
        // Anchor both projections to the pane where the gesture began.
        // Crossing the divider must not jump a cut to the opposite rim.
        let anchor = if response.dragged() || response.drag_stopped() {
            ui.input(|i| i.pointer.press_origin()).or(cursor)
        } else {
            cursor
        };
        let over_map = dual && anchor.is_some_and(|p| p.x > center);
        let frame = if !dual {
            area
        } else if over_map {
            area.with_min_x(center + 5.)
        } else {
            area.with_max_x(center - 5.)
        };
        let rect = self
            .surface
            .view
            .edit(ui, frame.shrink(17.), &response, Vec2::splat(1.));
        let map = Map {
            rect,
            radius: rect.width() * 0.5,
            modes: if dual {
                over_map
            } else {
                self.page == Page::Modes
            },
        };
        let pointer = cursor.map(|p| map.point(p));
        let gesture = self.input(ui, &response, pointer, map, face, view.sheet);
        self.draw(ui, frame, map, view, pointer);
        if dual {
            let shift = vec2((frame.width() + 10.) * if over_map { -1. } else { 1. }, 0.);
            let other = Map {
                rect: map.rect.translate(shift),
                modes: !map.modes,
                ..map
            };
            self.draw(ui, frame.translate(shift), other, view, pointer);
        }
        gesture
    }

    fn footer(&self, ui: &mut Ui, view: &View<'_>) {
        let s = view.sheet;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} cuts", s.cuts.len()));
            ui.label(format!("{:.1}% open", 100. * s.open()));
            ui.separator();
            ui.label(format!("{} impressions", s.marks.len()));
            if let Some(solved) = view.solution {
                let skin = solved.skin(self.bottom);
                ui.separator();
                ui.strong(format!("{:.0} g", skin.mass * 1000.))
                    .on_hover_text("Modelled mass of this plate");
            }
        });
        if let Some((msg, _)) = self.message.filter(|(_, t)| ui.input(|i| i.time) < *t) {
            ui.colored_label(ui.visuals().warn_fg_color, msg);
        } else {
            let hint = match self.tool {
                Tool::Move => "Drag a hole to detach it · Delete to remove",
                Tool::Punch => "Click to punch · Drag existing holes to move",
                Tool::Hammer => "Drag to paint · Right-click to lift a dent",
                Tool::Erase => "Drag over a hole or a painted dent",
                Tool::Strike if self.bottom => {
                    "Strike plays the pair from above · Shift closes the pedal"
                }
                Tool::Strike => "Click to play · Right-click to choke",
            };
            ui.weak(format!("{hint}   ·   Wheel to zoom · Middle-drag to pan"));
        }
    }
}
