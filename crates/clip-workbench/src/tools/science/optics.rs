//! Thin-lens photography and an interactive radial distortion chart.
mod bench;
pub(crate) use bench::GlowGpuRuntime;
mod diffraction;
mod photo;
use super::{accent, value};
use crate::tools::{art::ToolExport, view};
use bench::{reset_field, reset_value_slider, section};
use egui::{Align2, Color32, FontId, Sense, Ui, pos2, vec2};

pub(super) const PAGES: &[&str] = &[
    "Lens distortion",
    "Focus & depth of field",
    "Optical bench",
    "Diffraction",
];

pub(super) struct Optics {
    focal: f64,
    aperture: f64,
    distance: f64,
    sensor: f64,
    height: f64,
    coc: f64,
    wavelength: f64,
    pub(super) diagram: crate::tools::standalone::Page,
    pitch: f64,
    pub(super) bench: bench::Bench,
    photo: photo::Photo,
    pub(super) export: ToolExport,
    dispersion: f64,
}

impl Default for Optics {
    fn default() -> Self {
        Self {
            focal: 50.,
            aperture: 2.8,
            distance: 3.,
            sensor: 36.,
            height: 24.,
            coc: 0.03,
            wavelength: 550.,
            diagram: Default::default(),
            pitch: 4.,
            bench: bench::Bench::default(),
            photo: photo::Photo::with_barrel(),
            export: ToolExport::default(),
            dispersion: 0.012,
        }
    }
}

enum CameraPage {
    Focus,
    Diffraction,
}

struct Focus {
    image: f64,
    hyperfocal: f64,
    near: f64,
    far: f64,
    magnification: f64,
}

fn focus(f: f64, n: f64, c: f64, d: f64) -> Focus {
    let h = f * f / (n * c);
    let image = f * d / (d - f);
    Focus {
        image,
        hyperfocal: h + f,
        near: h * d / (h + d - f),
        far: if d >= h + f {
            f64::INFINITY
        } else {
            h * d / (h - d + f)
        },
        magnification: image / d,
    }
}

fn distance(mm: f64) -> String {
    if mm.is_infinite() {
        return "∞".to_string();
    }
    if mm < 1000. {
        format!("{mm:.2} mm")
    } else {
        format!("{:.3} m", mm / 1000.)
    }
}

const CHANNELS: [(Color32, f32); 3] = [
    (Color32::from_rgb(234, 81, 81), 1.),
    (Color32::from_rgb(63, 185, 111), 0.),
    (Color32::from_rgb(63, 156, 245), -1.),
];

impl Optics {
    pub(super) fn studio(
        &mut self,
        ui: &mut Ui,
        config: &crate::AppConfig,
        palette: &crate::AppPalette,
    ) -> bool {
        self.diagram.index == 2
            && self
                .bench
                .edit_image(ui, config, palette, &mut self.photo.input)
    }

    pub(super) fn show(&mut self, ui: &mut Ui, item: Option<&crate::ClipItem>, height: f32) {
        let top = ui.cursor().top();
        if self.diagram.fixed && self.diagram.index == 2 {
            return self
                .bench
                .show(ui, height, &mut self.export, &mut self.photo, item);
        }
        if !self.diagram.fixed {
            ui.horizontal_wrapped(|ui| {
                for (i, label) in PAGES.iter().enumerate() {
                    ui.selectable_value(&mut self.diagram.index, i, *label);
                }
            });
            ui.separator();
        }
        let remaining = (height - (ui.cursor().top() - top) - 2.).max(160.);
        if self.diagram.index == 0 {
            self.distortion(ui, item, remaining);
        } else if self.diagram.index == 2 {
            self.bench
                .show(ui, remaining, &mut self.export, &mut self.photo, item);
        } else if self.diagram.index == 3 {
            self.diffraction(ui, remaining);
        } else {
            let left = (ui.available_width() * 0.40).clamp(340., 470.);
            crate::tools::layout::split(ui, remaining, left, |settings, plot| {
                self.lens(settings);
                self.chromatic(plot, remaining);
            });
        }
    }

    pub(super) fn sensor_presets(&mut self, ui: &mut Ui) {
        for (name, w, h, c) in [
            ("Full frame", 36., 24., 0.03),
            ("APS-C", 23.6, 15.7, 0.02),
            ("Micro 4/3", 17.3, 13., 0.015),
        ] {
            if ui
                .selectable_label(self.sensor == w && self.height == h, name)
                .clicked()
            {
                self.sensor = w;
                self.height = h;
                self.coc = c;
            }
        }
    }

