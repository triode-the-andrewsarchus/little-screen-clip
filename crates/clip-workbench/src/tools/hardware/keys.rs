//! Multi-board physical keyboard tester and graphical QMK / ZMK / custom keymap editor.
mod boards;
mod editor;
mod formats;
mod keymap;
mod layouts;
mod render;
mod svg;
mod vial;

use crate::tools::{
    file_input::choose_file,
    settings::{STORAGE, Writer},
};
use boards::{ALL_BOARDS, BoardCategory, BoardId};
use editor::{EditorState, RightPane, show_editor, show_layer_bar};
use egui::{Context, ScrollArea, Ui};
use egui_winit::{key_test, winit::keyboard::PhysicalKey};
use formats::{
    ImportOutcome, export_custom_json, export_qmk_c, export_qmk_json, export_zmk_keymap,
    import_auto,
};
use keymap::{Binding, History, KeymapDoc, os_to_spec};
use layouts::{ALL_LAYOUTS, LayoutId, Prefs};
use little_clip_core::{
    file_source::{read_file_snapshot, write_new_file_in},
    jobs::task::Task,
    kernel_interface::create_content_directory,
};
use render::{BoardAction, Mode, RenderState, draw_all_layers, draw_board};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::PathBuf,
    sync::atomic::AtomicBool,
    time::Duration,
};
use svg::export_svg_cheatsheet;
use vial::export_vial;

fn caption(layout: LayoutId, name: &str) -> &str {
    let mapped = layout.caption(name);
    if !mapped.is_empty() {
        return mapped;
    }
    name.trim_start_matches("Key")
        .trim_start_matches("Digit")
        .trim_start_matches("Numpad")
}

struct InitResult {
    prefs: Result<Prefs, String>,
    detected: Option<(LayoutId, String)>,
}

pub(super) struct Tester {
    capture: Option<Context>,
    down: BTreeSet<String>,
    hits: BTreeMap<String, usize>,
    peak: usize,
    last: String,
    prefs: Prefs,
    detected: Option<(LayoutId, String)>,
    init_started: bool,
    edited_prefs: bool,
    init_job: Option<Task<InitResult>>,
    detect_job: Option<Task<Option<(LayoutId, String)>>>,
    writer: Writer<()>,
    storage_error: Option<String>,

    mode: Mode,
    doc: KeymapDoc,
    doc_modified: bool,
    active_layer: usize,
    selected_key: Option<usize>,
    history: History,
    editor: EditorState,
    listening_assign: bool,
    show_combos: bool,
    heatmap: bool,
    all_layers: bool,
    sim_layers: bool,
    sim_held_keys: BTreeSet<usize>,
    sim_toggled_layers: BTreeSet<u8>,
    drag_from: Option<usize>,

    io_job: Option<Task<Result<Option<(String, String)>, String>>>,
    export_writer: Writer<PathBuf>,
    io_notice: Option<String>,
    io_error: Option<String>,
    hovered_drop: bool,
}

impl Default for Tester {
    fn default() -> Self {
        Self {
            capture: None,
            down: BTreeSet::new(),
            hits: BTreeMap::new(),
            peak: 0,
            last: String::new(),
            prefs: Prefs::default(),
            detected: None,
            init_started: false,
            edited_prefs: false,
            init_job: None,
            detect_job: None,
            writer: Writer::default(),
            storage_error: None,
            mode: Mode::Test,
            doc: KeymapDoc::default_for(BoardId::Ansi104.build()),
            doc_modified: false,
            active_layer: 0,
            selected_key: None,
            history: History::default(),
            editor: EditorState::default(),
            listening_assign: false,
            show_combos: true,
            heatmap: false,
            all_layers: false,
            sim_layers: true,
            sim_held_keys: BTreeSet::new(),
            sim_toggled_layers: BTreeSet::new(),
            drag_from: None,
            io_job: None,
            export_writer: Writer::default(),
            io_notice: None,
            io_error: None,
            hovered_drop: false,
        }
    }
}

impl Tester {
    pub fn stop(&mut self) {
        if let Some(ctx) = self.capture.take() {
            key_test::stop(&ctx);
        }
        self.listening_assign = false;
        self.down.clear();
    }

    fn active_layout(&self) -> LayoutId {
        self.prefs
            .manual_layout
            .or(self.detected.as_ref().map(|(id, _)| *id))
            .unwrap_or(LayoutId::QwertyUs)
    }

    fn sync_default_board_with_layout(&mut self) {
        if self.doc_modified || self.prefs.manual_board.is_some() {
            return;
        }
        let target = if self.active_layout().is_iso() {
            BoardId::Iso105
        } else {
            BoardId::Ansi104
        };
        if self.doc.board.id != Some(target) {
            self.doc = KeymapDoc::default_for(target.build());
            self.active_layer = 0;
            self.selected_key = None;
        }
    }

    fn select_board(&mut self, next: Option<BoardId>, ctx: &Context) {
        self.edited_prefs = true;
        self.prefs.manual_board = next;
        let id = next.unwrap_or(if self.active_layout().is_iso() {
            BoardId::Iso105
        } else {
            BoardId::Ansi104
        });
        self.doc = KeymapDoc::default_for(id.build());
        self.doc_modified = false;
        self.active_layer = 0;
        self.selected_key = None;
        self.editor.selected_combo = None;
        self.editor.picking_combo_keys = false;
        self.reset_sim_layers();
        self.history.clear();
        self.save_prefs(ctx);
    }

    fn reset_sim_layers(&mut self) {
        self.sim_held_keys.clear();
        self.sim_toggled_layers.clear();
    }

    fn effective_test_layer(&self) -> (usize, Option<String>) {
        if self.mode != Mode::Test || !self.sim_layers {
            return (self.active_layer, None);
        }
        let mut held_layers = BTreeSet::new();
        for &ki in &self.sim_held_keys {
            match self.doc.binding_at(self.active_layer, ki) {
                Binding::MomentaryLayer(l)
                | Binding::LayerTap { layer: l, .. }
                | Binding::LayerMod { layer: l, .. } => {
                    held_layers.insert(*l);
                }
                _ => {}
            }
        }
        self.doc
            .resolve_effective_layer(self.active_layer, &held_layers, &self.sim_toggled_layers)
    }

