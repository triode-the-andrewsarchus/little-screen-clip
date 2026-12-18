//! Interactive custom cable builder (2 or 3 ends), Bezier wire routing, DRC, undo/redo, and persistence.

use super::catalog::{cable_presets, connectors, find_connector};
use super::model::{
    ALL_WIRE_COLORS, CableEnd, CableProject, CableWire, Gender, PinRef, ViewFace, WireColor,
    validate_cable,
};
use super::render::{RenderOptions, draw_connector};
use crate::tools::history::history;
use crate::tools::settings::{JsonFile, STORAGE, Writer};
use crate::tools::view;
use egui::{
    Color32, Pos2, Rect, ScrollArea, Sense, Stroke, Ui, epaint::CubicBezierShape, pos2, vec2,
};
use little_clip_core::config::get_user_config_path;
use little_clip_core::jobs::task::Task;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

const STORAGE_FILE: &str = "pinout_cables.json";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct SavedCables {
    cables: Vec<CableProject>,
}

pub(super) struct CableState {
    pub project: CableProject,
    pub undo: egui::util::undoer::Undoer<CableProject>,
    pub selected_wire: Option<usize>,
    pub hovered_wire: Option<usize>,
    pub draft_from: Option<PinRef>,
    saved: Vec<CableProject>,
    init_started: bool,
    load_job: Option<Task<Result<Vec<CableProject>, String>>>,
    writer: Writer<Vec<CableProject>>,
    pub storage_error: Option<String>,
}

