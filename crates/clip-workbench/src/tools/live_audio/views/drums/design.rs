//! Edit a kit's cymbals without changing the current sound on entry.
//! A recipe is committed by the first edit or an explicit sound switch.
mod canvas;
mod controls;
mod gallery;
mod layers;
mod metal;
mod modes;
mod shade;
#[cfg(test)]
mod tests;

use super::{controls as build, *};
use canvas::{Gesture, Surface};
use egui::{Pos2, Vec2};
pub(super) use metal::render;
use model::metalwork::{self as mw, Cut, Design, Face, Origin, Pt, Sheet};
use std::sync::Arc;
use surface::construction::Solution;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tool {
    #[default]
    Strike,
    Move,
    Punch,
    Hammer,
    Erase,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Holes,
    Finish,
    Modes,
}

#[derive(Default)]
pub(super) struct Editor {
    pub slot: usize,
    bottom: bool,
    show_dents: bool,
    page: Page,
    tool: Tool,
    focus: Selection,
    cutter: mw::Cutter,
    surface: Surface,
    gallery: gallery::Gallery,
    modes: modes::Lens,
    draft: Option<(Face, Arc<Sheet>)>,
    message: Option<(&'static str, f64)>,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Selection {
    #[default]
    None,
    Layer(usize),
    Single(Origin),
}

impl Editor {
    pub fn clear_selection(&mut self) {
        self.focus = Selection::None;
        self.surface.cancel();
        self.message = None;
    }

    pub fn stop(&mut self) {
        self.surface.stop();
    }

    fn switch(&mut self, slot: usize, bottom: bool) {
        if (self.slot, self.bottom) != (slot, bottom) {
            self.clear_selection();
            self.slot = slot;
            self.bottom = bottom;
            self.surface.fit();
            self.modes = modes::Lens::default();
        }
    }

    fn resolve(&mut self, face: &Face, p: Piece) -> Arc<Sheet> {
        let r = p.size * 12.7;
        if let Some((f, s)) = &self.draft
            && f == face
            && s.radius_mm == r
        {
            return s.clone();
        }
        let s = Arc::new(face.resolve(r));
        self.draft = Some((face.clone(), s.clone()));
        s
    }

    fn warn(&mut self, ui: &Ui, msg: &'static str) {
        self.message = Some((msg, ui.input(|i| i.time) + 1.9));
        ui.ctx().request_repaint_after(Duration::from_secs(2));
    }
}

impl Drums {
    pub(super) fn design_metal(&mut self, target: usize) {
        let id = [target, self.designer.slot, CRASH]
            .into_iter()
            .chain(self.kit.bank(false))
            .find(|&i| self.kit.has(i) && metal(self.kit.role(i)));
        let Some(id) = id else {
            self.desk = Desk::Kit;
            self.error = "Add a cymbal in Kit pieces to open the designer.".into();
            return;
        };
        self.select(id);
        self.pad_view.visible = false;
        self.desk = Desk::Cymbals;
        self.designer.switch(id, false);
    }

    pub(super) fn design_priority(&mut self) -> usize {
        if self.desk != Desk::Cymbals {
            return self.play.selected;
        }
        if !self.kit.has(self.designer.slot) || !metal(self.kit.role(self.designer.slot)) {
            self.design_metal(CRASH);
        }
        self.designer.slot
    }

    pub(super) fn design_link(&mut self, ui: &mut Ui, id: usize) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Sculpt in Craft →")
                .on_hover_text("Cutouts, hammering, lathing and vibration modes")
                .clicked()
            {
                self.design_metal(id);
            }
            if let Some(d) = self.library.designs.get(&id) {
                let mut use_design = d.enabled;
                if ui.checkbox(&mut use_design, "Use design").changed()
                    && let Some(current) = Arc::make_mut(&mut self.library.designs).get_mut(&id)
                {
                    current.enabled = use_design;
                }
            }
            self.builder.status(ui, id);
        });
    }

    fn cymbal_selector(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for id in self.kit.bank(false) {
                if !metal(self.kit.role(id)) {
                    continue;
                }
                let label = format!("{}  {}″", self.kit.label(id), self.kit.pieces[id].size);
                if ui
                    .selectable_label(self.designer.slot == id, label)
                    .clicked()
                {
                    self.design_metal(id);
                }
            }
            let id = self.designer.slot;
            if self.kit.role(id) == HAT {
                ui.separator();
                for (bottom, name) in [(false, "Top"), (true, "Bottom")] {
                    if ui
                        .selectable_label(self.designer.bottom == bottom, name)
                        .clicked()
                    {
                        self.designer.switch(id, bottom);
                    }
                }
            }
            ui.separator();
            if ui
                .button("Strike")
                .on_hover_text("Space · Repeat the last hit")
                .clicked()
            {
                self.select(id);
                self.strike();
            }
            ui.spacing_mut().slider_width = 125.;
            value_slider(ui, "0.00", &mut self.play.strength, 0.76, |v| {
                egui::Slider::new(v, 0.05..=1.)
                    .clamping(egui::SliderClamping::Edits)
                    .fixed_decimals(2)
                    .text("Velocity")
            });
            let repeating = self.play.looping
                && self.play.groove == Pattern::Repeat
                && self.play.selected == id;
            if ui.selectable_label(repeating, "Repeat").clicked() {
                self.select(id);
                self.play.groove = Pattern::Repeat;
                self.play.looping = !repeating;
            }
            if self.play.looping && ui.button("Stop").clicked() {
                self.play.looping = false;
            }
        });
    }

    pub(super) fn cymbal_design(&mut self, ui: &mut Ui) {
        self.cymbal_selector(ui);
        ui.separator();
        let id = self.designer.slot;
        let old = self.library.designs.get(&id);
        let mut p = self.kit.pieces[id];
        let mut d = old
            .cloned()
            .unwrap_or_else(|| Design::preview(p.role(id), p));
        let pointer = Vec2::angled(self.play.angle[id]) * self.play.radius[id];
        let last = self.flash[id];
        let mut sheet = d.face(self.designer.bottom).clone();
        let mut gesture = None;
        let width = (ui.available_width() * 0.22).clamp(330., 460.);
        let h = (ui.available_height() - 3.).max(450.);
        crate::tools::layout::panes(ui, h, width, |left, rest| {
            self.designer
                .stock(left, &mut d, &mut sheet, &mut p, &self.builder);
            let solution = self
                .builder
                .lookup(id, p, &d)
                .filter(|_| d.face(self.designer.bottom) == &sheet);
            gesture = self.designer.work_area(
                rest,
                &mut sheet,
                p,
                solution.map(Arc::as_ref),
                pointer,
                last,
            );
        });
        let edited = d.face(self.designer.bottom) != &sheet;
        if edited {
            *d.face_mut(self.designer.bottom) = sheet;
        }
        if edited || p != self.kit.pieces[id] {
            d.enabled = true;
        }
        if old.map_or(d.enabled, |v| *v != d) {
            Arc::make_mut(&mut self.library.designs).insert(id, d);
        }
        if id == HAT && self.kit.pieces[id].open != p.open {
            self.pedal_open = None;
        }
        self.kit.pieces[id] = p;
        match gesture {
            Some(Gesture::Play(pt)) => {
                self.select(id);
                self.play.angle[id] = pt.y.atan2(pt.x);
                self.play.radius[id] = pt.norm();
                self.strike();
            }
            Some(Gesture::Choke) => self.trigger(Action::Choke(id)),
            _ => {}
        }
    }
}
