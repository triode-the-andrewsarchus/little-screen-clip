use super::*;
use crate::tools::{
    settings::{STORAGE, Writer},
    view::number_size,
};
use little_clip_core::{
    config::get_user_config_path,
    file_source::{FileSource, create_file_in, read_file_snapshot_with_source},
    jobs::task::Task,
    kernel_interface::create_content_directory,
};
use num_complex::Complex64;
use serde::{Deserialize, Serialize};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Default, PartialEq, Clone, Copy)]
enum Tab {
    #[default]
    Numbers,
    History,
    Constants,
    Plane,
}
#[derive(Default, PartialEq, Clone, Copy)]
pub enum Style {
    #[default]
    Auto,
    Decimal,
    Significant,
    Scientific,
    Engineering,
}
#[derive(Clone, Copy)]
pub struct Format {
    style: Style,
    digits: usize,
}
impl Default for Format {
    fn default() -> Self {
        Self {
            style: Style::Auto,
            digits: 6,
        }
    }
}
impl Format {
    pub fn render(self, v: f64) -> String {
        let d = self.digits;
        if !v.is_finite() {
            return v.to_string();
        }
        match self.style {
            Style::Auto => v.to_string(),
            Style::Decimal => format!("{v:.d$}"),
            Style::Scientific => format!("{v:.d$e}"),
            Style::Significant => format!("{:.*e}", d - 1, v),
            Style::Engineering => {
                let exp = if v == 0. {
                    0
                } else {
                    (v.abs().log10() / 3.).floor() as i32 * 3
                };
                let m = if exp < -306 {
                    v * 1e300 / 10f64.powi(exp + 300)
                } else {
                    v / 10f64.powi(exp)
                };
                format!("{m:.d$}e{exp}")
            }
        }
    }
    pub fn decimal(self, a: &Answer) -> Option<String> {
        if !a.warning.is_empty() {
            return None;
        }
        if self.style == Style::Auto {
            return a.approximation.clone();
        }
        if let Some(roots) = &a.roots {
            let values = roots
                .iter()
                .map(|&x| self.render(x))
                .collect::<Vec<_>>()
                .join(", ");
            return Some(
                match a
                    .approximation
                    .as_deref()
                    .and_then(|s| s.split_once(" ∈ {"))
                {
                    Some((var, _)) => format!("{var} ∈ {{{values}}}"),
                    None => values,
                },
            );
        }
        a.value
            .map(|v| self.render(v))
            .or_else(|| a.approximation.clone())
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    enabled: bool,
    rows: Vec<(String, String)>,
}
#[derive(Default)]
pub struct Panel {
    pub open: bool,
    tab: Tab,
    pub format: Format,
    search: String,
    constants: String,
    saved: Saved,
    source: Arc<Mutex<Option<FileSource>>>,
    load_job: Option<Task<Result<(Option<FileSource>, Saved, Option<String>)>>>,
    writer: Writer<()>,
    dirty: bool,
    user_modified: bool,
    pub enabled: bool,
    loaded: bool,
    error: Option<String>,
    plane: String,
    transform: String,
    roots: bool,
    points: Vec<Complex64>,
    problem: Option<String>,
}
impl Panel {
    pub fn inserting(&self) -> bool {
        self.tab == Tab::Constants
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        if !self.loaded {
            self.loaded = true;
            self.load_job = Some(Task::start_unbounded(&STORAGE, |_| {
                let Some(p) = get_user_config_path() else {
                    return Ok((None, Saved::default(), None));
                };
                match read_file_snapshot_with_source(
                    &p.with_file_name("calculator-history.json"),
                    4 * 1024 * 1024,
                ) {
                    Ok((bytes, file)) => match serde_json::from_slice(&bytes) {
                        Ok(saved) => Ok((Some(file), saved, None)),
                        Err(e) => Ok((Some(file), Saved::default(), Some(e.to_string()))),
                    },
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        Ok((None, Saved::default(), None))
                    }
                    Err(e) => Err(e.to_string()),
                }
            }));
        }
        if let Some(job) = &self.load_job {
            if let Some(res) = job.poll() {
                self.load_job = None;
                match res {
                    Ok(Ok((file, saved, parse_err))) => {
                        if let Ok(mut guard) = self.source.lock()
                            && guard.is_none()
                        {
                            *guard = file;
                        }
                        if !self.user_modified {
                            self.saved = saved;
                            self.enabled = self.saved.enabled;
                            if let Some(err) = parse_err {
                                self.error = Some(err);
                            }
                        }
                    }
                    Ok(Err(e)) => self.error = Some(e),
                    Err(e) => self.error = Some(e.to_string()),
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(25));
            }
        }
        let _ = self.writer.poll(ctx);
        if let Some(err) = self.writer.error.take() {
            self.error = Some(err);
        }
        if self.dirty && self.load_job.is_none() {
            self.dirty = false;
            self.enqueue_write(ctx);
        }
    }
    fn enqueue_write(&mut self, ctx: &egui::Context) {
        self.error = None;
        self.saved.enabled = self.enabled;
        let snapshot = self.saved.clone();
        let source = Arc::clone(&self.source);
        self.writer.start(ctx, move || {
            let p = get_user_config_path()
                .ok_or("No configuration directory")?
                .with_file_name("calculator-history.json");
            let bytes = serde_json::to_vec(&snapshot).map_err(|e| e.to_string())?;
            if bytes.len() > 4 * 1024 * 1024 {
                return Err("History file full".into());
            }
            let mut guard = source
                .lock()
                .map_err(|_| "History state unavailable".to_string())?;
            let next = if let Some(f) = guard.as_ref() {
                f.write(&p, &bytes)?
            } else {
                let dir = create_content_directory(p.parent().ok_or("Missing directory")?)
                    .map_err(|e| e.to_string())?;
                FileSource::capture_file(&create_file_in(&p, &bytes, &dir)?)?
            };
            *guard = Some(next);
            Ok(())
        });
    }
    pub fn record(&mut self, ctx: Option<&egui::Context>, row: &Row) {
        if !self.enabled {
            return;
        }
        let result = if row.graph.is_some() {
            "Plot".into()
        } else {
            let mut answers = row.answers().map(|a| a.plain.as_str()).collect::<Vec<_>>();
            answers.dedup();
            answers.join(" · ")
        };
        self.saved
            .rows
            .push((row.text.clone(), result.chars().take(1024).collect()));
        if self.saved.rows.len() > 256 {
            self.saved.rows.remove(0);
        }
        self.user_modified = true;
        if let Some(ctx) = ctx
            && self.load_job.is_none()
        {
            self.enqueue_write(ctx);
        } else {
            self.dirty = true;
        }
    }
    fn history(&mut self, ui: &mut Ui, tape: &[Row]) -> Option<String> {
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            if ui
                .checkbox(&mut self.enabled, "Save history on this device")
                .on_hover_text(
                    "Keeps 256 inputs and result summaries. Turning this off erases saved history.",
                )
                .changed()
            {
                if self.enabled {
                    self.saved.rows.clear();
                    for row in tape.iter().rev().take(256).rev() {
                        if !row.pending() {
                            self.saved.rows.push((
                                row.text.clone(),
                                row.answers()
                                    .next()
                                    .map(|a| a.plain.chars().take(1024).collect())
                                    .unwrap_or_default(),
                            ));
                        }
                    }
                } else {
                    self.saved.rows.clear();
                }
                self.user_modified = true;
                if self.load_job.is_none() {
                    self.enqueue_write(ui.ctx());
                } else {
                    self.dirty = true;
                }
            }
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search calculations"));
            if ui.button("Erase saved history").clicked() {
                self.saved.rows.clear();
                self.user_modified = true;
                if self.load_job.is_some() {
                    self.dirty = true;
                } else if self.source.lock().is_ok_and(|g| g.is_some()) {
                    self.enqueue_write(ui.ctx());
                }
            }
        });
        let q = self.search.to_lowercase();
        ScrollArea::vertical()
            .id_salt("calculator_history_scroll")
            .max_height(165.)
            .show(ui, |ui| {
                let mut line = |s: &str, a: &str| {
                    if format!("{s} {a}").to_lowercase().contains(&q)
                        && ui.selectable_label(false, format!("{s}   {a}")).clicked()
                    {
                        pick = Some(s.to_owned())
                    }
                };
                if self.enabled {
                    for (s, a) in self.saved.rows.iter().rev() {
                        line(s, a)
                    }
                } else {
                    for row in tape.iter().rev() {
                        line(
                            &row.text,
                            row.answers().next().map_or("", |a| a.plain.as_str()),
                        );
                    }
                }
            });
        pick
    }
    pub fn show(&mut self, ui: &mut Ui, tape: &[Row]) -> Option<String> {
        ui.horizontal_wrapped(|ui| {
            for (tab, name) in [
                (Tab::Numbers, "Number format"),
                (Tab::History, "History"),
                (Tab::Constants, "Constants"),
                (Tab::Plane, "Complex plane"),
            ] {
                ui.selectable_value(&mut self.tab, tab, name);
            }
        });
        if let Some(e) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        match self.tab {
            Tab::Numbers => {
                ui.horizontal_wrapped(|ui| {
                    for (s, name) in [
                        (Style::Auto, "Auto"),
                        (Style::Decimal, "Decimal"),
                        (Style::Significant, "Significant figures"),
                        (Style::Scientific, "Scientific"),
                        (Style::Engineering, "Engineering"),
                    ] {
                        ui.selectable_value(&mut self.format.style, s, name);
                    }
                    if self.format.style != Style::Auto {
                        ui.add(
                            egui::DragValue::new(&mut self.format.digits)
                                .min_size(number_size(ui, "88 digits"))
                                .range(1..=15)
                                .suffix(" digits"),
                        );
                    }
                });
                ui.weak("Formatting applies to approximate values. Changing digits preserves the exact result and engine precision.");
            }
            Tab::History => return self.history(ui, tape),
            Tab::Constants => return constants(ui, &mut self.constants),
            Tab::Plane => self.plane(ui),
        }
        None
    }
    fn plane(&mut self, ui: &mut Ui) {
        let mut result = None;
        let submitted = |ui: &Ui, edit: &egui::Response| {
            edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
        };
        ui.horizontal_wrapped(|ui| {
            if ui
                .toggle_value(&mut self.roots, "Polynomial roots")
                .changed()
            {
                self.points.clear();
                self.problem = None;
            }
            let hint = if self.roots {
                "Coefficients, highest power first · 1 0 1"
            } else {
                "Real, imaginary · 1,2 ; -3,4"
            };
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.plane)
                    .desired_width(425.)
                    .char_limit(1024)
                    .hint_text(hint),
            );
            let plane_enter = submitted(ui, &r);
            if ui.button("Draw").clicked() || plane_enter {
                self.points.clear();
                result = Some(plane_data(&self.plane, self.roots));
                if plane_enter {
                    r.request_focus();
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Transform");
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.transform)
                    .desired_width(215.)
                    .char_limit(1024)
                    .hint_text("z^2 + i"),
            );
            let transform_enter = submitted(ui, &edit);
            if ui.button("Apply").clicked() || transform_enter {
                result = Some(transform(&self.points, &self.transform));
                if transform_enter {
                    edit.request_focus();
                }
            }
        });
        if let Some(result) = result {
            match result {
                Ok(points) => {
                    self.points = points;
                    self.problem = None;
                }
                Err(error) => self.problem = Some(error),
            }
        }
        if let Some(e) = &self.problem {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        if self.points.is_empty() {
            return;
        }
        ui.horizontal(|ui| {
            egui_plot::Plot::new("complex")
                .height(225.)
                .width(ui.available_width() * 0.6)
                .data_aspect(1.)
                .include_x(0.)
                .include_y(0.)
                .x_axis_label("Real")
                .y_axis_label("Imaginary")
                .show(ui, |p| {
                    p.points(
                        egui_plot::Points::new(
                            "z",
                            self.points.iter().map(|z| [z.re, z.im]).collect::<Vec<_>>(),
                        )
                        .radius(5.),
                    );
                });
            ui.vertical(|ui| {
                ui.strong(format!("{} points", self.points.len()));
                ScrollArea::vertical()
                    .id_salt("complex_values")
                    .max_height(190.)
                    .show(ui, |ui| {
                        for (idx, z) in self.points.iter().enumerate() {
                            let label = format!("{}   {:.6} {:+.6}i", idx + 1, z.re, z.im);
                            if ui
                                .add(
                                    egui::Button::new(RichText::new(label).monospace())
                                        .frame(false),
                                )
                                .on_hover_text("Copy coordinates")
                                .clicked()
                            {
                                ui.ctx().copy_text(format!("{},{}", z.re, z.im));
                            }
                        }
                    });
            });
        });
    }
}
fn plane_data(text: &str, roots: bool) -> Result<Vec<Complex64>> {
    let numbers = |s: &str| {
        s.split([',', ' '])
            .filter(|s| !s.is_empty())
            .map(|s| {
                s.trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| "Enter finite numbers".to_string())
            })
            .collect::<Result<Vec<_>>>()
    };
    if roots {
        return super::super::roots::polynomial(&numbers(text)?);
    }
    text.split(';')
        .map(|s| match numbers(s)?.as_slice() {
            [x, y] => Ok(Complex64::new(*x, *y)),
            _ => Err("Enter pairs such as 1,2 ; 3,4".into()),
        })
        .collect()
}
fn constants(ui: &mut Ui, query: &mut String) -> Option<String> {
    ui.add(egui::TextEdit::singleline(query).hint_text("Search name or unit"));
    let mut pick = None;
    ScrollArea::vertical()
        .id_salt("calculator_constants_scroll")
        .max_height(175.)
        .show(ui, |ui| {
            for (name, v) in [
                ("Pi", "pi"),
                ("Euler’s number", "e"),
                ("Golden ratio", "((1+sqrt(5))/2)"),
                ("Speed of light · m/s", "299792458"),
                ("Planck constant · J s", "6.62607015e-34"),
                ("Boltzmann constant · J/K", "1.380649e-23"),
                ("Elementary charge · C", "1.602176634e-19"),
                ("Avogadro constant · 1/mol", "6.02214076e23"),
                ("Standard gravity · m/s²", "9.80665"),
                ("Standard atmosphere · Pa", "101325"),
                ("Inch · m", "0.0254"),
                ("One horsepower · W", "745.69987158227"),
            ] {
                if name.to_lowercase().contains(&query.to_lowercase())
                    && ui
                        .selectable_label(false, format!("{name}   {v}"))
                        .clicked()
                {
                    pick = Some(v.into());
                }
            }
        });
    pick
}

