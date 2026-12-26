//! Interactive views shared by both desktop hosts. All writes return through
//! WireEditor's existing, revision-checked source transaction.
use super::*;
use crate::{harness::faces, shell::StudioPanelLayout};
use clip_harness::{
    catalog::{connectors, find_connector},
    model::{Gender, ViewFace},
    parts::{ACCESSORIES, product},
    project::{Item, next_name},
    report::{Table, owner},
};
use egui::{Pos2, RichText, ScrollArea, Ui, pos2, vec2};
mod board;
mod library;
mod sheets;
#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Tab {
    #[default]
    Design,
    Wiring,
    Faces,
    Assembly,
    Materials,
    Test,
    Checks,
}
#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Rail {
    #[default]
    Inspect,
    Parts,
    Build,
}
#[derive(Default)]
pub(super) struct Designer {
    pub(super) active: bool,
    tab: Tab,
    rail: Rail,
    pub(super) camera: Camera,
    folded: HashSet<String>,
    overlay: Option<Drawing>,
    moving: Option<(usize, Pos2)>,
    query: String,
    part: String,
    custom_pins: u16,
    template: Option<Item>,
    cores: usize,
    shield: bool,
    bundle: bool,
    designator: String,
    draft: Option<(String, Item)>,
    probe: usize,
    filter: String,
    picking: Option<Endpoint>,
    batch: usize,
    show_labels: bool,
    narrow: bool,
    confirm_remove: bool,
}
impl Designer {
    pub(super) fn cancel(&mut self) {
        self.moving = None;
        self.overlay = None;
        self.picking = None;
        self.confirm_remove = false;
    }
    pub(super) fn changed(&mut self) {
        self.cancel();
        self.draft = None;
    }
    pub(super) fn reset(&mut self) {
        self.changed();
        self.probe = 0;
        self.folded.clear();
        self.camera.fitted = false;
    }
}

