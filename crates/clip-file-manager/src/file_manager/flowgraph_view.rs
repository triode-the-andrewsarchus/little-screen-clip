//! Saved GNU Radio topology and inspected block settings.

mod canvas;
mod rate_overlay;
pub(super) mod strip;

use crate::file_manager::navigation::{self, Wheel};
use crate::{file_source::ReadCheck, ui_appearance::WorkbenchColors};
use canvas::{Camera, Highlights, Scene};
use egui::{PointerButton, ScrollArea, Sense, Ui, Vec2, vec2};
use little_clip_core::{
    engineering::flowgraph::{self, Direction, Endpoint, Graph, Layout, Preview, Setting, Step},
    palette::AppPalette,
};
use std::{path::Path, sync::atomic::AtomicBool};

const TRACE_LIMIT: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Selection {
    Block(usize),
    Wire(usize),
}

pub(super) struct Viewer {
    graph: Graph,
    layout: Layout,
    camera: Camera,
    selected: Option<Selection>,
    reveal: Option<Selection>,
    trace_direction: Option<Direction>,
    trace_steps: Vec<Step>,
    trace_blocks: Vec<bool>,
    trace_connections: Vec<bool>,
    query: String,
    matches: Vec<usize>,
    search_marks: Vec<bool>,
    rates: rate_overlay::Overlay,
    show_rates: bool,
    show_rate_checks: bool,
    rate_check: Option<(Selection, Camera)>,
}

impl Viewer {
    pub fn load(path: &Path, cancel: &AtomicBool) -> Result<Self, String> {
        let graph = guarded(path, cancel, flowgraph::read)?;
        let layout = graph.layout();
        let selected = graph
            .connections
            .first()
            .map(|wire| wire.source.block)
            .or_else(|| (!graph.blocks.is_empty()).then_some(0))
            .map(Selection::Block);
        let block_count = graph.blocks.len();
        let connection_count = graph.connections.len();
        let rates = rate_overlay::Overlay::new(&graph);
        Ok(Self {
            graph,
            layout,
            selected,
            camera: Camera::default(),
            reveal: None,
            trace_direction: None,
            trace_steps: Vec::new(),
            trace_blocks: vec![false; block_count],
            trace_connections: vec![false; connection_count],
            query: String::new(),
            matches: Vec::new(),
            search_marks: vec![false; block_count],
            rates,
            show_rates: false,
            show_rate_checks: false,
            rate_check: None,
        })
    }