fn transform(points: &[Complex64], formula: &str) -> Result<Vec<Complex64>> {
    if points.is_empty() {
        return Err("Draw points or roots first.".into());
    }
    let expr = super::expression::parse(formula)?;
    points
        .iter()
        .map(|z| {
            complex_value(&expr, *z)
                .filter(|v| v.is_finite())
                .ok_or_else(|| "Invalid transform. Try z^2, 1/z or exp(i*pi/4)*z.".into())
        })
        .collect()
}
fn complex_value(e: &super::expression::Expr, z: Complex64) -> Option<Complex64> {
    let args =
        e.1.iter()
            .map(|arg| complex_value(arg, z))
            .collect::<Option<Vec<_>>>()?;
    Some(match (e.0.as_str(), args.as_slice()) {
        ("z", []) => z,
        ("i", []) => Complex64::i(),
        ("pi", []) => std::f64::consts::PI.into(),
        ("e", []) => std::f64::consts::E.into(),
        (s, []) => s.parse::<f64>().ok()?.into(),
        ("neg", [x]) => -*x,
        ("conj", [x]) => x.conj(),
        ("exp", [x]) => x.exp(),
        ("sin", [x]) => x.sin(),
        ("cos", [x]) => x.cos(),
        ("tan", [x]) => x.tan(),
        ("sinh", [x]) => x.sinh(),
        ("cosh", [x]) => x.cosh(),
        ("tanh", [x]) => x.tanh(),
        ("sqrt", [x]) => x.sqrt(),
        ("ln" | "log", [x]) => x.ln(),
        ("abs", [x]) => Complex64::new(x.norm(), 0.0),
        ("+", [a, b]) => a + b,
        ("-", [a, b]) => a - b,
        ("*", [a, b]) => a * b,
        ("/", [a, b]) => a / b,
        ("^", [a, b]) => a.powc(*b),
        _ => return None,
    })
}
#[test]
fn plane_transform_and_engineering() {
    let points = plane_data("1 0 1", true).unwrap();
    assert!(
        transform(&points, "z^2")
            .unwrap()
            .iter()
            .all(|v| (*v + 1.).norm() < 1e-10)
    );
    assert_eq!(
        Format {
            style: Style::Engineering,
            digits: 2
        }
        .render(0.000123),
        "123.00e-6"
    );
}

