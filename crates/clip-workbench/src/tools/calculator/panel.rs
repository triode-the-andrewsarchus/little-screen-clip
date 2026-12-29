use super::*;
use crate::tools::{settings::STORAGE, view::number_size};
use little_clip_core::{
    config::get_user_config_path,
    file_source::{FileSource, create_file_in, read_file_snapshot_with_source},
    jobs::{
        JobError,
        task::{AcceptedWrite, Task},
    },
    kernel_interface::create_content_directory,
};
use num_complex::Complex64;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Default, PartialEq, Clone, Copy)]
enum Tab {
    #[default]
    Numbers,
    History,
    Constants,
    Units,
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
    pub precision_digits: usize,
}
impl Default for Format {
    fn default() -> Self {
        Self {
            style: Style::Auto,
            digits: 6,
            precision_digits: 15,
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
    #[serde(default)]
    date_format: super::datetime::DateFormat,
    rows: Vec<(String, String)>,
}
type HistorySnapshot = (Option<FileSource>, Saved);

#[derive(Default)]
pub struct Panel {
    pub open: bool,
    tab: Tab,
    pub format: Format,
    search: String,
    constants: String,
    units_query: String,
    unit_sym_draft: String,
    unit_name_draft: String,
    unit_def_draft: String,
    unit_si_prefix: bool,
    unit_iec_prefix: bool,
    custom_units: super::units::CustomUnitStore,
    units_path: Option<PathBuf>,
    units_source: Option<FileSource>,
    units_load_job: Option<Task<Result<(Option<FileSource>, super::units::CustomUnitStore)>>>,
    units_writer: Option<AcceptedWrite<Result<FileSource>>>,
    units_dirty: bool,
    units_ready: bool,
    units_error: Option<String>,
    saved: Saved,
    path: Option<PathBuf>,
    source: Option<FileSource>,
    load_job: Option<Task<Result<HistorySnapshot>>>,
    writer: Option<AcceptedWrite<Result<FileSource>>>,
    dirty: bool,
    ready: bool,
    error: Option<String>,
    plane: String,
    transform: String,
    roots: bool,
    points: Vec<Complex64>,
    problem: Option<String>,
}
impl Saved {
    fn read(path: &Path) -> Result<HistorySnapshot> {
        match read_file_snapshot_with_source(path, 4 * 1024 * 1024) {
            Ok((bytes, file)) => serde_json::from_slice(&bytes)
                .map(|saved| (Some(file), saved))
                .map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((None, Self::default())),
            Err(e) => Err(e.to_string()),
        }
    }

    fn write(&self, path: &Path, source: Option<FileSource>) -> Result<FileSource> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if bytes.len() > 4 * 1024 * 1024 {
            return Err("History file full".into());
        }
        if let Some(file) = source {
            return file.write(path, &bytes);
        }
        let dir = create_content_directory(path.parent().ok_or("Missing directory")?)
            .map_err(|e| e.to_string())?;
        FileSource::capture_file(&create_file_in(path, &bytes, &dir)?)
    }

    fn trim(&mut self) {
        self.rows.drain(..self.rows.len().saturating_sub(256));
    }
}

impl Panel {
    pub fn date_format(&self) -> super::datetime::DateFormat {
        self.saved.date_format
    }
    pub fn inserting(&self) -> bool {
        matches!(self.tab, Tab::Constants | Tab::Units)
    }
    pub fn start_load(&mut self, ctx: &egui::Context) {
        if self.path.is_none() && self.error.is_none() {
            self.path = get_user_config_path().map(|p| p.with_file_name("calculator-history.json"));
            if self.path.is_none() {
                self.error = Some("No configuration directory".into());
            }
        }
        if self.units_path.is_none() && self.units_error.is_none() {
            self.units_path = super::units::CustomUnitStore::file_path();
        }
        if self.path.is_some() || self.units_path.is_some() {
            self.poll_save(ctx);
        }
    }

    fn finish_load(&mut self, source: Option<FileSource>, mut saved: Saved) {
        self.source = source;
        if saved.enabled && !self.saved.rows.is_empty() {
            saved.rows.append(&mut self.saved.rows);
            saved.trim();
            self.dirty = true;
        }
        self.saved = saved;
        self.ready = true;
    }

