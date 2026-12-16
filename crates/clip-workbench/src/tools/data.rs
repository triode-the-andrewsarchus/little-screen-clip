mod charts;
mod stats;
use super::cache::Cache;
use super::view;
use super::{Color32, Ui};
use charts::*;
use egui::{ScrollArea, TextEdit};
use egui_plot::{Bar, BarChart, Line, Plot, Points};
use stats::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
pub(super) const TABS: &[&str] = &[
    "Table",
    "Statistics",
    "Chart",
    "Distribution",
    "Matrix",
    "Curve fit",
];
const EXAMPLE: &str = "Time,Temperature,Power,Mode\n0,20,5,Idle\n1,21,8,Idle\n2,24,13,Running\n3,30,21,Running\n4,38,34,Running\n5,44,38,Running\n6,47,45,Running\n7,49,46,Running\n8,52,51,Running\n9,55,54,Running\n10,56,57,Running";
struct Table {
    names: Vec<String>,
    rows: Vec<csv::StringRecord>,
}
fn parse(text: &str, header: bool) -> Result<Table, String> {
    let text = text.trim_start_matches(['\r', '\n']);
    let line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default();
    let sep = if line.contains('\t') {
        b'\t'
    } else if line.contains(';') && !line.contains(',') {
        b';'
    } else {
        b','
    };
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(sep)
        .has_headers(header)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());
    let headings = reader.headers().map_err(|e| e.to_string())?;
    if !(1..=64).contains(&headings.len()) {
        return Err("Use 1–64 columns".into());
    }
    let names = headings
        .iter()
        .enumerate()
        .map(|(i, h)| {
            if header && !h.is_empty() {
                h.to_owned()
            } else {
                format!("Column {}", i + 1)
            }
        })
        .collect::<Vec<_>>();
    let limit = 20000.min(250000 / names.len());
    let rows = reader
        .records()
        .take(limit + 1)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    if rows.is_empty() || rows.len() > limit {
        return Err(format!("Use 1–{limit} rows at this width"));
    }
    Ok(Table { names, rows })
}
pub(super) struct State {
    text: String,
    table: Arc<Table>,
    preview: Cache<Selection, Sample>,
    prediction_key: Option<(u64, usize)>,
    header: bool,
    error: String,
    filter: String,
    x: usize,
    y: usize,
    mode: usize,
    bins: usize,
    quadratic: bool,
    correlations: Correlations,
    matrix: bool,
    predict: f64,
    generation: u64,
    dirty: bool,
    previous: Option<(String, bool)>,
    residuals: bool,
}
impl Default for State {
    fn default() -> Self {
        Self {
            text: EXAMPLE.into(),
            table: Arc::new(parse(EXAMPLE, true).unwrap()),
            preview: Cache::default(),
            prediction_key: None,
            header: true,
            error: String::new(),
            filter: String::new(),
            x: 0,
            y: 1,
            mode: 0,
            bins: 10,
            quadratic: false,
            correlations: Default::default(),
            matrix: true,
            predict: 5.,
            generation: 0,
            dirty: false,
            previous: None,
            residuals: false,
        }
    }
}
fn val(row: &csv::StringRecord, i: usize) -> Option<f64> {
    row.get(i)?.parse::<f64>().ok().filter(|v| v.is_finite())
}
#[derive(Clone)]
struct Selection {
    table: Arc<Table>,
    query: String,
}
impl PartialEq for Selection {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.table, &other.table) && self.query == other.query
    }
}
struct Sample {
    indices: Vec<usize>,
    columns: Vec<Column>,
}
struct Column {
    values: Vec<Option<f64>>,
    sorted: Vec<f64>,
    spacing: f64,
    missing: usize,
    stats: Option<[f64; 7]>,
    categories: Vec<(String, usize)>,
}
impl Sample {
    fn build(key: Selection, cancel: &AtomicBool) -> Result<Self, String> {
        let rows = &key.table.rows;
        let mut indices = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            if key.query.is_empty() || row.iter().any(|v| v.to_lowercase().contains(&key.query)) {
                indices.push(i);
            }
        }
        let mut columns = Vec::new();
        for i in 0..key.table.names.len() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            let values: Vec<_> = indices.iter().map(|&k| val(&rows[k], i)).collect();
            let mut sorted: Vec<_> = values.iter().flatten().copied().collect();
            let stats = summary(&mut sorted);
            let spacing = sorted
                .windows(2)
                .map(|w| w[1] - w[0])
                .filter(|d| *d > 0.)
                .reduce(f64::min)
                .unwrap_or(1.);
            let missing = indices.iter().filter(|&&k| rows[k][i].is_empty()).count();
            let mut categories = Vec::new();
            if stats.is_none() {
                let mut counts = std::collections::BTreeMap::new();
                for &k in &indices {
                    *counts.entry(&rows[k][i]).or_insert(0) += 1;
                }
                categories.extend(counts.into_iter().map(|(key, n)| (key.to_owned(), n)));
                categories.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
            }
            columns.push(Column {
                values,
                sorted,
                stats,
                missing,
                categories,
                spacing,
            });
        }
        Ok(Self { indices, columns })
    }
    fn pairs(&self, x: usize, y: usize) -> (Vec<[f64; 2]>, Vec<usize>) {
        self.columns[x]
            .values
            .iter()
            .zip(&self.columns[y].values)
            .enumerate()
            .filter_map(|(i, (&a, &b))| Some(([a?, b?], i + 1)))
            .unzip()
    }
}
fn number(v: f64) -> String {
    if !v.is_finite() {
        "—".into()
    } else if v.abs() >= 1e7 || v != 0. && v.abs() < 0.0001 {
        format!("{v:.4e}")
    } else {
        format!("{v:.5}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .into()
    }
}
fn select(ui: &mut Ui, label: &str, i: &mut usize, names: &[String]) {
    ui.weak(label);
    egui::ComboBox::from_id_salt(label)
        .width(150.)
        .truncate()
        .selected_text(&names[*i])
        .show_ui(ui, |ui| {
            for (n, name) in names.iter().enumerate() {
                ui.selectable_value(i, n, name);
            }
        });
}
fn csv_string(names: &[String], rows: &[&csv::StringRecord]) -> String {
    let mut w = csv::Writer::from_writer(Vec::new());
    let _ = w.write_record(names);
    for row in rows {
        let _ = w.write_record(row.iter());
    }
    w.into_inner()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default()
}
impl State {
    pub(super) fn show(&mut self, ui: &mut Ui, index: usize, slots: Option<&crate::SlotManager>) {
        ui.push_id(("dataset", index), |ui| {
            if index == 0 {
                ui.columns(2, |cols| {
                    self.input(&mut cols[0], slots);
                    self.preview(&mut cols[1], index);
                });
            } else {
                self.preview(ui, index);
            }
        });
    }
    fn preview(&mut self, ui: &mut Ui, index: usize) {
        self.filters(ui, index);
        let key = Selection {
            table: self.table.clone(),
            query: self.filter.to_lowercase(),
        };
        let Some(sample) = self
            .preview
            .get(ui, self.table.rows.len() <= 32, key, Sample::build)
        else {
            ui.spinner();
            return;
        };
        let rows: Vec<_> = sample
            .indices
            .iter()
            .map(|&i| &self.table.rows[i])
            .collect();
        let names = &self.table.names;
        ui.horizontal_wrapped(|ui| {
            ui.weak(format!(
                "{} of {} rows · {} columns",
                rows.len(),
                self.table.rows.len(),
                names.len()
            ));
            view::copy_action(
                ui,
                if self.filter.is_empty() {
                    "Copy CSV"
                } else {
                    "Copy filtered CSV"
                },
                !rows.is_empty(),
                || csv_string(names, &rows),
            );
            if self.dirty {
                ui.colored_label(ui.visuals().warn_fg_color, "Unapplied table edits");
            }
        });
        ui.separator();
        if rows.is_empty() {
            ui.label("No matching rows");
            return;
        }
        match index {
            0 => view::grid(ui, names, &rows, None),
            1 => statistics(ui, names, sample, &mut self.y, self.generation),
            3 => distribution(
                ui,
                &sample.columns[self.y],
                self.y,
                &names[self.y],
                &mut self.bins,
                self.generation,
            ),
            4 => matrix(
                ui,
                names,
                &rows,
                sample,
                self.matrix,
                &mut self.correlations,
                self.generation,
            ),
            _ => {
                let (points, row_ids) = sample.pairs(self.x, self.y);
                if points.is_empty() {
                    ui.label("Choose numeric columns with values on the same rows.");
                    return;
                }
                let plot = chart((index, self.generation, self.x, self.y, self.mode))
                    .height(ui.available_height().max(150.))
                    .x_axis_label(&names[self.x])
                    .y_axis_label(&names[self.y]);
                if index == 5 {
                    let key = (self.generation, self.x);
                    if self.prediction_key != Some(key) {
                        self.prediction_key = Some(key);
                        self.predict = points.iter().map(|p| p[0] / points.len() as f64).sum();
                    }
                    regression(
                        ui,
                        plot.label_formatter(labels(row_ids)),
                        points,
                        &mut self.quadratic,
                        &mut self.predict,
                        &mut self.residuals,
                    );
                } else {
                    series(
                        ui,
                        plot,
                        points,
                        row_ids,
                        self.mode,
                        sample.columns[self.x].spacing,
                    );
                }
            }
        }
    }
    fn filters(&mut self, ui: &mut Ui, index: usize) {
        ui.horizontal_wrapped(|ui| {
            let edit = ui.add(
                TextEdit::singleline(&mut self.filter)
                    .hint_text("Filter rows…")
                    .desired_width(165.),
            );
            let clear = !self.filter.is_empty() && ui.button("Clear").clicked();
            if clear {
                self.filter.clear();
            }
            if edit.changed() || clear {
                self.generation += 1;
            }
            if matches!(index, 2 | 5) {
                select(ui, "X", &mut self.x, &self.table.names);
                if ui.button("Swap").clicked() {
                    std::mem::swap(&mut self.x, &mut self.y);
                }
                select(ui, "Y", &mut self.y, &self.table.names);
            }
            if index == 3 {
                select(ui, "Column", &mut self.y, &self.table.names);
            }
            if index == 2 {
                for (i, s) in ["Scatter", "Line", "Bars"].iter().enumerate() {
                    ui.selectable_value(&mut self.mode, i, *s);
                }
            }
            if index == 4 {
                ui.selectable_value(&mut self.matrix, true, "Pearson correlation");
                ui.selectable_value(&mut self.matrix, false, "Heatmap");
            }
        });
    }
    fn replace(&mut self, text: String, header: bool) {
        self.previous = Some((std::mem::replace(&mut self.text, text), self.header));
        self.header = header;
        self.apply();
    }
    fn apply(&mut self) {
        match parse(&self.text, self.header) {
            Ok(t) => {
                self.x = 0;
                self.y = 1.min(t.names.len() - 1);
                self.table = Arc::new(t);
                self.error.clear();
                self.filter.clear();
                self.generation += 1;
                self.dirty = false;
            }
            Err(e) => {
                self.error = e;
                self.dirty = true;
            }
        }
    }
    fn input(&mut self, ui: &mut Ui, slots: Option<&crate::SlotManager>) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("CSV or TSV");
            self.dirty |= ui.checkbox(&mut self.header, "Header row").changed();
            if view::primary(ui, "Apply", self.dirty) {
                self.apply();
            }
            if ui.button("Left hand").clicked() {
                if let Some(text) = slots
                    .and_then(|s| s.left_hand())
                    .and_then(|v| v.to_clipboard_text())
                    .filter(|v| v.len() <= 2_000_000)
                {
                    self.replace(text, self.header);
                } else {
                    self.error = "Left hand needs a text table up to 2 MB".into();
                }
            }
            if self.previous.is_some()
                && ui.button("Restore").clicked()
                && let Some((text, h)) = self.previous.take()
            {
                self.replace(text, h);
            }
        });
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
        let h = ui.available_height();
        ScrollArea::vertical()
            .id_salt("data_input")
            .max_height(h)
            .show(ui, |ui| {
                if ui
                    .add_sized(
                        [ui.available_width(), h],
                        TextEdit::multiline(&mut self.text)
                            .code_editor()
                            .margin(9)
                            .char_limit(2000000),
                    )
                    .changed()
                {
                    self.dirty = true;
                    self.error.clear();
                }
            });
    }
}
#[derive(Default)]
struct Correlations {
    selected: Option<(usize, usize)>,
    generation: Option<u64>,
    entries: Vec<Vec<(f64, usize)>>,
}
impl Correlations {
    fn update(&mut self, generation: u64, cols: &[usize], rows: &[&csv::StringRecord]) {
        if self.generation == Some(generation) {
            return;
        }
        let numeric = cols
            .iter()
            .map(|&i| rows.iter().map(|r| val(r, i)).collect::<Vec<_>>())
            .collect::<Vec<_>>();
        self.entries = vec![vec![(0., 0); cols.len()]; cols.len()];
        let mut pts = Vec::with_capacity(rows.len());
        for (i, x) in numeric.iter().enumerate() {
            for (j, y) in numeric.iter().take(i + 1).enumerate() {
                pts.clear();
                pts.extend(x.iter().zip(y).filter_map(|(&a, &b)| Some([a?, b?])));
                let cell = (correlation(&pts), pts.len());
                self.entries[i][j] = cell;
                self.entries[j][i] = cell;
            }
        }
        self.selected = cols.first().map(|&a| (a, *cols.get(1).unwrap_or(&a)));
        self.generation = Some(generation);
    }
}
fn matrix(
    ui: &mut Ui,
    names: &[String],
    rows: &[&csv::StringRecord],
    sample: &Sample,
    corr: bool,
    cache: &mut Correlations,
    generation: u64,
) {
    let cols = (0..names.len())
        .filter(|&i| sample.columns[i].stats.is_some())
        .collect::<Vec<_>>();
    if cols.is_empty() {
        ui.label("No numeric data");
        return;
    }
    if !corr {
        heatmap(ui, names, &cols, rows, sample);
        return;
    }
    cache.update(generation, &cols, rows);
    ui.columns(2, |c| {
        let [l, r] = c else { return };
        l.weak("Select a pair · blue is positive, orange is negative");
        ScrollArea::both().show(l, |ui| {
            egui::Grid::new("correlations").show(ui, |ui| {
                ui.label("");
                for &k in &cols {
                    ui.strong(&names[k]);
                }
                ui.end_row();
                for (i, &a) in cols.iter().enumerate() {
                    ui.strong(&names[a]);
                    for (j, &b) in cols.iter().enumerate() {
                        let (r, count) = cache.entries[i][j];
                        let color = if r < 0. {
                            Color32::from_rgb(205, 90, 30)
                        } else {
                            BLUE
                        };
                        let intensity = if r.is_finite() { r.abs() as f32 } else { 0. };
                        let label = if r.is_finite() {
                            format!("{r:.3}")
                        } else {
                            "—".to_owned()
                        };
                        let mut btn =
                            egui::Button::new(label).fill(color.gamma_multiply(intensity * 0.65));
                        if cache.selected == Some((a, b)) {
                            btn = btn.stroke((2., ui.visuals().text_color()));
                        }
                        if ui
                            .add_sized([110., 50.], btn)
                            .on_hover_text(format!("{} × {} · {} pairs", names[a], names[b], count))
                            .clicked()
                        {
                            cache.selected = Some((a, b));
                        }
                    }
                    ui.end_row();
                }
            });
        });
        if let Some((a, b)) = cache.selected {
            let (points, row_ids) = sample.pairs(a, b);
            let value = number(correlation(&points));
            view::heading(
                r,
                &format!("r = {value}  ·  {} pairs", points.len()),
                |ui| view::copy(ui, "Copy r", &value),
            );
            let plot = chart(("pair", generation, a, b))
                .height(r.available_height().max(150.))
                .x_axis_label(&names[a])
                .y_axis_label(&names[b]);
            series(r, plot, points, row_ids, 0, 1.);
        }
    });
}
#[test]
fn parses_tsv() {
    for text in ["\n7;8\n1;2", "\r\n7\t8\n1\t2"] {
        assert_eq!(parse(text, true).unwrap().names, ["7", "8"]);
    }
    let t = parse("x\ty\n3\t4\n5\t", true).unwrap();
    assert_eq!(
        Sample::build(
            Selection {
                table: Arc::new(t),
                query: String::new()
            },
            &AtomicBool::new(false)
        )
        .unwrap()
        .pairs(0, 1),
        (vec![[3., 4.]], vec![1])
    );
}
#[test]
fn filters_invalidate_pairwise_statistics() {
    let t = parse("x,y\n1,2\n2,4\n3,\n4,1", true).unwrap();
    let rows = t.rows.iter().collect::<Vec<_>>();
    let mut cache = Correlations::default();
    cache.update(1, &[0, 1], &rows);
    assert_eq!(cache.entries[0][1].1, 3);
    assert!(cache.entries[0][1].0 < 0.);
    cache.update(2, &[0, 1], &rows[..2]);
    assert!((cache.entries[0][1].0 - 1.).abs() < 1e-10);
}

#[test]
fn skipped_cells_keep_filtered_row_numbers() {
    let table = parse("x,y\n1,a\n2,5\n,3\n4,8", true).unwrap();
    let rows = table.rows.iter().collect::<Vec<_>>();
    let sample = Sample::build(
        Selection {
            table: Arc::new(parse("x,y\n1,a\n2,5\n,3\n4,8", true).unwrap()),
            query: String::new(),
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    let (points, indices) = sample.pairs(0, 1);
    assert_eq!(indices, vec![2, 4]);
    assert_eq!(points, vec![[2., 5.], [4., 8.]]);
    assert_eq!(
        parse(&csv_string(&table.names, &rows), true).unwrap().rows,
        table.rows
    );
}
