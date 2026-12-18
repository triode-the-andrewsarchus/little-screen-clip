//! Optical conditions shared by picked field points, optimization and
//! tolerance trials. The field is measured in object half-heights.
use super::{
    super::{V, controls::reset_drag},
    Page,
};
use egui::{Slider, Ui};
mod illumination;
pub(super) use illumination::Polarization;

pub(super) const MAX_PROBES: usize = 5;

pub(in super::super) struct Plan {
    pub(super) page: Page,
    pub(super) probes: Vec<Probe>,
    pub(super) grid: usize,
    pub(super) contrast: bool,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Pixel {
    #[default]
    Optical,
    Camera,
    Fixed {
        pitch_mm: f64,
        fill: f64,
    },
}

impl Pixel {
    fn geometry(self, camera_um: f64) -> Option<(f64, f64)> {
        match self {
            Self::Optical => None,
            Self::Camera => Some((camera_um * 0.001, 1.)),
            Self::Fixed { pitch_mm, fill } => Some((pitch_mm, fill)),
        }
    }
    pub fn width(self, camera_um: f64) -> f64 {
        self.geometry(camera_um)
            .map_or(0., |(pitch, fill)| pitch * fill.sqrt())
    }
    pub fn aliased(self, frequency: f64, camera_um: f64) -> bool {
        self.geometry(camera_um)
            .is_some_and(|(pitch, _)| frequency > 0.5 / pitch)
    }
    pub fn describe(self) -> String {
        match self {
            Self::Optical => "optical".into(),
            Self::Camera => "camera pixel".into(),
            Self::Fixed { pitch_mm, fill } => {
                format!("{:.3} µm pitch · {:.1}% fill", pitch_mm * 1e3, fill * 100.)
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Conditions {
    pub nm: f64,
    /// Axial offset relative to the trial's physical plate position.
    pub z_mm: f64,
    pub pixel: Pixel,
    pub polarization: Option<Polarization>,
}

impl Default for Conditions {
    fn default() -> Self {
        Self {
            nm: 550.,
            z_mm: 0.,
            pixel: Pixel::Optical,
            polarization: None,
        }
    }
}

impl Conditions {
    pub fn controls(&mut self, ui: &mut Ui, contrast: bool, pitch_um: f64) {
        ui.add(
            Slider::new(&mut self.nm, 380.0..=780.)
                .text("nm")
                .max_decimals(2),
        );
        ui.horizontal_wrapped(|ui| {
            reset_drag(ui, "Plate offset", &mut self.z_mm, 0., |v|
                v.speed(0.001).suffix(" mm").max_decimals(6).range(-30.0..=30.))
                .on_hover_text("Axial shift from the physical plate in each trial. A nonzero offset lets you design for a range of focus positions.");
        });
        let mut jones = self.polarization.is_some();
        if ui.checkbox(&mut jones,"Jones pupil").on_hover_text("Trace both transverse polarizations through polarizers, wave plates and coated lenses.").changed() {
            self.polarization=jones.then(Polarization::default);
        }
        if !contrast {
            if jones {
                ui.weak("RMS uses geometric path error with unpolarized ray weights. Use MTF to include coating and wave plate phase.");
            }
            return;
        }
        if let Some(s) = self.polarization.as_mut() {
            s.controls(ui);
        }
        if let Pixel::Fixed { .. } = self.pixel {
            ui.horizontal_wrapped(|ui| {
                ui.label(self.pixel.describe()).on_hover_text(
                    "Fixed at the detector pitch and fill used when picking this point.",
                );
                if ui.small_button("Use camera pixel").clicked() {
                    self.pixel = Pixel::Camera;
                }
                if ui.small_button("Optical only").clicked() {
                    self.pixel = Pixel::Optical;
                }
            });
        } else {
            let mut on = self.pixel == Pixel::Camera;
            if ui
                .checkbox(&mut on, format!("Include {pitch_um:.2} µm square pixels"))
                .changed()
            {
                self.pixel = if on { Pixel::Camera } else { Pixel::Optical };
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Probe {
    pub field: V,
    pub frequency: f64,
    pub angle: f64,
    pub weight: f64,
    pub conditions: Conditions,
}
impl Default for Probe {
    fn default() -> Self {
        Self {
            field: V::zeros(),
            frequency: 50.,
            angle: 0.,
            weight: 1.,
            conditions: Conditions::default(),
        }
    }
}
