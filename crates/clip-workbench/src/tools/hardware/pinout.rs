//! Connector & Cable Pinout Bench:
//! - Inspector mode: Mating Face and Solder Side side-by-side; click/hover any pin to highlight in both.
//! - Cable mode: Custom multi-end cable builder (incl. TRS Y-cables) with live DRC & JSON save/load.
//! - Checklist mode: Step-by-step continuity testing with pass/open/short logging & Markdown report.

mod cable;
mod maker;
use clip_harness::{catalog, model};
mod checklist;
mod connections;
use clip_studios::harness::faces as render;

use crate::tools::{layout, view};
use catalog::{connectors, find_connector};
use egui::{RichText, ScrollArea, Sense, Ui, vec2};
use model::{ALL_FAMILIES, Family, Gender, ViewFace};
use render::{RenderOptions, draw_connector};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Harness,
    Inspector,
    Cable,
    Checklist,
}

pub(super) struct Bench {
    mode: Mode,
    maker: maker::Project,
    search: String,
    family: Option<Family>,
    connector_id: String,
    profile_id: String,
    gender: Gender,
    primary_face: ViewFace,
    selected_pin: Option<usize>,
    hovered_pin: Option<usize>,
    show_labels: bool,
    swap_faces: bool,
    cable: cable::CableState,
    checklist: checklist::ChecklistState,
}

impl Default for Bench {
    fn default() -> Self {
        let def = find_connector("din_5_180").unwrap_or(&connectors()[0]);
        Self {
            mode: Mode::Harness,
            maker: Default::default(),
            search: String::new(),
            family: None,
            connector_id: def.id.to_owned(),
            profile_id: def.profiles[0].id.to_owned(),
            gender: def.canonical_gender,
            primary_face: ViewFace::Mating,
            selected_pin: Some(0),
            hovered_pin: None,
            show_labels: true,
            swap_faces: false,
            cable: cable::CableState::default(),
            checklist: checklist::ChecklistState::default(),
        }
    }
}

impl Bench {
    pub fn poll_save(&mut self, ctx: &egui::Context) -> bool {
        let busy = self.maker.poll(ctx);
        self.cable.poll_save(ctx) || busy
    }
    pub fn suspend(&mut self) {
        self.maker.suspend();
    }