    pub fn focus_block(&mut self, ordinal: u64) {
        if let Ok(block) = usize::try_from(ordinal)
            && block < self.graph.blocks.len()
        {
            self.select(Some(Selection::Block(block)), true);
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, close: &mut bool, palette: &AppPalette) {
        let colors = WorkbenchColors::from_palette(palette);
        let mut shell = crate::shell::StudioShell::new(
            "GNU Radio flowgraph",
            crate::icons::Icon::NodeTree,
            palette,
            close,
        );
        if !self.graph.title.is_empty() && self.graph.title != "GNU Radio flowgraph" {
            shell = shell.with_badge(&self.graph.title, None);
        }
        let version_badge = self.graph.version.as_ref().map_or_else(
            || self.graph.format.label().to_owned(),
            |version| format!("GRC {version}"),
        );
        shell = shell
            .with_badge(
                format!(
                    "{} blocks · {} connections",
                    self.graph.blocks.len(),
                    self.graph.connections.len()
                ),
                None,
            )
            .with_badge(version_badge, None);
        if self.graph.skipped_blocks > 0 || self.graph.skipped_connections > 0 {
            shell = shell.with_badge(
                format!(
                    "{} unresolved",
                    self.graph.skipped_blocks + self.graph.skipped_connections
                ),
                Some(colors.warning),
            );
        }
        let mut fit_clicked = false;
        shell.render_header(ui, |ui| {
            if ui
                .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Fit"))
                .clicked()
            {
                fit_clicked = true;
            }
        });
        if fit_clicked {
            self.camera = Camera::default();
            self.reveal = None;
        }
        self.toolbar(ui);
        let size = ui.available_size_before_wrap();
        if size.x >= 680.0 {
            let default_w = (size.x * 0.28).clamp(220.0, 380.0);
            let max_w = (size.x * 0.55).max(240.0);
            egui::Panel::right("flowgraph_inspector")
                .resizable(true)
                .default_size(default_w)
                .size_range(180.0..=max_w)
                .show(ui, |ui| {
                    let h = ui.available_height().max(120.0);
                    self.inspector(ui, h);
                });
            let canvas_size = ui.available_size().max(vec2(100.0, 120.0));
            self.canvas(ui, canvas_size, colors);
        } else {
            let canvas_height = (size.y * 0.57).max(100.0);
            self.canvas(ui, vec2(size.x, canvas_height), colors);
            self.inspector(ui, (size.y - canvas_height).max(76.0));
        }
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let query = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .id_salt("flowgraph-search")
                    .hint_text("Find block or type")
                    .char_limit(192)
                    .desired_width(170.0),
            );
            if query.changed() {
                self.search();
            }
            if query.lost_focus()
                && ui.input(|input| input.key_pressed(egui::Key::Enter))
                && let Some(&block) = self.matches.first()
            {
                self.select(Some(Selection::Block(block)), true);
            }
            ui.separator();
            let last = self.trace_direction;
            clip_ui::buttons::choice(ui, &mut self.trace_direction, None, "Direct links");
            clip_ui::buttons::choice(
                ui,
                &mut self.trace_direction,
                Some(Direction::Upstream),
                "Upstream",
            );
            clip_ui::buttons::choice(
                ui,
                &mut self.trace_direction,
                Some(Direction::Downstream),
                "Downstream",
            );
            if self.trace_direction != last {
                self.refresh_trace();
            }
            self.rate_controls(ui);
        });
    }

    fn canvas(&mut self, ui: &mut Ui, size: Vec2, colors: WorkbenchColors) {
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        match self.reveal.take() {
            Some(Selection::Block(node)) => self.camera.reveal(rect, &self.layout, node),
            Some(Selection::Wire(index)) => {
                self.camera
                    .reveal_wire(rect, &self.graph, &self.layout, index)
            }
            None => {}
        }
        if let Some((pointer, scroll)) =
            navigation::hover_wheel(ui.ctx(), rect, &response, Wheel::Observe)
            && scroll.y != 0.0
        {
            self.camera.zoom_at(rect, &self.layout, pointer, scroll.y);
        }
        if response.dragged() {
            self.camera.pan(
                self.camera.projection(rect, &self.layout),
                response.drag_delta(),
            );
        }
        if let Some((check, camera)) = &mut self.rate_check
            && self.selected == Some(*check)
        {
            *camera = self.camera;
        }
        let projection = self.camera.projection(rect, &self.layout);
        let scene = Scene {
            graph: &self.graph,
            layout: &self.layout,
        };
        let mut highlights = Highlights {
            selected: self.selected,
            traced_blocks: &self.trace_blocks,
            traced_links: &self.trace_connections,
            search: &self.search_marks,
            rates: self.show_rates.then_some(&self.rates),
            ..Default::default()
        };
        let hovered = response
            .hover_pos()
            .or_else(|| {
                response
                    .interact_pointer_pos()
                    .filter(|point| rect.contains(*point))
            })
            .and_then(|point| {
                scene
                    .pick(projection, point)
                    .map(Selection::Block)
                    .or_else(|| {
                        scene
                            .pick_wire(projection, point, &highlights)
                            .map(Selection::Wire)
                    })
            });
        if let Some(Selection::Wire(edge)) = hovered {
            highlights.hovered_wire = Some(edge);
        }
        scene.draw(
            &ui.painter_at(rect),
            rect,
            projection,
            &highlights,
            colors,
            false,
        );
        if response.clicked_by(PointerButton::Primary) {
            self.select(hovered, false);
            ui.ctx().request_repaint();
        }
        response.on_hover_ui(|ui| self.canvas_hint(ui, hovered));
    }

    fn canvas_hint(&self, ui: &mut Ui, hovered: Option<Selection>) {
        match hovered {
            Some(Selection::Block(index)) => {
                let block = &self.graph.blocks[index];
                ui.strong(&block.name);
                ui.monospace(&block.kind);
                ui.weak(block.state.label());
            }
            Some(Selection::Wire(index)) => {
                let wire = &self.graph.connections[index];
                ui.label(format!(
                    "{} · {} → {} · {}",
                    self.graph.blocks[wire.source.block].name,
                    wire.source.port,
                    self.graph.blocks[wire.sink.block].name,
                    wire.sink.port,
                ));
                if self.show_rates
                    && let Some(rate) = self.rates.wire(index)
                {
                    ui.weak(&rate.text);
                }
            }
            None => {
                ui.weak("Click a block or connection to inspect · Drag to pan · Scroll to zoom");
            }
        }
    }

    fn inspector(&mut self, ui: &mut Ui, height: f32) {
        let mut select = None;
        let top = ui.cursor().top();
        if self.show_rate_checks {
            if let Some((check, camera)) = self.rate_check
                && self.selected != Some(check)
                && ui
                    .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Back to rate check"))
                    .clicked()
            {
                self.select(Some(check), false);
                self.camera = camera;
                self.show_rates = true;
                ui.ctx().request_repaint();
            }
            if let Some(check) = self
                .rates
                .issue_list(ui, &self.graph, self.selected, height)
            {
                self.rate_check = Some((check, self.camera));
                self.show_rates = true;
                select = Some(check);
            }
            ui.separator();
        }
        self.search_results(ui, height, &mut select);
        let available = (height - (ui.cursor().top() - top)).max(32.0);
        ScrollArea::vertical()
            .id_salt(("flowgraph-inspector", self.selected))
            .max_height(available)
            .show(ui, |ui| match self.selected {
                Some(Selection::Block(index)) => self.block_inspector(ui, index, &mut select),
                Some(Selection::Wire(index)) => self.connection_inspector(ui, index, &mut select),
                None => {
                    ui.strong("Flowgraph options");
                    show_settings(ui, &self.graph.options);
                }
            });
        if let Some(selection) = select {
            self.select(Some(selection), true);
            ui.ctx().request_repaint();
        }
    }

    fn search_results(&self, ui: &mut Ui, height: f32, select: &mut Option<Selection>) {
        if self.query.trim().is_empty() {
            return;
        }
        ui.strong(format!("{} matches", self.matches.len()));
        ScrollArea::vertical()
            .id_salt("flowgraph-matches")
            .max_height((height * 0.28).clamp(38.0, 130.0))
            .show_rows(ui, 20.0, self.matches.len(), |ui, rows| {
                for row in rows {
                    let selection = Selection::Block(self.matches[row]);
                    let block = &self.graph.blocks[self.matches[row]];
                    if ui
                        .selectable_label(self.selected == Some(selection), &block.name)
                        .on_hover_text(&block.kind)
                        .clicked()
                    {
                        *select = Some(selection);
                    }
                }
            });
        ui.separator();
    }

    fn block_inspector(&self, ui: &mut Ui, index: usize, select: &mut Option<Selection>) {
        let block = &self.graph.blocks[index];
        ui.strong(&block.name);
        ui.monospace(&block.kind);
        ui.horizontal_wrapped(|ui| {
            ui.weak(block.state.label());
            if let Some(degrees) = block.rotation.filter(|rotation| *rotation != 0) {
                ui.weak(format!("{degrees}°"));
            }
        });
        if self.show_rates {
            self.rates.inspector(ui, &self.graph, index, select);
        }
        ui.separator();
        if self.trace_direction.is_none() {
            self.links_inspector(ui, index, select);
        }
        if !block.settings.is_empty() {
            ui.separator();
            show_settings(ui, &block.settings);
        }
        if self.trace_direction.is_some() {
            ui.separator();
            self.trace_inspector(ui, select);
        }
    }

    fn connection_inspector(&self, ui: &mut Ui, index: usize, select: &mut Option<Selection>) {
        let wire = &self.graph.connections[index];
        ui.strong("Connection");
        for (role, endpoint) in [("From", &wire.source), ("To", &wire.sink)] {
            self.endpoint_button(ui, role, endpoint, select);
        }
        self.rates.connection(ui, &self.graph, index, select);
        if !wire.settings.is_empty() {
            ui.separator();
            show_settings(ui, &wire.settings);
        }
        if self.trace_direction.is_some() {
            ui.separator();
            self.trace_inspector(ui, select);
        }
    }

    fn endpoint_button(
        &self,
        ui: &mut Ui,
        role: &str,
        endpoint: &Endpoint,
        select: &mut Option<Selection>,
    ) {
        let block = &self.graph.blocks[endpoint.block];
        ui.horizontal_wrapped(|ui| {
            ui.weak(role);
            if ui
                .add(
                    clip_ui::buttons::ButtonRole::Secondary
                        .for_ui(ui, &block.name)
                        .small(),
                )
                .on_hover_text(&block.kind)
                .clicked()
            {
                *select = Some(Selection::Block(endpoint.block));
            }
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("Port {}", endpoint.port)).monospace(),
                )
                .extend(),
            );
            if block.state != flowgraph::State::Enabled {
                ui.weak(block.state.label());
            }
        });
    }

    fn links_inspector(&self, ui: &mut Ui, index: usize, select: &mut Option<Selection>) {
        for (direction, name) in [
            (Direction::Upstream, "Inputs"),
            (Direction::Downstream, "Outputs"),
        ] {
            let links = self.graph.adjacent(index, direction);
            ui.weak(format!("{} {name}", links.len()));
            for &edge in links.iter().take(128) {
                self.link_row(ui, edge, direction, select);
            }
            if links.len() > 128 {
                ui.weak(format!("First 128 of {} connected ports", links.len()));
            }
        }
    }

    fn link_row(
        &self,
        ui: &mut Ui,
        index: usize,
        direction: Direction,
        select: &mut Option<Selection>,
    ) {
        let wire = &self.graph.connections[index];
        let other = match direction {
            Direction::Upstream => wire.source.block,
            Direction::Downstream => wire.sink.block,
        };
        let ports = format!("{} → {}", wire.source.port, wire.sink.port);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(
                    clip_ui::buttons::ButtonRole::Secondary
                        .for_ui(ui, ports)
                        .small(),
                )
                .on_hover_text("Inspect this connection")
                .clicked()
            {
                *select = Some(Selection::Wire(index));
            }
            let block = &self.graph.blocks[other];
            if ui
                .add(
                    clip_ui::buttons::ButtonRole::Secondary
                        .for_ui(ui, self.rate_link_label(block.name.clone(), index))
                        .small(),
                )
                .on_hover_text(&block.kind)
                .clicked()
            {
                *select = Some(Selection::Block(other));
            }
        });
    }

    fn trace_inspector(&self, ui: &mut Ui, select: &mut Option<Selection>) {
        if self.trace_steps.is_empty() {
            ui.weak("No connected blocks in this direction");
        }
        let mut last_hops = 0;
        for step in self.trace_steps.iter() {
            if last_hops != step.hops {
                ui.weak(format!(
                    "{} {}",
                    step.hops,
                    if step.hops == 1 { "hop" } else { "hops" }
                ));
                last_hops = step.hops;
            }
            let name = self.graph.blocks[step.block].name.clone();
            if ui
                .add(
                    clip_ui::buttons::ButtonRole::Secondary
                        .for_ui(ui, self.rate_link_label(name, step.connection)),
                )
                .clicked()
            {
                *select = Some(Selection::Block(step.block));
            }
        }
        if self.trace_steps.len() == TRACE_LIMIT {
            ui.weak(format!("First {TRACE_LIMIT} connected blocks"));
        }
    }

    fn select(&mut self, selection: Option<Selection>, reveal: bool) {
        self.selected = selection;
        self.reveal = selection.filter(|_| reveal);
        self.refresh_trace();
    }

    fn refresh_trace(&mut self) {
        self.trace_blocks.fill(false);
        self.trace_connections.fill(false);
        self.trace_steps = self.selected.zip(self.trace_direction).map_or_else(
            Vec::new,
            |(selection, direction)| {
                let start = match selection {
                    Selection::Block(block) => block,
                    Selection::Wire(index) => {
                        let wire = &self.graph.connections[index];
                        match direction {
                            Direction::Upstream => wire.source.block,
                            Direction::Downstream => wire.sink.block,
                        }
                    }
                };
                self.graph.trace(start, direction, TRACE_LIMIT)
            },
        );
        for step in &self.trace_steps {
            self.trace_blocks[step.block] = true;
            self.trace_connections[step.connection] = true;
        }
    }

    fn search(&mut self) {
        self.search_marks.fill(false);
        self.matches.clear();
        let query = self.query.trim().to_lowercase();
        if query.is_empty() {
            return;
        }
        for (index, block) in self.graph.blocks.iter().enumerate() {
            if block.name.to_lowercase().contains(&query)
                || block.kind.to_lowercase().contains(&query)
            {
                self.search_marks[index] = true;
                self.matches.push(index);
            }
        }
    }
}

