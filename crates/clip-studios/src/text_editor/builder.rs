//! Source-backed design surfaces. A worker indexes one immutable revision.
//! Gestures return a single draft for the text session's existing undo and save.
use crate::shell::StudioPanelLayout;
use clip_ui::buttons::ButtonRole;
use egui::{self, Align2, FontId, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use little_clip_core::{
    BackgroundJobs, JobError, diagram::Format, jobs::task::Task, palette::AppPalette,
};
use std::{ops::Range, sync::Arc, time::Duration};

mod activity;
mod architecture;
mod ascii;
mod bit_grid;
mod block_grid;
mod blocks;
mod canvas;
pub(super) use canvas::Shape as CanvasShape;
mod chart;
use egui::Vec2;
mod drawing;
pub(super) use drawing::drag_arrow;
mod graph;
mod history;
mod layout;
mod machine;
mod mindmap;
mod numbers;
mod packet;
mod pie;
mod pikchr;
mod ports;
mod quadrant;
mod radar;
mod requirements;
mod sankey;
mod schedule;
mod schema;
mod slots;
pub(super) mod starters;
mod storyboard;
mod topology;
mod treemap;
mod validation;
mod wave;
mod xy;

#[derive(Default, Copy, Clone, PartialEq, Eq)]
pub(super) enum Pane {
    #[default]
    Canvas,
    Inspect,
    Rendered,
    Source,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Arrangement {
    Preview,
    Inspector,
    Tabs,
}

impl Arrangement {
    fn for_size(format: Format, available: Vec2) -> Self {
        // Grids and charts own their controls. The chart preview also
        // receives fields dragged across from the designer.
        match format {
            Format::Vega | Format::VegaLite | Format::Goat | Format::Ditaa | Format::Svgbob => {
                Self::Preview
            }
            _ if available.x < 760. || available.y < 344. => Self::Tabs,
            _ => Self::Inspector,
        }
    }
}

#[derive(Default)]
pub(super) struct Builder {
    revision: Option<Arc<str>>,
    checked: Option<crate::diagram_preview::Pixels>,
    format: Option<Format>,
    reveal: Option<Range<usize>>,
    proposal: Option<validation::Proposal>,
    pub error: Option<String>,
    notices: bool,
    parsing: Option<Task<Result<Design, String>>>,
    design: Option<Result<Design, String>>,
    pub(super) pane: Pane,
    pub full: bool,
    tools: ascii::Tools,
    view: canvas::View,
    output: canvas::View,
    chart_cursor: chart::Cursor,
    page: Option<usize>,
}

enum Design {
    Drawing(Box<dyn drawing::Surface>),
    Layout(layout::Book),
    Pikchr(Box<pikchr::Figure>),
    Ports(Box<ports::Ports>),
    Schema(Box<schema::Schema>),
    Grid(ascii::Grid),
    Chart(Box<chart::Chart>),
    Graph(Box<graph::Graph>),
}

fn mermaid_header(s: &str) -> Option<(&str, Range<usize>)> {
    little_clip_core::diagram::mermaid::header(s, 80).map(|h| (h.family, h.line))
}

fn mermaid_family(s: &str) -> &str {
    mermaid_header(s).map_or("", |(family, _)| family)
}

fn sequence(format: Format, source: &str) -> bool {
    match format {
        Format::Seqdiag => true,
        Format::Plantuml => !source.contains("<C4/"),
        Format::Mermaid => mermaid_family(source) == "sequenceDiagram",
        _ => false,
    }
}

pub(super) fn title(format: Format, source: &str) -> Option<&'static str> {
    use Format::*;
    if let Some(kind) = drawing::kind(format, source) {
        return Some(kind.title);
    }
    if let Some(lang) = schema::language(format, source) {
        return Some(lang.title());
    }
    Some(match format {
        Umlet | Drawio | Bpmn => "Layout canvas",
        Pikchr => "Figure",
        Symbolator => "Ports",
        Goat | Ditaa | Svgbob => "Character canvas",
        Vega | VegaLite => "Chart designer",
        _ if sequence(format, source) => "Sequence editor",
        Tikz => "Figure",
        D2 | Graphviz | Blockdiag | Actdiag | Lini | Plantuml | Structurizr => "Graph",
        _ => return None,
    })
}

impl Design {
    fn parse(format: Format, source: &str) -> Result<Self, String> {
        if source.len() > 256 * 1024 {
            return Err("Design view supports files up to 256 KiB.".into());
        }
        if let Some(kind) = drawing::kind(format, source) {
            return (kind.parse)(format, source).map(Self::Drawing);
        }
        use Format::*;
        match format {
            _ if schema::language(format, source).is_some() => {
                schema::Schema::parse(format, source)
                    .map(Box::new)
                    .map(Self::Schema)
            }
            Symbolator => ports::Ports::parse(source).map(Box::new).map(Self::Ports),
            Pikchr => pikchr::Figure::parse(source).map(Self::Pikchr),
            Umlet | Drawio | Bpmn => layout::Book::parse(format, source).map(Self::Layout),
            Goat | Ditaa | Svgbob => ascii::Grid::parse(format, source).map(Self::Grid),
            Vega | VegaLite => chart::Chart::parse(format, source)
                .map(Box::new)
                .map(Self::Chart),
            _ => graph::Graph::parse(format, source)
                .map(Box::new)
                .map(Self::Graph),
        }
    }
}

impl Builder {
    pub fn suspend(&mut self) {
        self.parsing = None;
        self.checked = None;
        self.cancel_gesture();
    }

    fn handle_escape(&mut self, ui: &Ui) {
        // An idle surface leaves Escape for the host. Consume a held
        // gesture before processing release so it cannot commit an edit.
        if !ui.is_enabled() || !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            return;
        }
        let editing = match &self.design {
            Some(Ok(Design::Drawing(surface))) => surface.owns_escape(),
            Some(Ok(Design::Layout(book))) => book.owns_escape(),
            Some(Ok(Design::Ports(data))) => data.owns_escape(),
            Some(Ok(Design::Graph(graph))) => graph.owns_escape(),
            Some(Ok(Design::Schema(schema))) => schema.owns_escape(),
            _ => false,
        };
        if ui.input_mut(|i| {
            (editing || i.pointer.primary_down() || i.pointer.primary_released())
                && i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
        }) {
            self.cancel_gesture();
            ui.ctx().request_repaint();
        }
    }

    fn cancel_gesture(&mut self) {
        self.tools.cancel();
        match &mut self.design {
            Some(Ok(Design::Drawing(data))) => data.cancel(),
            Some(Ok(Design::Ports(data))) => data.cancel(),
            Some(Ok(Design::Pikchr(data))) => data.cancel(),
            Some(Ok(Design::Schema(data))) => data.cancel(),
            Some(Ok(Design::Graph(graph))) => graph.cancel(),
            Some(Ok(Design::Chart(chart))) => chart.cancel(),
            Some(Ok(Design::Layout(plan))) => plan.cancel(),
            _ => {}
        }
    }

    fn sync(&mut self, ui: &mut Ui, format: Format, source: &str) {
        if self.revision.as_deref() != Some(source) || self.format != Some(format) {
            self.page = match &self.design {
                Some(Ok(Design::Layout(book))) => Some(book.current()),
                Some(Ok(Design::Ports(pages))) => Some(pages.current()),
                _ => self.page,
            };
            self.format = Some(format);
            self.suspend();
            self.design = None;
            self.reveal = None;
            self.error = None;
            self.revision = Some(Arc::from(source));
        }
        if let Some(result) = self.parsing.as_ref().and_then(Task::poll) {
            self.parsing = None;
            self.design = match result {
                Ok(mut design) => {
                    if let Some(page) = self.page.take() {
                        match &mut design {
                            Ok(Design::Layout(book)) => book.choose(page),
                            Ok(Design::Ports(ports)) => ports.choose(page),
                            _ => {}
                        }
                    }
                    Some(design)
                }
                Err(JobError::QueueFull) => None,
                Err(error) => Some(Err(error.to_string())),
            };
        }
        if self.design.is_none() {
            self.parsing
                .get_or_insert_with(|| Design::index(format, self.revision.clone().unwrap()));
            ui.ctx().request_repaint_after(Duration::from_millis(30));
        }
    }

    fn show(
        &mut self,
        ui: &mut Ui,
        source: &str,
        palette: &AppPalette,
        frame: Option<&crate::diagram_preview::NativeFrame>,
        preview: &mut crate::diagram_preview::Preview,
    ) -> Option<String> {
        self.handle_escape(ui);
        match self.pane {
            Pane::Inspect => return self.inspector(ui, palette, source),
            Pane::Rendered => {
                self.rendered(ui, self.format?, source, preview, palette);
                return None;
            }
            Pane::Canvas | Pane::Source => {}
        }
        let mut edit = None;
        if let Some(Ok(design)) = self.design.as_mut() {
            let page = drawing::plane::Page {
                source,
                palette,
                frame,
                failed: preview.failed(),
            };
            let draft = match design {
                Design::Drawing(data) => {
                    if let Some(frame) = frame.filter(|f| f.fresh) {
                        data.rendered(frame.geometry.as_deref());
                    }
                    Some(data.show(ui, source, palette, &mut self.view))
                }
                Design::Pikchr(data) => Some(data.show(ui, &mut self.view, page)),
                Design::Ports(data) => Some(data.show(ui, &mut self.view, page)),
                Design::Graph(graph) if graph.sequence => {
                    Some(graph.sequence_surface(ui, source, palette, &mut self.view))
                }
                Design::Graph(graph) => Some(graph.surface(ui, &mut self.view, page)),
                Design::Grid(grid) => {
                    return self
                        .tools
                        .show(ui, grid, source, palette)
                        .filter(|edit| edit != source);
                }
                Design::Layout(plan) => Some(plan.show(ui, source, palette, &mut self.view)),
                Design::Schema(schema) => Some(schema.show(ui, source, palette, &mut self.view)),
                _ => None,
            };
            if let Some(mut changed) = draft {
                if !self.view.docked {
                    changed = self.inspector(ui, palette, source).or(changed);
                }
                return changed.filter(|s| s != source);
            }
        }
        egui::ScrollArea::vertical()
            .id_salt("design_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(6.);
                edit = match self.design.as_mut() {
                    None => {
                        ui.spinner();
                        None
                    }
                    Some(Err(_)) => unreachable!("Read-only diagrams use the rendered view"),
                    Some(Ok(Design::Schema(_) | Design::Drawing(_))) => unreachable!(),
                    Some(Ok(Design::Ports(_) | Design::Pikchr(_))) => unreachable!(),
                    Some(Ok(Design::Layout(_))) => unreachable!(),
                    Some(Ok(Design::Grid(_))) => unreachable!(),
                    Some(Ok(Design::Chart(chart))) => {
                        chart.show(ui, source, palette, &mut self.chart_cursor)
                    }
                    Some(Ok(Design::Graph(_))) => unreachable!(),
                };
            });
        edit.filter(|s| s != source)
    }
}

