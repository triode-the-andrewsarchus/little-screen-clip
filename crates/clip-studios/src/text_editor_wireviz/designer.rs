//! Interactive views shared by both desktop hosts. All writes return through
//! WireEditor's existing, revision-checked source transaction.
use super::*;
use crate::{harness::faces, shell::StudioPanelLayout};
use clip_harness::{
    catalog::connectors,
    model::{Gender, ViewFace},
    parts::{ACCESSORIES, product},
    project::{Item, next_name},
    report::{Table, owner},
};
use egui::{Pos2, RichText, ScrollArea, Ui, pos2, vec2};
mod board;
mod library;
mod sheets;

/// The same band order is used on the board and in the wiring report.
fn swatch(p: &egui::Painter, rect: Rect, bands: &[[u8; 3]], rim: Color32) {
    let h = rect.height() / bands.len().max(1) as f32;
    for (i, &[r, g, b]) in bands.iter().enumerate() {
        let band = Rect::from_min_size(rect.min + vec2(0., i as f32 * h), vec2(rect.width(), h));
        p.rect_filled(band, 0., Color32::from_rgb(r, g, b));
    }
    p.rect_stroke(rect, 1., (1., rim), egui::StrokeKind::Outside);
}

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
    pub(super) whole: bool,
    tab: Tab,
    rail: Rail,
    pub(super) camera: Camera,
    folded: HashSet<String>,
    overlay: Option<Drawing>,
    moving: Option<board::Moving>,
    focus: Option<board::Focus>,
    library: library::Library,
    placing: Option<library::Placement>,
    draft: Option<(String, Item)>,
    probe: usize,
    pub(super) after_test: Option<usize>,
    sheet: sheets::Sheet,
    picking: Option<Endpoint>,
    batch: usize,
    show_labels: bool,
    narrow: bool,
    confirm_remove: bool,
}
impl Designer {
    pub(super) fn cancel(&mut self) {
        self.moving = None;
        self.placing = None;
        self.focus = None;
        self.overlay = None;
        self.picking = None;
        self.confirm_remove = false;
    }
    fn changed(&mut self) {
        self.cancel();
        self.draft = None;
        self.sheet.invalidate();
    }
    // Undo and redo of a test result should keep the pair under review.
    // Positional indices cannot carry over to a different circuit.
    pub(super) fn refresh_report(&mut self, before: Option<&Model>, after: &Model) {
        self.changed();
        if before.is_none_or(|previous| previous.report.revision != after.report.revision) {
            self.probe = 0;
            self.sheet = Default::default();
            self.after_test = None;
        }
    }

    pub(super) fn reset(&mut self) {
        self.changed();
        self.library.designator.clear();
        self.after_test = None;
        self.whole = false;
        self.folded.clear();
        self.camera.fitted = false;
    }
}

