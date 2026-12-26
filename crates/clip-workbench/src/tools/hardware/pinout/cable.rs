//! Interactive custom cable builder (2 or 3 ends), terminal wiring, DRC, undo/redo, and persistence.

use super::catalog::{cable_presets, connectors, find_connector};
use super::model::{
    ALL_WIRE_COLORS, CableEnd, CableProject, CableWire, Gender, PinRef, PinRole, ViewFace,
    WireColor, validate_cable,
};

use crate::tools::history::history;
use crate::tools::settings::{JsonFile, STORAGE, Writer};
use crate::tools::view;
use egui::{ScrollArea, Sense, Stroke, Ui, vec2};
use little_clip_core::config::get_user_config_path;
use little_clip_core::jobs::task::Task;
use serde::{Deserialize, Serialize};

use std::path::Path;

const STORAGE_FILE: &str = "pinout_cables.json";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct SavedCables {
    cables: Vec<CableProject>,
}

type Library = (JsonFile, Vec<CableProject>);

pub(super) struct CableState {
    pub project: CableProject,
    pub undo: egui::util::undoer::Undoer<CableProject>,
    pub selected_wire: Option<usize>,
    pub draft_from: Option<PinRef>,
    saved: Vec<CableProject>,
    file: Option<JsonFile>,
    load_job: Option<Task<Result<Library, String>>>,
    writer: Writer<Library>,
    pub storage_error: Option<String>,
}

impl Default for CableState {
    fn default() -> Self {
        Self {
            project: CableProject::default(),
            undo: egui::util::undoer::Undoer::default(),
            selected_wire: Some(0),
            draft_from: None,
            saved: Vec::new(),
            file: None,
            load_job: None,
            writer: Writer::default(),
            storage_error: None,
        }
    }
}

fn cables_path() -> Result<std::path::PathBuf, String> {
    Ok(get_user_config_path()
        .ok_or("No user configuration directory")?
        .with_file_name(STORAGE_FILE))
}

fn load_cables_at(path: &Path) -> Result<Library, String> {
    let (file, data) = JsonFile::read::<SavedCables>(path)?;
    if let Some(bad) = data.cables.iter().find(|c| !c.valid()) {
        return Err(format!(
            "Unknown connector, profile or missing contact in {}",
            bad.name
        ));
    }
    Ok((file, data.cables))
}

fn save_cables(mut file: JsonFile, cables: Vec<CableProject>) -> Result<Library, String> {
    let data = SavedCables { cables };
    file.write(&data)?;
    Ok((file, data.cables))
}

impl CableState {
    pub fn poll_save(&mut self, ctx: &egui::Context) -> bool {
        if let Some(job) = &self.load_job {
            if let Some(result) = job.poll() {
                self.load_job = None;
                match result {
                    Ok(Ok((file, cables))) => {
                        self.file = Some(file);
                        self.saved = cables;
                    }
                    Ok(Err(e)) => self.storage_error = Some(e),
                    Err(e) => self.storage_error = Some(e.to_string()),
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(30));
            }
        }
        if let Some((file, saved)) = self.writer.poll(ctx) {
            self.file = Some(file);
            self.saved = saved;
            self.storage_error = None;
        }
        if let Some(err) = self.writer.error.take() {
            self.storage_error = Some(err);
        }
        self.writer.busy()
    }

    fn ensure_loaded(&mut self, ctx: &egui::Context) {
        if self.file.is_none() && self.load_job.is_none() && self.storage_error.is_none() {
            self.load_job = Some(Task::start_unbounded(&STORAGE, move |_| {
                load_cables_at(&cables_path()?)
            }));
            ctx.request_repaint();
        }
    }