impl super::Editor {
    pub(super) fn designer(
        &mut self,
        ui: &mut Ui,
        palette: &AppPalette,
        format: Format,
        preview: &mut crate::diagram_preview::Preview,
        title: &str,
    ) {
        let id = self.id;
        let arrangement = Arrangement::for_size(format, ui.available_size());
        ui.horizontal_wrapped(|ui| {
            self.builder
                .get_or_insert_default()
                .toolbar(ui, format, title, preview, arrangement);
            self.history_ui(ui, id, palette);
        });
        let builder = self.builder.get_or_insert_default();
        let source = builder.pane == Pane::Source;
        if !source {
            builder.sync(ui, format, &self.text);
            if let Some(Err(message)) = &builder.design {
                // A valid document can exceed the edit index or use syntax
                // that the renderer supports but the canvas cannot modify.
                ui.horizontal_wrapped(|ui| {
                    edit_limitation(ui, message);
                    if ui
                        .add(
                            ButtonRole::Secondary
                                .button("Edit in Source", palette)
                                .compact(),
                        )
                        .clicked()
                    {
                        builder.pane = Pane::Source;
                    }
                });
                builder.rendered(ui, format, &self.text, preview, palette);
                return;
            }
        }
        let native = builder.native(format);
        if builder.busy() {
            ui.disable();
        }
        let layout = builder.layout(ui, palette, arrangement);
        let frame = builder.native_frame(ui, preview, format, &self.text, layout.right.is_some());
        let mut changed = None;
        StudioPanelLayout::show_region(ui, layout.center, |ui| {
            if source {
                let builder = self.builder.as_mut().unwrap();
                builder.suspend();
                let range = builder.reveal.take();
                self.reveal_source(ui, id, range);
                self.source_ui(ui, palette, Some(format), id);
            } else {
                changed = self.builder.as_mut().unwrap().show(
                    ui,
                    &self.text,
                    palette,
                    frame.as_ref(),
                    preview,
                );
            }
        });
        let builder = self.builder.as_mut().unwrap();
        if let Some(right) = layout.right {
            StudioPanelLayout::show_region(ui, right, |ui| {
                changed = builder
                    .sidebar(ui, format, &self.text, preview, palette, native)
                    .or(changed.take());
            });
        }
        if native && builder.notes_open(preview) {
            crate::diagram_preview::show_notices(ui, layout.center, |ui| preview.status_ui(ui));
        }
        if let Some(edit) = changed.filter(|s| s != &self.text) {
            if builder.needs_validation() {
                builder.propose(ui.ctx(), format, &self.text, edit);
            } else {
                self.apply_graphical_edit(ui.ctx(), id, edit);
            }
        } else if builder.reveal.is_some() {
            builder.pane = Pane::Source;
            ui.ctx().request_repaint();
        }
    }
}