impl Model {
    fn part(&self, connector: usize) -> &Item {
        let name = &self.editable.harness().connectors[connector].name;
        self.suggested[connector]
            .as_ref()
            .unwrap_or(&self.build.items[name])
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
            self.designer.sheet = Default::default();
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
                Tab::Design => self.board(ui, m, palette),
                Tab::Faces => self.faces_view(ui, m),
                _ => self.wiring_grid(ui, m),
            });
        }
        if right {
            StudioPanelLayout::show_region(ui, layout.right.unwrap_or(layout.center), |ui| {
                let old = self.designer.rail;
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.designer.rail, Rail::Inspect, "Inspect");
                    ui.selectable_value(&mut self.designer.rail, Rail::Parts, "+ Parts");
                    ui.selectable_value(&mut self.designer.rail, Rail::Build, "Properties");
                });
                ui.separator();
                if old != self.designer.rail {
                    self.designer.placing = None;
                }
                match self.designer.rail {
                    Rail::Inspect => {
                        let target = self.selected.map(|e| owner(m.editable.harness(), e));
                        ScrollArea::vertical()
                            .id_salt(("maker_rail", target, self.designer.whole))
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.inspect(ui, palette, m));
                    }
                    Rail::Parts => self.library(ui, m, !narrow && self.designer.tab == Tab::Design),
                    Rail::Build => self.properties(ui, m),
                }
            });
        }
    }
    fn pick(&mut self, e: Endpoint) {
        if self.selected != Some(e) {
            self.designer.draft = None;
            self.designer.picking = None;
            self.designer.batch = 1;
            self.designer.confirm_remove = false;
        }
        self.select(Some(e));
    }
    fn pick_part(&mut self, e: Endpoint) {
        self.pick(e);
        // A cable header uses the first core as its owner key but does not
        // represent an electrical connection to that core.
        self.designer.whole = true;
        self.connected.clear();
    }

    pub(super) fn restore_selection(&mut self) {
        let Some(m) = &self.model else {
            return;
        };
        if let Some(i) = self.designer.after_test.take()
            && let Some(&(pin, _)) = m.report.probes.get(i)
        {
            self.designer.probe = i;
            self.pick(pin);
            return;
        }
        if let Some(Change::Place { name, .. }) = self.request.as_ref().map(|r| &r.edit)
            && let Some(b) = m.drawing.blocks.iter().find(|b| b.name == *name)
        {
            self.pick_part(b.body);
            self.designer.library.designator.clear();
            self.designer.rail = Rail::Inspect;
            return;
        }
        let selection = self.selected.filter(|e| m.report.names.contains_key(e));
        if self.designer.whole
            && let Some(e) = selection
        {
            self.pick_part(e);
        } else {
            self.select(selection);
        }
    }

    fn suggestion(&mut self, ui: &mut Ui, m: &Model, index: usize) {
        ui.weak("Example housing · unbound").on_hover_text("Matched by type and cavity IDs. Confirm the physical end and signal profile before using it for checks.");
        if ui.button("Review housing").clicked() {
            self.pick(Endpoint::Connector(index));
            self.designer.rail = Rail::Build;
            self.designer.narrow = true;
            let name = &m.editable.harness().connectors[index].name;
            let mut item = m.part(index).clone();
            if let Some(def) = item.definition() {
                item.profile = def.profile(&item.profile).id.into();
            }
            self.designer.draft = Some((name.clone(), item));
        }
    }
    fn inspect(&mut self, ui: &mut Ui, palette: &AppPalette, m: &Model) {
        let h = m.editable.harness();
        if let Some(e) = self.selected {
            let name = owner(h, e);
            let item = &m.build.items[name];
            if self.designer.tab != Tab::Faces
                && let Endpoint::Pin { connector, .. } | Endpoint::Connector(connector) = e
                && let Some(def) = m.part(connector).definition()
            {
                self.face(ui, m, connector, def, ViewFace::Mating, 160.);
                if m.suggested[connector].is_some() {
                    ui.horizontal_wrapped(|ui| self.suggestion(ui, m, connector));
                }
            }
            if !item.mpn.is_empty() {
                ui.label(format!("{} {}", item.make, item.mpn));
            }
            if !item.note.is_empty() {
                ui.small(&item.note);
            }
            if self.designer.whole {
                self.component_list(ui, m, name);
            } else if let Some(edit) = self.inspector(ui, palette) {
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
                    self.pick_part(block.body);
                    self.designer.focus = Some(board::Focus::Part(block.body));
                }
            }
        }
    }
    fn component_list(&mut self, ui: &mut Ui, m: &Model, name: &str) {
        let Some(b) = m.drawing.blocks.iter().find(|b| b.name == name) else {
            return;
        };
        ui.heading(&b.name);
        ui.label(&b.subtitle);
        ui.separator();
        for port in &b.ports {
            ui.horizontal(|ui| {
                if let Some([r, g, b]) = port.bands.first() {
                    let (rct, _) = ui.allocate_exact_size(vec2(10., 10.), egui::Sense::hover());
                    ui.painter().circle(
                        rct.center(),
                        5.,
                        Color32::from_rgb(*r, *g, *b),
                        (1., ui.visuals().weak_text_color()),
                    );
                }
                if ui
                    .selectable_label(false, format!("{}  {}", port.id, port.label))
                    .clicked()
                {
                    self.pick(port.endpoint);
                }
                let peers = m.report.neighbors.get(&port.endpoint);
                let hint = peers
                    .into_iter()
                    .flatten()
                    .take(2)
                    .filter_map(|e| m.report.names.get(e).map(String::as_str))
                    .collect::<Vec<_>>();
                ui.small(if hint.is_empty() {
                    "Open".into()
                } else {
                    hint.join(" · ")
                });
            });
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