    // Keep the original revision through the write. Publish the new list
    // only when the existing settings writer confirms installation.
    fn save(&mut self, ctx: &egui::Context, delete: Option<usize>) {
        let Some(file) = self.file.clone() else {
            return;
        };
        if self.writer.busy() {
            return;
        }
        let mut next = self.saved.clone();
        if let Some(i) = delete {
            next.remove(i);
        } else if let Some(existing) = next.iter_mut().find(|c| c.name == self.project.name) {
            *existing = self.project.clone();
        } else {
            next.push(self.project.clone());
        }
        self.writer.start(ctx, move || save_cables(file, next));
    }

    pub fn start_with_connector(&mut self, connector_id: &str, profile_id: &str, gender: Gender) {
        let Some(def) = find_connector(connector_id) else {
            return;
        };
        let opposite = match gender {
            Gender::Plug => Gender::Receptacle,
            Gender::Receptacle => Gender::Plug,
        };
        self.project = CableProject {
            name: format!("Custom {} Cable", def.short_name),
            ends: vec![
                CableEnd {
                    label: "End A".into(),
                    connector_id: def.id.to_owned(),
                    profile_id: profile_id.to_owned(),
                    gender,
                    face: ViewFace::Solder,
                },
                CableEnd {
                    label: "End B".into(),
                    connector_id: def.id.to_owned(),
                    profile_id: profile_id.to_owned(),
                    gender: opposite,
                    face: ViewFace::Solder,
                },
            ],
            wires: Vec::new(),
        };
        self.auto_wire(false);
    }

    fn auto_wire(&mut self, by_signal: bool) {
        let [left, right, ..] = self.project.ends.as_slice() else {
            return;
        };
        let (Some(a), Some(b)) = (
            find_connector(&left.connector_id),
            find_connector(&right.connector_id),
        ) else {
            return;
        };
        let source = a.profile(&left.profile_id);
        let target = b.profile(&right.profile_id);
        self.draft_from = None;
        self.project
            .wires
            .retain(|w| w.from.end == 2 || w.to.end == 2 || w.from.end == w.to.end);
        let mut used = vec![false; b.pins.len()];
        for (i, pin) in a.pins.iter().enumerate() {
            let from = PinRef { end: 0, pin: i };
            if self.project.contact(from).is_none() {
                continue;
            }
            let signal = &source.signals[i];
            let matched = b.pins.iter().enumerate().position(|(j, other)| {
                if used[j] || self.project.contact(PinRef { end: 1, pin: j }).is_none() {
                    return false;
                }
                if by_signal {
                    // Keep polarity, voltage and suffixes. In particular, "Loop (+)"
                    // and "Loop (−)" must never collapse into the same signal.
                    let candidate = &target.signals[j];
                    signal.role != PinRole::NcKey
                        && candidate.role == signal.role
                        && !signal.name.is_empty()
                        && candidate
                            .name
                            .trim()
                            .eq_ignore_ascii_case(signal.name.trim())
                } else {
                    other.number == pin.number
                }
            });
            if let Some(j) = matched {
                used[j] = true;
                self.project.wires.push(CableWire {
                    from,
                    to: PinRef { end: 1, pin: j },
                    color: WireColor::from_hint(signal.wire_color, signal.role),
                    label: signal.name.to_owned(),
                    shielded: signal.role == PinRole::Shield,
                });
            }
        }
        self.selected_wire = self.project.wires.first().map(|_| 0);
    }

    fn toggle_y_branch(&mut self) {
        if self.project.ends.len() >= 3 {
            self.project.ends.truncate(2);
            self.project
                .wires
                .retain(|w| w.from.end < 2 && w.to.end < 2);
            self.draft_from = None;
            if self
                .selected_wire
                .is_some_and(|i| i >= self.project.wires.len())
            {
                self.selected_wire = None;
            }
        } else {
            let base = self.project.ends.last().cloned().unwrap_or(CableEnd {
                label: "End C".into(),
                connector_id: "trs".into(),
                profile_id: "balanced".into(),
                gender: Gender::Plug,
                face: ViewFace::Solder,
            });
            self.project.ends.push(CableEnd {
                label: "End C (Branch)".into(),
                ..base
            });
        }
    }

