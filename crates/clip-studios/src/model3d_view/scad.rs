//! The UI retains the last finished mesh while a single debounced variation renders.
use super::*;
use little_clip_core::{
    BackgroundJobs,
    jobs::task::Task,
    model3d::scad::{Parameter, Script, TokenKind},
};
use serde_json::Value;
use std::time::Instant;

#[derive(Default, PartialEq)]
enum Page {
    #[default]
    Customize,
    Outline,
    Source,
}

#[derive(Default)]
pub(super) struct Controls {
    page: Page,
    jump: Option<usize>,
    original: Option<Arc<Model3d>>,
    values: Vec<Value>,
    due: Option<Instant>,
    task: Option<Task<Result<Arc<Model3d>, String>>>,
    error: Option<String>,
    lines: Vec<usize>,
}

impl Controls {
    pub fn update(&mut self, ctx: &egui::Context, mesh: &mut Option<Arc<Model3d>>) {
        let Some(model) = mesh else { return };
        let Some(script) = &model.details.scad else {
            return;
        };
        if self.original.is_none() {
            self.original = Some(model.clone());
            self.values = defaults(script);
            self.lines = std::iter::once(0)
                .chain(script.source.match_indices('\n').map(|(i, _)| i + 1))
                .collect();
            if self.values.is_empty() || model.details.scad_error.is_some() {
                self.page = Page::Source;
            }
        }
        if let Some(due) = self.due {
            if due > Instant::now() {
                ctx.request_repaint_after(due.saturating_duration_since(Instant::now()));
                return;
            }
            self.due = None;
            if self.values == defaults(script) {
                *mesh = self.original.clone();
                return;
            }
            let (source, name, values) = (script.clone(), model.name.clone(), self.values.clone());
            self.task = Some(Task::start(
                BackgroundJobs::global(),
                Duration::from_secs(40),
                move |token| source.regenerate(name, &values, token).map(Arc::new),
            ));
        }
        if let Some(task) = &self.task {
            if let Some(result) = task.poll() {
                self.task = None;
                match result.map_err(|e| e.to_string()).and_then(|r| r) {
                    Ok(model) => *mesh = Some(model),
                    Err(error) => self.error = Some(error),
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(40));
            }
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, script: &Script, libraries: &[String]) {
        if ui.available_width() < 550. {
            egui::CollapsingHeader::new("OpenSCAD")
                .default_open(true)
                .show(ui, |ui| {
                    ui.set_max_height((ui.available_height() * 0.44).max(0.));
                    self.panel(ui, script, libraries);
                });
        } else {
            egui::Panel::left(ui.scope_id().with("scad"))
                .default_size(310.)
                .size_range(215.0..=ui.available_width() * 0.66)
                .show(ui, |ui| self.panel(ui, script, libraries));
        }
    }

    fn panel(&mut self, ui: &mut egui::Ui, script: &Script, libraries: &[String]) {
        let missing: Vec<_> = script.unresolved(libraries).collect();
        if !missing.is_empty() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "Incomplete preview · {} missing files (see Outline)",
                    missing.len()
                ),
            );
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.page, Page::Customize, "Parameters");
            ui.selectable_value(&mut self.page, Page::Outline, "Outline");
            ui.selectable_value(&mut self.page, Page::Source, "Source");
        });
        ui.separator();
        if self.task.is_some() || self.due.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Updating preview…");
            });
        }
        if let Some(error) = &self.error {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Render failed. Showing the last result.",
            )
            .on_hover_text(error);
        }
        match self.page {
            Page::Customize => self.customize(ui, script),
            Page::Outline => self.outline(ui, script, &missing, libraries),
            Page::Source => self.code(ui, script),
        }
    }

    fn customize(&mut self, ui: &mut egui::Ui, script: &Script) {
        if self.values.is_empty() {
            ui.weak("No editable top-level literals.");
            return;
        }
        let mut changed = ui
            .horizontal_wrapped(|ui| {
                let reset = ui.button("Reset values").clicked();
                ui.weak("Preview only");
                reset
            })
            .inner;
        if changed {
            self.values = defaults(script)
        }
        egui::ScrollArea::vertical()
            .min_scrolled_height(0.)
            .show(ui, |ui| {
                let mut group = "";
                for (i, (param, v)) in script.parameters.iter().zip(&mut self.values).enumerate() {
                    if param.group != group {
                        group = &param.group;
                        ui.add_space(4.);
                        ui.strong(group);
                        ui.separator();
                    }
                    ui.push_id(i, |ui| {
                        ui.label(&param.name);
                        if !param.help.is_empty() {
                            ui.small(&param.help);
                        }
                        changed |= control(ui, param, v);
                        ui.add_space(6.);
                    });
                }
            });
        if changed {
            self.task = None;
            self.error = None;
            self.due = Some(Instant::now() + Duration::from_millis(230));
            ui.ctx().request_repaint();
        }
    }

    fn outline(
        &mut self,
        ui: &mut egui::Ui,
        script: &Script,
        missing: &[&str],
        libraries: &[String],
    ) {
        egui::ScrollArea::vertical()
            .id_salt("outline")
            .min_scrolled_height(0.)
            .show(ui, |ui| {
                ui.strong("Modules and functions");
                for sym in &script.symbols {
                    let kind = if sym.function { "fn" } else { "module" };
                    let indent = "  ".repeat(sym.depth.min(8));
                    if ui
                        .link(format!(
                            "{indent}{kind} {}  ·  L{}",
                            sym.signature, sym.line
                        ))
                        .clicked()
                    {
                        self.jump = Some(sym.line - 1);
                        self.page = Page::Source;
                    }
                }
                if script.symbols.is_empty() {
                    ui.weak("No declarations");
                }
                if !missing.is_empty() {
                    ui.separator();
                    ui.strong("Missing or unavailable");
                    for &name in missing {
                        ui.label(name);
                    }
                }
                if !libraries.is_empty() {
                    ui.separator();
                    ui.strong("Bundled libraries");
                    for name in libraries {
                        ui.label(name);
                    }
                }
                if script.references().next().is_some() {
                    ui.separator();
                    ui.strong("Local files");
                    for name in script.references() {
                        ui.label(name);
                    }
                }
            });
    }

    fn code(&mut self, ui: &mut egui::Ui, script: &Script) {
        ui.horizontal(|ui| {
            ui.weak("Original script");
            if ui.small_button("Copy source").clicked() {
                ui.ctx().copy_text(script.source.clone());
            }
        });
        let height = ui.text_style_height(&egui::TextStyle::Monospace);
        let mut scroll = egui::ScrollArea::both()
            .id_salt("script")
            .min_scrolled_height(0.);
        if let Some(row) = self.jump.take() {
            scroll =
                scroll.vertical_scroll_offset(row as f32 * (height + ui.spacing().item_spacing.y));
        }
        scroll.show_rows(ui, height, self.lines.len(), |ui, rows| {
            for i in rows {
                let start = self.lines[i];
                let end = self
                    .lines
                    .get(i + 1)
                    .copied()
                    .unwrap_or(script.source.len());
                let end = script.source.floor_char_boundary(end.min(start + 4096));
                let line = script.source[start..end].trim_end_matches(['\n', '\r']);
                ui.add(egui::Label::new(highlight(ui, script, start, line, i)).extend());
            }
        });
    }
}
fn defaults(s: &Script) -> Vec<Value> {
    s.parameters.iter().map(|p| p.default.clone()).collect()
}

