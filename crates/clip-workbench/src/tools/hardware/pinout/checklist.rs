//! Step-by-step continuity verification checklist for custom and preset cables.

use super::catalog::find_connector;
use super::model::{CableProject, CheckEntry, CheckStatus, PinRef, ViewFace, net_members};
use crate::tools::view;
use egui::{Color32, RichText, ScrollArea, Sense, Ui, vec2};

#[derive(Default)]
pub(super) struct ChecklistState {
    pub entries: Vec<CheckEntry>,
    pub step: usize,
    snapshot: Option<CableProject>,
}

impl ChecklistState {
    pub fn sync(&mut self, cable: &CableProject) {
        if self.snapshot.as_ref().is_some_and(|old| {
            old.wires == cable.wires
                && old.ends.len() == cable.ends.len()
                && old.ends.iter().zip(&cable.ends).all(|(a, b)| {
                    a.connector_id == b.connector_id
                        && a.gender == b.gender
                        && a.profile_id == b.profile_id
                })
        }) {
            return;
        }
        self.snapshot = Some(cable.clone());
        self.entries = vec![CheckEntry::default(); cable.wires.len()];
        self.step = 0;
    }

    pub fn reset(&mut self) {
        for e in &mut self.entries {
            *e = CheckEntry::default();
        }
        self.step = 0;
    }

    pub fn advance(&mut self) {
        let n = self.entries.len();
        if n == 0 {
            return;
        }
        // Prefer jumping to the next Pending item, otherwise step sequentially.
        if let Some(next_pending) = ((self.step + 1)..n)
            .chain(0..self.step)
            .find(|&i| self.entries[i].status == CheckStatus::Pending)
        {
            self.step = next_pending;
        } else if self.step + 1 < n {
            self.step += 1;
        }
    }

    pub fn record_and_advance(&mut self, status: CheckStatus) {
        if let Some(entry) = self.entries.get_mut(self.step) {
            entry.status = status;
        }
        self.advance();
    }

