//! Step-by-step continuity verification checklist for custom and preset cables.

use super::catalog::find_connector;
use super::model::{
    CableProject, CableWire, CheckEntry, CheckStatus, PinRef, ViewFace, net_members,
};
use super::render::{RenderOptions, draw_connector};
use crate::tools::view;
use egui::{
    Color32, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Ui, epaint::CubicBezierShape, pos2,
    vec2,
};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct ChecklistState {
    pub entries: Vec<CheckEntry>,
    pub step: usize,
    snapshot_wires: Vec<CableWire>,
}

impl ChecklistState {
    pub fn sync(&mut self, wires: &[CableWire]) {
        if self.snapshot_wires != wires {
            let mut next = vec![CheckEntry::default(); wires.len()];
            for (i, w) in wires.iter().enumerate() {
                if let Some(old_idx) = self.snapshot_wires.iter().position(|ow| ow == w)
                    && let Some(old_entry) = self.entries.get(old_idx)
                {
                    next[i] = old_entry.clone();
                }
            }
            self.entries = next;
            self.snapshot_wires = wires.to_vec();
            if self.step >= wires.len() {
                self.step = 0;
            }
        }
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

    pub fn show(&mut self, ui: &mut Ui, cable: &mut CableProject, go_cable: &mut bool) {
        self.sync(&cable.wires);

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
            let report = self.markdown_report(cable);
            view::copy(ui, "Copy Test Report", &report);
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

        // Keyboard shortcuts for rapid bench probing (only when no text box or popup has focus)
        if !ui.ctx().text_edit_focused() && !egui::Popup::is_any_open(ui.ctx()) {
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
            } else if next && self.step + 1 < total {
                self.step += 1;
            }
        }

        let wire = &cable.wires[self.step];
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
                            .map(|&pr| describe_pin_short(cable, pr))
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
                self.show_probe_canvas(ui, cable, wire, &expected_net);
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
                            if ui
                                .selectable_label(active, describe_pin_short(cable, w.from))
                                .clicked()
                            {
                                self.step = idx;
                            }
                            if ui
                                .selectable_label(active, describe_pin_short(cable, w.to))
                                .clicked()
                            {
                                self.step = idx;
                            }
                            ui.horizontal(|ui| {
                                let (r, _) =
                                    ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                                ui.painter().rect_filled(r, 2.0, w.color.rgb());
                                ui.label(w.color.label());
                            });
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

    fn show_probe_canvas(
        &self,
        ui: &mut Ui,
        cable: &CableProject,
        active_wire: &CableWire,
        expected_net: &[PinRef],
    ) {
        let total_w = ui.available_width().max(320.0);
        let has_c = cable.ends.len() >= 3;
        let canvas_h = if has_c { 340.0 } else { 250.0 };
        let (canvas_rect, _) = ui.allocate_exact_size(vec2(total_w, canvas_h), Sense::hover());

        let end_w = (total_w * 0.37).max(120.0);
        let rect_a = Rect::from_min_max(
            canvas_rect.min,
            pos2(canvas_rect.left() + end_w, canvas_rect.bottom()),
        );
        let mut rects = vec![rect_a];
        if has_c {
            let half_h = (canvas_h - 10.0) * 0.5;
            rects.push(Rect::from_min_max(
                pos2(canvas_rect.right() - end_w, canvas_rect.top()),
                pos2(canvas_rect.right(), canvas_rect.top() + half_h),
            ));
            rects.push(Rect::from_min_max(
                pos2(
                    canvas_rect.right() - end_w,
                    canvas_rect.top() + half_h + 10.0,
                ),
                canvas_rect.max,
            ));
        } else {
            rects.push(Rect::from_min_max(
                pos2(canvas_rect.right() - end_w, canvas_rect.top()),
                canvas_rect.max,
            ));
        }

        let accent = ui.visuals().selection.stroke.color;
        let amber = ui.visuals().warn_fg_color;
        let mut pin_positions: HashMap<PinRef, Pos2> = HashMap::new();

        for (ei, (end, &r)) in cable.ends.iter().zip(&rects).enumerate() {
            let Some(def) = find_connector(&end.connector_id) else {
                continue;
            };
            let prof = def.profile(&end.profile_id);
            let mut highlights = Vec::new();
            for &pr in expected_net {
                if pr.end == ei && pr != active_wire.from && pr != active_wire.to {
                    highlights.push((pr.pin, amber));
                }
            }
            if active_wire.from.end == ei {
                highlights.push((active_wire.from.pin, accent));
            }
            if active_wire.to.end == ei {
                highlights.push((active_wire.to.pin, accent));
            }

            let hits = draw_connector(
                ui,
                r,
                def,
                prof,
                &RenderOptions {
                    gender: end.gender,
                    face: end.face,
                    selected_pin: (active_wire.from.end == ei)
                        .then_some(active_wire.from.pin)
                        .or_else(|| (active_wire.to.end == ei).then_some(active_wire.to.pin)),
                    hovered_pin: None,
                    highlighted_pins: highlights,
                    dim_unhighlighted: true,
                    show_pin_labels: true,
                    emphasized_border: active_wire.from.end == ei || active_wire.to.end == ei,
                    title: Some(end.label.clone()),
                },
            );
            for h in hits {
                pin_positions.insert(
                    PinRef {
                        end: ei,
                        pin: h.pin,
                    },
                    h.center,
                );
            }
        }

        if let (Some(&a), Some(&b)) = (
            pin_positions.get(&active_wire.from),
            pin_positions.get(&active_wire.to),
        ) {
            let painter = ui.painter_at(canvas_rect);
            let pts = if active_wire.from.end == active_wire.to.end {
                let dir = if active_wire.from.end == 0 { 1.0 } else { -1.0 };
                [a, a + vec2(dir * 42.0, 0.0), b + vec2(dir * 42.0, 0.0), b]
            } else {
                let dx = ((b.x - a.x).abs() * 0.48).max(40.0);
                let dir = if a.x <= b.x { 1.0 } else { -1.0 };
                [a, pos2(a.x + dir * dx, a.y), pos2(b.x - dir * dx, b.y), b]
            };
            painter.add(CubicBezierShape::from_points_stroke(
                pts,
                false,
                Color32::TRANSPARENT,
                Stroke::new(3.5, active_wire.color.rgb()),
            ));
        }
    }

    fn markdown_report(&self, cable: &CableProject) -> String {
        let mut out = format!("# Continuity Test Report: {}\n\n", cable.name);
        out.push_str("| Step | Status | From | To | Color | Note |\n| :--- | :--- | :--- | :--- | :--- | :--- |\n");
        for (idx, (w, entry)) in cable.wires.iter().zip(&self.entries).enumerate() {
            out.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} |\n",
                idx + 1,
                entry.status.label(),
                describe_pin_short(cable, w.from),
                describe_pin_short(cable, w.to),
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

fn describe_pin_short(cable: &CableProject, pr: PinRef) -> String {
    let Some(end) = cable.ends.get(pr.end) else {
        return "?".into();
    };
    let Some(def) = find_connector(&end.connector_id) else {
        return end.label.clone();
    };
    let sig = &def.profile(&end.profile_id).signals[pr.pin];
    format!(
        "{} Pin {} ({})",
        end.label, def.pins[pr.pin].number, sig.name
    )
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