impl Builder {
    fn toolbar(
        &mut self,
        ui: &mut Ui,
        format: Format,
        title: &str,
        preview: &crate::diagram_preview::Preview,
        arrangement: Arrangement,
    ) {
        ui.strong(format.name());
        ui.separator();
        let read_only = matches!(self.design, Some(Err(_)));
        let compact = arrangement == Arrangement::Tabs;
        if (!compact || read_only) && matches!(self.pane, Pane::Inspect | Pane::Rendered) {
            self.pane = Pane::Canvas;
        }
        ui.selectable_value(&mut self.pane, Pane::Canvas, title);
        if compact && !read_only {
            ui.selectable_value(&mut self.pane, Pane::Inspect, "Inspect")
                .on_hover_text("Edit the selection and browse the outline");
            ui.selectable_value(&mut self.pane, Pane::Rendered, "Rendered")
                .on_hover_text("See the rendered draft at full width");
        }
        ui.selectable_value(&mut self.pane, Pane::Source, "Source");
        if self.pane != Pane::Source && read_only {
            return;
        }
        let native = self.native(format);
        if native {
            preview.status_button(ui, &mut self.notices);
        }
        if !compact {
            ui.checkbox(
                &mut self.full,
                if native {
                    "Wide canvas"
                } else {
                    "Hide preview"
                },
            );
        }
        ui.separator();
    }

