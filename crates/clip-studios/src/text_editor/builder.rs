//! Source-backed design surfaces. A worker indexes one immutable revision.
//! Gestures return a single draft for the text session's existing undo and save.
use crate::shell::StudioPanelLayout;
use clip_ui::buttons::ButtonRole;
use egui::{self, Align2, FontId, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use little_clip_core::{
    BackgroundJobs, JobError, diagram::Format, jobs::task::Task, palette::AppPalette,
};
use std::{ops::Range, sync::Arc, time::Duration};

mod ascii;
mod chart;
mod graph;
mod layout;
mod pipeline;
mod ports;
mod schema;
mod slots;
pub(super) mod starters;

#[derive(Default)]
pub(super) struct Builder {
    revision: Option<Arc<str>>,
    parsing: Option<Task<Result<Design, String>>>,
    design: Option<Result<Design, String>>,
    pub source: bool,
    pub full: bool,
    tools: ascii::Tools,
    chart_cursor: (usize, usize),
}

enum Design {
    Layout(layout::Layout),
    Pipeline(pipeline::Pipeline),
    Ports(ports::Ports),
    Schema(schema::Schema),
    Grid(ascii::Grid),
    Chart(chart::Chart),
    Graph(graph::Graph),
    Slots(slots::Slots),
}

fn sequence(format: Format, source: &str) -> bool {
    match format {
        Format::Seqdiag => true,
        Format::Plantuml => !source.contains("<C4/"),
        Format::Mermaid => source
            .lines()
            .take(32)
            .any(|l| l.trim().trim_start_matches('\u{feff}') == "sequenceDiagram"),
        _ => false,
    }
}

pub(super) fn title(format: Format, source: &str) -> Option<&'static str> {
    use Format::*;
    Some(match format {
        Umlet | Drawio | Bpmn => "Layout canvas",
        Pikchr => "Shape strip",
        Symbolator => "Ports",
        Dbml | Erd | Nwdiag => "Structure",
        Goat | Ditaa | Svgbob => "Character canvas",
        Vega | VegaLite => "Chart designer",
        Packetdiag | Bytefield | Rackdiag => "Layout",
        _ if sequence(format, source) => "Sequence editor",
        D2 | Graphviz | Blockdiag | Actdiag | Lini | Nomnoml | Plantuml | Structurizr | Tikz => {
            "Connections"
        }
        _ => return None,
    })
}

impl Design {
    fn parse(format: Format, source: &str) -> Result<Self, String> {
        if source.len() > 256 * 1024 {
            return Err("Design view supports files up to 256 KiB.".into());
        }
        use Format::*;
        match format {
            Dbml | Erd | Nwdiag => schema::Schema::parse(format, source).map(Self::Schema),
            Symbolator => ports::Ports::parse(source).map(Self::Ports),
            Pikchr => pipeline::Pipeline::parse(source).map(Self::Pipeline),
            Umlet | Drawio | Bpmn => layout::Layout::parse(format, source).map(Self::Layout),
            Goat | Ditaa | Svgbob => ascii::Grid::parse(source).map(Self::Grid),
            Vega | VegaLite => chart::Chart::parse(format, source).map(Self::Chart),
            Packetdiag | Rackdiag | Bytefield => {
                slots::Slots::parse(format, source).map(Self::Slots)
            }
            _ => graph::Graph::parse(format, source).map(Self::Graph),
        }
    }
}

impl Builder {
    pub fn suspend(&mut self) {
        self.parsing = None;
        self.tools.cancel();
    }