    fn prune_invalid_wires(&mut self) {
        let wires = std::mem::take(&mut self.project.wires);
        self.project.wires = wires
            .into_iter()
            .filter(|w| {
                self.project.contact(w.from).is_some() && self.project.contact(w.to).is_some()
            })
            .collect();
        self.draft_from = None;
        self.selected_wire = None;
    }

    fn project_controls(&mut self, ui: &mut Ui) {
        let presets = cable_presets();

        // Top toolbar
        ui.horizontal_wrapped(|ui| {
            ui.label("Cable:");
            ui.add(
                egui::TextEdit::singleline(&mut self.project.name)
                    .desired_width(210.0_f32.min((ui.available_width() * 0.35).max(110.0))),
            );
            if history(ui, &mut self.undo, &mut self.project) {
                self.draft_from = None;
                self.prune_invalid_wires();
            }

            egui::ComboBox::from_id_salt("pinout_cable_presets")
                .selected_text("Presets")
                .show_ui(ui, |ui| {
                    for preset in presets {
                        if ui
                            .selectable_label(self.project.name == preset.name, &preset.name)
                            .clicked()
                        {
                            self.project = preset.clone();
                            self.draft_from = None;
                            self.selected_wire = self.project.wires.first().map(|_| 0);
                        }
                    }
                });

            if !self.saved.is_empty() {
                let mut remove_idx = None;
                egui::ComboBox::from_id_salt("pinout_cable_saved")
                    .selected_text(format!("Saved ({})", self.saved.len()))
                    .show_ui(ui, |ui| {
                        for (idx, cable) in self.saved.iter().enumerate() {
                            ui.horizontal(|ui| {
                                if ui
                                    .selectable_label(self.project.name == cable.name, &cable.name)
                                    .clicked()
                                {
                                    self.project = cable.clone();
                                    self.draft_from = None;
                                    self.selected_wire = self.project.wires.first().map(|_| 0);
                                }
                                if ui
                                    .add_enabled(
                                        !self.writer.busy(),
                                        egui::Button::new("×").small(),
                                    )
                                    .on_hover_text("Delete saved cable")
                                    .clicked()
                                {
                                    remove_idx = Some(idx);
                                }
                            });
                        }
                    });
                if let Some(idx) = remove_idx {
                    self.save(ui.ctx(), Some(idx));
                }
            }

            if ui
                .add_enabled(
                    self.file.is_some()
                        && !self.writer.busy()
                        && !self.project.name.trim().is_empty(),
                    egui::Button::new(if self.writer.busy() {
                        "Saving…"
                    } else {
                        "Save"
                    }),
                )
                .on_hover_text("Save cable to pinout_cables.json")
                .clicked()
            {
                self.save(ui.ctx(), None);
            }
        });
    }