    fn notes_open(&self, preview: &crate::diagram_preview::Preview) -> bool {
        preview.failed() || preview.has_status() && self.notices
    }

    fn native_frame(
        &mut self,
        ui: &mut Ui,
        preview: &mut crate::diagram_preview::Preview,
        format: Format,
        source: &str,
        sidebar: bool,
    ) -> Option<crate::diagram_preview::NativeFrame> {
        if let Some(pixels) = self.checked.take()
            && self.format == Some(format)
            && self.revision.as_deref() == Some(source)
        {
            preview.accepted(ui.ctx(), format, source, pixels);
        }
        let inspect_services = self.pane == Pane::Canvas
            && self.view.docked
            && format == Format::Mermaid
            && mermaid_family(source) == "architecture-beta";
        if self.native(format) || inspect_services {
            preview.native_frame(ui, format, source)
        } else {
            if !sidebar && self.pane != Pane::Rendered {
                preview.suspend();
            }
            None
        }
    }
    fn native(&self, format: Format) -> bool {
        matches!(self.pane, Pane::Canvas | Pane::Inspect)
            && (matches!(format, Format::Pikchr | Format::Symbolator)
                || matches!(
                    format,
                    Format::Lini
                        | Format::Tikz
                        | Format::Graphviz
                        | Format::D2
                        | Format::Blockdiag
                        | Format::Actdiag
                ) && !self.view.schematic
                    && !self.view.matrix)
    }
    fn layout(
        &mut self,
        ui: &mut Ui,
        palette: &AppPalette,
        arrangement: Arrangement,
    ) -> crate::shell::StudioPanelRects {
        let graph = arrangement != Arrangement::Preview && self.pane != Pane::Source;
        let compact = arrangement == Arrangement::Tabs;
        let layout = StudioPanelLayout {
            right: !compact && !self.full,
            right_width: ui.available_width() * if graph { 0.32 } else { 0.42 },
            ..Default::default()
        }
        .allocate_resizable(
            ui,
            palette,
            if graph {
                "diagram_graph"
            } else {
                "diagram_builder"
            },
        );
        self.view.docked = graph && (compact || layout.right.is_some());
        layout
    }
    fn inspector(&mut self, ui: &mut Ui, palette: &AppPalette, s: &str) -> Option<String> {
        let native = self.format.is_some_and(|format| self.native(format));
        let design = self.design.as_mut()?.as_mut().ok()?;
        let selection = match design {
            Design::Drawing(data) => data.selected(),
            Design::Pikchr(data) => data.selection(),
            Design::Ports(data) => data.selected(),
            Design::Graph(g) => g.board.selected,
            Design::Schema(d) => d.board.selected,
            Design::Layout(plan) => plan.selected(),
            _ => return None,
        };
        let height = if self.view.docked && !native && self.pane != Pane::Inspect {
            (ui.available_height() * 0.49).max(90.)
        } else {
            ui.available_height()
        };
        let edit = egui::ScrollArea::vertical()
            .id_salt(("diagram_inspector", selection))
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(6.);
                let mut panel = drawing::Inspector {
                    source: s,
                    palette,
                    view: &mut self.view,
                    reveal: &mut self.reveal,
                };
                match design {
                    Design::Drawing(data) => data.properties(ui, &mut panel),
                    Design::Pikchr(data) => data.properties(ui, &mut panel),
                    Design::Ports(data) => data.properties(ui, &mut panel),
                    Design::Graph(g) if g.sequence => g.sequence_inspector(ui, panel),
                    Design::Graph(g) => g.properties(ui, panel),
                    Design::Schema(d) => d.properties(ui, panel),
                    Design::Layout(plan) => plan.properties(ui, s, palette, panel.reveal),
                    _ => None,
                }
            })
            .inner;
        if self.view.docked && self.pane != Pane::Inspect {
            ui.separator();
        }
        edit
    }
}