    pub fn select_connector(&mut self, id: &str) {
        if let Some(def) = find_connector(id) {
            self.connector_id = def.id.to_owned();
            self.profile_id = def.profiles[0].id.to_owned();
            self.gender = def.canonical_gender;
            self.selected_pin = Some(0);
            self.hovered_pin = None;
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.mode, Mode::Harness, "Harness");
            ui.selectable_value(&mut self.mode, Mode::Inspector, "Pinout reference");
            ui.selectable_value(&mut self.mode, Mode::Cable, "Quick cable");
            ui.selectable_value(&mut self.mode, Mode::Checklist, "Quick test");
            ui.separator();
            if self.mode == Mode::Harness {
                self.maker.tools(ui);
            }
            if self.mode == Mode::Cable
                && ui
                    .add_enabled(!self.maker.busy(), egui::Button::new("Open in Harness"))
                    .clicked()
            {
                self.maker
                    .replace(clip_harness::examples::from_quick(&self.cable.project));
                self.mode = Mode::Harness;
            }
            if self.mode == Mode::Inspector {
                ui.weak("Hover to compare faces. Click a pin to inspect its signal.");
            }
        });
        ui.separator();

        match self.mode {
            Mode::Harness => self.maker.show(ui),
            Mode::Inspector => self.show_inspector(ui),
            Mode::Cable => {
                let mut go_checklist = false;
                self.cable.show(ui, &mut go_checklist);
                if go_checklist {
                    self.mode = Mode::Checklist;
                }
            }
            Mode::Checklist => {
                let mut go_cable = false;
                self.checklist
                    .show(ui, &mut self.cable.project, &mut go_cable);
                if go_cable {
                    self.mode = Mode::Cable;
                }
            }
        }
    }

    fn show_inspector(&mut self, ui: &mut Ui) {
        let h = ui.available_height().max(200.0);
        let left_w = (ui.available_width() * 0.30).clamp(210.0, 276.0);
        layout::panes(ui, h, left_w, |left, right| {
            self.inspector_sidebar(left);
            self.inspector_surface(right);
        });
    }

    fn inspector_sidebar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Search connectors (DIN, XLR, ATX, eDP…)")
                    .desired_width((ui.available_width() - 56.0).max(80.0)),
            );
            view::clear_text(ui, &mut self.search);
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui.selectable_label(self.family.is_none(), "All").clicked() {
                self.family = None;
            }
            for &fam in ALL_FAMILIES {
                if ui
                    .selectable_label(self.family == Some(fam), fam.label())
                    .clicked()
                {
                    self.family = Some(fam);
                }
            }
        });
        ui.separator();

        let query = self.search.trim().to_ascii_lowercase();
        let all = connectors();
        ScrollArea::vertical()
            .id_salt("pinout_catalog_list")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut shown = 0usize;
                for def in all {
                    if let Some(fam) = self.family
                        && def.family != fam
                    {
                        continue;
                    }
                    if !query.is_empty()
                        && !query.split_whitespace().all(|word| {
                            def.name.to_ascii_lowercase().contains(word)
                                || def.short_name.to_ascii_lowercase().contains(word)
                                || def.keywords.contains(word)
                                || def.description.to_ascii_lowercase().contains(word)
                        })
                    {
                        continue;
                    }
                    shown += 1;
                    let selected = self.connector_id == def.id;
                    let label = def.name;
                    if ui
                        .selectable_label(selected, label)
                        .on_hover_text(def.description)
                        .clicked()
                    {
                        self.select_connector(def.id);
                    }
                }
                if shown == 0 {
                    ui.weak("No matching connectors.");
                }
            });
    }

    fn inspector_surface(&mut self, ui: &mut Ui) {
        let Some(def) = find_connector(&self.connector_id) else {
            return;
        };
        let prof = def.profile(&self.profile_id);

        ScrollArea::vertical()
            .id_salt("pinout_inspector_surface")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.heading(def.name);
                    ui.weak(format!("{} pins · {}", def.pins.len(), def.family.label()));
                });
                ui.weak(def.description);
                ui.add_space(4.0);

                // Controls strip
                ui.horizontal_wrapped(|ui| {
                    ui.label("Pinout:");
                    if def.profiles.len() > 1 {
                        egui::ComboBox::from_id_salt(("pinout_profile", def.id))
                            .selected_text(prof.name)
                            .show_ui(ui, |ui| {
                                for candidate in def.profiles {
                                    ui.selectable_value(
                                        &mut self.profile_id,
                                        candidate.id.to_owned(),
                                        candidate.name,
                                    );
                                }
                            });
                    } else {
                        ui.strong(prof.name);
                    }

                    ui.separator();
                    ui.label("Connector:");
                    ui.selectable_value(
                        &mut self.gender,
                        Gender::Plug,
                        def.gender_labels.label(Gender::Plug),
                    );
                    ui.selectable_value(
                        &mut self.gender,
                        Gender::Receptacle,
                        def.gender_labels.label(Gender::Receptacle),
                    );
                });

                ui.horizontal_wrapped(|ui| {
                    ui.label("Looking at:");
                    ui.selectable_value(&mut self.primary_face, ViewFace::Mating, "Mating face");
                    ui.selectable_value(
                        &mut self.primary_face,
                        ViewFace::Solder,
                        "Solder / rear side",
                    );
                    ui.separator();
                    ui.checkbox(&mut self.swap_faces, "Swap L/R");
                    ui.checkbox(&mut self.show_labels, "Pin numbers");
                    if ui
                        .button("Build cable with this →")
                        .on_hover_text("Create a new custom cable starting from this connector")
                        .clicked()
                    {
                        self.cable
                            .start_with_connector(def.id, prof.id, self.gender);
                        self.mode = Mode::Cable;
                    }
                });
                ui.weak(prof.summary);
                clip_harness::parts::product(def.id, self.gender).inspect(|p| {
                    ui.horizontal_wrapped(|ui| clip_studios::harness::product_details(ui, p));
                });
                ui.add_space(6.0);

                // Side-by-side dual faces (stack cleanly only on ultra-narrow < 420 px surface)
                let avail_w = ui.available_width();
                let stacked = avail_w < 420.0;
                let diagram_h = if stacked { 200.0 } else { 256.0 };
                let faces = if self.swap_faces {
                    [ViewFace::Solder, ViewFace::Mating]
                } else {
                    [ViewFace::Mating, ViewFace::Solder]
                };

                let mut next_hover = None;
                let mut draw_face = |ui: &mut Ui, face: ViewFace, w: f32| {
                    let (rect, resp) =
                        ui.allocate_exact_size(vec2(w, diagram_h), Sense::click_and_drag());
                    let hits = draw_connector(
                        ui,
                        rect,
                        def,
                        prof,
                        &RenderOptions {
                            gender: self.gender,
                            face,
                            selected_pin: self.selected_pin,
                            hovered_pin: self.hovered_pin,
                            highlighted_pins: Vec::new(),
                            dim_unhighlighted: false,
                            show_pin_labels: self.show_labels,
                            emphasized_border: self.primary_face == face,
                            title: None,
                        },
                    );
                    let pointer = resp.hover_pos().or_else(|| resp.interact_pointer_pos());
                    if let Some(pt) = pointer
                        && let Some(hit) = hits
                            .iter()
                            .filter(|h| h.center.distance(pt) <= h.hit_radius)
                            .min_by(|a, b| a.center.distance(pt).total_cmp(&b.center.distance(pt)))
                    {
                        next_hover = Some(hit.pin);
                        if resp.clicked() || resp.drag_started() {
                            self.selected_pin = Some(hit.pin);
                        }
                        let sig = &prof.signals[hit.pin];
                        resp.on_hover_text(format!(
                            "Pin {} · {} ({})",
                            def.pins[hit.pin].number,
                            sig.name,
                            sig.role.label()
                        ));
                    } else if resp.clicked() {
                        // Clicking background keeps current pin or clears? Keeping selected pin avoids accidental loss,
                        // clicking empty card background outside pin radii focuses that face!
                        self.primary_face = face;
                    }
                };

                if stacked {
                    for face in faces {
                        draw_face(ui, face, avail_w);
                        ui.add_space(6.0);
                    }
                } else {
                    let gap = ui.spacing().item_spacing.x;
                    let half_w = ((avail_w - gap) * 0.5).max(160.0);
                    ui.horizontal(|ui| {
                        draw_face(ui, faces[0], half_w);
                        draw_face(ui, faces[1], half_w);
                    });
                }
                if self.hovered_pin != next_hover {
                    ui.ctx().request_repaint();
                }
                self.hovered_pin = next_hover;
                ui.add_space(8.0);

                self.pin_reference(ui, def, prof);
            });
    }
    fn pin_reference(&mut self, ui: &mut Ui, def: &model::ConnectorDef, prof: &model::PinProfile) {
        let dark = ui.visuals().dark_mode;
        // Selected pin readout card
        if let Some(idx) = self.selected_pin.filter(|&i| i < def.pins.len()) {
            let pin = def.pins[idx];
            let sig = &prof.signals[idx];
            view::panel(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("Pin {}", pin.number));
                    ui.colored_label(
                        view::trace_color(ui, sig.role.color(dark)),
                        RichText::new(sig.name).strong(),
                    );
                    ui.weak(format!("[{}]", sig.role.label()));
                    if let Some(wc) = sig.wire_color {
                        ui.separator();
                        ui.weak(format!("Std color: {wc}"));
                    }
                });
                if !sig.note.is_empty() {
                    ui.label(sig.note);
                }
            });
            ui.add_space(8.0);
        }

        // Full pinout table (clickable rows light up both faces!) + Copy Markdown / CSV

        view::heading(ui, "Pinout Reference", |ui| {
            view::copy_action(ui, "Copy CSV", true, || format_csv_table(def, prof));
            view::copy_action(ui, "Copy Markdown", true, || {
                format_markdown_table(def, prof)
            });
        });
        ui.add_space(4.0);

        egui::Grid::new(("pinout_table", def.id, prof.id))
            .striped(true)
            .spacing([12.0, 4.0])
            .show(ui, |ui| {
                ui.strong("Pin");
                ui.strong("Signal");
                ui.strong("Role");
                ui.strong("Color");
                ui.strong("Notes");
                ui.end_row();
                for (idx, (pin, sig)) in def.pins.iter().zip(prof.signals).enumerate() {
                    let selected = self.selected_pin == Some(idx);
                    if ui
                        .selectable_label(selected, RichText::new(pin.number).monospace())
                        .clicked()
                    {
                        self.selected_pin = Some(idx);
                    }
                    if ui
                        .selectable_label(
                            selected,
                            RichText::new(sig.name)
                                .color(view::trace_color(ui, sig.role.color(dark))),
                        )
                        .clicked()
                    {
                        self.selected_pin = Some(idx);
                    }
                    ui.weak(sig.role.label());
                    ui.weak(sig.wire_color.unwrap_or("—"));
                    ui.label(sig.note);
                    ui.end_row();
                }
            });
    }
}