    pub fn show(&mut self, ui: &mut Ui, go_checklist: &mut bool) {
        self.ensure_loaded(ui.ctx());
        self.poll_save(ui.ctx());
        self.project_controls(ui);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Auto-wire 1:1")
                .on_hover_text("Connect matching pin numbers (1↔1, 2↔2, …) between End A & End B")
                .clicked()
            {
                self.auto_wire(false);
            }
            if ui
                .button("Match signals")
                .on_hover_text("Connect exact signal names and roles between A and B")
                .clicked()
            {
                self.auto_wire(true);
            }
            let has_y = self.project.ends.len() >= 3;
            if ui
                .button(if has_y {
                    "Remove Y-branch"
                } else {
                    "+ Add Y-branch"
                })
                .on_hover_text(
                    "Toggle optional 3rd connector (for TRS insert Y-cables & breakouts)",
                )
                .clicked()
            {
                self.toggle_y_branch();
            }
            if ui
                .add_enabled(
                    !self.project.wires.is_empty(),
                    egui::Button::new("Clear wires"),
                )
                .clicked()
            {
                self.project.wires.clear();
                self.selected_wire = None;
                self.draft_from = None;
            }
            view::copy_action(ui, "Copy Wiring List", true, || self.wiring_markdown());
            if view::primary(
                ui,
                "Step Continuity Checklist →",
                !self.project.wires.is_empty(),
            ) {
                *go_checklist = true;
            }
        });

        if let Some(err) = &self.storage_error {
            ui.colored_label(ui.visuals().error_fg_color, format!("Storage: {err}"));
            if ui.button("Reload saved cables").clicked() {
                self.file = None;
                self.storage_error = None;
                self.saved.clear();
            }
        }

        // Delete key removes selected wire when no text field is active
        if !ui.ctx().text_edit_focused()
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace))
            && let Some(idx) = self.selected_wire
            && idx < self.project.wires.len()
        {
            self.project.wires.remove(idx);
            self.selected_wire = if self.project.wires.is_empty() {
                None
            } else {
                Some(idx.min(self.project.wires.len() - 1))
            };
        }

        // Cancel active wire draft on Escape / Secondary click
        if self.draft_from.is_some()
            && ui.input(|i| i.key_pressed(egui::Key::Escape) || i.pointer.secondary_clicked())
        {
            self.draft_from = None;
        }

        // DRC banner
        let warnings = validate_cable(&self.project);
        if !warnings.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for w in &warnings {
                    let col = if w.is_error {
                        ui.visuals().error_fg_color
                    } else {
                        ui.visuals().warn_fg_color
                    };
                    let tag = if w.is_error { "⚠ DRC:" } else { "Note:" };
                    ui.colored_label(col, format!("{tag} {}", w.message));
                }
            });
        }

        ScrollArea::vertical()
            .id_salt("pinout_cable_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                self.show_end_pickers(ui);
                ui.add_space(4.0);
                self.show_canvas(ui);
                ui.add_space(6.0);
                self.show_wire_editor_and_list(ui);
            });
    }

    fn show_end_pickers(&mut self, ui: &mut Ui) {
        let all = connectors();
        let n_ends = self.project.ends.len();
        let mut changed_conn = false;

        ui.columns(n_ends.max(1), |cols| {
            for (ei, end) in self.project.ends.iter_mut().enumerate() {
                let ui = &mut cols[ei];
                let Some(def) = find_connector(&end.connector_id) else {
                    continue;
                };
                let prof = def.profile(&end.profile_id);
                view::panel(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(["A", "B", "C"][ei]);
                        ui.add(
                            egui::TextEdit::singleline(&mut end.label)
                                .desired_width((ui.available_width() - 123.).clamp(65., 184.)),
                        );
                        egui::ComboBox::from_id_salt(("end_conn", ei))
                            .selected_text(def.short_name)
                            .show_ui(ui, |ui| {
                                for c in all {
                                    if ui
                                        .selectable_label(end.connector_id == c.id, c.name)
                                        .clicked()
                                    {
                                        end.connector_id = c.id.to_owned();
                                        end.profile_id = c.profiles[0].id.to_owned();
                                        end.gender = c.canonical_gender;
                                        changed_conn = true;
                                    }
                                }
                            });
                    });
                    ui.horizontal_wrapped(|ui| {
                        if def.profiles.len() > 1 {
                            egui::ComboBox::from_id_salt(("end_prof", ei))
                                .selected_text(prof.name)
                                .show_ui(ui, |ui| {
                                    for p in def.profiles {
                                        ui.selectable_value(
                                            &mut end.profile_id,
                                            p.id.to_owned(),
                                            p.name,
                                        );
                                    }
                                });
                        }
                        if n_ends == 3 && def.profiles.len() > 1 {
                            ui.end_row();
                        }
                        let (plug, socket) = match def.gender_labels {
                            super::model::GenderLabels::HEADER => ("Cable", "Header"),
                            super::model::GenderLabels::CARD => ("Card", "Slot"),
                            _ => ("Plug", "Socket"),
                        };
                        ui.selectable_value(&mut end.gender, Gender::Plug, plug);
                        ui.selectable_value(&mut end.gender, Gender::Receptacle, socket);
                        ui.selectable_value(&mut end.face, ViewFace::Mating, "Mating");
                        ui.selectable_value(&mut end.face, ViewFace::Solder, "Solder");
                    });
                });
            }
        });
        if changed_conn {
            self.prune_invalid_wires();
        }
    }

    fn show_canvas(&mut self, ui: &mut Ui) {
        if let Some(pin) = self.draft_from {
            ui.label(format!(
                "From {} · Choose a destination or right-click to cancel",
                self.project.describe_pin(pin)
            ));
        } else {
            ui.weak("Click two pins to connect them. Hover a wire to trace its contacts or click to edit.");
        }
        let input = super::connections::canvas(
            ui,
            &self.project,
            self.selected_wire,
            self.draft_from,
            None,
        );
        if let Some(i) = input.clicked {
            self.selected_wire = Some(i);
            self.draft_from = None;
        }
        if input.start.is_some() {
            self.draft_from = input.start;
        }
        if input.pressed || input.released {
            match (self.draft_from.take(), input.pin) {
                (Some(from), Some(to)) if from != to => self.add_wire(from, to),
                (None, pin) if input.pressed => self.draft_from = pin,
                _ => {}
            }
        }
    }

    fn add_wire(&mut self, from: PinRef, to: PinRef) {
        if let Some(index) = self
            .project
            .wires
            .iter()
            .position(|w| w.normalized_pair() == (from.min(to), from.max(to)))
        {
            self.selected_wire = Some(index);
            return;
        }
        let mut color = WireColor::Cyan;
        let mut label = String::new();
        let mut shielded = false;
        if let Some(end) = self.project.ends.get(from.end)
            && let Some(def) = find_connector(&end.connector_id)
        {
            let sig = &def.profile(&end.profile_id).signals[from.pin];
            color = WireColor::from_hint(sig.wire_color, sig.role);
            label = sig.name.to_owned();
            shielded = matches!(sig.role, PinRole::Shield);
        }
        self.project.wires.push(CableWire {
            from,
            to,
            color,
            label,
            shielded,
        });
        self.selected_wire = Some(self.project.wires.len() - 1);
    }

    fn show_wire_editor_and_list(&mut self, ui: &mut Ui) {
        if let Some(wi) = self.selected_wire
            && wi < self.project.wires.len()
        {
            let mut remove = false;
            view::panel(ui, |ui| {
                let w = &mut self.project.wires[wi];
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("Wire #{}", wi + 1));
                    ui.label("Label:");
                    ui.add(egui::TextEdit::singleline(&mut w.label).desired_width(150.0));
                    ui.checkbox(&mut w.shielded, "Shielded");
                    if ui.button("Remove wire").clicked() {
                        remove = true;
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Color:");
                    for &c in ALL_WIRE_COLORS {
                        let (r, resp) = ui.allocate_exact_size(vec2(18.0, 16.0), Sense::click());
                        ui.painter().rect(
                            r,
                            3.0,
                            c.rgb(),
                            Stroke::new(
                                if w.color == c { 2.0 } else { 1.0 },
                                if w.color == c {
                                    ui.visuals().selection.stroke.color
                                } else {
                                    ui.visuals().weak_text_color()
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        if resp.on_hover_text(c.label()).clicked() {
                            w.color = c;
                        }
                    }
                });
            });
            if remove {
                self.project.wires.remove(wi);
                self.selected_wire = if self.project.wires.is_empty() {
                    None
                } else {
                    Some(wi.min(self.project.wires.len() - 1))
                };
            }
            ui.add_space(4.0);
        }

        if self.project.wires.is_empty() {
            ui.weak("No wires defined yet.");
            return;
        }

        egui::Grid::new("pinout_wire_list")
            .striped(true)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                ui.strong("#");
                ui.strong("From");
                ui.strong("To");
                ui.strong("Color");
                ui.strong("Signal / Note");
                ui.end_row();
                for (idx, w) in self.project.wires.iter().enumerate() {
                    let sel = self.selected_wire == Some(idx);
                    if ui.selectable_label(sel, format!("{}", idx + 1)).clicked() {
                        self.selected_wire = Some(idx);
                    }
                    if super::connections::wire_cells(ui, &self.project, w, sel) {
                        self.selected_wire = Some(idx);
                    }
                    ui.label(if w.shielded {
                        format!("{} (shielded)", w.label)
                    } else {
                        w.label.clone()
                    });
                    ui.end_row();
                }
            });
    }

    fn wiring_markdown(&self) -> String {
        let mut out = format!("# {}\n\n", self.project.name);
        for (i, end) in self.project.ends.iter().enumerate() {
            let cname =
                find_connector(&end.connector_id).map_or(end.connector_id.as_str(), |d| d.name);
            out.push_str(&format!(
                "- End {}: **{}** — {} ({:?}, {:?})\n",
                i + 1,
                end.label,
                cname,
                end.gender,
                end.face
            ));
        }
        out.push_str("\n| # | From | To | Color | Shield | Label |\n| :--- | :--- | :--- | :--- | :--- | :--- |\n");
        for (i, w) in self.project.wires.iter().enumerate() {
            out.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} |\n",
                i + 1,
                self.project.describe_pin(w.from),
                self.project.describe_pin(w.to),
                w.color.label(),
                if w.shielded { "Yes" } else { "No" },
                w.label
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cable_library_preserves_concurrent_edits_and_rejects_invalid_contacts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cables.json");
        let (file, _) = load_cables_at(&path).unwrap();
        let presets = cable_presets();
        let (file, saved) = save_cables(file, presets[..2].to_vec()).unwrap();
        assert_eq!(load_cables_at(&path).unwrap().1, saved);
        std::fs::write(&path, b"invalid").unwrap();
        assert!(load_cables_at(&path).is_err());
        assert!(save_cables(file, saved.clone()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"invalid");
        let mut bad = SavedCables { cables: saved };
        bad.cables[0].wires[0].to.pin = usize::MAX;
        std::fs::write(&path, serde_json::to_vec(&bad).unwrap()).unwrap();
        assert!(load_cables_at(&path).is_err());
    }

    #[test]
    fn automatic_wiring_uses_contact_names_and_skips_keys() {
        let mut state = CableState::default();
        state.start_with_connector("din_5_180", "midi", Gender::Plug);
        state.project.ends[1].connector_id = "de_9".into();
        state.auto_wire(false);
        assert_eq!(state.project.wires.len(), 5);
        for wire in &state.project.wires {
            assert_eq!(
                state.project.contact(wire.from).unwrap().number,
                state.project.contact(wire.to).unwrap().number
            );
        }
        state.start_with_connector("ide_40", "pata40", Gender::Plug);
        assert_eq!(state.project.wires.len(), 39);
        assert!(
            state
                .project
                .wires
                .iter()
                .all(|w| state.project.contact(w.to).unwrap().number != "20")
        );
    }

    #[test]
    fn matching_signals_connects_all_de9_contacts() {
        let mut st = CableState::default();
        st.start_with_connector("de_9", "rs232", Gender::Plug);
        assert_eq!(st.project.wires.len(), 9);
        st.project.wires.clear();
        st.auto_wire(true);
        assert_eq!(st.project.wires.len(), 9);
    }

    #[test]
    fn undo_redo_reverts_wire_edits_cleanly() {
        let mut st = CableState::default();
        let initial = st.project.clone();
        st.undo.feed_state(0.0, &st.project);
        st.undo.add_undo(&st.project);
        st.project.wires.pop();
        st.undo.feed_state(2.0, &st.project);
        st.undo.add_undo(&st.project);
        let prev = st.undo.undo(&st.project).unwrap().clone();
        assert_eq!(prev, initial);
    }
}
