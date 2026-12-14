mod stats;
use super::{Color32, Ui};
use egui::{ScrollArea, TextEdit};
use egui_plot::{Bar, BarChart, BoxElem, BoxPlot, BoxSpread, Line, Plot, Points};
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
        }
    }
}
fn val(row: &csv::StringRecord, i: usize) -> Option<f64> {
    row.get(i)?.parse::<f64>().ok().filter(|v| v.is_finite())
}
fn pairs(rows: &[&csv::StringRecord], x: usize, y: usize) -> Vec<[f64; 2]> {
    rows.iter()
        .filter_map(|r| Some([val(r, x)?, val(r, y)?]))
        .collect()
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
    egui::ComboBox::from_label(label)
        .selected_text(&names[*i])
        .show_ui(ui, |ui| {
            for (n, name) in names.iter().enumerate() {
                ui.selectable_value(i, n, name);
            }
        });
}
impl State {
    pub(super) fn show(&mut self, ui: &mut Ui, index: usize, slots: Option<&crate::SlotManager>) {
        if index == 0 {
            self.input(ui, slots);
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(
                    TextEdit::singleline(&mut self.filter)
                        .hint_text("Filter rows…")
                        .desired_width(155.),
                )
                .changed()
            {
                self.generation += 1;
            }
            if matches!(index, 2 | 5) {
                select(ui, "X", &mut self.x, &self.table.names);
            }
            if matches!(index, 2 | 3 | 5) {
                select(ui, "Y", &mut self.y, &self.table.names);
            }
            if index == 2 {
                for (i, s) in ["Scatter", "Line", "Bars"].iter().enumerate() {
                    ui.selectable_value(&mut self.mode, i, *s);
                }
            }
        });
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
            if ui.button("Copy filtered CSV").clicked() {
                let mut w = csv::Writer::from_writer(Vec::new());
                let _ = w.write_record(names);
                for row in &rows {
                    let _ = w.write_record(row.iter());
                }
                if let Ok(bytes) = w.into_inner() {
                    ui.ctx()
                        .copy_text(String::from_utf8_lossy(&bytes).into_owned());
                }
            }
            if index != 0 {
                ui.weak("Plots and summaries use finite numeric values only.");
            }
        });
        ui.separator();
        if rows.is_empty() {
            ui.label("No matching rows");
            return;
        }
        let plot = Plot::new((index, self.generation, self.x, self.y, self.mode))
            .height(ui.available_height().max(150.));
        match index {
            0 => table(ui, names, &rows),
            1 => statistics(ui, names, &rows),
            3 => distribution(ui, &rows, self.y, &mut self.bins),
            4 => matrix(
                ui,
                names,
                &rows,
                &mut self.matrix,
                &mut self.correlations,
                self.generation,
            ),
            _ => {
                let points = pairs(&rows, self.x, self.y);
                if points.is_empty() {
                    ui.label("Choose two numeric columns.");
                    return;
                }
                let plot = plot
                    .x_axis_label(&names[self.x])
                    .y_axis_label(&names[self.y]);
                if index == 5 {
                    regression(ui, plot, points, &mut self.quadratic, &mut self.predict);
                    return;
                }
                plot.show(ui, |p| match self.mode {
                    0 => p.points(
                        Points::new("Samples", points)
                            .radius(4.)
                            .color(Color32::from_rgb(58, 180, 213)),
                    ),
                    1 => p.line(Line::new("Series", points).width(2.)),
                    _ => {
                        let mut xs = points.iter().map(|v| v[0]).collect::<Vec<_>>();
                        xs.sort_by(f64::total_cmp);
                        let w = xs
                            .windows(2)
                            .map(|w| w[1] - w[0])
                            .filter(|v| *v > 0.)
                            .reduce(f64::min)
                            .unwrap_or(1.)
                            * 0.8;
                        p.bar_chart(BarChart::new(
                            "Values",
                            points
                                .into_iter()
                                .map(|[x, y]| Bar::new(x, y).width(w))
                                .collect(),
                        ));
                    }
                });
            }
        }
    }
    fn input(&mut self, ui: &mut Ui, slots: Option<&crate::SlotManager>) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("CSV or tab-separated data");
            ui.checkbox(&mut self.header, "Header row");
            let mut apply = ui.button("Apply").clicked();
            if ui.button("Load left hand").clicked() {
                if let Some(text) = slots
                    .and_then(|s| s.left_hand())
                    .and_then(|v| v.to_clipboard_text())
                    .filter(|v| v.len() <= 2_000_000)
                {
                    self.text = text;
                    apply = true;
                } else {
                    self.error = "Left hand needs a text table up to 2 MB".into();
                }
            }
            if ui.button("Example").clicked() {
                self.text = EXAMPLE.into();
                self.header = true;
                apply = true;
            }
            if apply {
                match parse(&self.text, self.header) {
                    Ok(t) => {
                        self.x = 0;
                        self.y = 1.min(t.names.len() - 1);
                        self.table = t;
                        self.error.clear();
                        self.filter.clear();
                        self.generation += 1;
                    }
                    Err(e) => self.error = e,
                }
            }
        });
        ScrollArea::both()
            .id_salt("data_input")
            .max_height(125.)
            .show(ui, |ui| {
                ui.add(
                    TextEdit::multiline(&mut self.text)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(5)
                        .char_limit(2000000),
                );
            });
        if !self.error.is_empty() {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("{} · previous dataset retained", self.error),
            );
        }
    }
}
fn table(ui: &mut Ui, names: &[String], rows: &[&csv::StringRecord]) {
    ScrollArea::both()
        .id_salt("records")
        .show_rows(ui, 24., rows.len() + 1, |ui, range| {
            for i in range {
                ui.horizontal(|ui| {
                    for k in 0..names.len() {
                        let v = if i == 0 {
                            egui::RichText::new(&names[k]).strong()
                        } else {
                            egui::RichText::new(&rows[i - 1][k]).monospace()
                        };
                        ui.add_sized([145., 24.], egui::Label::new(v).truncate());
                    }
                });
            }
        });
}
fn statistics(ui: &mut Ui, names: &[String], rows: &[&csv::StringRecord]) {
    ScrollArea::both().show(ui, |ui| {
        egui::Grid::new("summary").striped(true).show(ui, |ui| {
            for title in [
                "Field",
                "Numeric",
                "Missing",
                "Min",
                "Q1",
                "Median",
                "Q3",
                "Max",
                "Mean",
                "Sample SD",
            ] {
                ui.strong(title);
            }
            ui.end_row();
            for (i, name) in names.iter().enumerate() {
                let v = rows.iter().filter_map(|r| val(r, i)).collect::<Vec<_>>();
                ui.label(name);
                ui.label(v.len().to_string());
                ui.label(rows.iter().filter(|r| r[i].is_empty()).count().to_string());
                if let Some(s) = summary(v) {
                    for v in s {
                        ui.monospace(number(v));
                    }
                }
                ui.end_row();
            }
        });
    });
}
fn regression(
    ui: &mut Ui,
    plot: Plot<'_>,
    points: Vec<[f64; 2]>,
    quadratic: &mut bool,
    predict: &mut f64,
) {
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(quadratic, false, "Linear");
        ui.selectable_value(quadratic, true, "Quadratic");
        ui.label("Predict at X");
        ui.add(egui::DragValue::new(predict).speed(0.1));
    });
    let Some(f) = fit(&points, *quadratic) else {
        ui.label("Need more distinct X values to fit this curve.");
        return;
    };
    ui.horizontal_wrapped(|ui| {
        let equation = if !*quadratic {
            format!("y = {} {:+.6}x", number(f.a - f.b * f.mean), f.b)
        } else {
            format!(
                "y = {:.6} {:+.6}t {:+.6}t²   ·   t = x − ({})",
                f.a,
                f.b,
                f.c,
                number(f.mean)
            )
        };
        ui.monospace(&equation);
        if ui.button("Copy").clicked() {
            ui.ctx().copy_text(equation);
        }
        ui.strong(format!(
            "R² {}   ·   predicted Y {}",
            number(f.r2),
            number(f.predict(*predict))
        ));
    });
    let (lo, hi) = points
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
            (a.min(p[0]), b.max(p[0]))
        });
    let curve = (0..=250)
        .map(|i| {
            let x = lo + (hi - lo) * i as f64 / 250.;
            [x, f.predict(x)]
        })
        .collect::<Vec<_>>();
    plot.height(ui.available_height()).show(ui, |p| {
        p.points(
            Points::new("Samples", points)
                .radius(4.)
                .color(Color32::from_rgb(58, 180, 213)),
        );
        p.line(
            Line::new("Fit", curve)
                .width(2.5)
                .color(Color32::from_rgb(239, 157, 61)),
        );
    });
}
fn distribution(ui: &mut Ui, rows: &[&csv::StringRecord], y: usize, bins: &mut usize) {
    let v = rows.iter().filter_map(|r| val(r, y)).collect::<Vec<_>>();
    let Some([min, q1, med, q3, max, mean, _]) = summary(v.clone()) else {
        ui.label("Choose a numeric column");
        return;
    };
    ui.horizontal_wrapped(|ui| {
        ui.add(egui::Slider::new(bins, 2..=100).text("Bins"));
        ui.label(format!(
            "Median {}   ·   Mean {}   ·   Whiskers show min and max",
            number(med),
            number(mean)
        ));
    });
    let w = if min == max {
        1.
    } else {
        (max - min) / *bins as f64
    };
    let mut counts = vec![0; if min == max { 1 } else { *bins }];
    for x in v {
        counts[(((x - min) / w) as usize).min(*bins - 1)] += 1;
    }
    ui.columns(2, |c| {
        let h = c[0].available_height();
        Plot::new(("hist", y, *bins))
            .height(h)
            .y_axis_label("Count")
            .show(&mut c[0], |p| {
                p.bar_chart(BarChart::new(
                    "Frequency",
                    counts
                        .iter()
                        .enumerate()
                        .map(|(i, &n)| {
                            Bar::new(
                                if min == max {
                                    min
                                } else {
                                    min + (i as f64 + 0.5) * w
                                },
                                n as f64,
                            )
                            .width(w)
                        })
                        .collect(),
                ))
            });
        Plot::new(("box", y))
            .show_x(false)
            .height(h)
            .show(&mut c[1], |p| {
                p.box_plot(BoxPlot::new(
                    "Range",
                    vec![BoxElem::new(1., BoxSpread::new(min, q1, med, q3, max))],
                ))
            });
    });
}
#[derive(Default)]
struct Correlations {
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
        self.generation = Some(generation);
    }
}
fn matrix(
    ui: &mut Ui,
    names: &[String],
    rows: &[&csv::StringRecord],
    corr: &mut bool,
    cache: &mut Correlations,
    generation: u64,
) {
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(corr, true, "Pearson correlation");
        ui.selectable_value(corr, false, "Heatmap");
    });
    let cols = (0..names.len())
        .filter(|&i| rows.iter().any(|r| val(r, i).is_some()))
        .collect::<Vec<_>>();
    if cols.is_empty() {
        ui.label("No numeric data");
        return;
    }
    if !*corr {
        let values = rows
            .iter()
            .flat_map(|r| cols.iter().map(move |&i| val(r, i).unwrap_or(f64::NAN)))
            .collect::<Vec<_>>();
        ui.label(
            cols.iter()
                .enumerate()
                .map(|(i, &k)| format!("{} · {}", i, names[k]))
                .collect::<Vec<_>>()
                .join("    "),
        );
        Plot::new(("heatmap", generation))
            .height(ui.available_height())
            .x_axis_label("Column")
            .y_axis_label("Row")
            .show(ui, |p| {
                p.heatmap(egui_plot::Heatmap::new(values, cols.len()))
            });
        return;
    }
    cache.update(generation, &cols, rows);
    ui.weak("Pairwise complete observations · blue is positive, orange is negative.");
    ScrollArea::both().show(ui, |ui| {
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
                        Color32::from_rgb(35, 122, 180)
                    };
                    let intensity = if r.is_finite() { r.abs() as f32 } else { 0. };
                    let label = if r.is_finite() {
                        format!("{r:.3}")
                    } else {
                        "—".to_owned()
                    };
                    if ui
                        .add_sized(
                            [100., 40.],
                            egui::Button::new(label).fill(color.gamma_multiply(intensity)),
                        )
                        .on_hover_text(format!("{} × {} · {} pairs", names[a], names[b], count))
                        .clicked()
                    {
                        ui.ctx().copy_text(number(r));
                    }
                }
                ui.end_row();
            }
        });
    });
}
#[test]
fn parses_tsv() {
    let t = parse("x\ty\n3\t4\n5\t", true).unwrap();
    assert_eq!(
        pairs(&t.rows.iter().collect::<Vec<_>>(), 0, 1),
        vec![[3., 4.]]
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