impl WireEditor {
    pub(super) fn workshop(&mut self, ui: &mut Ui, palette: &AppPalette) {
        if let Some(msg) = self.parse_error.as_ref().or(self.edit_error.as_ref()) {
            ui.colored_label(ui.visuals().error_fg_color, msg);
        }
        let Some(model) = self.model.clone() else {
            if self.parse_error.is_none() {
                ui.spinner();
            }
            return;
        };
        let ready = !self.model_stale
            && !self.busy()
            && self.pending.is_none()
            && self.parse_error.is_none();
        if !ready {
            self.drag = None;
            self.designer.cancel();
        }
        ui.add_enabled_ui(ready, |ui| {
            self.views(ui, &model);
            let tab = self.designer.tab;
            if matches!(tab, Tab::Design | Tab::Wiring | Tab::Faces) {
                self.split_view(ui, palette, &model);
            } else {
                self.sheet_view(ui, &model);
            }
        });
    }
    fn views(&mut self, ui: &mut Ui, m: &Model) {
        use Tab::*;
        let old = self.designer.tab;
        ui.horizontal_wrapped(|ui| {
            for (tab, title) in [
                (Design, "Design"),
                (Wiring, "Wiring"),
                (Faces, "Connectors"),
                (Assembly, "Assembly"),
                (Materials, "Materials"),
                (Test, "Test"),
            ] {
                ui.selectable_value(&mut self.designer.tab, tab, title);
            }
            let issues = &m.report.issues.rows;
            let mut label = RichText::new(format!("Checks · {}", issues.len()));
            if issues.iter().any(|r| r.cells[0] == "Error") {
                label = label.color(ui.visuals().error_fg_color);
            }
            ui.selectable_value(&mut self.designer.tab, Checks, label);
            if self.busy() {
                ui.spinner();
            }
        });
        if self.designer.tab != old {
            self.designer.cancel();
            self.designer.filter.clear();
            self.drag = None;
            if self.designer.tab == Test
                && let Some(e) = self.selected
            {
                let trace = m.report.trace(e);
                if let Some(i) = m
                    .report
                    .probes
                    .iter()
                    .position(|(a, z)| trace.contains(a) || trace.contains(z))
                {
                    self.designer.probe = i;
                }
            }
        }
        ui.separator();
    }
    fn split_view(&mut self, ui: &mut Ui, palette: &AppPalette, m: &Model) {
        let narrow = ui.available_width() < 710.;
        if narrow {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.designer.narrow, false, "Workspace");
                ui.selectable_value(&mut self.designer.narrow, true, "Inspector & parts");
            });
        }
        let right = !narrow || self.designer.narrow;
        let layout = StudioPanelLayout {
            right: right && !narrow,
            right_width: 296.,
            ..Default::default()
        }
        .allocate_resizable(ui, palette, "harness_maker");
        if !narrow || !right {
            StudioPanelLayout::show_region(ui, layout.center, |ui| match self.designer.tab {
                Tab::Design => self.board(ui, m),
                Tab::Faces => self.faces_view(ui, m),
                _ => self.wiring_grid(ui, m),
            });
        }
        if right {
            StudioPanelLayout::show_region(ui, layout.right.unwrap_or(layout.center), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.designer.rail, Rail::Inspect, "Inspect");
                    ui.selectable_value(&mut self.designer.rail, Rail::Parts, "+ Parts");
                    ui.selectable_value(&mut self.designer.rail, Rail::Build, "Properties");
                });
                ui.separator();
                ScrollArea::vertical()
                    .id_salt(("maker_rail", self.designer.rail as u8))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        match self.designer.rail {
                            Rail::Inspect => self.inspect(ui, palette, m),
                            Rail::Parts => self.library(ui, m),
                            Rail::Build => self.properties(ui, m),
                        }
                    });
            });
        }
    }
    fn pick(&mut self, e: Endpoint) {
        if self.selected != Some(e) {
            self.designer.draft = None;
            self.designer.confirm_remove = false;
        }
        self.select(Some(e));
    }
    fn inspect(&mut self, ui: &mut Ui, palette: &AppPalette, m: &Model) {
        let h = m.editable.harness();
        if let Some(e) = self.selected {
            let name = owner(h, e);
            let item = &m.build.items[name];
            if self.designer.tab != Tab::Faces
                && let Some(def) = item.definition()
                && let Endpoint::Pin { connector, .. } | Endpoint::Connector(connector) = e
            {
                self.face(ui, m, connector, def, ViewFace::Mating, 160.);
            }
            if !item.mpn.is_empty() {
                ui.label(format!("{} {}", item.make, item.mpn));
            }
            if !item.note.is_empty() {
                ui.small(&item.note);
            }
            if let Some(edit) = self.inspector(ui, palette) {
                self.queue(edit);
            }
            if ui.button("Edit part & build details").clicked() {
                self.designer.rail = Rail::Build;
            }
        } else {
            ui.heading(if m.build.title.is_empty() {
                "Harness"
            } else {
                &m.build.title
            });
            ui.label(format!(
                "Connectors {}   ·   Cables {}",
                h.connectors.len(),
                h.cables.len()
            ));
            ui.add_space(6.);
            ui.label("Select a terminal to trace its circuit. Drag pin to pin for a new wire, or pin to core to terminate an existing cable.");
            ui.add_space(6.);
            if ui
                .add(ButtonRole::Primary.button("Add a part", palette))
                .clicked()
            {
                self.designer.rail = Rail::Parts;
            }
            ui.separator();
            for block in &m.drawing.blocks {
                if ui
                    .selectable_label(false, format!("{}   {}", block.name, block.subtitle))
                    .clicked()
                {
                    self.pick(block.body);
                }
            }
        }
    }
    fn save_build(&mut self, update: impl FnOnce(&mut Build)) {
        if let Some(m) = &self.model {
            let mut data = m.build.clone();
            update(&mut data);
            self.queue(Change::Workshop(data));
        }
    }
}
impl WireEditor {
    pub(crate) fn design(&mut self, ui: &mut Ui, source: &str, palette: &AppPalette) {
        self.designer.active = true;
        self.prepare(ui, source);
        self.workshop(ui, palette);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_harness_views_share_a_selected_net_at_both_panel_widths() {
        let ctx = egui::Context::default();
        let source = clip_harness::examples::example(0);
        let mut editor = WireEditor {
            model: Some(Arc::new(Model::parse(&source).unwrap())),
            source: Some(Arc::from(source.as_str())),
            ..Default::default()
        };
        let pin = Endpoint::Pin {
            connector: 0,
            pin: 1,
        };
        editor.pick(pin);
        let palette =
            AppPalette::for_appearance(little_clip_core::config::WorkbenchAppearance::Dark);
        for width in [1080., 620.] {
            for (tab, rail) in [
                (Tab::Design, Rail::Inspect),
                (Tab::Design, Rail::Parts),
                (Tab::Wiring, Rail::Build),
                (Tab::Faces, Rail::Inspect),
                (Tab::Assembly, Rail::Inspect),
                (Tab::Materials, Rail::Inspect),
                (Tab::Test, Rail::Inspect),
                (Tab::Checks, Rail::Inspect),
            ] {
                editor.designer.tab = tab;
                editor.designer.rail = rail;
                editor.designer.narrow = rail != Rail::Inspect;
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 520.))),
                    ..Default::default()
                };
                ctx.run_ui(raw, |ui| editor.design(ui, &source, &palette))
                    .textures_delta
                    .clear();
                assert_eq!(editor.selected, Some(pin));
                assert_eq!(editor.connected.len(), 3);
                assert!(!editor.busy());
            }
        }
    }
}