fn show_settings(ui: &mut Ui, settings: &[Setting]) {
    if settings.is_empty() {
        return;
    }
    if ui
        .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Copy settings"))
        .clicked()
    {
        let mut output = String::new();
        for setting in settings {
            use std::fmt::Write as _;
            let suffix = if setting.shortened { "…" } else { "" };
            let _ = writeln!(output, "{} = {}{suffix}", setting.name, setting.value);
        }
        ui.ctx().copy_text(output);
    }
    setting_rows(ui, settings);
}

fn setting_rows(ui: &mut Ui, settings: &[Setting]) {
    for setting in settings {
        let boundary = setting
            .value
            .floor_char_boundary(setting.value.len().min(144));
        let abbreviated = boundary < setting.value.len() || setting.shortened;
        ui.horizontal_wrapped(|ui| {
            ui.weak(&setting.name);
            let value = &setting.value[..boundary];
            let value = if value.is_empty() { "—" } else { value };
            let response = ui.monospace(value);
            if abbreviated {
                response.on_hover_text(&setting.value);
                ui.weak("…");
            }
        });
    }
}

fn guarded<T>(
    path: &Path,
    cancel: &AtomicBool,
    read: impl FnOnce(std::fs::File, &AtomicBool) -> Result<T, String>,
) -> Result<T, String> {
    let check = ReadCheck::default();
    let (file, revision) = check.open(path, None, cancel)?;
    let loaded = read(file, cancel)?;
    revision.check()?;
    check.validate(cancel)?;
    Ok(loaded)
}

fn preview(path: &Path, cancel: &AtomicBool) -> Result<Preview, String> {
    guarded(path, cancel, flowgraph::preview)
}
