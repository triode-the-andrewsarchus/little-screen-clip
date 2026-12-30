//! The strip and reader share one sampled plane. Only changing the selected
//! dataset or a leading dimension starts another cancellable read.
mod charts;
use super::{Align2, Color32, FontId, Rect, Report, Ui, WorkbenchColors, pos2, vec2};
use clip_file_formats::inspection::arrays::{Arrays, Dataset, Plane, Weather};
use little_clip_core::{BackgroundJobs, jobs::task::Task};
use std::{collections::BTreeMap, sync::LazyLock, time::Duration};

static JOBS: LazyLock<BackgroundJobs> = LazyLock::new(|| BackgroundJobs::new(2, 6));

#[derive(Default, Clone, Copy, PartialEq)]
enum Chart {
    #[default]
    Heatmap,
    Profile,
    Histogram,
}

#[derive(Default)]
pub(super) struct State {
    generation: u64,
    tree: Tree,
    active: Option<usize>,
    indices: Vec<usize>,
    view: View,
    task: Option<Task<Result<Plane, String>>>,
    plane: Option<Plane>,
    error: Option<String>,
    pending: Option<f64>,
}

impl State {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        doc: &Report,
        arrays: &Arrays,
        height: f32,
        c: WorkbenchColors,
        selected: usize,
    ) -> Option<usize> {
        if self.generation != arrays.generation {
            *self = Self {
                generation: arrays.generation,
                tree: Tree::new(arrays),
                ..Default::default()
            };
        }
        let dataset = arrays.datasets.get(selected)?;
        let now = ui.input(|i| i.time);
        if self.active != Some(selected) {
            self.active = Some(selected);
            self.indices = vec![0; dataset.slice_axes().len()];
            self.view.row = 0;
            if dataset.shape.len() == 1 || dataset.shape.iter().rev().take(2).any(|d| *d == 1) {
                self.view.chart = Chart::Profile;
            }
            self.schedule(arrays, selected, now);
        }
        let mut next = selected;
        ui.horizontal_wrapped(|ui| {
            if let Some(current) = &dataset.weather {
                weather_choices(ui, arrays, current, &mut next);
            } else {
                egui::ComboBox::from_id_salt("datasets")
                    .selected_text(&dataset.name)
                    .width(ui.available_width().clamp(80., 240.))
                    .truncate()
                    .show_ui(ui, |ui| self.tree.show(ui, doc, &mut next));
                if dataset.numeric && self.slices(ui, dataset) {
                    self.schedule(arrays, selected, now + 0.12);
                }
            }
        });
        let changed = (next != selected).then_some(next);
        if !dataset.numeric {
            return changed;
        }
        self.poll(ui, arrays, selected, now, c);
        let initial = selected == 0 && self.indices.iter().all(|&v| v == 0);
        let Some(plane) = (if initial {
            arrays.first.as_ref()
        } else {
            self.plane.as_ref()
        }) else {
            return changed;
        };
        self.view.show(
            ui,
            dataset,
            plane,
            (arrays.generation, selected, &self.indices),
            height,
            c,
        );
        changed
    }

    fn slices(&mut self, ui: &mut Ui, dataset: &Dataset) -> bool {
        let mut changed = false;
        for (i, index) in self.indices.iter_mut().enumerate() {
            let top = dataset.shape[i] - 1;
            ui.label(dataset.axis_name(i));
            changed |= ui.add(egui::DragValue::new(index).range(0..=top)).changed();
            ui.weak(format!("/ {top}"));
        }
        changed
    }

    fn schedule(&mut self, arrays: &Arrays, selected: usize, after: f64) {
        self.task = None;
        self.plane = None;
        self.pending = None;
        self.error = None;
        if selected == 0 && self.indices.iter().all(|&v| v == 0) {
            self.error = arrays.error.clone();
        } else if arrays.datasets[selected].numeric {
            self.pending = Some(after);
        }
    }

    fn poll(
        &mut self,
        ui: &mut Ui,
        arrays: &Arrays,
        selected: usize,
        now: f64,
        c: WorkbenchColors,
    ) {
        if self.pending.is_some_and(|when| when <= now) {
            self.pending = None;
            let Some(reader) = arrays.reader.clone() else {
                self.error = Some("Reopen the file to read another slice".into());
                return;
            };
            let indices = self.indices.clone();
            self.task = Some(Task::start(&JOBS, Duration::from_secs(28), move |cancel| {
                reader.request(selected, &indices, cancel)
            }));
        }
        if let Some(result) = self.task.as_ref().and_then(Task::poll) {
            self.task = None;
            match result.map_err(|e| e.to_string()).and_then(|r| r) {
                Ok(plane) => self.plane = Some(plane),
                Err(e) => self.error = Some(e),
            }
        }
        if self.pending.is_some() || self.task.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(32));
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Reading slice");
                if ui.button("Cancel").clicked() {
                    self.task = None;
                    self.pending = None;
                    self.error = Some("Cancelled".into());
                }
            });
        }
        if let Some(error) = &self.error {
            ui.colored_label(c.warning, error);
            if (selected != 0 || self.indices.iter().any(|&v| v != 0))
                && ui.small_button("Retry").clicked()
            {
                self.schedule(arrays, selected, now);
                ui.ctx().request_repaint();
            }
        }
    }
}