    fn handle_shortcuts(&mut self, ui: &Ui) {
        // Keyboard shortcuts for rapid bench probing (only when no text box or popup has focus)
        if ui.input(|i| i.modifiers.is_none())
            && !ui.ctx().text_edit_focused()
            && !egui::Popup::is_any_open(ui.ctx())
        {
            let (pass, open, short, prev, next) = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::Space) || i.key_pressed(egui::Key::P),
                    i.key_pressed(egui::Key::F) || i.key_pressed(egui::Key::O),
                    i.key_pressed(egui::Key::S),
                    i.key_pressed(egui::Key::ArrowLeft),
                    i.key_pressed(egui::Key::ArrowRight),
                )
            });
            if pass {
                self.record_and_advance(CheckStatus::Pass);
            } else if open {
                self.record_and_advance(CheckStatus::Open);
            } else if short {
                self.record_and_advance(CheckStatus::Short);
            } else if prev && self.step > 0 {
                self.step -= 1;
            } else if next && self.step + 1 < self.entries.len() {
                self.step += 1;
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cable: &mut CableProject, go_cable: &mut bool) {
        self.sync(cable);

        if cable.wires.is_empty() {
            view::panel(ui, |ui| {
                ui.strong("No wires to test");
                ui.label("Add wires in Cable Builder first, then step through them here.");
                if ui.button("← Open Cable Builder").clicked() {
                    *go_cable = true;
                }
            });
            return;
        }

        let total = cable.wires.len();
        let passed = self
            .entries
            .iter()
            .filter(|e| e.status == CheckStatus::Pass)
            .count();
        let faults = self
            .entries
            .iter()
            .filter(|e| matches!(e.status, CheckStatus::Open | CheckStatus::Short))
            .count();
        let pending = total.saturating_sub(passed + faults);

        // Progress + quick probe-face switcher bar
        ui.horizontal_wrapped(|ui| {
            ui.strong(&cable.name);
            ui.add(
                egui::ProgressBar::new(passed as f32 / total.max(1) as f32)
                    .desired_width(140.0)
                    .text(format!("{passed}/{total} pass")),
            );
            if faults > 0 {
                ui.colored_label(ui.visuals().error_fg_color, format!("{faults} fault(s)"));
            } else if pending == 0 {
                ui.colored_label(Color32::from_rgb(56, 188, 98), "All wires verified ✓");
            }
            if ui.button("Reset checklist").clicked() {
                self.reset();
            }
            view::copy_action(ui, "Copy Test Report", true, || self.markdown_report(cable));
        });

        ui.horizontal_wrapped(|ui| {
            ui.weak("Probe face:");
            for (ei, end) in cable.ends.iter_mut().enumerate() {
                ui.push_id(("probe_face", ei), |ui| {
                    ui.label(format!("{}:", end.label));
                    ui.selectable_value(&mut end.face, ViewFace::Mating, "Mating");
                    ui.selectable_value(&mut end.face, ViewFace::Solder, "Solder");
                });
            }
        });

        self.handle_shortcuts(ui);
        let step = self.step;
        let wire = &cable.wires[step];
        let expected_net = net_members(cable, wire.from);

        ScrollArea::vertical()
            .id_salt("pinout_checklist_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());

                // Active step banner + controls
                view::panel(ui, |ui| {
                    let from_desc = describe_pin_verbose(cable, wire.from);
                    let to_desc = describe_pin_verbose(cable, wire.to);
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(format!("Step {} / {total}", self.step + 1));
                        let (swatch, _) = ui.allocate_exact_size(vec2(16.0, 14.0), Sense::hover());
                        ui.painter().rect_filled(swatch, 3.0, wire.color.rgb());
                        ui.strong(wire.color.label());
                        if !wire.label.is_empty() {
                            ui.weak(format!("· {}", wire.label));
                        }
                        if wire.shielded {
                            ui.weak("· Shielded");
                        }
                    });
                    ui.label(RichText::new(format!("{from_desc}  ⇄  {to_desc}")).strong());
                    if expected_net.len() > 2 {
                        let extra: Vec<String> = expected_net
                            .iter()
                            .filter(|&&pr| pr != wire.from && pr != wire.to)
                            .map(|&pr| cable.describe_pin(pr))
                            .collect();
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            format!(
                                "Shared net ({} pins beep together): also connected to {}",
                                expected_net.len(),
                                extra.join(", ")
                            ),
                        );
                    } else {
                        ui.weak("Verify continuity beep between highlighted pins, and no continuity to adjacent pins.");
                    }
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if view::primary(ui, "✓ Pass (Space)", true) {
                            self.record_and_advance(CheckStatus::Pass);
                        }
                        if ui.button("✗ Open (F)").clicked() {
                            self.record_and_advance(CheckStatus::Open);
                        }
                        if ui.button("! Short (S)").clicked() {
                            self.record_and_advance(CheckStatus::Short);
                        }
                        ui.separator();
                        if ui
                            .add_enabled(self.step > 0, egui::Button::new("← Prev"))
                            .clicked()
                        {
                            self.step -= 1;
                        }
                        if ui
                            .add_enabled(self.step + 1 < total, egui::Button::new("Next →"))
                            .clicked()
                        {
                            self.step += 1;
                        }
                        if let Some(entry) = self.entries.get_mut(self.step) {
                            ui.label("Note:");
                            ui.add(
                                egui::TextEdit::singleline(&mut entry.note)
                                    .hint_text("optional fault note…")
                                    .desired_width(150.0),
                            );
                        }
                    });
                });

                ui.add_space(6.0);
                super::connections::canvas(ui, cable, Some(step), None, Some(&expected_net));
                ui.add_space(8.0);

                // Clickable table of all steps
                egui::Grid::new("pinout_checklist_table")
                    .striped(true)
                    .spacing([10.0, 4.0])
                    .show(ui, |ui| {
                        ui.strong("#");
                        ui.strong("Status");
                        ui.strong("From");
                        ui.strong("To");
                        ui.strong("Color");
                        ui.strong("Note");
                        ui.end_row();
                        for (idx, (w, entry)) in cable.wires.iter().zip(&self.entries).enumerate() {
                            let active = self.step == idx;
                            if ui
                                .selectable_label(active, format!("{}", idx + 1))
                                .clicked()
                            {
                                self.step = idx;
                            }
                            let scol = status_color(ui, entry.status);
                            if ui
                                .selectable_label(
                                    active,
                                    RichText::new(entry.status.label()).color(scol),
                                )
                                .clicked()
                            {
                                self.step = idx;
                            }
                            if super::connections::wire_cells(ui, cable, w, active) {
                                self.step = idx;
                            }
                            ui.weak(if entry.note.is_empty() {
                                "—"
                            } else {
                                &entry.note
                            });
                            ui.end_row();
                        }
                    });
            });
    }

    fn markdown_report(&self, cable: &CableProject) -> String {
        let mut out = format!("# Continuity Test Report: {}\n\n", cable.name);
        out.push_str("| Step | Status | From | To | Color | Note |\n| :--- | :--- | :--- | :--- | :--- | :--- |\n");
        for (idx, (w, entry)) in cable.wires.iter().zip(&self.entries).enumerate() {
            out.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} |\n",
                idx + 1,
                entry.status.label(),
                cable.describe_pin(w.from),
                cable.describe_pin(w.to),
                w.color.label(),
                if entry.note.is_empty() {
                    "—"
                } else {
                    &entry.note
                }
            ));
        }
        out
    }
}

fn describe_pin_verbose(cable: &CableProject, pr: PinRef) -> String {
    let Some(end) = cable.ends.get(pr.end) else {
        return "?".into();
    };
    let Some(def) = find_connector(&end.connector_id) else {
        return end.label.clone();
    };
    let sig = &def.profile(&end.profile_id).signals[pr.pin];
    format!(
        "{} [{} · {}] Pin {} ({})",
        end.label,
        def.short_name,
        end.face.label(),
        def.pins[pr.pin].number,
        sig.name
    )
}

fn status_color(ui: &Ui, status: CheckStatus) -> Color32 {
    match status {
        CheckStatus::Pending => ui.visuals().weak_text_color(),
        CheckStatus::Pass => Color32::from_rgb(56, 188, 98),
        CheckStatus::Open | CheckStatus::Short => ui.visuals().error_fg_color,
    }
}