#[test]
fn record_queues_history_write_without_ui_thread_disk_io() {
    let mut panel = Panel {
        enabled: true,
        ..Default::default()
    };
    let row = Row {
        text: "1 + 1".into(),
        input: Scope::default().compile("1 + 1").unwrap(),
        graph: None,
        states: vec![],
        vote: Vote::Empty,
        preview: Default::default(),
    };
    panel.record(None, &row);
    assert!(panel.dirty);
    assert!(panel.user_modified);
    assert_eq!(panel.saved.rows.len(), 1);
    assert_eq!(panel.saved.rows[0].0, "1 + 1");
}

#[test]
fn complex_transform_supports_elementary_funcs_and_format_decimal_respects_warning_and_roots() {
    let pts = [Complex64::new(3.0, 4.0)];
    let abs_out = transform(&pts, "abs(z)").unwrap();
    assert!((abs_out[0].re - 5.0).abs() < 1e-12 && abs_out[0].im.abs() < 1e-12);

    let euler = transform(&[Complex64::new(1.0, 0.0)], "e^(i*pi)*z").unwrap();
    assert!((euler[0] + Complex64::new(1.0, 0.0)).norm() < 1e-12);

    let sin_out = transform(&[Complex64::new(0.5, 0.25)], "sin(z)").unwrap();
    assert!((sin_out[0] - Complex64::new(0.5, 0.25).sin()).norm() < 1e-12);

    let fmt = Format {
        style: Style::Decimal,
        digits: 2,
    };
    let mut warn_ans: Answer = serde_json::from_value(serde_json::json!({
        "plain": "x",
        "value": 1.5,
        "warning": "No conclusive result"
    }))
    .unwrap();
    assert_eq!(fmt.decimal(&warn_ans), None);
    warn_ans.warning.clear();
    warn_ans.approximation = Some("theta ∈ {1.5, -2.25}".into());
    warn_ans.roots = Some(vec![-2.25, 1.5]);
    assert_eq!(
        fmt.decimal(&warn_ans).as_deref(),
        Some("theta ∈ {-2.25, 1.50}")
    );
}