impl Default for CableState {
    fn default() -> Self {
        Self {
            project: CableProject::default(),
            undo: egui::util::undoer::Undoer::default(),
            selected_wire: Some(0),
            hovered_wire: None,
            draft_from: None,
            saved: Vec::new(),
            init_started: false,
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

fn load_cables_at(path: &Path) -> Result<Vec<CableProject>, String> {
    let (_file, data) = JsonFile::read::<SavedCables>(path)?;
    Ok(data.cables)
}

fn save_cables_at(path: &Path, cables: &[CableProject]) -> Result<Vec<CableProject>, String> {
    let (mut file, _bytes) = JsonFile::snapshot(path)?;
    file.write(&SavedCables {
        cables: cables.to_vec(),
    })?;
    Ok(cables.to_vec())
}

impl CableState {
    pub fn poll_save(&mut self, ctx: &egui::Context) -> bool {
        if let Some(job) = &self.load_job
            && let Some(res) = job.poll()
        {
            self.load_job = None;
            match res {
                Ok(Ok(cables)) => self.saved = cables,
                Ok(Err(e)) => self.storage_error = Some(e),
                Err(e) => self.storage_error = Some(e.to_string()),
            }
        }
        if let Some(saved) = self.writer.poll(ctx) {
            self.saved = saved;
            self.storage_error = None;
        }
        if let Some(err) = self.writer.error.take() {
            self.storage_error = Some(err);
        }
        self.writer.busy()
    }

    fn ensure_loaded(&mut self, ctx: &egui::Context) {
        if self.init_started {
            return;
        }
        self.init_started = true;
        if let Ok(path) = cables_path() {
            let ctx_wake = ctx.clone();
            self.load_job = Some(Task::start_unbounded(&STORAGE, move |_| {
                let res = load_cables_at(&path);
                ctx_wake.request_repaint();
                res
            }));
        }
    }

    pub fn save_current(&mut self, ctx: &egui::Context) {
        let mut next = self.saved.clone();
        if let Some(existing) = next.iter_mut().find(|c| c.name == self.project.name) {
            *existing = self.project.clone();
        } else {
            next.push(self.project.clone());
        }
        self.saved = next.clone();
        match cables_path() {
            Ok(path) => {
                self.writer.start(ctx, move || save_cables_at(&path, &next));
            }
            Err(e) => self.storage_error = Some(e),
        }
    }

    pub fn delete_saved(&mut self, ctx: &egui::Context, idx: usize) {
        if idx >= self.saved.len() {
            return;
        }
        let mut next = self.saved.clone();
        next.remove(idx);
        self.saved = next.clone();
        match cables_path() {
            Ok(path) => {
                self.writer.start(ctx, move || save_cables_at(&path, &next));
            }
            Err(e) => self.storage_error = Some(e),
        }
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
        self.auto_wire_one_to_one();
        self.draft_from = None;
        self.selected_wire = self.project.wires.first().map(|_| 0);
    }

    pub fn auto_wire_one_to_one(&mut self) {
        if self.project.ends.len() < 2 {
            return;
        }
        let (Some(def_a), Some(def_b)) = (
            find_connector(&self.project.ends[0].connector_id),
            find_connector(&self.project.ends[1].connector_id),
        ) else {
            return;
        };
        let prof_a = def_a.profile(&self.project.ends[0].profile_id);
        let n = def_a.pins.len().min(def_b.pins.len());
        self.project.wires.clear();
        for i in 0..n {
            let sig = &prof_a.signals[i];
            self.project.wires.push(CableWire {
                from: PinRef { end: 0, pin: i },
                to: PinRef { end: 1, pin: i },
                color: WireColor::from_hint(sig.wire_color, sig.role),
                label: format!("{} ({})", def_a.pins[i].number, sig.name),
                shielded: matches!(sig.role, super::model::PinRole::Shield),
            });
        }
        self.selected_wire = self.project.wires.first().map(|_| 0);
    }

    pub fn auto_wire_match_signals(&mut self) {
        if self.project.ends.len() < 2 {
            return;
        }
        let (Some(def_a), Some(def_b)) = (
            find_connector(&self.project.ends[0].connector_id),
            find_connector(&self.project.ends[1].connector_id),
        ) else {
            return;
        };
        let prof_a = def_a.profile(&self.project.ends[0].profile_id);
        let prof_b = def_b.profile(&self.project.ends[1].profile_id);
        let norm = |s: &str| {
            s.split(['(', '/'])
                .next()
                .unwrap_or(s)
                .trim()
                .to_ascii_uppercase()
        };
        self.project.wires.clear();
        let mut used_b = vec![false; def_b.pins.len()];
        for (ia, sig_a) in prof_a.signals.iter().enumerate() {
            let na = norm(sig_a.name);
            if na.is_empty() || na == "NC" || na.starts_with("KEY") || na.starts_with("RSV") {
                continue;
            }
            if let Some(ib) = prof_b
                .signals
                .iter()
                .enumerate()
                .position(|(ib, sig_b)| !used_b[ib] && norm(sig_b.name) == na)
            {
                used_b[ib] = true;
                self.project.wires.push(CableWire {
                    from: PinRef { end: 0, pin: ia },
                    to: PinRef { end: 1, pin: ib },
                    color: WireColor::from_hint(sig_a.wire_color, sig_a.role),
                    label: sig_a.name.to_owned(),
                    shielded: matches!(sig_a.role, super::model::PinRole::Shield),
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
        self.project.wires.retain(|w| {
            let ok = |pr: PinRef| {
                self.project
                    .ends
                    .get(pr.end)
                    .and_then(|e| find_connector(&e.connector_id))
                    .is_some_and(|d| pr.pin < d.pins.len())
            };
            ok(w.from) && ok(w.to) && w.from != w.to
        });
        if self
            .selected_wire
            .is_some_and(|i| i >= self.project.wires.len())
        {
            self.selected_wire = None;
        }
        if let Some(d) = self.draft_from {
            let valid = self
                .project
                .ends
                .get(d.end)
                .and_then(|e| find_connector(&e.connector_id))
                .is_some_and(|def| d.pin < def.pins.len());
            if !valid {
                self.draft_from = None;
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, go_checklist: &mut bool) {
        self.ensure_loaded(ui.ctx());
        self.poll_save(ui.ctx());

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
                    for preset in &presets {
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
                                    .small_button("×")
                                    .on_hover_text("Delete saved cable")
                                    .clicked()
                                {
                                    remove_idx = Some(idx);
                                }
                            });
                        }
                    });
                if let Some(idx) = remove_idx {
                    self.delete_saved(ui.ctx(), idx);
                }
            }

            if ui
                .button(if self.writer.busy() {
                    "Saving…"
                } else {
                    "Save"
                })
                .on_hover_text("Save cable to pinout_cables.json")
                .clicked()
            {
                self.save_current(ui.ctx());
            }
        });

        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Auto-wire 1:1")
                .on_hover_text("Connect matching pin numbers (1↔1, 2↔2, …) between End A & End B")
                .clicked()
            {
                self.auto_wire_one_to_one();
            }
            if ui
                .button("Match signals")
                .on_hover_text("Connect matching signal names between End A & End B")
                .clicked()
            {
                self.auto_wire_match_signals();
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
            let wiring_md = self.wiring_markdown();
            view::copy(ui, "Copy Wiring List", &wiring_md);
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
                egui::Frame::group(ui.style())
                    .inner_margin(6)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut end.label).desired_width(110.0));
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
                            ui.selectable_value(&mut end.gender, Gender::Plug, "Plug");
                            ui.selectable_value(&mut end.gender, Gender::Receptacle, "Socket");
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
        let total_w = ui.available_width().max(320.0);
        let has_c = self.project.ends.len() >= 3;
        let canvas_h = if has_c { 370.0 } else { 296.0 };

        if let Some(draft) = self.draft_from {
            ui.horizontal_wrapped(|ui| {
                if let Some(end) = self.project.ends.get(draft.end)
                    && let Some(def) = find_connector(&end.connector_id)
                {
                    ui.colored_label(
                        ui.visuals().selection.stroke.color,
                        format!(
                            "Wiring from {} pin {} — click destination pin (Esc or right-click to cancel)",
                            end.label, def.pins[draft.pin].number
                        ),
                    );
                }
                if ui.small_button("Cancel wire").clicked() {
                    self.draft_from = None;
                }
            });
        } else {
            ui.weak("Click any pin on End A / B / C, then click another pin to route a wire. Click a wire to select & color it.");
        }

        let (canvas_rect, canvas_resp) =
            ui.allocate_exact_size(vec2(total_w, canvas_h), Sense::click_and_drag());

        let end_w = (total_w * 0.34).max(115.0);
        let rect_a = Rect::from_min_max(
            canvas_rect.min,
            pos2(canvas_rect.left() + end_w, canvas_rect.bottom()),
        );
        let rect_b;
        let mut rect_c = None;
        if has_c {
            let half_h = (canvas_h - 10.0) * 0.5;
            rect_b = Rect::from_min_max(
                pos2(canvas_rect.right() - end_w, canvas_rect.top()),
                pos2(canvas_rect.right(), canvas_rect.top() + half_h),
            );
            rect_c = Some(Rect::from_min_max(
                pos2(
                    canvas_rect.right() - end_w,
                    canvas_rect.top() + half_h + 10.0,
                ),
                canvas_rect.max,
            ));
        } else {
            rect_b = Rect::from_min_max(
                pos2(canvas_rect.right() - end_w, canvas_rect.top()),
                canvas_rect.max,
            );
        }

        let end_rects: Vec<Rect> = if let Some(rc) = rect_c {
            vec![rect_a, rect_b, rc]
        } else {
            vec![rect_a, rect_b]
        };

        // Collect pin highlights per end from selected/hovered wire and draft pin
        let mut highlights: Vec<Vec<(usize, Color32)>> = vec![Vec::new(); self.project.ends.len()];
        let accent = ui.visuals().selection.stroke.color;
        if let Some(d) = self.draft_from
            && d.end < highlights.len()
        {
            highlights[d.end].push((d.pin, accent));
        }
        if let Some(wi) = self.selected_wire
            && let Some(w) = self.project.wires.get(wi)
        {
            let c = w.color.rgb();
            if w.from.end < highlights.len() {
                highlights[w.from.end].push((w.from.pin, c));
            }
            if w.to.end < highlights.len() {
                highlights[w.to.end].push((w.to.pin, c));
            }
        }

        let mut pin_positions: HashMap<PinRef, Pos2> = HashMap::new();
        let mut all_hits: Vec<(PinRef, Pos2, f32)> = Vec::new();
        for (ei, (end, &r)) in self.project.ends.iter().zip(&end_rects).enumerate() {
            let Some(def) = find_connector(&end.connector_id) else {
                continue;
            };
            let prof = def.profile(&end.profile_id);
            let hits = draw_connector(
                ui,
                r,
                def,
                prof,
                &RenderOptions {
                    gender: end.gender,
                    face: end.face,
                    selected_pin: self.draft_from.filter(|d| d.end == ei).map(|d| d.pin),
                    hovered_pin: None,
                    highlighted_pins: highlights[ei].clone(),
                    dim_unhighlighted: false,
                    show_pin_labels: true,
                    emphasized_border: false,
                    title: Some(end.label.clone()),
                },
            );
            for h in hits {
                let pr = PinRef {
                    end: ei,
                    pin: h.pin,
                };
                pin_positions.insert(pr, h.center);
                all_hits.push((pr, h.center, h.hit_radius));
            }
        }

        let painter = ui.painter_at(canvas_rect);
        let pointer = canvas_resp
            .hover_pos()
            .or_else(|| canvas_resp.interact_pointer_pos());
        let hovered_pin = pointer.and_then(|pt| {
            all_hits
                .iter()
                .filter(|(_, c, r)| c.distance(pt) <= *r)
                .min_by(|a, b| a.1.distance(pt).total_cmp(&b.1.distance(pt)))
                .map(|(pr, _, _)| *pr)
        });

        // Bezier helper
        let bezier_pts =
            |a: Pos2, b: Pos2, from_end: usize, to_end: usize, idx: usize| -> [Pos2; 4] {
                if from_end == to_end {
                    // Same-connector jumper loops cleanly toward the center channel!
                    let dir = if from_end == 0 { 1.0 } else { -1.0 };
                    let bow = 36.0 + (idx % 4) as f32 * 10.0;
                    [a, a + vec2(dir * bow, 0.0), b + vec2(dir * bow, 0.0), b]
                } else {
                    let dx = ((b.x - a.x).abs() * 0.48).max(40.0);
                    let dir_a = if a.x <= b.x { 1.0 } else { -1.0 };
                    let offset = ((idx as f32 % 5.0) - 2.0) * 4.0;
                    [
                        a,
                        pos2(a.x + dir_a * dx, a.y + offset),
                        pos2(b.x - dir_a * dx, b.y + offset),
                        b,
                    ]
                }
            };

        // Detect wire hover when cursor isn't over a pin
        let mut next_hover_wire = None;
        if hovered_pin.is_none()
            && let Some(pt) = pointer
        {
            let mut best_d = 9.0_f32;
            for (idx, w) in self.project.wires.iter().enumerate() {
                if let (Some(&a), Some(&b)) = (pin_positions.get(&w.from), pin_positions.get(&w.to))
                {
                    let pts = bezier_pts(a, b, w.from.end, w.to.end, idx);
                    let d = bezier_distance_to_point(pts, pt);
                    if d < best_d {
                        best_d = d;
                        next_hover_wire = Some(idx);
                    }
                }
            }
        }
        self.hovered_wire = next_hover_wire;

        // Paint existing wires cleanly across the center routing bay & endpoints
        let casing_col = if ui.visuals().dark_mode {
            Color32::from_rgb(16, 18, 22)
        } else {
            Color32::from_rgb(245, 246, 250)
        };
        for (idx, w) in self.project.wires.iter().enumerate() {
            let (Some(&a), Some(&b)) = (pin_positions.get(&w.from), pin_positions.get(&w.to))
            else {
                continue;
            };
            let pts = bezier_pts(a, b, w.from.end, w.to.end, idx);
            let selected = self.selected_wire == Some(idx);
            let hovered = self.hovered_wire == Some(idx);
            let core_w = if selected {
                4.2
            } else if hovered {
                3.4
            } else {
                2.4
            };
            painter.add(CubicBezierShape::from_points_stroke(
                pts,
                false,
                Color32::TRANSPARENT,
                Stroke::new(core_w + 2.4, if selected { accent } else { casing_col }),
            ));
            painter.add(CubicBezierShape::from_points_stroke(
                pts,
                false,
                Color32::TRANSPARENT,
                Stroke::new(core_w, w.color.rgb()),
            ));
            if w.shielded {
                // Draw subtle shield collar ticks near the wire midpoint
                let mid = eval_cubic(pts, 0.5);
                painter.circle(
                    mid,
                    4.5,
                    casing_col,
                    Stroke::new(1.5, WireColor::Shield.rgb()),
                );
            }
        }

        // Rubber-band draft wire
        if let Some(draft) = self.draft_from
            && let Some(&a) = pin_positions.get(&draft)
        {
            let target = hovered_pin
                .and_then(|hp| pin_positions.get(&hp).copied())
                .or(pointer)
                .unwrap_or(a);
            let pts = bezier_pts(
                a,
                target,
                draft.end,
                hovered_pin.map_or(1 - draft.end.min(1), |h| h.end),
                0,
            );
            painter.add(CubicBezierShape::from_points_stroke(
                pts,
                false,
                Color32::TRANSPARENT,
                Stroke::new(2.5, accent),
            ));
        }

        // Pin click/drag interaction
        if let Some(hp) = hovered_pin {
            if let Some(end) = self.project.ends.get(hp.end)
                && let Some(def) = find_connector(&end.connector_id)
            {
                let prof = def.profile(&end.profile_id);
                let sig = &prof.signals[hp.pin];
                canvas_resp.clone().on_hover_text(format!(
                    "{} · Pin {}: {} ({})",
                    end.label,
                    def.pins[hp.pin].number,
                    sig.name,
                    sig.role.label()
                ));
            }
            if canvas_resp.drag_started() && self.draft_from.is_none() {
                self.draft_from = Some(hp);
            } else if canvas_resp.clicked() {
                if let Some(from) = self.draft_from {
                    if from != hp {
                        self.add_wire(from, hp);
                    }
                    self.draft_from = None;
                } else {
                    self.draft_from = Some(hp);
                }
            } else if canvas_resp.drag_stopped()
                && let Some(from) = self.draft_from
            {
                if from != hp {
                    self.add_wire(from, hp);
                }
                self.draft_from = None;
            }
        } else if canvas_resp.drag_stopped() {
            self.draft_from = None;
        } else if canvas_resp.clicked() {
            if let Some(wi) = self.hovered_wire {
                self.selected_wire = Some(wi);
            } else {
                self.draft_from = None;
            }
        }
    }

    fn add_wire(&mut self, from: PinRef, to: PinRef) {
        let mut color = WireColor::Cyan;
        let mut label = String::new();
        let mut shielded = false;
        if let Some(end) = self.project.ends.get(from.end)
            && let Some(def) = find_connector(&end.connector_id)
        {
            let sig = &def.profile(&end.profile_id).signals[from.pin];
            color = WireColor::from_hint(sig.wire_color, sig.role);
            label = sig.name.to_owned();
            shielded = matches!(sig.role, super::model::PinRole::Shield);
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
                    let from_s = self.describe_pin(w.from);
                    let to_s = self.describe_pin(w.to);
                    if ui.selectable_label(sel, &from_s).clicked() {
                        self.selected_wire = Some(idx);
                    }
                    if ui.selectable_label(sel, &to_s).clicked() {
                        self.selected_wire = Some(idx);
                    }
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                        ui.painter().rect_filled(r, 2.0, w.color.rgb());
                        ui.label(w.color.label());
                    });
                    ui.label(if w.shielded {
                        format!("{} (shielded)", w.label)
                    } else {
                        w.label.clone()
                    });
                    ui.end_row();
                }
            });
    }

    pub fn describe_pin(&self, pr: PinRef) -> String {
        let Some(end) = self.project.ends.get(pr.end) else {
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
                self.describe_pin(w.from),
                self.describe_pin(w.to),
                w.color.label(),
                if w.shielded { "Yes" } else { "No" },
                w.label
            ));
        }
        out
    }
}

