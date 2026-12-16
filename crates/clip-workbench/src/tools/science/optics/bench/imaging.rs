//! Full-field camera simulation alongside the non-sequential bench section.
mod study;
pub(super) use study::Study;
mod sensor;
mod spectral;
pub(super) use spectral::Curve;
mod film;
pub(super) use film::Stack;
mod ghosts;
pub(super) use ghosts::paths;
mod depth;
mod plots;
mod quality;
mod spots;
pub(super) use quality::QualityPanel;
#[derive(Default, PartialEq, Clone, Copy)]
pub(super) enum Page {
    #[default]
    Diagram,
    Quality,
    Optimize,
    Tolerances,
    Ghosts,
}
mod render;
mod train;
use super::controls::{reset_field, reset_slider, reset_value_slider};
use super::view;
pub(super) use depth::Depth;
use egui::Ui;
pub(super) use render::{Input, expose};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Settings {
    pub active: bool,
    pub camera: sensor::Camera,
    pub spectrum: spectral::Spectrum,
    pub stray: ghosts::Stray,
    pub blades: u8,
    pub rotation: f64,
    pub roundness: f64,
    pub squeeze: f64,
    pub rays: usize,
    pub depth: bool,
    pub span: f64,
    pub focus: f64,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            active: false,
            camera: Default::default(),
            spectrum: Default::default(),
            stray: Default::default(),
            blades: 0,
            rotation: 0.,
            roundness: 0.,
            squeeze: 1.,
            rays: 48,
            depth: false,
            span: 30.,
            focus: 0.5,
        }
    }
}
impl Settings {
    pub fn valid(&self) -> bool {
        self.camera.valid()
            && self.spectrum.valid()
            && self.stray.valid()
            && (self.blades == 0 || (3..=16).contains(&self.blades))
            && (0.0..=1.).contains(&self.roundness)
            && self.rotation.abs() <= 180.
            && (0.1..=1.).contains(&self.squeeze)
            && (8..=256).contains(&self.rays)
            && (0.0..=500.).contains(&self.span)
            && (0.0..=1.).contains(&self.focus)
    }
    pub fn controls(&mut self, ui: &mut Ui) {
        let d = Self::default();
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.blades, 0, "Round");
            if ui.selectable_label(self.blades > 0, "Blades").clicked() && self.blades == 0 {
                self.blades = 6;
            }
            if self.blades != 0 {
                ui.add(egui::DragValue::new(&mut self.blades).range(3..=16));
            }
        });
        if self.blades > 0 {
            reset_value_slider(
                ui,
                "0.00",
                &mut self.roundness,
                d.roundness,
                0.0..=1.,
                "Roundness",
            );
        }
        reset_field(
            ui,
            "Height / width",
            &mut self.squeeze,
            d.squeeze,
            0.1..=1.,
            "×",
            0.01,
        );
        if self.blades > 0 || self.squeeze < 1. {
            reset_field(
                ui,
                "Rotate",
                &mut self.rotation,
                d.rotation,
                -180.0..=180.,
                "°",
                0.5,
            );
        }
        ui.horizontal_wrapped(|ui| {
            ui.weak("Rays");
            for n in [16, 48, 96, 192] {
                ui.selectable_value(&mut self.rays, n, n.to_string());
            }
        });
        ui.checkbox(&mut self.depth, "Depth from photo · DA3");
        if self.depth {
            reset_field(
                ui,
                "Depth span",
                &mut self.span,
                d.span,
                0.0..=500.,
                "mm",
                0.5,
            );
            reset_slider(ui, &mut self.focus, d.focus, 0.0..=1., "Reference");
            ui.weak("Far 0 · Near 1. This depth lies on the source plane.");
        }
    }
    pub fn offending_part(&self, scene: &[super::Part]) -> Option<usize> {
        train::Train::offending_part(scene)
    }
    pub fn check(&self, scene: &[super::Part]) -> Result<(), String> {
        let train = train::Train::build(scene, self)?;
        if self.depth && self.span * (1. - self.focus) >= train.entrance().1 {
            return Err(
                "The foreground reaches the pupil. Reduce depth span or increase the reference."
                    .into(),
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
