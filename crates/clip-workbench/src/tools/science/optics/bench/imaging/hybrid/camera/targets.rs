//! Keep a short list of normalized field coordinates across camera edits.
//! Nothing changes in a running study until the user replaces its probes.
use super::{
    super::super::{
        Page,
        probe::{MAX_PROBES, Plan, Probe},
    },
    Action, Ui,
};

#[derive(Default)]
pub(in super::super) struct Targets {
    points: Vec<Probe>,
    contrast: bool,
}

impl Targets {
    pub fn controls(
        &mut self,
        ui: &mut Ui,
        current: Probe,
        mtf: bool,
        grid: usize,
    ) -> Option<Action> {
        let mut action = None;
        let pinned = self.points.contains(&current);
        let enabled = !pinned && self.points.len() < MAX_PROBES;
        let label = if pinned {
            "Pinned"
        } else if current
            .conditions
            .polarization
            .is_some_and(|s| s.analyzer.is_none())
        {
            "Pin unpolarized PSF"
        } else {
            "Pin for study"
        };
        let button = egui::Button::new(label).small();
        if ui.add_enabled(enabled, button)
            .on_hover_text("Save the selected object position, wavelength and virtual plate shift. An MTF map also supplies the axis, frequency and pixel settings.")
            .on_disabled_hover_text(if pinned { "Already in the study list." } else { "Remove a field point before adding another." })
            .clicked() {
            if self.points.is_empty() { self.contrast = mtf; }
            self.points.push(current);
        }
        if !self.points.is_empty() {
            ui.menu_button(format!("Study points · {}", self.points.len()), |ui| {
                action = self.menu(ui, grid);
            });
        }
        action
    }

    fn menu(&mut self, ui: &mut Ui, grid: usize) -> Option<Action> {
        ui.set_max_width(360.);
        ui.strong("Object points in source half-heights");
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.contrast, false, "RMS WFE");
            ui.selectable_value(&mut self.contrast, true, "MTF");
        });
        let mut remove = None;
        for (i, probe) in self.points.iter().enumerate() {
            ui.push_id(i, |ui| {
                let s = probe.conditions;
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!(
                        "{}   ({:+.3}, {:+.3})   {:.1} nm",
                        i + 1,
                        probe.field.x,
                        probe.field.y,
                        s.nm
                    ));
                    if ui.small_button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
                ui.weak(format!("Plate offset {:+.5} mm", s.z_mm));
                if let Some(pol) = s.polarization {
                    ui.weak(if self.contrast {
                        format!("Jones · {}", pol.describe())
                    } else {
                        "Jones · geometric OPD".into()
                    });
                }
                if self.contrast {
                    ui.label(format!(
                        "{:.2} lp/mm · {:.1}° · {}",
                        probe.frequency,
                        probe.angle,
                        s.pixel.describe()
                    ));
                }
            });
        }
        if let Some(i) = remove {
            self.points.remove(i);
            if self.points.is_empty() {
                ui.close();
                return None;
            }
        }
        ui.separator();
        ui.weak(format!(
            "Replace study probes at {grid}². Review variables before running."
        ));
        let mut send = None;
        ui.horizontal_wrapped(|ui| {
            for (page, label) in [
                (Page::Optimize, "Use in Optimize"),
                (Page::Tolerances, "Use in Tolerances"),
            ] {
                if ui.button(label).clicked() {
                    send = Some(Action::Study(Plan {
                        page,
                        grid,
                        contrast: self.contrast,
                        probes: self.points.clone(),
                    }));
                    ui.close();
                }
            }
        });
        send
    }
}