    fn handle_test_layer_click(&mut self, idx: usize) {
        if !self.sim_layers {
            return;
        }
        if self.sim_held_keys.remove(&idx) {
            return;
        }
        let (eff_layer, _) = self.effective_test_layer();
        let binding = self.doc.binding_at(eff_layer, idx).clone();
        match binding {
            Binding::MomentaryLayer(_) | Binding::LayerTap { .. } | Binding::LayerMod { .. } => {
                self.sim_held_keys.insert(idx);
            }
            Binding::ToggleLayer(l) | Binding::TapToggleLayer(l) | Binding::StickyLayer(l) => {
                if !self.sim_toggled_layers.remove(&l) {
                    self.sim_toggled_layers.insert(l);
                }
            }
            Binding::ToLayer(l) | Binding::DefaultLayer(l) => {
                self.active_layer = (l as usize).min(self.doc.layers.len().saturating_sub(1));
                self.reset_sim_layers();
            }
            _ => {}
        }
    }

    fn apply_key_swap(&mut self, from: usize, to: usize, copy: bool) {
        let count = self.doc.board.keys.len();
        if from >= count || to >= count || from == to {
            return;
        }
        self.history.push(&self.doc);
        self.doc_modified = true;
        if copy {
            let b = self.doc.layers[self.active_layer].bindings[from].clone();
            self.doc.layers[self.active_layer].bindings[to] = b;
            if let Some(a) = self.doc.custom_assigns.get(&from).cloned() {
                self.doc.custom_assigns.insert(to, a);
            }
            self.io_notice = Some(format!("Copied key #{from} → #{to}"));
        } else {
            self.doc.layers[self.active_layer].bindings.swap(from, to);
            let a_from = self.doc.custom_assigns.remove(&from);
            let a_to = self.doc.custom_assigns.remove(&to);
            if let Some(a) = a_from {
                self.doc.custom_assigns.insert(to, a);
            }
            if let Some(a) = a_to {
                self.doc.custom_assigns.insert(from, a);
            }
            self.io_notice = Some(format!("Swapped key #{from} ↔ #{to}"));
        }
        self.selected_key = Some(to);
    }

    fn save_prefs(&mut self, ctx: &Context) {
        self.storage_error = None;
        let prefs = self.prefs;
        self.writer.start(ctx, move || layouts::save_prefs(prefs));
    }

    fn apply_import(&mut self, ctx: &Context, filename: &str, text: &str) {
        self.io_error = None;
        match import_auto(filename, text, &self.doc.board) {
            Ok(ImportOutcome::Keymap(doc, msg)) => {
                self.prefs.manual_board = doc.board.id;
                self.edited_prefs = true;
                self.doc = doc;
                self.doc_modified = true;
                self.active_layer = 0;
                self.selected_key = None;
                self.editor.selected_combo = None;
                self.editor.picking_combo_keys = false;
                self.reset_sim_layers();
                self.history.clear();
                self.show_combos = true;
                self.io_notice = Some(msg);
                self.save_prefs(ctx);
            }
            Ok(ImportOutcome::BoardOnly(board, msg)) => {
                self.doc = KeymapDoc::default_for(board);
                self.doc_modified = true;
                self.active_layer = 0;
                self.selected_key = None;
                self.editor.selected_combo = None;
                self.editor.picking_combo_keys = false;
                self.reset_sim_layers();
                self.history.clear();
                self.io_notice = Some(msg);
            }
            Ok(ImportOutcome::CustomAssignments(assigns, board_id, name, msg)) => {
                if let Some(id) = board_id
                    && self.doc.board.id != Some(id)
                {
                    self.doc = KeymapDoc::default_for(id.build());
                    self.prefs.manual_board = Some(id);
                    self.edited_prefs = true;
                    self.save_prefs(ctx);
                }
                self.history.push(&self.doc);
                let count = self.doc.board.keys.len();
                for (idx, assign) in assigns {
                    if idx < count {
                        self.doc.custom_assigns.insert(idx, assign);
                    }
                }
                if let Some(n) = name {
                    self.doc.name = n;
                }
                self.doc_modified = true;
                self.io_notice = Some(msg);
            }
            Err(e) => self.io_error = Some(e),
        }
    }

    pub(super) fn handle_drop(&mut self, ctx: &Context, path: Option<PathBuf>, hovered: bool) {
        self.hovered_drop = hovered;
        let Some(path) = path else { return };
        if self.io_job.is_some() {
            return;
        }
        self.io_error = None;
        self.io_notice = None;
        let ctx = ctx.clone();
        self.io_job = Some(Task::start_unbounded(&STORAGE, move |_| {
            let bytes = read_file_snapshot(&path, 2 * 1024 * 1024).map_err(|e| e.to_string())?;
            let text = String::from_utf8(bytes)
                .map_err(|_| "Configuration file is not valid UTF-8.".to_owned())?;
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("drop.json")
                .to_owned();
            ctx.request_repaint();
            Ok(Some((name, text)))
        }));
    }

    fn start_load_dialog(&mut self, ctx: &Context) {
        if self.io_job.is_some() {
            return;
        }
        self.io_error = None;
        self.io_notice = None;
        let ctx = ctx.clone();
        self.io_job = Some(Task::start_unbounded(&STORAGE, move |cancel| {
            let Some(path) = choose_file(
                &[
                    "--title=Load QMK, Vial, ZMK, KLE, or Custom Keyboard Config",
                    "--file-filter=Keyboard configs (*.json *.vil *.keymap *.c *.h *.dtsi) | *.json *.vil *.keymap *.c *.h *.dtsi",
                    "--file-filter=All files | *",
                ],
                cancel,
            )?
            else {
                ctx.request_repaint();
                return Ok(None);
            };
            let bytes = read_file_snapshot(&path, 2 * 1024 * 1024).map_err(|e| e.to_string())?;
            let text = String::from_utf8(bytes)
                .map_err(|_| "Configuration file is not valid UTF-8.".to_owned())?;
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("config.json")
                .to_owned();
            ctx.request_repaint();
            Ok(Some((name, text)))
        }));
    }