    pub fn poll_save(&mut self, ctx: &egui::Context) -> bool {
        let Some(path) = self.path.clone() else {
            return false;
        };
        if !self.ready && self.error.is_none() {
            let job = self.load_job.get_or_insert_with(|| {
                let path = path.clone();
                Task::start_unbounded(&STORAGE, move |_| Saved::read(&path))
            });
            if let Some(result) = job.poll() {
                self.load_job = None;
                match result {
                    Ok(Ok((source, saved))) => self.finish_load(source, saved),
                    Err(JobError::QueueFull) => {}
                    Ok(Err(e)) => self.error = Some(e),
                    Err(e) => self.error = Some(e.to_string()),
                }
            }
        }
        if let Some(result) = self.writer.as_ref().and_then(AcceptedWrite::poll) {
            self.writer = None;
            match result {
                Ok(Ok(source)) => self.source = Some(source),
                Err(JobError::QueueFull) => self.dirty = true,
                Ok(Err(e)) => self.error = Some(e),
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        // Only the completed write knows the revision for the next snapshot.
        if self.ready && self.dirty && self.writer.is_none() {
            self.dirty = false;
            self.error = None;
            let snapshot = self.saved.clone();
            let source = self.source.clone();
            self.writer = Some(AcceptedWrite::start(&STORAGE, move || {
                snapshot.write(&path, source)
            }));
        }
        let units_pending = self.poll_custom_units();
        let pending =
            (!self.ready && self.error.is_none()) || self.writer.is_some() || units_pending;
        if pending {
            ctx.request_repaint_after(Duration::from_millis(25));
        }
        pending
    }

    fn poll_custom_units(&mut self) -> bool {
        let Some(path) = self.units_path.clone() else {
            return false;
        };
        if !self.units_ready && self.units_error.is_none() {
            let job = self.units_load_job.get_or_insert_with(|| {
                let path = path.clone();
                Task::start_unbounded(&STORAGE, move |_| {
                    super::units::CustomUnitStore::load_from_path(&path)
                })
            });
            if let Some(result) = job.poll() {
                self.units_load_job = None;
                match result {
                    Ok(Ok((source, mut store))) => {
                        self.units_source = source;
                        if !self.custom_units.units.is_empty() {
                            store.units.extend(self.custom_units.units.clone());
                            self.units_dirty = true;
                        }
                        super::units::set_custom_units(store.units.clone());
                        self.custom_units = store;
                        self.units_ready = true;
                    }
                    Err(JobError::QueueFull) => {}
                    Ok(Err(e)) => self.units_error = Some(e),
                    Err(e) => self.units_error = Some(e.to_string()),
                }
            }
        }
        if let Some(result) = self.units_writer.as_ref().and_then(AcceptedWrite::poll) {
            self.units_writer = None;
            match result {
                Ok(Ok(source)) => self.units_source = Some(source),
                Err(JobError::QueueFull) => self.units_dirty = true,
                Ok(Err(e)) => self.units_error = Some(e),
                Err(e) => self.units_error = Some(e.to_string()),
            }
        }
        if self.units_ready && self.units_dirty && self.units_writer.is_none() {
            self.units_dirty = false;
            self.units_error = None;
            let snapshot = self.custom_units.clone();
            let source = self.units_source.clone();
            self.units_writer = Some(AcceptedWrite::start(&STORAGE, move || {
                super::units::CustomUnitStore::save_to_path(&path, source, &snapshot)
            }));
        }
        (!self.units_ready && self.units_error.is_none()) || self.units_writer.is_some()
    }

    fn erase(&mut self) {
        self.saved.rows.clear();
        self.dirty = true;
    }

    pub fn record(&mut self, row: &Row) {
        if self.ready && !self.saved.enabled {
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
        self.saved.trim();
        self.dirty = self.ready;
    }
    fn history(&mut self, ui: &mut Ui, tape: &[Row]) -> Option<String> {
        let mut pick = None;
        if !self.ready && self.error.is_none() {
            ui.spinner();
        }
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(self.ready, |ui| {
                if ui.checkbox(&mut self.saved.enabled, "Save history on this device")
                    .on_hover_text("Keeps 256 inputs and result summaries. Turning this off erases saved history.")
                    .changed()
                {
                    self.erase();
                    if self.saved.enabled {
                        for row in tape.iter().rev().take(256).rev().filter(|row| !row.pending()) {
                            self.record(row);
                        }
                    }
                }
                if ui.button("Erase saved history").clicked() {
                    self.erase();
                }
            });
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search calculations"));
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
                if self.saved.enabled {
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
                (Tab::Units, "Units"),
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
                    ui.separator();
                    ui.label("N() precision:");
                    ui.add(
                        egui::DragValue::new(&mut self.format.precision_digits)
                            .min_size(number_size(ui, "500 digits"))
                            .range(1..=500)
                            .suffix(" digits"),
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Date format:");
                    let before = self.saved.date_format;
                    for fmt in [
                        super::datetime::DateFormat::Iso,
                        super::datetime::DateFormat::Us,
                        super::datetime::DateFormat::Eu,
                    ] {
                        ui.selectable_value(&mut self.saved.date_format, fmt, fmt.label());
                    }
                    if self.saved.date_format != before {
                        self.dirty = self.ready;
                    }
                });
                ui.weak("Formatting applies to approximate values. Changing digits preserves the exact result and engine precision.");
            }
            Tab::History => return self.history(ui, tape),
            Tab::Constants => return constants(ui, &mut self.constants),
            Tab::Units => return self.units_tab(ui),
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

impl Panel {
    fn units_tab(&mut self, ui: &mut Ui) -> Option<String> {
        let mut pick = None;
        if let Some(err) = &self.units_error {
            ui.colored_label(ui.visuals().error_fg_color, err);
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.unit_sym_draft)
                    .desired_width(80.)
                    .hint_text("Symbol"),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.unit_name_draft)
                    .desired_width(110.)
                    .hint_text("Name"),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.unit_def_draft)
                    .desired_width(130.)
                    .hint_text("67 * in"),
            );
            ui.checkbox(&mut self.unit_si_prefix, "SI");
            ui.checkbox(&mut self.unit_iec_prefix, "IEC");
            if ui.button("Add unit").clicked() {
                let sym = self.unit_sym_draft.trim().to_owned();
                let def_src = self.unit_def_draft.trim().to_owned();
                let valid = !sym.is_empty()
                    && sym.chars().all(|c| c.is_alphanumeric() || c == '_')
                    && super::units::parse_unit_formula(&def_src, &Default::default()).is_ok();
                if valid {
                    let name = if self.unit_name_draft.trim().is_empty() {
                        sym.clone()
                    } else {
                        self.unit_name_draft.trim().to_owned()
                    };
                    self.custom_units.units.retain(|u| u.symbol != sym);
                    self.custom_units.units.push(super::units::CustomUnitDef {
                        symbol: sym,
                        name,
                        definition: def_src,
                        allow_si_prefix: self.unit_si_prefix,
                        allow_iec_prefix: self.unit_iec_prefix,
                    });
                    super::units::set_custom_units(self.custom_units.units.clone());
                    self.units_dirty = true;
                    self.units_error = None;
                    self.unit_sym_draft.clear();
                    self.unit_name_draft.clear();
                    self.unit_def_draft.clear();
                } else {
                    self.units_error = Some(
                        "Enter an alphanumeric symbol and valid unit formula (e.g. 67 * in)."
                            .into(),
                    );
                }
            }
        });
        if let Some(warn) = super::units::builtin_shadows_warning(&self.unit_sym_draft) {
            ui.colored_label(ui.visuals().warn_fg_color, warn);
        }
        if !self.custom_units.units.is_empty() {
            let mut remove_sym = None;
            ui.horizontal_wrapped(|ui| {
                ui.weak("Custom:");
                for u in &self.custom_units.units {
                    if ui
                        .small_button(format!("{} = {}  ×", u.symbol, u.definition))
                        .on_hover_text("Click to remove custom unit")
                        .clicked()
                    {
                        remove_sym = Some(u.symbol.clone());
                    }
                }
            });
            if let Some(sym) = remove_sym {
                self.custom_units.units.retain(|u| u.symbol != sym);
                super::units::set_custom_units(self.custom_units.units.clone());
                self.units_dirty = true;
            }
        }
        ui.add(
            egui::TextEdit::singleline(&mut self.units_query)
                .hint_text("Search unit symbol or family"),
        );
        let q = self.units_query.to_lowercase();
        ScrollArea::vertical()
            .id_salt("calculator_units_scroll")
            .max_height(130.)
            .show(ui, |ui| {
                for (label, token) in [
                    ("SI energy · J, kJ, MJ", "J"),
                    ("SI power · W, kW, MW", "kW"),
                    ("Typography · pt, pica, twip, px", "pt"),
                    ("IEC data · bit, B, KiB, MiB, GiB", "KiB"),
                    ("Temperature · K, degC, degF, degR", "degC"),
                    ("Logarithmic · dB, dBm, dBW, dBV, Np", "dBm"),
                    ("Fuel economy · mpg, L/100km, km/L", "L/100km"),
                    ("Astronomy · au, ly, pc, M_sun, R_sun", "pc"),
                    ("Cooking · tsp, tbsp, floz, cup, pint, gal", "floz"),
                    ("Pressure · Pa, bar, atm, torr, psi", "psi"),
                    ("CGS magnetism · G (gauss), Oe, Mx", "G"),
                    ("Radiation · Bq, Gy, Sv, Ci, rem, R", "Sv"),
                ] {
                    if label.to_lowercase().contains(&q)
                        && ui.selectable_label(false, label).clicked()
                    {
                        pick = Some(token.to_owned());
                    }
                }
            });
        pick
    }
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
            digits: 2,
            precision_digits: 15,
        }
        .render(0.000123),
        "123.00e-6"
    );
}