fn units(count: usize, name: &str) -> String {
    format!("{count} {name}{}", if count == 1 { "" } else { "s" })
}
fn outline_heading(ui: &mut Ui, noun: &str, n: usize, links: usize) {
    ui.horizontal(|ui| {
        ui.strong("Outline");
        ui.small(format!("{}   ·   {}", units(n, noun), units(links, "link")));
    });
}

// Keep both trimmed text offsets and complete statement ranges. Removing
// a line must consume its original terminator, including CRLF.
type Statement<'a> = (&'a str, usize, Range<usize>);

fn statements(source: &str) -> impl Iterator<Item = Statement<'_>> {
    source.split_inclusive('\n').scan(0, |offset, raw| {
        let first = *offset;
        *offset += raw.len();
        Some((raw.trim(), *offset - raw.trim_start().len(), first..*offset))
    })
}

// For Mermaid families with a single record per line. Keep offsets in
// the original source, including any front matter and line terminators.
fn mermaid_rows(source: &str) -> Option<impl Iterator<Item = Statement<'_>>> {
    let (_, header) = mermaid_header(source)?;
    Some(statements(source).filter(move |(text, _, line)| {
        line.start >= header.end && !text.is_empty() && !text.starts_with("%%")
    }))
}

fn trimmed(s: &str, span: Range<usize>) -> Range<usize> {
    let text = &s[span.clone()];
    let start = span.end - text.trim_start().len();
    start..start + text.trim().len()
}

