mod charts;
mod stats;
use super::view;
use super::{Color32, Ui};
use charts::*;
use egui::{ScrollArea, TextEdit};
use egui_plot::{Bar, BarChart, Line, Plot, Points};
use stats::*;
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
    let line = text.lines().next().unwrap_or_default();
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
    table: Table,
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
            table: parse(EXAMPLE, true).unwrap(),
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
fn pairs(rows: &[&csv::StringRecord], x: usize, y: usize) -> (Vec<[f64; 2]>, Vec<usize>) {
    rows.iter()
        .enumerate()
        .filter_map(|(i, r)| Some(([val(r, x)?, val(r, y)?], i + 1)))
        .unzip()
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
        let q = self.filter.to_lowercase();
        let rows = self
            .table
            .rows
            .iter()
            .filter(|r| q.is_empty() || r.iter().any(|v| v.to_lowercase().contains(&q)))
            .collect::<Vec<_>>();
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
                if q.is_empty() {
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
            1 => statistics(ui, names, &rows, &mut self.y, self.generation),
            3 => distribution(
                ui,
                &rows,
                self.y,
                &names[self.y],
                &mut self.bins,
                self.generation,
            ),
            4 => matrix(
                ui,
                names,
                &rows,
                self.matrix,
                &mut self.correlations,
                self.generation,
            ),
            _ => {
                let (points, row_ids) = pairs(&rows, self.x, self.y);
                if points.is_empty() {
                    ui.label("Choose numeric columns with values on the same rows.");
                    return;
                }
                let plot = chart((index, self.generation, self.x, self.y, self.mode))
                    .height(ui.available_height().max(150.))
                    .x_axis_label(&names[self.x])
                    .y_axis_label(&names[self.y]);
                if index == 5 {
                    regression(
                        ui,
                        plot.label_formatter(labels(row_ids)),
                        points,
                        &mut self.quadratic,
                        &mut self.predict,
                        &mut self.residuals,
                    );
                } else {
                    series(ui, plot, points, row_ids, self.mode);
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
                self.table = t;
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
            if ui.button("Example").clicked() {
                self.replace(EXAMPLE.into(), true);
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
    corr: bool,
    cache: &mut Correlations,
    generation: u64,
) {
    let cols = (0..names.len())
        .filter(|&i| rows.iter().any(|r| val(r, i).is_some()))
        .collect::<Vec<_>>();
    if cols.is_empty() {
        ui.label("No numeric data");
        return;
    }
    if !corr {
        heatmap(ui, names, &cols, rows);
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
            let (points, row_ids) = pairs(rows, a, b);
            let value = number(correlation(&points));
            view::heading(
                r,
                &format!("r = {value}  ·  {} pairs", points.len()),
                |ui| view::copy(ui, "Copy r", &value),
            );
            let plot = chart(("pair", generation, a, b))
                .height(r.available_height())
                .x_axis_label(&names[a])
                .y_axis_label(&names[b]);
            series(r, plot, points, row_ids, 0);
        }
    });
}
#[test]
fn parses_tsv() {
    let t = parse("x\ty\n3\t4\n5\t", true).unwrap();
    assert_eq!(
        pairs(&t.rows.iter().collect::<Vec<_>>(), 0, 1),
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
    let (points, indices) = pairs(&rows, 0, 1);
    assert_eq!(indices, vec![2, 4]);
    assert_eq!(points, vec![[2., 5.], [4., 8.]]);
    assert_eq!(
        parse(&csv_string(&table.names, &rows), true).unwrap().rows,
        table.rows
    );
}
