//! Full-field camera simulation alongside the non-sequential bench section.
mod probe;
mod study;
pub(super) use study::Study;
mod sensor;
pub(super) use sensor::{gaussian, shot_noise};
mod spectral;
pub(super) use spectral::Curve;
mod film;
pub(super) use film::Stack;
mod ghosts;
pub(super) use ghosts::paths;
mod depth;
mod hybrid;
pub(super) use hybrid::Signal;
pub(super) mod plots;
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
pub(super) use depth::{Depth, infer as infer_depth};
use egui::Ui;
pub(super) use render::{
    Input, develop_linear, expose, expose_batch, plate_extent, readout, record,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Settings {
    pub active: bool,
    pub camera: sensor::Camera,
    pub frame: hybrid::FrameSpec,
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
            frame: Default::default(),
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
    /// Only the entrance aperture changes the direct ray family.
    fn pupil_settings(self) -> Self {
        Self {
            blades: self.blades,
            rotation: self.rotation,
            roundness: self.roundness,
            squeeze: self.squeeze,
            ..Default::default()
        }
    }
    pub fn valid(&self) -> bool {
        self.camera.valid()
            && self.frame.valid()
            && self.spectrum.valid()
            && self.stray.valid()
            && (self.blades == 0 || (3..=16).contains(&self.blades))
            && (0.0..=1.).contains(&self.roundness)
            && self.rotation.abs() <= 180.
            && (0.1..=1.).contains(&self.squeeze)
            && (8..=4096).contains(&self.rays)
            && (0.0..=500.).contains(&self.span)
            && (0.0..=1.).contains(&self.focus)
    }
    pub fn pupil_controls(&mut self, ui: &mut Ui) {
        let d = Self::default();
        ui.horizontal(|ui| {
            let (sil, _) = ui.allocate_exact_size(egui::vec2(52., 52.), egui::Sense::hover());
            let painter = ui.painter_at(sil);
            painter.rect_filled(sil, 4., view::plot_bg(ui));
            let r_max = (sil.width().min(sil.height()) * 0.4).max(4.);
            let (sin_r, cos_r) = self.rotation.to_radians().sin_cos();
            let mut pts = Vec::with_capacity(64);
            for k in 0..64 {
                let th = std::f64::consts::TAU * k as f64 / 64.;
                let poly = if self.blades < 3 {
                    1.
                } else {
                    let half_s = std::f64::consts::PI / f64::from(self.blades);
                    let a = (th + half_s)
                        .rem_euclid(std::f64::consts::TAU / f64::from(self.blades))
                        - half_s;
                    let r = half_s.cos() / a.cos();
                    r + (1. - r) * self.roundness
                };
                let (ux, uy) = (th.cos() * poly, th.sin() * poly * self.squeeze);
                let rx = ux * cos_r - uy * sin_r;
                let ry = ux * sin_r + uy * cos_r;
                pts.push(sil.center() + egui::vec2(rx as f32 * r_max, -ry as f32 * r_max));
            }
            let stroke_col = crate::tools::science::accent(ui);
            painter.add(egui::Shape::convex_polygon(
                pts,
                stroke_col.gamma_multiply(0.32),
                (1.4, stroke_col),
            ));
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.blades, 0, "Round");
                    if ui.selectable_label(self.blades > 0, "Blades").clicked() && self.blades == 0
                    {
                        self.blades = 6;
                    }
                    if self.blades != 0 {
                        super::controls::reset_drag(ui, "Count", &mut self.blades, 6, |v| {
                            v.range(3..=16)
                        });
                    }
                });
                ui.weak("Live pupil shape");
            });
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
            for n in [16, 48, 96, 192, 384] {
                ui.selectable_value(&mut self.rays, n, n.to_string());
            }
        });
    }

    pub fn depth_controls(&mut self, ui: &mut Ui) {
        let d = Self::default();
        ui.checkbox(&mut self.depth, "Photo depth").on_hover_text("Use this photo’s captured depth when attached. Otherwise estimate relative depth from the photo.");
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
    pub fn sequential(&self, scene: &[super::Part]) -> bool {
        train::Train::build(scene, self).is_ok()
    }
}

impl super::Project {
    pub fn check_image(&self) -> Result<(), (Option<usize>, &'static str)> {
        use super::Kind::{Plate, Slide, Source};
        if !self.photo() {
            return Ok(());
        }
        let scene = &self.scene;
        let plate = scene
            .iter()
            .position(|p| p.kind == Plate)
            .ok_or((None, "Add a receiving plate."))?;
        if scene[plate].muted {
            return Err((Some(plate), "Enable the receiving plate."));
        }
        if !scene.iter().any(|p| p.kind == Source && !p.muted) {
            return Err((
                scene.iter().position(|p| p.kind == Source),
                "Add or enable a light source.",
            ));
        }
        if super::Part::active_photo(scene).is_none()
            && !scene.iter().any(|p| p.kind == Slide && !p.muted)
        {
            let part = scene.iter().position(|p| {
                p.muted
                    && (p.kind == Slide
                        || (p.kind == Source && p.emission == super::Emission::Photo))
            });
            return Err((part, "Enable a photo source or a slide to form an image."));
        }
        let settings = &self.imaging;
        if settings.depth
            && let Ok(train) = train::Train::build(scene, settings)
            && settings.span * (1. - settings.focus) >= train.entrance().1
        {
            return Err((
                None,
                "The foreground reaches the pupil. Reduce depth span or increase the reference.",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