fn replace(source: &str, range: Range<usize>, text: &str) -> String {
    let mut result = source.to_owned();
    result.replace_range(range, text);
    result
}

// Apply disjoint source ranges from right to left. Insertion offsets and
// field spans are always relative to the same immutable revision.
fn patches(s: &str, mut changes: Vec<(Range<usize>, String)>) -> String {
    // Builders emit coincident insertions from right to left.
    changes.reverse();
    little_clip_core::diagram::apply_edits(s, changes).unwrap_or_else(|_| s.to_owned())
}

fn swap(s: &str, [first, last]: [Range<usize>; 2]) -> String {
    let content = |r: Range<usize>| r.start..r.start + s[r].trim_end_matches(['\r', '\n']).len();
    let (first, last) = (content(first), content(last));
    patches(
        s,
        vec![
            (last.clone(), s[first.clone()].into()),
            (first, s[last].into()),
        ],
    )
}

fn newline(source: &str) -> &'static str {
    if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

fn insert(source: &str, at: usize, statement: &str) -> String {
    let nl = newline(source);
    let prefix = if at > 0 && !source[..at].ends_with('\n') {
        nl
    } else {
        ""
    };
    replace(source, at..at, &format!("{prefix}{statement}{nl}"))
}

fn simple_identifier(v: &str) -> bool {
    v.starts_with(|c: char| c.is_ascii_alphabetic())
        && v.chars().all(|c| c == '_' || c.is_ascii_alphanumeric())
}

fn edit_limitation(ui: &mut Ui, message: &str) {
    let message = message.trim();
    if !message.contains('\n') && message.chars().count() <= 120 {
        ui.label(message);
        return;
    }
    // DBML and other parsers put a source excerpt above the explanation.
    // Keep the excerpt available without displacing the whole drawing.
    let reason = message.lines().next_back().unwrap_or(message).trim();
    ui.label(short(reason.strip_prefix("= ").unwrap_or(reason), 120));
    ui.menu_button("Details", |ui| {
        ui.set_max_width(520.);
        egui::ScrollArea::vertical()
            .max_height(200.)
            .show(ui, |ui| {
                ui.monospace(message);
            });
    });
}

pub(super) fn short(label: &str, count: usize) -> String {
    let mut chars = label.chars();
    let mut text: String = chars.by_ref().take(count).collect();
    if chars.next().is_some() {
        text.push('…');
    }
    text
}

fn plain(text: &str) -> bool {
    !text.trim().is_empty()
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || " _.-?!/".contains(c))
}

pub(super) fn text_field(
    ui: &mut Ui,
    draft: &mut String,
    hint: &str,
    focus: &mut bool,
    width: f32,
    limit: usize,
) -> bool {
    let mut field = egui::TextEdit::singleline(draft)
        .hint_text(hint)
        .desired_width(width)
        .char_limit(limit)
        .show(ui);
    if std::mem::take(focus) {
        clip_ui::ui_ext::focus_text(ui.ctx(), &mut field, draft.chars().count());
    }
    field.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

fn field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) {
    ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(hint)
            .desired_width(width)
            .char_limit(80),
    );
}

fn action(ui: &mut Ui, palette: &AppPalette, label: &str, valid: bool) -> bool {
    ui.add_enabled(valid, ButtonRole::Primary.button(label, palette).compact())
        .clicked()
}