#[derive(Default)]
struct View {
    chart: Chart,
    row: usize,
    hide_borders: bool,
}

impl View {
    fn show(
        &mut self,
        ui: &mut Ui,
        dataset: &Dataset,
        plane: &Plane,
        key: charts::Key<'_>,
        height: f32,
        c: WorkbenchColors,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(
                &mut self.chart,
                Chart::Heatmap,
                if dataset.weather.is_some() {
                    "Map"
                } else {
                    "Heatmap"
                },
            );
            ui.selectable_value(&mut self.chart, Chart::Profile, "Profile");
            ui.selectable_value(&mut self.chart, Chart::Histogram, "Histogram");
            if self.chart == Chart::Heatmap
                && !plane.borders.is_empty()
                && ui
                    .selectable_label(!self.hide_borders, "Borders")
                    .on_hover_text("Show the bundled World Atlas coastlines and country outlines")
                    .clicked()
            {
                self.hide_borders = !self.hide_borders;
            }
            if self.chart == Chart::Profile && plane.height > 1 && plane.width > 1 {
                self.row = self.row.min(plane.height - 1);
                ui.add(
                    egui::DragValue::new(&mut self.row)
                        .range(0..=plane.height - 1)
                        .prefix("Sample row "),
                );
            }
            if plane.magnitude {
                ui.strong("Complex values shown as magnitude");
            }
            ui.weak(format!(
                "{} × {} samples  ·  {}",
                plane.width,
                plane.height,
                charts::range(plane, &dataset.units)
            ));
        });
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(1.), height.max(32.)),
            egui::Sense::click(),
        );
        let mut plot = charts::Plot::new(ui, rect, plane, c);
        match self.chart {
            Chart::Heatmap => {
                plot.map(ui, key, !self.hide_borders);
                if let Some(hit) = response.hover_pos().and_then(|p| plot.hit(p)) {
                    let clicked = response.clicked();
                    response.on_hover_text(charts::value(plane, dataset, hit));
                    if clicked {
                        self.row = hit / plane.width;
                        self.chart = Chart::Profile;
                    }
                }
            }
            Chart::Profile => {
                self.row = self.row.min(plane.height - 1);
                if let Some(hit) = plot.profile(self.row, response.hover_pos()) {
                    response.on_hover_text(charts::value(plane, dataset, hit));
                }
            }
            Chart::Histogram => {
                if let Some(text) = plot.histogram(response.hover_pos()) {
                    response.on_hover_text(text);
                }
            }
        }
    }
}

#[derive(Default)]
struct Tree {
    groups: BTreeMap<String, Tree>,
    leaves: Vec<usize>,
}

impl Tree {
    fn new(arrays: &Arrays) -> Self {
        let mut tree = Self::default();
        for (index, dataset) in arrays.datasets.iter().enumerate() {
            let mut node = &mut tree;
            if let Some((prefix, _)) = dataset.name.rsplit_once('/') {
                for part in prefix.split('/').filter(|s| !s.is_empty()).take(32) {
                    node = node.groups.entry(part.to_owned()).or_default();
                }
            }
            node.leaves.push(index);
        }
        tree
    }

    fn show(&self, ui: &mut Ui, doc: &Report, selected: &mut usize) {
        for (name, branch) in &self.groups {
            egui::CollapsingHeader::new(name)
                .default_open(true)
                .show(ui, |ui| branch.show(ui, doc, selected));
        }
        for &index in &self.leaves {
            let row = &doc.rows[index];
            let name = row
                .name
                .rsplit_once('/')
                .map_or(row.name.as_str(), |(_, n)| n);
            let label = if name.is_empty() { "/" } else { name };
            ui.selectable_value(selected, index, label)
                .on_hover_text(&row.value);
        }
    }
}