fn control(ui: &mut egui::Ui, param: &Parameter, v: &mut Value) -> bool {
    if !param.choices.is_empty() {
        let selected = param
            .choices
            .iter()
            .find(|(_, value)| value == v)
            .map_or_else(|| v.to_string(), |(s, _)| s.clone());
        let mut changed = false;
        egui::ComboBox::from_id_salt("choices")
            .selected_text(selected)
            .show_ui(ui, |ui| {
                for (label, option) in &param.choices {
                    changed |= ui.selectable_value(v, option.clone(), label).changed();
                }
            });
        return changed;
    }
    match v {
        Value::Bool(b) => ui.checkbox(b, "Enabled").changed(),
        Value::String(s) => ui
            .add(egui::TextEdit::singleline(s).char_limit(512))
            .changed(),
        Value::Array(vec) => {
            let mut changed = false;
            for (i, n) in vec.iter_mut().enumerate() {
                changed |= ui.push_id(i, |ui| numeric(ui, n, param.range)).inner;
            }
            changed
        }
        _ => numeric(ui, v, param.range),
    }
}
fn numeric(ui: &mut egui::Ui, v: &mut Value, range: Option<[f64; 3]>) -> bool {
    let Some(mut x) = v.as_f64() else {
        return false;
    };
    let response = if let Some([lo, step, hi]) = range {
        ui.spacing_mut().slider_width = (ui.available_width() - 84.).max(48.);
        ui.add(
            egui::Slider::new(&mut x, lo..=hi)
                .step_by(step)
                .clamping(egui::SliderClamping::Edits),
        )
    } else {
        ui.add(egui::DragValue::new(&mut x).speed(0.1))
    };
    if response.changed() {
        *v = Value::from(x);
    }
    response.changed()
}

fn highlight(
    ui: &egui::Ui,
    script: &Script,
    start: usize,
    line: &str,
    i: usize,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let weak = ui.visuals().weak_text_color();
    let plain = ui.visuals().text_color();
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let mut append =
        |s: &str, color| job.append(s, 0., egui::TextFormat::simple(font.clone(), color));
    append(&format!("{:>3}  ", i + 1), weak);
    let mut at = 0;
    let first = script.tokens.partition_point(|(span, _)| span.end <= start);
    for (span, kind) in &script.tokens[first..] {
        if span.start >= start + line.len() {
            break;
        }
        let begin = span.start.saturating_sub(start);
        let end = (span.end - start).min(line.len());
        let color = match kind {
            TokenKind::Comment => weak,
            TokenKind::Keyword => ui.visuals().hyperlink_color,
            TokenKind::Call => ui.visuals().strong_text_color(),
            TokenKind::Literal => ui.visuals().warn_fg_color,
            TokenKind::Plain => plain,
        };
        append(&line[at..begin], plain);
        append(&line[begin..end], color);
        at = end;
    }
    append(&line[at..], plain);
    job
}

#[test]
#[ignore = "Requires bubblewrap and either clip-scad-worker or OpenSCAD"]
fn regeneration_replaces_geometry_and_reset_reuses_the_original() {
    let original = Arc::new(
        Model3d::load_bytes(
            b"width = 24; // [10:50]\ncube([width,5,5]);",
            "scad",
            "block".into(),
        )
        .unwrap(),
    );
    assert_eq!(original.size.x, 24., "{:?}", original.details.scad_error);
    let mut mesh = Some(original.clone());
    let ctx = egui::Context::default();
    let mut controls = Controls::default();
    controls.update(&ctx, &mut mesh);
    controls.values[0] = Value::from(36.);
    controls.due = Some(Instant::now());
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        controls.update(&ctx, &mut mesh);
        if controls.task.is_none() {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(mesh.as_ref().unwrap().size.x, 36., "{:?}", controls.error);
    controls.values[0] = Value::from(24.);
    controls.due = Some(Instant::now());
    controls.update(&ctx, &mut mesh);
    assert!(controls.task.is_none() && Arc::ptr_eq(mesh.as_ref().unwrap(), &original));
}