    fn camera_controls(&mut self, ui: &mut Ui, page: CameraPage) {
        ui.spacing_mut().item_spacing.y = 6.;
        let focus = matches!(page, CameraPage::Focus);
        let (id, title, details, changed) = match page {
            CameraPage::Focus => (
                "optics-focus-inputs",
                "Lens & sensor",
                format!("{:.0}×{:.0} mm", self.sensor, self.height),
                self.distance != 3. || self.coc != 0.03 || self.dispersion != 0.012,
            ),
            CameraPage::Diffraction => (
                "optics-diff-camera",
                "Camera & sensor",
                format!("{:.2} µm", self.pitch),
                self.pitch != 4.,
            ),
        };
        let dirty = changed
            || self.focal != 50.
            || self.aperture != 2.8
            || self.sensor != 36.
            || self.height != 24.
            || self.wavelength != 550.;
        let summary = format!("{:.0} mm · f/{:.1} · {details}", self.focal, self.aperture);
        section(ui, id, title, &summary, dirty, true, |ui| {
            ui.horizontal_wrapped(|ui| {
                self.sensor_presets(ui);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Reset").clicked() {
                        self.focal = 50.;
                        self.aperture = 2.8;

                        self.sensor = 36.;
                        self.height = 24.;
                        if focus {
                            self.distance = 3.;
                            self.coc = 0.03;
                            self.dispersion = 0.012;
                        } else {
                            self.pitch = 4.;
                        }
                        self.wavelength = 550.;
                    }
                });
            });
            ui.separator();
            reset_field(
                ui,
                "Focal length",
                &mut self.focal,
                50.,
                1.0..=2000.,
                "mm",
                0.5,
            );
            reset_field(
                ui,
                "Aperture (f/)",
                &mut self.aperture,
                2.8,
                0.5..=128.,
                "",
                0.1,
            );
            if focus {
                reset_field(
                    ui,
                    "Subject distance",
                    &mut self.distance,
                    3.,
                    0.001..=1e6,
                    "m",
                    0.05,
                );
            }
            reset_field(
                ui,
                "Wavelength",
                &mut self.wavelength,
                550.,
                380.0..=780.,
                "nm",
                1.,
            );
            ui.separator();
            reset_field(
                ui,
                "Sensor width",
                &mut self.sensor,
                36.,
                0.1..=400.,
                "mm",
                0.1,
            );
            reset_field(
                ui,
                "Sensor height",
                &mut self.height,
                24.,
                0.1..=400.,
                "mm",
                0.1,
            );
            if focus {
                reset_field(
                    ui,
                    "Circle of confusion",
                    &mut self.coc,
                    0.03,
                    0.0001..=1.,
                    "mm",
                    0.001,
                );
            } else {
                reset_field(
                    ui,
                    "Pixel pitch",
                    &mut self.pitch,
                    4.,
                    0.5..=50.,
                    "µm",
                    0.05,
                );
            }
        });
    }
    fn lens(&mut self, ui: &mut Ui) {
        self.camera_controls(ui, CameraPage::Focus);
        let f = self.focal;
        let d = self.distance * 1000.;
        let angle = |size: f64| 2. * (size / (2. * f)).atan().to_degrees();
        section(
            ui,
            "optics-focus-framing",
            "Framing & diffraction",
            &format!("{:.1}° × {:.1}°", angle(self.sensor), angle(self.height)),
            false,
            true,
            |ui| {
                value(
                    ui,
                    "Angle of view",
                    format!("{:.2}° × {:.2}°", angle(self.sensor), angle(self.height)),
                );
                value(
                    ui,
                    "Full-frame equivalent",
                    format!(
                        "{:.2} mm",
                        f * 36_f64.hypot(24.) / self.sensor.hypot(self.height)
                    ),
                );
                value(ui, "Entrance pupil", distance(f / self.aperture));
                let airy = 2.44 * self.aperture * self.wavelength * 0.001;
                value(
                    ui,
                    "Airy disk at infinity",
                    format!("{airy:.2} µm diameter"),
                );
            },
        );
        if d <= f {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Move the subject beyond the focal length for a real image.",
            );
            return;
        }
        let s = focus(f, self.aperture, self.coc, d);
        section(
            ui,
            "optics-focus-dof",
            "Depth of field",
            &format!("{} – {}", distance(s.near), distance(s.far)),
            false,
            true,
            |ui| {
                value(
                    ui,
                    "Depth of field",
                    format!("{} – {}", distance(s.near), distance(s.far)),
                );
                value(ui, "Hyperfocal distance", distance(s.hyperfocal));
                value(ui, "Image distance", distance(s.image));
                value(ui, "Magnification", format!("{:.5}×", s.magnification));
                value(
                    ui,
                    "Frame at subject",
                    format!(
                        "{} × {}",
                        distance(self.sensor / s.magnification),
                        distance(self.height / s.magnification)
                    ),
                );
                ui.weak("Thin lens · nominal angles at infinity · geometric depth of field");
            },
        );
    }

    fn chromatic(&mut self, ui: &mut Ui, height: f32) {
        ui.strong("Longitudinal chromatic aberration");
        let f = self.focal;
        let d = self.distance * 1000.;
        if d <= f * (1. + self.dispersion) {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Move the subject past every focal plane or reduce focal shift below.",
            );
            reset_value_slider(
                ui,
                "−8.8888",
                &mut self.dispersion,
                0.012,
                0.0..=0.05,
                "Focal shift ±",
            );
            return;
        }
        let v = |x: f64| d * x / (d - x);
        let plane = v(f);
        let pupil = f / self.aperture;
        let plot_h = (height * 0.50).clamp(180., 420.);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), plot_h), Sense::hover());
        let p = ui.painter_at(rect);
        let cy = rect.center().y;
        let x =
            |z: f64| rect.left() + 20. + (rect.width() - 40.) * ((z / plane - 0.86) / 0.28) as f32;
        p.rect_filled(rect, 5., view::plot_bg(ui));
        p.hline(rect.x_range(), cy, (1., Color32::GRAY));
        p.vline(
            x(plane),
            rect.y_range(),
            (1., ui.visuals().weak_text_color()),
        );
        p.text(
            pos2(x(plane), rect.top() + 8.),
            Align2::CENTER_TOP,
            "Sensor",
            FontId::proportional(13.),
            ui.visuals().text_color(),
        );
        for (color, index) in CHANNELS {
            let color = view::trace_color(ui, color);
            let focal = f * (1. + self.dispersion * f64::from(index));
            let at = v(focal);
            for s in [-1., 1.] {
                let ray = |z| {
                    pos2(
                        x(z),
                        cy + s * (pupil / 2. * (1. - z / at) / f * 1600.) as f32,
                    )
                };
                p.line_segment([ray(plane * 0.86), ray(plane * 1.14)], (2., color));
            }
            p.circle_filled(pos2(x(at), cy), 4., color);
        }
        reset_value_slider(
            ui,
            "−8.8888",
            &mut self.dispersion,
            0.012,
            0.0..=0.05,
            "Focal shift ±",
        );
        for (name, index) in [("Red", 1.), ("Green", 0.), ("Blue", -1.)] {
            let at = v(f * (1. + index * self.dispersion));
            let blur = pupil * (1. - plane / at).abs();
            value(
                ui,
                name,
                format!("{at:.3} mm focus · {:.2} µm blur diameter", blur * 1000.),
            );
        }
        ui.colored_label(
            accent(ui),
            "Stop down the lens to reduce the defocus circles.",
        );
        ui.weak("Illustrative dispersion model. Different wavelengths come to focus at different distances. The green image is in focus at the sensor. Vertical scale is exaggerated.");
    }
}

