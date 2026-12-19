//! Offline science references, interactive models and calculators.
mod astronomy;
mod chemistry;
mod constants;
mod optics;
mod speakers;
mod waves;

use super::{file_input::Destination, view};
use egui::{Color32, RichText, Ui};

pub(super) const OPTICS: usize = 4;
pub(super) const SPEAKER_BOX: usize = 6;
pub(super) const TABS: &[&str] = &[
    "Elements",
    "Formula mass",
    "Constants",
    "Astronomy",
    "Optics",
    "Waves",
    "Speaker box",
];

use super::standalone::Subtools;
pub(super) const GROUPS: &[Subtools] = &[
    Subtools {
        parent: "Astronomy",
        labels: astronomy::PAGES,
        page: |tools| &mut tools.science.sky.page,
    },
    Subtools {
        parent: "Optics",
        labels: optics::PAGES,
        page: |tools| &mut tools.science.optics.diagram,
    },
    Subtools {
        parent: "Waves",
        labels: waves::PAGES,
        page: |tools| &mut tools.science.waves.page,
    },
];

#[derive(Default)]
pub(super) struct State {
    chemistry: chemistry::Chemistry,
    constants: constants::Constants,
    sky: astronomy::Sky,
    optics: optics::Optics,
    waves: waves::Waves,
    speakers: speakers::Cabinet,
    expression: Option<String>,
}

impl State {
    pub(super) fn destination(&self, selected: Option<usize>) -> Option<Destination> {
        match selected {
            Some(OPTICS) if !self.optics.bench.image_editor_active() => Some(Destination::Optics),
            Some(SPEAKER_BOX) => Some(Destination::SpeakerProject),
            _ => None,
        }
    }
    pub(super) fn separate_previews(&mut self) {
        self.optics.bench.detached = true;
    }
    pub(super) fn poll_files(
        &mut self,
        ctx: &egui::Context,
        owner: Option<Destination>,
        path: &mut Option<std::path::PathBuf>,
        hovered: bool,
    ) {
        let mut take = |target| {
            if owner == Some(target) {
                (path.take(), hovered)
            } else {
                (None, false)
            }
        };
        let (image, over) = take(Destination::Optics);
        self.optics.poll(ctx, image, over);
        let (project, over) = take(Destination::SpeakerProject);
        self.speakers.poll(ctx, project, over);
    }
    pub(super) fn saving(&self) -> bool {
        self.optics.export.saving()
            || self.optics.bench.image_write_pending()
            || self.speakers.export.saving()
    }
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        index: usize,
        slots: Option<&crate::SlotManager>,
        config: &crate::AppConfig,
        palette: &crate::AppPalette,
    ) {
        if index == OPTICS && self.optics.studio(ui, config, palette) {
            return;
        }
        let height = ui.available_height();
        egui::ScrollArea::vertical()
            .id_salt(("science", index))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.push_id(("science", index), |ui| match index {
                    0 => self.chemistry.elements(ui),
                    1 => self.chemistry.formula(ui),
                    2 => self.constants.show(ui, height, &mut self.expression),
                    3 => self.sky.show(ui),
                    OPTICS => self
                        .optics
                        .show(ui, slots.and_then(|s| s.left_hand()), height),
                    5 => self.waves.show(ui),
                    SPEAKER_BOX => self.speakers.show(ui, height),
                    _ => {}
                });
            });
    }

    pub(super) fn take_expression(&mut self) -> Option<String> {
        self.expression.take()
    }
}

fn accent(ui: &Ui) -> Color32 {
    ui.visuals().hyperlink_color
}

fn value(ui: &mut Ui, label: &str, text: impl Into<String>) {
    let text = text.into();
    let inline = ui.layout().main_dir().is_horizontal();
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 21.;
        ui.horizontal_wrapped(|ui| {
            if inline {
                ui.weak(label);
            } else {
                let width = (ui.available_width() * 0.42).clamp(130., 197.);
                view::aligned(
                    ui,
                    width,
                    21.,
                    egui::Label::new(RichText::new(label).weak()),
                );
            }
            let r = ui
                .add(egui::Label::new(RichText::new(&text).strong()).sense(egui::Sense::click()))
                .on_hover_cursor(egui::CursorIcon::Copy);
            let now = ui.input(|i| i.time);
            if r.clicked() {
                ui.ctx().copy_text(text);
                ui.data_mut(|d| d.insert_temp(r.id, now));
            }
            let recent = ui
                .data(|d| d.get_temp::<f64>(r.id))
                .is_some_and(|t| now - t < 1.);
            r.on_hover_text(if recent { "Copied" } else { "Copy value" });
        });
    });
}

fn field(
    ui: &mut Ui,
    label: &str,
    number: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    unit: &str,
    speed: f64,
) {
    let inline = ui.layout().main_dir().is_horizontal();
    ui.horizontal(|ui| {
        if !inline {
            let w = (ui.available_width() - 109.).clamp(130., 209.);
            view::aligned(ui, w, 28., egui::Label::new(label));
        } else if !label.is_empty() {
            ui.label(label);
        }
        ui.add(
            egui::DragValue::new(number)
                .min_size(view::number_size(ui, "−8888.8888"))
                .range(range)
                .speed(speed)
                .max_decimals(6)
                .suffix(format!(" {unit}")),
        );
    });
}

fn ratio(
    ui: &mut Ui,
    label: &str,
    number: &mut f64,
    default: f64,
    range: std::ops::RangeInclusive<f64>,
) {
    view::value_slider(ui, "−8.8888", number, default, |val| {
        egui::Slider::new(val, range).text(label).max_decimals(4)
    });
}

fn choices(ui: &mut Ui, selected: &mut usize, names: &[&str]) {
    ui.horizontal_wrapped(|ui| {
        for (i, name) in names.iter().enumerate() {
            ui.selectable_value(selected, i, *name);
        }
    });
}

fn format_unit(value: f64, unit: &str) -> String {
    if value == 0. {
        return format!("0 {unit}");
    }
    if !value.is_finite() {
        return format!("{value} {unit}");
    }
    let exponent = ((value.abs().log10() / 3.).floor() as i32).clamp(-5, 5);
    let prefix = ["f", "p", "n", "µ", "m", "", "k", "M", "G", "T", "P"][(exponent + 5) as usize];
    let scaled = value / 1000_f64.powi(exponent);
    let number = if scaled.abs() >= 1000. || scaled.abs() < 0.001 {
        return format!("{value:.5e} {unit}");
    } else {
        format!("{scaled:.5}")
    };
    format!(
        "{} {prefix}{unit}",
        number.trim_end_matches('0').trim_end_matches('.')
    )
}

#[test]
fn engineering_units_cover_extreme_magnitudes() {
    assert_eq!(format_unit(1e-15, "s"), "1 fs");
    assert_eq!(format_unit(-1e18, "Hz"), "-1.00000e18 Hz");
    assert_eq!(format_unit(1e-30, "m"), "1.00000e-30 m");
    assert_eq!(format_unit(f64::INFINITY, "s"), "inf s");
    assert_eq!(format_unit(f64::NAN, "s"), "NaN s");
}