    fn start_export(
        &mut self,
        ctx: &Context,
        title: &'static str,
        filename: String,
        suffix: &'static str,
        payload: Result<String, String>,
    ) {
        self.io_error = None;
        self.io_notice = None;
        let content = match payload {
            Ok(c) => c,
            Err(e) => {
                self.io_error = Some(e);
                return;
            }
        };
        self.export_writer.start(ctx, move || {
            let cancel = AtomicBool::new(false);
            let Some(mut path) = choose_file(
                &[
                    "--save",
                    "--confirm-overwrite",
                    &format!("--title={title}"),
                    &format!("--filename={filename}"),
                ],
                &cancel,
            )?
            else {
                return Err("Export cancelled".into());
            };
            if !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(suffix))
            {
                path.as_mut_os_string().push(format!(".{suffix}"));
            }
            let dir = create_content_directory(path.parent().ok_or("Missing folder")?)
                .map_err(|e| e.to_string())?;
            write_new_file_in(&path, &dir, |out| {
                out.write_all(content.as_bytes()).map_err(|e| e.to_string())
            })?;
            Ok(path)
        });
    }

    fn poll_state(&mut self, ctx: &Context) {
        if !self.init_started {
            self.init_started = true;
            let ctx_bg = ctx.clone();
            self.init_job = Some(Task::start_unbounded(&STORAGE, move |_| {
                let res = InitResult {
                    prefs: layouts::load_prefs(),
                    detected: layouts::detect_system_layout(),
                };
                ctx_bg.request_repaint();
                res
            }));
        }
        if let Some(job) = &self.init_job {
            if let Some(res) = job.poll() {
                self.init_job = None;
                match res {
                    Ok(InitResult { prefs, detected }) => {
                        self.detected = detected;
                        if !self.edited_prefs {
                            match prefs {
                                Ok(p) => {
                                    self.prefs = p;
                                    if let Some(board_id) = p.manual_board
                                        && !self.doc_modified
                                    {
                                        self.doc = KeymapDoc::default_for(board_id.build());
                                        self.active_layer = 0;
                                    }
                                }
                                Err(e) => self.storage_error = Some(e),
                            }
                        }
                        self.sync_default_board_with_layout();
                    }
                    Err(e) if !self.edited_prefs => self.storage_error = Some(e.to_string()),
                    Err(_) => {}
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(25));
            }
        }
        if let Some(job) = &self.detect_job {
            if let Some(res) = job.poll() {
                self.detect_job = None;
                if let Ok(detected) = res {
                    self.detected = detected;
                    self.sync_default_board_with_layout();
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(25));
            }
        }
        if let Some(job) = &self.io_job {
            if let Some(res) = job.poll() {
                self.io_job = None;
                match res {
                    Ok(Ok(Some((name, text)))) => self.apply_import(ctx, &name, &text),
                    Ok(Ok(None)) => {}
                    Ok(Err(e)) => self.io_error = Some(e),
                    Err(e) => self.io_error = Some(e.to_string()),
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(25));
            }
        }
    }

    pub(super) fn poll_save(&mut self, ctx: &Context) -> bool {
        self.writer.poll(ctx);
        if let Some(path) = self.export_writer.poll(ctx) {
            self.io_notice = Some(format!("Saved {}", path.display()));
        }
        self.writer.busy() || self.export_writer.busy()
    }

    fn record(&mut self, key: String, pressed: bool) {
        if self.listening_assign {
            if pressed
                && let Some(idx) = self.selected_key
                && idx < self.doc.board.keys.len()
            {
                self.history.push(&self.doc);
                self.doc_modified = true;
                if let Some(spec) = os_to_spec(&key) {
                    self.doc.layers[self.active_layer].bindings[idx] =
                        Binding::Key(spec.qmk.to_owned());
                } else {
                    self.doc.custom_assigns.entry(idx).or_default().code = Some(key.clone());
                }
                if self.editor.auto_advance && idx + 1 < self.doc.board.keys.len() {
                    self.selected_key = Some(idx + 1);
                }
                self.stop();
            }
            return;
        }
        if !pressed {
            self.down.remove(&key);
            return;
        }
        if self.down.insert(key.clone()) {
            self.peak = self.peak.max(self.down.len());
            self.last.clone_from(&key);
            *self.hits.entry(key).or_default() += 1;
        }
    }

    fn collect_keys(&mut self) {
        if let Some(ctx) = &self.capture {
            if let Some(events) = key_test::drain(ctx) {
                for (key, pressed) in events {
                    let name = match key {
                        PhysicalKey::Code(code) => format!("{code:?}"),
                        PhysicalKey::Unidentified(native) => format!("{native:?}"),
                    };
                    self.record(name, pressed);
                }
            } else {
                self.stop();
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.poll_state(ui.ctx());
        self.poll_save(ui.ctx());
        self.collect_keys();
        if self.mode == Mode::Edit
            && self.capture.is_none()
            && !ui.ctx().egui_wants_keyboard_input()
        {
            let undo = ui.input(|i| {
                i.modifiers.command && !i.modifiers.shift && i.key_pressed(egui::Key::Z)
            });
            let redo = ui.input(|i| {
                (i.modifiers.command && i.modifiers.shift && i.key_pressed(egui::Key::Z))
                    || (i.modifiers.command && i.key_pressed(egui::Key::Y))
            });
            if undo && self.history.undo(&mut self.doc) {
                self.doc_modified = true;
            } else if redo && self.history.redo(&mut self.doc) {
                self.doc_modified = true;
            }
        }

        let height = ui.available_height();
        ScrollArea::vertical()
            .id_salt("keyboard_test")
            .show(ui, |ui| self.controls(ui, height));
    }

    fn board_picker(&mut self, ui: &mut Ui) {
        ui.label("Board");
        let selected_text = if self.prefs.manual_board.is_none() && self.doc.board.id.is_some() {
            format!("Auto ({})", self.doc.board.name)
        } else {
            self.doc.board.name.clone()
        };
        let mut next_board = if self.doc.board.id.is_none() {
            None
        } else {
            Some(self.prefs.manual_board)
        };
        egui::ComboBox::from_id_salt("keyboard_physical_board")
            .selected_text(selected_text)
            .show_ui(ui, |ui| {
                let mut auto_clicked = false;
                if ui
                    .selectable_label(
                        self.prefs.manual_board.is_none() && !self.doc_modified,
                        "Auto (ANSI / ISO)",
                    )
                    .clicked()
                {
                    auto_clicked = true;
                }
                if auto_clicked {
                    next_board = Some(None);
                }
                for &cat in BoardCategory::ALL {
                    ui.separator();
                    ui.weak(cat.label());
                    for &id in ALL_BOARDS.iter().filter(|id| id.category() == cat) {
                        let checked = self.doc.board.id == Some(id)
                            && (self.prefs.manual_board == Some(id) || self.doc_modified);
                        if ui.selectable_label(checked, id.label()).clicked() {
                            next_board = Some(Some(id));
                        }
                    }
                }
            });
        if let Some(choice) = next_board
            && (choice != self.prefs.manual_board || self.doc_modified)
            && choice
                != Some(BoardId::Ansi104)
                    .filter(|_| self.prefs.manual_board.is_none() && self.doc.board.id.is_none())
        {
            if choice != self.prefs.manual_board {
                self.select_board(choice, ui.ctx());
            }
        }
    }

    fn layout_picker(&mut self, ui: &mut Ui) {
        ui.label("Keymap");
        let auto_text = match &self.detected {
            Some((id, raw)) => format!("Auto ({} · {raw})", id.label()),
            None => format!("Auto (fallback · {})", LayoutId::QwertyUs.label()),
        };
        let selected_text = self
            .prefs
            .manual_layout
            .map_or(auto_text.as_str(), |id| id.label());
        let mut next_manual = self.prefs.manual_layout;
        egui::ComboBox::from_id_salt("keyboard_layout")
            .selected_text(selected_text)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut next_manual, None, auto_text);
                ui.separator();
                for &id in ALL_LAYOUTS {
                    ui.selectable_value(&mut next_manual, Some(id), id.label());
                }
            });
        if next_manual != self.prefs.manual_layout {
            self.edited_prefs = true;
            self.prefs.manual_layout = next_manual;
            self.sync_default_board_with_layout();
            self.save_prefs(ui.ctx());
        }
        if self.prefs.manual_layout.is_none()
            && ui
                .add_enabled(
                    self.init_job.is_none() && self.detect_job.is_none(),
                    egui::Button::new("Re-detect"),
                )
                .on_hover_text("Re-query OS / compositor active keyboard layout")
                .clicked()
        {
            let ctx = ui.ctx().clone();
            self.detect_job = Some(Task::start_unbounded(&STORAGE, move |_| {
                let res = layouts::detect_system_layout();
                ctx.request_repaint();
                res
            }));
        }
    }

    fn controls(&mut self, ui: &mut Ui, height: f32) {
        let top = ui.cursor().top();
        ui.horizontal_wrapped(|ui| {
            let prev_mode = self.mode;
            ui.selectable_value(&mut self.mode, Mode::Test, "Test");
            ui.selectable_value(&mut self.mode, Mode::Edit, "Edit QMK/ZMK");
            if self.mode != prev_mode {
                self.stop();
                self.editor.picking_combo_keys = false;
                self.drag_from = None;
                if self.mode == Mode::Edit {
                    self.reset_sim_layers();
                }
            }
            ui.separator();

            if self.mode == Mode::Test {
                let testing = self.capture.is_some();
                if ui
                    .button(if testing { "Stop test" } else { "Start test" })
                    .clicked()
                {
                    if testing {
                        self.stop();
                    } else {
                        key_test::start(ui.ctx());
                        self.capture = Some(ui.ctx().clone());
                    }
                }
                if ui.button("Clear").clicked() {
                    self.hits.clear();
                    self.last.clear();
                    self.peak = self.down.len();
                    self.reset_sim_layers();
                }
                ui.checkbox(&mut self.heatmap, "Heatmap")
                    .on_hover_text("Color keycaps by press frequency");
                ui.checkbox(&mut self.sim_layers, "Sim layers")
                    .on_hover_text("Click MO/LT/TG/TO layer keys on the board to preview layers and tri-layers");
            } else {
                if ui
                    .add_enabled(self.history.can_undo(), egui::Button::new("Undo"))
                    .on_hover_text("Ctrl+Z")
                    .clicked()
                {
                    self.history.undo(&mut self.doc);
                    self.doc_modified = true;
                }
                if ui
                    .add_enabled(self.history.can_redo(), egui::Button::new("Redo"))
                    .on_hover_text("Ctrl+Shift+Z")
                    .clicked()
                {
                    self.history.redo(&mut self.doc);
                    self.doc_modified = true;
                }
            }

            ui.checkbox(&mut self.all_layers, "All layers")
                .on_hover_text("Show all layers stacked together");

            ui.separator();
            self.board_picker(ui);
            ui.separator();
            self.layout_picker(ui);

            if !self.doc.combos.is_empty() {
                ui.separator();
                ui.checkbox(&mut self.show_combos, "Combos");
            }

            ui.separator();
            if ui
                .add_enabled(self.io_job.is_none(), egui::Button::new("Load…"))
                .on_hover_text("Load QMK (keymap.json / keymap.c / info.json), Vial (.vil), ZMK (.keymap), KLE (.json), or custom tester layout")
                .clicked()
            {
                self.start_load_dialog(ui.ctx());
            }
            ui.menu_button("Export", |ui| {
                let slug = self.doc.board.qmk_name.replace('/', "_");
                if ui.button("Vial layout (.vil)").clicked() {
                    ui.close();
                    let payload = export_vial(&self.doc);
                    self.start_export(
                        ui.ctx(),
                        "Export Vial .vil",
                        format!("{slug}.vil"),
                        "vil",
                        payload,
                    );
                }
                if ui.button("Cheat-sheet (.svg)").clicked() {
                    ui.close();
                    let payload = Ok(export_svg_cheatsheet(
                        &self.doc,
                        self.active_layout(),
                        self.show_combos,
                    ));
                    self.start_export(
                        ui.ctx(),
                        "Export SVG Cheat-sheet",
                        format!("{slug}_cheatsheet.svg"),
                        "svg",
                        payload,
                    );
                }
                ui.separator();
                if ui.button("QMK keymap.json").clicked() {
                    ui.close();
                    let payload = export_qmk_json(&self.doc);
                    self.start_export(
                        ui.ctx(),
                        "Export QMK keymap.json",
                        format!("{slug}_keymap.json"),
                        "json",
                        payload,
                    );
                }
                if ui.button("QMK keymap.c").clicked() {
                    ui.close();
                    let payload = Ok(export_qmk_c(&self.doc));
                    self.start_export(
                        ui.ctx(),
                        "Export QMK keymap.c",
                        "keymap.c".into(),
                        "c",
                        payload,
                    );
                }
                if ui.button("ZMK .keymap").clicked() {
                    ui.close();
                    let payload = Ok(export_zmk_keymap(&self.doc));
                    self.start_export(
                        ui.ctx(),
                        "Export ZMK .keymap",
                        format!("{slug}.keymap"),
                        "keymap",
                        payload,
                    );
                }
                if ui.button("Custom tester layout (.json)").clicked() {
                    ui.close();
                    let payload = export_custom_json(&self.doc);
                    self.start_export(
                        ui.ctx(),
                        "Export Custom Tester Layout",
                        format!("{slug}_tester.json"),
                        "json",
                        payload,
                    );
                }
            });
        });

        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} tested", self.hits.len()));
            ui.label(format!(
                "{} held    ·    {} simultaneous peak",
                self.down.len(),
                self.peak
            ));
            if !self.last.is_empty() {
                ui.monospace(format!(
                    "{} ({})   ×{}",
                    caption(self.active_layout(), &self.last),
                    self.last,
                    self.hits[&self.last]
                ));
            }
            if let Some(note) = &self.io_notice {
                ui.separator();
                ui.weak(note);
            }
        });

        if let Some(err) = self
            .io_error
            .as_deref()
            .or(self.storage_error.as_deref())
            .or(self.writer.error.as_deref())
            .or(self.export_writer.error.as_deref())
        {
            ui.colored_label(ui.visuals().warn_fg_color, format!("Keyboard · {err}"));
        }

        ui.add_space(6.);
        ui.weak(if self.listening_assign {
            "Listening for a physical keypress to assign to the selected key. Press any key…"
        } else if self.capture.is_some() {
            "Testing physical keys, including Esc and F keys. Click Stop test or switch windows to finish."
        } else if self.mode == Mode::Edit {
            "Click any key to edit QMK/ZMK bindings or tester overrides, or drag & drop a config file anywhere on the board."
        } else {
            "Start test, then press each key. Drop a QMK, ZMK, KLE, or custom JSON config onto the board at any time."
        });

        ui.add_space(6.);
        show_layer_bar(
            ui,
            &mut self.doc,
            &mut self.active_layer,
            &mut self.history,
            self.mode,
        );
        let (effective_layer, tri_reason) = self.effective_test_layer();
        if self.mode == Mode::Test
            && self.sim_layers
            && (effective_layer != self.active_layer
                || tri_reason.is_some()
                || !self.sim_held_keys.is_empty()
                || !self.sim_toggled_layers.is_empty())
        {
            let layer_name = self
                .doc
                .layers
                .get(effective_layer)
                .map_or("?", |l| l.name.as_str());
            let tri_txt = tri_reason
                .as_ref()
                .map_or_else(String::new, |r| format!("  (tri-layer {r})"));
            let sim_banner = format!("Simulated layer {effective_layer}: {layer_name}{tri_txt}");
            ui.horizontal(|ui| {
                ui.colored_label(ui.visuals().hyperlink_color, sim_banner);
                if ui.small_button("Reset layers").clicked() {
                    self.reset_sim_layers();
                }
            });
        }
        ui.add_space(6.);

        let layout = self.active_layout();
        let canvas_budget = if self.mode == Mode::Edit {
            (height - (ui.cursor().top() - top) - 290.).max(180.)
        } else {
            (height - (ui.cursor().top() - top) - 58.).max(180.)
        };
        let display_layer = if self.mode == Mode::Test {
            effective_layer
        } else {
            self.active_layer
        };
        let render_state = RenderState {
            doc: &self.doc,
            active_layer: display_layer,
            os_layout: layout,
            mode: self.mode,
            selected: self.selected_key,
            selected_combo: self.editor.selected_combo,
            picking_combo_keys: self.editor.picking_combo_keys,
            show_combos: self.show_combos,
            heatmap: self.heatmap,
            listening: self.listening_assign,
            down: &self.down,
            hits: &self.hits,
            sim_held_keys: &self.sim_held_keys,
            hovered_drop: self.hovered_drop,
        };
        let board_action = if self.all_layers {
            draw_all_layers(ui, &render_state, &mut self.drag_from)
        } else {
            draw_board(ui, &render_state, canvas_budget, &mut self.drag_from)
        };
        if let Some(action) = board_action {
            match action {
                BoardAction::ClickKey(idx) => {
                    if self.mode == Mode::Edit
                        && self.editor.picking_combo_keys
                        && let Some(ci) = self.editor.selected_combo
                        && ci < self.doc.combos.len()
                    {
                        self.history.push(&self.doc);
                        self.doc_modified = true;
                        let keys = &mut self.doc.combos[ci].keys;
                        if let Some(pos) = keys.iter().position(|&k| k == idx) {
                            keys.remove(pos);
                        } else {
                            keys.push(idx);
                        }
                    } else if self.mode == Mode::Edit {
                        self.selected_key = Some(idx);
                    } else {
                        self.handle_test_layer_click(idx);
                    }
                }
                BoardAction::ClickCombo(ci) => {
                    self.mode = Mode::Edit;
                    self.editor.right_pane = RightPane::Combos;
                    self.editor.selected_combo = Some(ci);
                }
                BoardAction::SwapKeys { from, to, copy } => {
                    self.apply_key_swap(from, to, copy);
                }
                BoardAction::SelectLayerKey { layer, key } => {
                    self.active_layer = layer;
                    if self.mode == Mode::Edit {
                        self.selected_key = Some(key);
                        self.all_layers = false;
                    } else {
                        self.handle_test_layer_click(key);
                    }
                }
            }
        }

        if self.mode == Mode::Edit {
            ui.add_space(10.);
            let before = (
                self.doc.layers.clone(),
                self.doc.combos.clone(),
                self.doc.hold_taps.clone(),
                self.doc.overrides.clone(),
                self.doc.conditional_layers.clone(),
                self.doc.tap_dances.clone(),
                self.doc.macros.clone(),
                self.doc.custom_assigns.clone(),
            );
            if show_editor(
                ui,
                &mut self.editor,
                &mut self.doc,
                self.active_layer,
                &mut self.selected_key,
                self.listening_assign,
                &mut self.history,
            ) {
                if self.listening_assign {
                    self.stop();
                } else {
                    self.stop();
                    key_test::start(ui.ctx());
                    self.capture = Some(ui.ctx().clone());
                    self.listening_assign = true;
                }
            }
            if (
                &self.doc.layers,
                &self.doc.combos,
                &self.doc.hold_taps,
                &self.doc.overrides,
                &self.doc.conditional_layers,
                &self.doc.tap_dances,
                &self.doc.macros,
                &self.doc.custom_assigns,
            ) != (
                &before.0, &before.1, &before.2, &before.3, &before.4, &before.5, &before.6,
                &before.7,
            ) {
                self.doc_modified = true;
            }
        } else {
            ui.add_space(10.);
            ui.horizontal_wrapped(|ui| {
                ui.label("Held");
                if self.down.is_empty() {
                    ui.weak("—");
                }
                for name in &self.down {
                    ui.strong(format!("{} ({name})", caption(layout, name)));
                }
            });
            let active_layer = display_layer;
            let extra = self
                .hits
                .keys()
                .filter(|name| {
                    let on_keys = (0..self.doc.board.keys.len()).any(|i| {
                        let single = BTreeSet::from([(*name).clone()]);
                        let m = self.doc.match_state(active_layer, i, &single, &self.hits);
                        m.tap_held || m.hold_held
                    });
                    let on_combos = self
                        .doc
                        .combos
                        .iter()
                        .any(|c| c.output.os_code() == Some(name.as_str()));
                    !on_keys && !on_combos
                })
                .cloned()
                .collect::<Vec<_>>();
            if !extra.is_empty() {
                ui.label(format!("Other keys   {}", extra.join("   ")));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Rect, pos2, vec2};

    #[test]
    fn rollover_counts_physical_presses_once() {
        let mut t = Tester::default();
        for key in ["ShiftLeft", "KeyA", "KeyA", "ShiftRight"] {
            t.record(key.into(), true);
        }
        assert_eq!(t.peak, 3);
        assert_eq!(t.hits["KeyA"], 1);
        t.record("KeyA".into(), false);
        assert_eq!(t.down.len(), 2);
        t.stop();
        assert!(t.down.is_empty());
    }

    #[test]
    fn renders_ansi_and_iso_layouts_cleanly() {
        let ctx = Context::default();
        let mut tester = Tester {
            init_started: true,
            detected: Some((LayoutId::Dvorak, "English (Dvorak)".to_owned())),
            ..Default::default()
        };
        assert_eq!(tester.active_layout(), LayoutId::Dvorak);
        tester.prefs.manual_layout = Some(LayoutId::QwertzDe);
        assert_eq!(tester.active_layout(), LayoutId::QwertzDe);
        tester.sync_default_board_with_layout();
        assert_eq!(tester.doc.board.id, Some(BoardId::Iso105));
        tester.record("IntlBackslash".to_owned(), true);
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1000., 600.))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw.take(), |ui| tester.show(ui));
        out.textures_delta.clear();
    }

    #[test]
    fn all_boards_render_cleanly_in_test_and_edit_modes() {
        let ctx = Context::default();
        for &board_id in ALL_BOARDS {
            for mode in [Mode::Test, Mode::Edit] {
                let mut tester = Tester {
                    init_started: true,
                    mode,
                    doc: KeymapDoc::default_for(board_id.build()),
                    doc_modified: true,
                    selected_key: Some(0),
                    ..Default::default()
                };
                let mut raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1100., 760.))),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw.take(), |ui| tester.show(ui));
                out.textures_delta.clear();
            }
        }
    }

    #[test]
    fn space_cadet_chords_combos_and_imported_layouts_highlight_live() {
        let ctx = Context::default();
        let zmk = r#"
            / {
                combos {
                    compatible = "zmk,combos";
                    combo_esc {
                        timeout-ms = <50>;
                        key-positions = <19 20>;
                        bindings = <&kp ESC>;
                    };
                };
                keymap {
                    compatible = "zmk,keymap";
                    default_layer {
                        display-name = "Base";
                        bindings = <
                            &gresc &kp Q &kp W &kp E &kp R &kp T &kp Y &kp U &kp I &kp O &kp P &kp BSPC
                            &kp LCTRL &kp A &kp S &kp D &kp F &kp G &kp H &kp J &kp K &kp L &kp SEMI &kp SQT
                            &mt LSHIFT LPAR &kp Z &kp X &kp C &kp V &kp B &kp N &kp M &kp COMMA &kp DOT &kp FSLH &mt RSHIFT RPAR
                            &kp LGUI &mo 1 &lt 1 SPACE &kp RET &kp LC(LS(TAB)) &kp RALT
                        >;
                    };
                    lower_layer {
                        display-name = "Lower";
                        bindings = <
                            &trans &kp N1 &kp N2 &kp N3 &kp N4 &kp N5 &kp N6 &kp N7 &kp N8 &kp N9 &kp N0 &trans
                            &trans &trans &trans &trans &trans &trans &kp LEFT &kp DOWN &kp UP &kp RIGHT &trans &trans
                            &trans &trans &trans &trans &trans &trans &trans &trans &trans &trans &trans &trans
                            &trans &trans &trans &trans &trans &trans
                        >;
                    };
                };
            };
        "#;
        let mut tester = Tester {
            init_started: true,
            ..Default::default()
        };
        tester.apply_import(&ctx, "corne.keymap", zmk);
        assert_eq!(tester.doc.board.id, Some(BoardId::Corne42));
        assert_eq!(tester.doc.combos.len(), 1);

        // Hold ShiftLeft -> SpaceCadet Lspo holds!
        tester.record("ShiftLeft".into(), true);
        let m_hold = tester.doc.match_state(0, 24, &tester.down, &tester.hits);
        assert!(m_hold.hold_held && !m_hold.tap_held);

        // Press combo output key Escape or constituent keys J+K -> combo lights up!
        tester.record("KeyJ".into(), true);
        tester.record("KeyK".into(), true);
        let (combo_held, _) =
            tester
                .doc
                .combo_active(&tester.doc.combos[0], 0, &tester.down, &tester.hits);
        assert!(combo_held);

        // Multi-mod chord LCS(Tab)
        tester.record("ControlLeft".into(), true);
        tester.record("Tab".into(), true);
        let m_chord = tester.doc.match_state(0, 40, &tester.down, &tester.hits);
        assert!(m_chord.tap_held);

        // Apply custom tester assignment JSON and verify mapping override
        tester.apply_import(
            &ctx,
            "custom.json",
            r#"{"keys": [{"index": 5, "code": "F13", "label": "Macro"}]}"#,
        );
        assert_eq!(tester.doc.effective_os_code(0, 5).as_deref(), Some("F13"));
        assert_eq!(tester.doc.legends(0, 5, LayoutId::QwertyUs).0, "Macro");

        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1100., 760.))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw.take(), |ui| tester.show(ui));
        out.textures_delta.clear();
    }

    #[test]
    fn virtual_layer_sim_activates_tri_layer_and_resets() {
        use super::keymap::{ConditionalLayer, Layer};
        let board = BoardId::Corne42.build();
        let mut doc = KeymapDoc::default_for(board);
        doc.layers.push(Layer {
            name: "Raise".into(),
            bindings: vec![Binding::Trans; 42],
            encoders: Vec::new(),
        });
        doc.layers.push(Layer {
            name: "Adjust".into(),
            bindings: vec![Binding::Trans; 42],
            encoders: Vec::new(),
        });
        doc.layers[0].bindings[37] = Binding::MomentaryLayer(1);
        doc.layers[0].bindings[40] = Binding::MomentaryLayer(2);
        doc.layers[1].bindings[40] = Binding::MomentaryLayer(2);
        doc.conditional_layers.push(ConditionalLayer {
            name: "adjust".into(),
            if_layers: vec![1, 2],
            then_layer: 3,
        });

        let mut tester = Tester {
            init_started: true,
            doc,
            doc_modified: true,
            ..Default::default()
        };
        tester.handle_test_layer_click(37);
        assert_eq!(tester.effective_test_layer(), (1, None));
        tester.handle_test_layer_click(40);
        assert_eq!(
            tester.effective_test_layer(),
            (3, Some("L1+L2 → L3".into()))
        );
        tester.reset_sim_layers();
        assert_eq!(tester.effective_test_layer(), (0, None));
    }

    #[test]
    fn drag_swap_and_copy_keys_support_undo() {
        let mut tester = Tester {
            init_started: true,
            mode: Mode::Edit,
            doc: KeymapDoc::default_for(BoardId::Corne42.build()),
            doc_modified: true,
            ..Default::default()
        };
        let orig_0 = tester.doc.layers[0].bindings[0].clone();
        let orig_1 = tester.doc.layers[0].bindings[1].clone();
        tester.apply_key_swap(0, 1, false);
        assert_eq!(tester.doc.layers[0].bindings[0], orig_1);
        assert_eq!(tester.doc.layers[0].bindings[1], orig_0);
        assert!(tester.history.can_undo());
        assert!(tester.history.undo(&mut tester.doc));
        assert_eq!(tester.doc.layers[0].bindings[0], orig_0);
        assert_eq!(tester.doc.layers[0].bindings[1], orig_1);

        tester.apply_key_swap(0, 2, true);
        assert_eq!(tester.doc.layers[0].bindings[2], orig_0);
        assert_eq!(tester.doc.layers[0].bindings[0], orig_0);
    }

    #[test]
    fn heatmap_and_all_layers_render_cleanly_with_encoders() {
        let ctx = Context::default();
        let mut doc = KeymapDoc::default_for(BoardId::Sofle.build());
        doc.layers[0].bindings[0] = Binding::Key("KC_BSPC".into());
        doc.overrides.push(super::keymap::KeyOverride {
            name: "shift_bspc".into(),
            trigger_mod: "LSFT".into(),
            trigger_key: "KC_BSPC".into(),
            replacement: Binding::Key("KC_DEL".into()),
            layers: vec![],
        });
        doc.layers[0].bindings[1] = Binding::TapDance("TD0".into());
        doc.tap_dances.push(super::keymap::TapDanceDef {
            name: "TD0".into(),
            on_tap: Binding::Key("KC_Q".into()),
            on_hold: Binding::Key("KC_ESC".into()),
            on_double_tap: Binding::Key("KC_TAB".into()),
            on_tap_hold: Binding::None,
            tapping_term_ms: 200,
        });
        let legs = doc.three_legends(0, 0, LayoutId::QwertyUs);
        assert_eq!(legs.primary, "Backspace");
        assert_eq!(legs.top_right.as_deref(), Some("⇧Del"));
        let td_legs = doc.three_legends(0, 1, LayoutId::QwertyUs);
        assert_eq!(td_legs.primary, "TD0");
        assert_eq!(td_legs.hold.as_deref(), Some("Esc"));
        assert_eq!(td_legs.top_right.as_deref(), Some("2×Tab"));

        let mut tester = Tester {
            init_started: true,
            doc,
            doc_modified: true,
            heatmap: true,
            all_layers: true,
            ..Default::default()
        };
        tester.hits.insert("KeyQ".into(), 12);
        tester.hits.insert("Comma".into(), 3);
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1100., 800.))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw.take(), |ui| tester.show(ui));
        out.textures_delta.clear();
    }

    #[test]
    fn ergodox_shifted_symbols_space_cadet_and_osl_sim_behave_accurately() {
        let ctx = Context::default();
        let src = r#"
enum layer_names { BASE, QWER, FNLR };
const uint16_t PROGMEM keymaps[][MATRIX_ROWS][MATRIX_COLS] = {
[BASE] = LAYOUT_ergodox(
        KC_ESC, KC_1, KC_2, KC_3, KC_4, KC_5, KC_GRV,
        KC_TAB, KC_QUOT, KC_COMM, KC_DOT, KC_P, KC_Y, KC_BSLS,
        KC_EQL, KC_A, KC_O, KC_E, KC_U, KC_I,
        SC_LSPO, KC_SCLN, KC_Q, KC_J, KC_K, KC_X, KC_AMPR,
        KC_WWW_BACK, KC_WWW_FORWARD, KC_LEFT_ALT, KC_UP, KC_DOWN,
        KC_LBRC, KC_HOME, KC_INS, KC_SPC, KC_LGUI, KC_DEL,
        OSL(FNLR), KC_6, KC_7, KC_8, KC_9, KC_0, KC_BSPC,
        KC_PGUP, KC_F, KC_G, KC_C, KC_R, KC_L, KC_SLSH,
        KC_D, KC_H, KC_T, KC_N, KC_S, KC_MINS,
        KC_PGDN, KC_B, KC_M, KC_W, KC_V, KC_Z, SC_RSPC,
        KC_LEFT, KC_RIGHT, KC_RALT, KC_MENU, TT(QWER),
        KC_END, KC_RBRC, KC_PSCR, KC_RALT, KC_RCTL, KC_ENT
),
[FNLR] = LAYOUT_ergodox(
       KC_NO, KC_F1, KC_F2, KC_F3, KC_F4, KC_F5, KC_NO,
       KC_NO, KC_F11, KC_F12, KC_F13, KC_F14, KC_F15, KC_NO,
       KC_NO, KC_F21, KC_F22, KC_F23, KC_F24, KC_NO,
       KC_NO, KC_PAUSE, KC_NO, KC_LSCR, KC_NO, KC_NO, KC_NO,
       KC_NO, TO(BASE), TO(BASE), TO(BASE), TO(BASE),
       KC_NO, KC_NO, KC_NO, KC_NO, KC_NO, KC_NO,
       TO(BASE), KC_F6, KC_F7, KC_F8, KC_F9, KC_F10, KC_NO,
       KC_NO, KC_F16, KC_F17, KC_F18, KC_F19, KC_F20, KC_NO,
       KC_NO, KC_NO, KC_NO, KC_NO, KC_NO, KC_NO,
       KC_NO, KC_NO, KC_NO, KC_NO, KC_NO, KC_NO, KC_NO,
       KC_NO, KC_NO, KC_NO, KC_NO, KC_NO,
       KC_NO, KC_NO, KC_NO, KC_NO, KC_RCTL, KC_NO
),
[QWER] = LAYOUT_ergodox(
        KC_ESC, KC_1, KC_2, KC_3, KC_4, KC_5, KC_GRV,
        KC_TAB, KC_Q, KC_W, KC_E, KC_R, KC_T, KC_BSLS,
        KC_AMPR, KC_A, KC_S, KC_D, KC_F, KC_G,
        KC_LSFT, KC_Z, KC_X, KC_C, KC_V, KC_B, KC_QUOT,
        KC_BSLS, KC_LCTL, KC_LGUI, KC_RALT, KC_APP,
        KC_LBRC, KC_HOME, KC_PGUP, KC_SPC, KC_LSFT, KC_PGDN,
        OSL(FNLR), KC_6, KC_7, KC_8, KC_9, KC_0, KC_BSPC,
        KC_MINS, KC_Y, KC_U, KC_I, KC_O, KC_P, KC_SLSH,
        KC_H, KC_J, KC_K, KC_L, KC_SCLN, KC_ENT,
        KC_EQL, KC_N, KC_M, KC_COMM, KC_DOT, KC_SLSH, KC_RSFT,
        KC_UP, KC_DOWN, KC_LEFT, KC_RIGHT, TO(BASE),
        KC_END, KC_INS, KC_DEL, KC_RGHT, KC_ENT, KC_SPC
)
};
"#;
        let mut tester = Tester {
            init_started: true,
            ..Default::default()
        };
        tester.apply_import(&ctx, "VegaDeftwing.c", src);
        assert_eq!(tester.doc.board.id, Some(BoardId::Ergodox));

        // Unshifted Digit7 lights KC_7 (#40) and NOT KC_AMPR (#26)
        tester.record("Digit7".into(), true);
        assert!(
            tester
                .doc
                .match_state(0, 40, &tester.down, &tester.hits)
                .tap_held
        );
        assert!(
            !tester
                .doc
                .match_state(0, 26, &tester.down, &tester.hits)
                .tap_held
        );
        // ShiftLeft + Digit7 highlights KC_AMPR (#26)
        tester.record("ShiftLeft".into(), true);
        assert!(
            tester
                .doc
                .match_state(0, 26, &tester.down, &tester.hits)
                .tap_held
        );
        tester.stop();

        // Unshifted Digit9 does not falsely highlight SC_LSPO (#20); ShiftLeft holds it; Shift+9 taps it
        tester.record("Digit9".into(), true);
        assert!(
            !tester
                .doc
                .match_state(0, 20, &tester.down, &tester.hits)
                .tap_held
        );
        tester.stop();
        tester.record("ShiftLeft".into(), true);
        let m_shift = tester.doc.match_state(0, 20, &tester.down, &tester.hits);
        assert!(m_shift.hold_held && !m_shift.tap_held);
        tester.record("Digit9".into(), true);
        assert!(
            tester
                .doc
                .match_state(0, 20, &tester.down, &tester.hits)
                .tap_held
        );
        tester.stop();

        // Virtual layer sim: click #38 (OSL(FNLR)) -> layer 2; click #38 (TO(BASE)) -> layer 0; click #69 (TT(QWER)) -> layer 1
        tester.handle_test_layer_click(38);
        assert_eq!(tester.effective_test_layer().0, 2);
        tester.handle_test_layer_click(38);
        assert_eq!(tester.effective_test_layer().0, 0);
        tester.handle_test_layer_click(69);
        assert_eq!(tester.effective_test_layer().0, 1);
        tester.reset_sim_layers();
        assert_eq!(tester.effective_test_layer().0, 0);

        for mode in [Mode::Test, Mode::Edit] {
            tester.mode = mode;
            tester.selected_key = Some(38);
            let mut raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1100., 800.))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw.take(), |ui| tester.show(ui));
            out.textures_delta.clear();
        }
    }
}