#[test]
fn fifty_millimeter_thin_lens() {
    let s = focus(50., 2.8, 0.03, 3000.);
    assert!((s.hyperfocal - 29811.904762).abs() < 0.001);
    assert!((s.image - 50.847458).abs() < 0.001);
    assert!((s.near - 2729.45).abs() < 0.1);
    assert!(focus(50., 2.8, 0.03, s.hyperfocal).far.is_infinite());
}

#[test]
fn show_renders_all_top_level_optical_pages_across_viewport_sizes() {
    let mut optics = Optics::default();
    let ctx = egui::Context::default();
    for (width, height) in [(1150., 740.), (1680., 980.)] {
        for (index, name) in PAGES.iter().enumerate() {
            optics.diagram.index = index;
            check_optical_frame(&ctx, width, height, name, |ui| {
                optics.show(ui, None, height - 20.)
            });
        }
    }
}

#[cfg(test)]
fn check_optical_frame(
    ctx: &egui::Context,
    width: f32,
    height: f32,
    name: &str,
    show: impl FnMut(&mut Ui),
) {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            vec2(width, height),
        )),
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw, show);
    // This headless check inspects geometry without uploading textures.
    out.textures_delta.clear();
    let primitives = ctx.tessellate(out.shapes, out.pixels_per_point);
    assert!(
        !primitives.is_empty(),
        "{name} at {width}×{height} rendered no primitives"
    );
    for item in primitives {
        if let egui::epaint::Primitive::Mesh(mesh) = item.primitive {
            assert!(
                mesh.vertices.iter().all(|v| v.pos.is_finite()),
                "{name} at {width}×{height} emitted a nonfinite vertex"
            );
        }
    }
}