impl Builder {
    fn sidebar(
        &mut self,
        ui: &mut Ui,
        format: Format,
        source: &str,
        preview: &mut crate::diagram_preview::Preview,
        palette: &AppPalette,
        native: bool,
    ) -> Option<String> {
        let mut edit = None;
        if self.view.docked {
            edit = self.inspector(ui, palette, source);
        }
        if native {
            return edit;
        }
        let area = self.rendered(ui, format, source, preview, palette);
        if self.pane == Pane::Canvas
            && let Some(Ok(Design::Chart(chart))) = &self.design
        {
            edit = chart
                .drop_zones(ui, area, source, palette, &self.chart_cursor)
                .or(edit);
        }
        edit
    }
    fn rendered(
        &mut self,
        ui: &mut Ui,
        format: Format,
        s: &str,
        preview: &mut crate::diagram_preview::Preview,
        p: &AppPalette,
    ) -> Rect {
        let frame = preview.native_frame(ui, format, s);
        ui.horizontal_wrapped(|ui| {
            ui.strong("Rendered");
            self.output.controls(ui, p);
            preview.status_button(ui, &mut self.notices);
        });
        preview.chart_controls(ui, p);
        if self.notes_open(preview) {
            egui::ScrollArea::vertical()
                .id_salt("render_notices")
                .max_height(ui.available_height() * 0.30)
                .show(ui, |ui| preview.status_ui(ui));
        }
        let (r, response) = ui.allocate_exact_size(
            ui.available_size().max(Vec2::splat(1.)),
            Sense::click_and_drag(),
        );
        let Some(frame) = frame else {
            if !preview.failed() {
                let side = crate::ui_ext::CONTROL_ICON_SIZE
                    .min(r.width())
                    .min(r.height());
                egui::Spinner::new()
                    .paint_at(ui, Rect::from_center_size(r.center(), Vec2::splat(side)));
            }
            return r;
        };
        self.output.update(ui, &response, frame.layout, 8.);
        if response.double_clicked() {
            self.output.reset();
        }
        if response.dragged_by(egui::PointerButton::Primary) {
            self.output.pan(response.drag_delta());
        }
        let image = self.output.image(frame.layout, r);
        let paint = ui.painter_at(r);
        paint.rect_filled(r, 4., egui::Color32::WHITE);
        frame.paint(ui, r, image, Default::default(), egui::Color32::WHITE);
        crate::diagram_preview::paint_updating_badge(
            &paint,
            ui,
            r,
            !frame.fresh && !preview.failed(),
            "Updating…",
            "design_output",
            p,
        );
        response
            .on_hover_cursor(egui::CursorIcon::Grab)
            .on_hover_text("Scroll to zoom · Drag to pan · Double-click to fit");
        r
    }
}

