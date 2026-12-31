//! The strip and reader share one sampled plane. Only changing the selected
//! dataset or a leading dimension starts another cancellable read.
mod charts;
use super::{Align2, Color32, FontId, Rect, Ui, WorkbenchColors, pos2, vec2};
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
    displayed: Option<(usize, Vec<usize>)>,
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
        arrays: &Arrays,
        c: WorkbenchColors,
        selected: usize,
    ) -> Option<usize> {
        if self.generation != arrays.generation {
            *self = Self {
                generation: arrays.generation,

                ..Default::default()
            };
        }
        let dataset = arrays.datasets.get(selected)?;
        let now = ui.input(|i| i.time);
        if self.active != Some(selected) {
            self.active = Some(selected);
            self.indices = vec![0; dataset.slice_axes().len()];
            self.schedule(arrays, selected, now);
        }
        if !dataset.numeric {
            ui.weak("No numeric preview for this dataset. See Details for its metadata.");
            return None;
        }
        let mut next = selected;
        ui.horizontal_wrapped(|ui| {
            ui.set_min_height(ui.spacing().interact_size.y);
            if let Some(current) = &dataset.weather {
                weather_choices(ui, arrays, current, &mut next);
            } else if self.slices(ui, dataset) {
                self.schedule(arrays, selected, now + 0.12);
            }
            self.poll(ui, arrays, selected, now, c);
        });
        if self.error.is_none() {
            self.plot(ui, arrays, selected, c);
        }
        (next != selected).then_some(next)
    }

    fn plot(&mut self, ui: &mut Ui, arrays: &Arrays, selected: usize, c: WorkbenchColors) {
        let Some((visible, indices)) = &self.displayed else {
            return;
        };
        let Some(plane) = self.plane.as_ref().or(arrays.first.as_ref()) else {
            return;
        };
        let dataset = &arrays.datasets[*visible];
        let current = *visible == selected && *indices == self.indices;
        // Keep the last frame, including its own texture key and units. A
        // pending request must never present its predecessor as new data.
        ui.scope(|ui| {
            if !current {
                ui.visuals_mut().disabled_alpha = 1.;
                ui.disable();
            }
            self.view.show(
                ui,
                dataset,
                plane,
                (arrays.generation, *visible, indices),
                c,
            );
        });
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
        self.pending = None;
        self.error = None;
        if selected == 0 && self.indices.iter().all(|&v| v == 0) {
            self.error = arrays.error.clone();
            self.plane = None;
            self.displayed = arrays
                .first
                .as_ref()
                .map(|_| (selected, self.indices.clone()));
            self.view.row = 0;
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
                Ok(plane) => {
                    self.plane = Some(plane);
                    self.displayed = Some((selected, self.indices.clone()));
                    self.view.row = 0;
                }
                Err(e) => self.error = Some(e),
            }
        }
        if self.pending.is_some() || self.task.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(32));
            if ui.small_button("Cancel").clicked() {
                self.task = None;
                self.pending = None;
                self.error = Some("Cancelled".into());
            }
            let label = if let Some((previous, indices)) = &self.displayed {
                let name = &arrays.datasets[*previous].name;
                let slice = if indices.is_empty() {
                    String::new()
                } else {
                    format!(" {indices:?}")
                };
                format!("Reading…  ·  Showing previous slice  {name}{slice}")
            } else {
                "Reading slice…".into()
            };
            ui.add(egui::Label::new(label).truncate());
        } else if self.error.is_none() {
            let hint = match self.view.chart {
                Chart::Heatmap => "Hover for values or click a cell to inspect its row.",
                Chart::Profile => "Hover to read individual samples.",
                Chart::Histogram => "Hover a bar for its range and count.",
            };
            ui.add(egui::Label::new(egui::RichText::new(hint).weak()).truncate());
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
            vec2(ui.available_width().max(1.), ui.available_height().max(1.)),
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
    fn zarr_switches_retain_the_chart_and_last_complete_plane() {
        let report = fixture("tide.zarr");
        let Visual::Arrays(arrays) = &report.visual else {
            panic!()
        };
        assert_eq!(arrays.datasets[1].shape, [32]);
        let ctx = egui::Context::default();
        let c = WorkbenchColors::from_palette(&Default::default());
        let mut state = State::default();
        let frame = |state: &mut State, index| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(840., 500.))),
                    ..Default::default()
                },
                |ui| {
                    state.show(ui, arrays, c, index);
                },
            )
            .drop_without_applying_deltas();
        };
        frame(&mut state, 0);
        for chart in [Chart::Heatmap, Chart::Histogram, Chart::Profile] {
            state.view.chart = chart;
            frame(&mut state, 1);
            assert!(state.view.chart == chart);
            // Publication can race with a fast native read. Switching back
            // synchronously restores the first plane in either case.
            frame(&mut state, 0);
            assert!(state.view.chart == chart);
            assert_eq!(state.displayed, Some((0, vec![0])));
            assert!(state.task.is_none() && state.plane.is_none());
        }
        state.schedule(arrays, 1, f64::MAX);
        assert_eq!(state.displayed, Some((0, vec![0])));
        assert!(state.pending.is_some());
        state.active = Some(1);
        state.indices.clear();
        state.pending = Some(0.);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            frame(&mut state, 1);
            if state.task.is_none() {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(state.error, None);
        assert_eq!(state.displayed, Some((1, vec![])));
        assert_eq!(state.plane.as_ref().unwrap().width, 32);
    }

    #[test]
    fn dataset_names_are_left_aligned_and_clicks_select_the_corresponding_plane() {
        let report = fixture("tide.zarr");
        let Visual::Arrays(arrays) = &report.visual else {
            panic!()
        };
        let ctx = egui::Context::default();
        let mut inspector = super::super::Inspector::default();
        let c = WorkbenchColors::from_palette(&Default::default());
        let mut frame = |events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900., 520.))),
                    events,
                    ..Default::default()
                },
                |ui| inspector.datasets(ui, &report, arrays, c),
            )
        };
        let output = frame(vec![]);
        let point = |name: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.pos.x < 160. && text.galley.text() == name => {
                        Some(text.pos)
                    }
                    _ => None,
                })
                .unwrap()
        };
        let first = point(&arrays.datasets[0].name);
        let next = point(&arrays.datasets[1].name);
        assert_eq!(first.x, next.x);
        assert!(next.y > first.y);
        output.drop_without_applying_deltas();
        for pressed in [true, false] {
            let pos = next + vec2(6., 6.);
            frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                },
            ])
            .drop_without_applying_deltas();
        }
        assert_eq!(inspector.selected, 1);
        assert_eq!(inspector.arrays.active, Some(1));
    }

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
                        state.show(ui, arrays, colors, 0);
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