#[test]
fn record_queues_history_write_without_ui_thread_disk_io() {
    let mut panel = Panel {
        ready: true,
        saved: Saved {
            enabled: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let row = Row {
        text: "1 + 1".into(),
        input_latex: None,
        input: Scope::default().compile("1 + 1").unwrap(),
        graph: None,
        states: vec![],
        vote: Vote::Empty,
        input_preview: Default::default(),
        preview: Default::default(),
    };
    panel.record(&row);
    assert!(panel.dirty);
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
        precision_digits: 15,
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

#[test]
fn load_merges_early_rows_only_when_saving_was_enabled() {
    for enabled in [true, false] {
        let mut panel = Panel::default();
        let row = Row {
            text: "2".into(),
            input_latex: None,
            input: Scope::default().compile("2").unwrap(),
            graph: None,
            states: vec![],
            vote: Vote::Empty,
            input_preview: Default::default(),
            preview: Default::default(),
        };
        panel.record(&row);
        assert!(!panel.dirty);
        let rows = if enabled {
            vec![("1".into(), "1".into()); 256]
        } else {
            vec![]
        };
        panel.finish_load(
            None,
            Saved {
                enabled,
                rows,
                ..Default::default()
            },
        );
        assert_eq!(panel.dirty, enabled);
        if enabled {
            assert_eq!(panel.saved.rows.len(), 256);
            assert_eq!(panel.saved.rows[0].0, "1");
            assert_eq!(panel.saved.rows[255].0, "2");
        } else {
            assert!(panel.saved.rows.is_empty());
        }
    }
}

#[test]
fn erase_follows_an_accepted_first_write_using_its_revision() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("history.json");
    let mut panel = Panel {
        path: Some(path.clone()),
        ready: true,
        ..Default::default()
    };
    panel.saved = Saved {
        enabled: true,
        rows: vec![("1".into(), "1".into())],
        ..Default::default()
    };
    let first = panel.saved.clone();
    let dest = path.clone();
    let (release, wait) = std::sync::mpsc::channel();
    let jobs = little_clip_core::BackgroundJobs::new(1, 1);
    panel.writer = Some(AcceptedWrite::start(&jobs, move || {
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        first.write(&dest, None)
    }));
    let ctx = egui::Context::default();
    panel.erase();
    assert!(panel.poll_save(&ctx) && panel.dirty && panel.source.is_none());
    release.send(()).unwrap();
    let start = std::time::Instant::now();
    while panel.poll_save(&ctx) {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::yield_now();
    }
    assert!(panel.error.is_none(), "{:?}", panel.error);
    let (source, saved) = Saved::read(&path).unwrap();
    assert!(source.is_some() && saved.enabled && saved.rows.is_empty());
}