fn show_source(
    ui: &mut Ui,
    p: &AppPalette,
    s: &str,
    r: Range<usize>,
    reveal: &mut Option<Range<usize>>,
) {
    let line = 1 + s[..r.start].bytes().filter(|&b| b == b'\n').count();
    if ui
        .add(
            ButtonRole::Secondary
                .button(format!("Line {line}"), p)
                .compact(),
        )
        .on_hover_text("Select this statement in Source")
        .clicked()
    {
        *reveal = Some(r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn render(format: Format, source: &str) {
        clip_diagrams::diagram::render_fixture(format, source, None)
            .unwrap_or_else(|e| panic!("{format:?}: {source}\n{e}"));
    }

    fn indexed(format: Format, source: &str) -> Builder {
        Builder {
            revision: Some(Arc::from(source)),
            format: Some(format),
            design: Some(Ok(Design::parse(format, source).unwrap())),
            ..Default::default()
        }
    }

    #[test]
    fn compact_inspector_shares_selection_and_source_stays_open_after_resize() {
        let ctx = egui::Context::default();
        let format = Format::Graphviz;
        let mut builder = indexed(format, "digraph { a -> b }");
        let Some(Ok(Design::Graph(graph))) = &mut builder.design else {
            panic!()
        };
        graph.board.selected = Some(1.into());
        let preview = Default::default();
        let palette =
            AppPalette::for_appearance(little_clip_core::config::WorkbenchAppearance::Dark);
        let narrow = vec2(620., 480.);
        let wide = vec2(1024., 600.);
        for (size, initial, expected, sidebar) in [
            (narrow, Pane::Inspect, Pane::Inspect, false),
            (vec2(1024., 260.), Pane::Rendered, Pane::Rendered, false),
            (wide, Pane::Rendered, Pane::Canvas, true),
            (narrow, Pane::Source, Pane::Source, false),
            (wide, Pane::Source, Pane::Source, true),
        ] {
            builder.pane = initial;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            };
            clip_ui::test_support::run_ui(&ctx, input, |ui| {
                let mode = Arrangement::for_size(format, ui.available_size());
                ui.horizontal(|ui| builder.toolbar(ui, format, "Graph", &preview, mode));
                let layout = builder.layout(ui, &palette, mode);
                assert!(builder.pane == expected);
                assert_eq!(layout.right.is_some(), sidebar);
                assert_eq!(builder.view.docked, expected != Pane::Source);
                let Some(Ok(Design::Graph(graph))) = &builder.design else {
                    panic!()
                };
                assert_eq!(graph.board.selected, Some(1.into()));
            });
        }
        for format in [Format::Vega, Format::VegaLite, Format::Svgbob] {
            assert!(Arrangement::for_size(format, narrow) == Arrangement::Preview);
        }
    }

    #[test]
    fn batch_edits_preserve_untouched_utf8_and_the_order_of_coincident_insertions() {
        let s = "x → y\r\n";
        let edits = vec![
            (6..7, "target".into()),
            (0..1, "start".into()),
            (7..7, ")".into()),
            (7..7, "(".into()),
        ];
        assert_eq!(patches(s, edits), "start → target()\r\n");
        for invalid in [3..4, 4..10, 8..18, 1..5] {
            assert_eq!(
                patches(s, vec![(0..2, "a".into()), (invalid, "b".into())]),
                s
            );
        }
    }

    #[test]
    fn an_armed_graph_connection_owns_one_escape_and_an_idle_board_leaves_it_for_the_host() {
        let mut builder = indexed(Format::Graphviz, "digraph { a -> b }");
        let Some(Ok(Design::Graph(graph))) = &mut builder.design else {
            panic!()
        };
        graph.board.connect = Some(0.into());
        let ctx = egui::Context::default();
        for idle in [false, true] {
            let input = clip_ui::test_support::key(egui::Key::Escape, egui::Modifiers::NONE);
            let _ = clip_ui::test_support::run_frame(&ctx, input, |ctx| {
                ctx.root_ui(|ui| {
                    builder.handle_escape(ui);
                    assert_eq!(ui.input(|i| i.key_pressed(egui::Key::Escape)), idle);
                })
            });
        }
    }

    #[test]
    fn a_held_canvas_gesture_owns_escape() {
        use egui::{Event, Key, Modifiers, PointerButton};
        let source = include_str!("../../../../docs/examples/diagrams/changes.mermaid");
        let format = Format::Mermaid;
        let palette =
            AppPalette::for_appearance(little_clip_core::config::WorkbenchAppearance::Dark);
        for pressed in [true, false] {
            let ctx = egui::Context::default();
            let mut builder = indexed(format, source);
            let mut input = egui::RawInput::default();
            if pressed {
                input.events.push(Event::PointerButton {
                    pos: pos2(155., 162.),
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                });
            }
            input.events.push(Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
            clip_ui::test_support::run_ui(&ctx, input, |ui| {
                builder.sync(ui, format, source);
                let draft = builder.show(ui, source, &palette, None, &mut Default::default());
                assert!(draft.is_none());
                assert_eq!(ui.input(|i| i.key_pressed(Key::Escape)), !pressed);
            });
        }
    }
}