fn eval_cubic(pts: [Pos2; 4], t: f32) -> Pos2 {
    let u = 1.0 - t;
    let b0 = u * u * u;
    let b1 = 3.0 * u * u * t;
    let b2 = 3.0 * u * t * t;
    let b3 = t * t * t;
    pos2(
        b0 * pts[0].x + b1 * pts[1].x + b2 * pts[2].x + b3 * pts[3].x,
        b0 * pts[0].y + b1 * pts[1].y + b2 * pts[2].y + b3 * pts[3].y,
    )
}

fn bezier_distance_to_point(pts: [Pos2; 4], target: Pos2) -> f32 {
    let mut prev = pts[0];
    let mut best = prev.distance(target);
    for step in 1..=20 {
        let cur = eval_cubic(pts, step as f32 / 20.0);
        best = best.min(dist_point_segment(target, prev, cur));
        prev = cur;
    }
    best
}

fn dist_point_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 <= 1e-6 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cable_save_load_roundtrips_and_recovers_corrupt_json() {
        let dir = std::env::temp_dir().join(format!("clip_pinout_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cables.json");

        let presets = cable_presets();
        let saved = save_cables_at(&path, &presets[..2]).unwrap();
        assert_eq!(saved.len(), 2);
        let loaded = load_cables_at(&path).unwrap();
        assert_eq!(loaded, saved);

        // Corrupt the JSON on disk and verify snapshot+write recovers cleanly
        std::fs::write(&path, b"{not valid json").unwrap();
        assert!(load_cables_at(&path).is_err());
        let recovered = save_cables_at(&path, &presets[..1]).unwrap();
        assert_eq!(load_cables_at(&path).unwrap(), recovered);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn auto_wire_match_signals_crosswires_null_modem_or_straight() {
        let mut st = CableState::default();
        st.start_with_connector("de_9", "rs232", Gender::Plug);
        assert_eq!(st.project.wires.len(), 9);
        st.project.wires.clear();
        st.auto_wire_match_signals();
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