fn format_markdown_table(def: &model::ConnectorDef, prof: &model::PinProfile) -> String {
    let mut out = format!(
        "# {} — {}\n\n| Pin | Signal | Role | Color | Notes |\n| :--- | :--- | :--- | :--- | :--- |\n",
        def.name, prof.name
    );
    for (pin, sig) in def.pins.iter().zip(prof.signals) {
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            pin.number,
            sig.name,
            sig.role.label(),
            sig.wire_color.unwrap_or("—"),
            sig.note
        ));
    }
    out
}

fn format_csv_table(def: &model::ConnectorDef, prof: &model::PinProfile) -> String {
    let mut out = String::from("Pin,Signal,Role,Color,Notes\n");
    for (pin, sig) in def.pins.iter().zip(prof.signals) {
        let note = sig.note.replace('"', "\"\"");
        out.push_str(&format!(
            "{},\"{}\",\"{}\",\"{}\",\"{}\"\n",
            pin.number,
            sig.name,
            sig.role.label(),
            sig.wire_color.unwrap_or(""),
            note
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_modes_render_without_panic_at_min_and_default_sizes() {
        let ctx = egui::Context::default();
        let mut bench = Bench::default();
        for mode in [Mode::Harness, Mode::Inspector, Mode::Cable, Mode::Checklist] {
            bench.mode = mode;
            for (w, h) in [(960.0, 540.0), (640.0, 400.0)] {
                let mut raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(w, h),
                    )),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw.take(), |ui| {
                    bench.show(ui);
                });
                assert!(!out.shapes.is_empty());
                out.textures_delta.clear();
            }
        }
    }

    #[test]
    fn checklist_steps_through_y_cable_shared_nets_and_advances() {
        let mut bench = Bench::default();
        bench.checklist.sync(&bench.cable.project);
        assert_eq!(bench.checklist.step, 0);
        // TRS insert cable wire 2 (Sleeve -> Send Sleeve) shares net with End C Sleeve
        let net = model::net_members(&bench.cable.project, bench.cable.project.wires[2].from);
        assert!(net.len() >= 3);
        bench.checklist.record_and_advance(model::CheckStatus::Pass);
        assert_eq!(bench.checklist.entries[0].status, model::CheckStatus::Pass);
        assert_eq!(bench.checklist.step, 1);
    }

    #[test]
    fn continuity_results_follow_the_cable_not_the_view() {
        let mut bench = Bench::default();
        let cable = &mut bench.cable.project;
        let state = &mut bench.checklist;
        assert_eq!(cable.wires.len(), 4);
        assert_eq!(cable.ends[1].connector_id, "ts");
        state.sync(cable);
        state.record_and_advance(model::CheckStatus::Pass);
        cable.ends[0].face = ViewFace::Mating;
        state.sync(cable);
        assert_eq!(state.entries[0].status, model::CheckStatus::Pass);
        cable.ends[0].gender = Gender::Receptacle;
        state.sync(cable);
        assert_eq!(state.entries[0].status, model::CheckStatus::Pending);
    }

    #[test]
    fn selecting_pin_on_de9_mirrors_correctly_between_faces() {
        let def = find_connector("de_9").unwrap();
        let prof = def.profile("rs232");
        let ctx = egui::Context::default();
        let mut mating_hits = Vec::new();
        let mut solder_hits = Vec::new();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let r1 = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 220.0));
            let r2 = egui::Rect::from_min_size(egui::pos2(330.0, 0.0), egui::vec2(320.0, 220.0));
            mating_hits = draw_connector(
                ui,
                r1,
                def,
                prof,
                &RenderOptions {
                    gender: Gender::Plug,
                    face: ViewFace::Mating,
                    selected_pin: Some(0),
                    ..Default::default()
                },
            );
            solder_hits = draw_connector(
                ui,
                r2,
                def,
                prof,
                &RenderOptions {
                    gender: Gender::Plug,
                    face: ViewFace::Solder,
                    selected_pin: Some(0),
                    ..Default::default()
                },
            );
        });
        out.textures_delta.clear();
        // Pin 1 on Male Mating Face is left of center; on Male Solder Side it is right of center.
        assert!(mating_hits[0].center.x < 160.0);
        assert!(solder_hits[0].center.x > 490.0);
    }
}