    fn sync(&mut self, ui: &mut Ui, format: Format, source: &str) {
        if self.revision.as_deref() != Some(source) {
            self.suspend();
            self.design = None;
            self.revision = Some(Arc::from(source));
        }
        if let Some(result) = self.parsing.as_ref().and_then(Task::poll) {
            self.parsing = None;
            self.design = match result {
                Ok(design) => Some(design),
                Err(JobError::QueueFull) => None,
                Err(error) => Some(Err(error.to_string())),
            };
        }
        if self.design.is_none() {
            self.parsing.get_or_insert_with(|| {
                let captured = self.revision.clone().unwrap();
                Task::start(
                    BackgroundJobs::global(),
                    Duration::from_secs(3),
                    move |_| Design::parse(format, &captured),
                )
            });
            ui.ctx().request_repaint_after(Duration::from_millis(30));
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        format: Format,
        source: &str,
        palette: &AppPalette,
    ) -> Option<String> {
        self.sync(ui, format, source);
        let mut edit = None;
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
                    Some(Err(message)) => {
                        ui.label(message.as_str());
                        ui.small("Open Source to edit the full document.");
                        None
                    }
                    Some(Ok(Design::Schema(data))) => data.show(ui, source, palette),
                    Some(Ok(Design::Ports(data))) => data.show(ui, source, palette),
                    Some(Ok(Design::Pipeline(data))) => data.show(ui, source, palette),
                    Some(Ok(Design::Layout(data))) => data.show(ui, source, palette),
                    Some(Ok(Design::Grid(grid))) => self.tools.show(ui, grid, source),
                    Some(Ok(Design::Chart(chart))) => {
                        (chart.series, chart.selected) = self.chart_cursor;
                        let edit = chart.show(ui, source, palette);
                        self.chart_cursor = (chart.series, chart.selected);
                        edit
                    }
                    Some(Ok(Design::Graph(graph))) => graph.show(ui, source, palette),
                    Some(Ok(Design::Slots(slots))) => slots.show(ui, source, palette),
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
        ui.horizontal_wrapped(|ui| {
            ui.strong(format.name());
            ui.separator();
            let builder = self.builder.get_or_insert_default();
            ui.selectable_value(&mut builder.source, false, title);
            ui.selectable_value(&mut builder.source, true, "Source");
            ui.checkbox(&mut builder.full, "Hide preview");
            ui.separator();
            self.history_ui(ui, id, palette);
        });
        let builder = self.builder.get_or_insert_default();
        let source = builder.source;
        let layout = StudioPanelLayout {
            right: !builder.full,
            right_width: ui.available_width() * 0.42,
            ..Default::default()
        }
        .allocate_resizable(ui, palette, "diagram_builder");
        StudioPanelLayout::show_region(ui, layout.center, |ui| {
            if source {
                self.builder.as_mut().unwrap().suspend();
                self.source_ui(ui, palette, Some(format), id);
            } else if let Some(edit) = self
                .builder
                .as_mut()
                .unwrap()
                .show(ui, format, &self.text, palette)
            {
                self.apply_graphical_edit(ui.ctx(), id, edit);
            }
        });
        if let Some(right) = layout.right {
            StudioPanelLayout::show_region(ui, right, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("designer_preview")
                    .show(ui, |ui| {
                        preview.show(ui, format, &self.text, palette);
                    });
            });
        } else {
            preview.suspend();
        }
    }
}

// Keep both trimmed text offsets and complete statement ranges. Removing
// a line must consume its original terminator, including CRLF.
fn statements(source: &str) -> impl Iterator<Item = (&str, usize, Range<usize>)> {
    source.split_inclusive('\n').scan(0, |offset, raw| {
        let first = *offset;
        *offset += raw.len();
        Some((raw.trim(), *offset - raw.trim_start().len(), first..*offset))
    })
}

fn replace(source: &str, range: Range<usize>, text: &str) -> String {
    let mut result = source.to_owned();
    result.replace_range(range, text);
    result
}

fn swap(s: &str, [first, last]: [Range<usize>; 2]) -> String {
    let content = |r: Range<usize>| r.start..r.start + s[r].trim_end_matches(['\r', '\n']).len();
    let (first, last) = (content(first), content(last));
    let result = replace(s, last.clone(), &s[first.clone()]);
    replace(&result, first, &s[last])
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

fn plain(text: &str) -> bool {
    !text.trim().is_empty()
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || " _.-?!/".contains(c))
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

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn render(format: Format, source: &str) {
        clip_diagrams::diagram::render_fixture(format, source, None)
            .unwrap_or_else(|e| panic!("{format:?}: {source}\n{e}"));
    }
}