fn weather_value(w: &Weather, axis: usize) -> &str {
    match axis {
        0 => &w.variable,
        1 => &w.level,
        _ => &w.time,
    }
}

fn weather_choices(ui: &mut Ui, arrays: &Arrays, current: &Weather, selected: &mut usize) {
    for (axis, label) in ["Variable", "Level", "Time"].iter().enumerate() {
        egui::ComboBox::from_id_salt(label)
            .selected_text(format!("{label}  {}", weather_value(current, axis)))
            .show_ui(ui, |ui| {
                let mut options = BTreeMap::new();
                for (i, w) in arrays
                    .datasets
                    .iter()
                    .enumerate()
                    .filter_map(|(i, d)| d.weather.as_ref().map(|w| (i, w)))
                {
                    // In sparse forecasts preserve as many other selectors as possible.
                    let distance = usize::from(w.variable != current.variable) * 4
                        + usize::from(w.time != current.time) * 2
                        + usize::from(w.level != current.level);
                    let entry = options
                        .entry(weather_value(w, axis))
                        .or_insert((distance, i));
                    *entry = (*entry).min((distance, i));
                }
                for (name, (_, index)) in options {
                    if ui
                        .selectable_label(name == weather_value(current, axis), name)
                        .clicked()
                    {
                        *selected = index;
                    }
                }
            })
            .response
            .on_hover_text(*label);
    }
}

pub(super) fn strip(ui: &Ui, rect: Rect, arrays: &Arrays, c: WorkbenchColors) {
    let p = ui.painter_at(rect);
    let Some(d) = arrays.datasets.first() else {
        return;
    };
    let (art, mut info) = rect.split_left_right_at_fraction(0.42);
    if let Some(plane) = &arrays.first {
        let mut plot = charts::Plot::new(ui, art, plane, c);
        if plane.height == 1 || plane.width == 1 {
            plot.profile(0, None);
        } else {
            plot.map(ui, (arrays.generation, 0, &[]), false)
        };
    } else {
        info = rect;
    }
    let info = info.shrink(5.);
    p.text(
        info.left_top(),
        Align2::LEFT_TOP,
        &d.name,
        FontId::proportional(13.),
        c.text_primary,
    );
    p.text(
        info.left_top() + vec2(0., 17.),
        Align2::LEFT_TOP,
        format!(
            "{}   {}  {}{}",
            d.dimensions(),
            d.dtype,
            d.units,
            if arrays.first.as_ref().is_some_and(|p| p.magnitude) {
                " · magnitude"
            } else {
                ""
            }
        ),
        FontId::proportional(12.),
        c.text_secondary,
    );
    if let Some(plane) = &arrays.first
        && info.height() > 48.
    {
        let bars = Rect::from_min_max(info.min + vec2(0., 37.), info.max);
        charts::Plot::new(ui, bars, plane, c).histogram(None);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Visual, fixture};
    use super::*;

    #[test]
    #[ignore = "requires bubblewrap, h5py and ecCodes"]
    fn strips_and_charts_render_with_live_selections() {
        let ctx = egui::Context::default();
        let mut state = State::default();
        let colors =
            WorkbenchColors::from_palette(&little_clip_core::palette::AppPalette::default());
        for name in ["tide.h5", "breeze.grib2"] {
            let report = fixture(name);
            let Visual::Arrays(arrays) = &report.visual else {
                panic!()
            };
            for chart in [Chart::Heatmap, Chart::Profile, Chart::Histogram] {
                state.view.chart = chart;
                let output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(760., 480.))),
                        ..Default::default()
                    },
                    |ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(vec2(650., 80.), egui::Sense::hover());
                        strip(ui, rect, arrays, colors);
                        state.show(ui, &report, arrays, 240., colors, 0);
                    },
                );
                assert!(state.view.chart == chart && state.task.is_none());
                assert!(output.shapes.iter().any(|shape|matches!(&shape.shape,egui::Shape::Text(t) if t.galley.text()=="Histogram")));
                output.drop_without_applying_deltas();
            }
            // Switching back before completion must retire the older read.
            state.schedule(arrays, 1, 0.);
            ctx.run_ui(egui::RawInput::default(), |ui| {
                state.poll(ui, arrays, 1, 1., colors)
            })
            .drop_without_applying_deltas();
            state.schedule(arrays, 0, 0.);
            assert!(state.task.is_none() && state.pending.is_none() && state.plane.is_none());
        }
    }
}
