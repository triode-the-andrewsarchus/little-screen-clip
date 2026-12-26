//! Session preferences for photographic plates. Dither and optional RGB
//! sensor simulation are downstream of linear optical measurements.
use super::super::plate::{Budget, Exposure as Plate};
use super::*;
use egui::ecolor::{gamma_u8_from_linear_f32, linear_f32_from_gamma_u8};
use rand::{Rng, SeedableRng, rngs::StdRng};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Default, PartialEq)]
enum Mode {
    Interactive,
    #[default]
    High,
    Reference,
    Custom,
}

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::Interactive => "Interactive",
            Self::High => "High",
            Self::Reference => "Reference",
            Self::Custom => "Custom",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Options {
    mode: Mode,
    custom: Budget,
    pub(super) progressive: bool,
    pub diagnose: bool,
    threshold: f32,
    pub gpu_raster: bool,
    pub denoise: bool,
    pub denoise_strength: f32,
    dither: bool,
    noise: bool,
    shot: bool,
    well: f64,
    read: f64,
    seed: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            mode: Mode::High,
            custom: Budget::HIGH,
            progressive: true,
            diagnose: false,
            threshold: 0.01,
            gpu_raster: true,
            denoise: false,
            denoise_strength: 1.0,
            dither: true,
            noise: false,
            shot: true,
            well: 24000.,
            read: 3.,
            seed: 7,
        }
    }
}

impl Options {
    pub(super) fn same_sampling(self, other: Self) -> bool {
        self.mode == other.mode && self.custom == other.custom
    }

    pub fn target(self, size: Quality) -> Quality {
        let edge = match size {
            Quality::Full => u32::MAX,
            Quality::Limit(n) | Quality::Render(n, _) | Quality::Draft(n) => n,
            Quality::Live => return size,
        };
        let budget = match self.mode {
            Mode::Interactive => Budget::FAST,
            Mode::High => Budget::HIGH,
            Mode::Reference => Budget::REFERENCE,
            Mode::Custom => self.custom,
        };
        Quality::Render(edge, budget)
    }

    pub fn intermediate(self, target: Quality) -> Option<Quality> {
        let Quality::Render(edge, _) = target else {
            return None;
        };
        (self.diagnose || (self.progressive && self.mode != Mode::Interactive))
            .then_some(Quality::Draft(edge))
    }

    pub fn controls(&mut self, ui: &mut Ui, full_field: bool, camera: bool) {
        ui.menu_button(format!("Sampling · {}", self.mode.label()), |ui| {
            ui.set_width(310.);
            ui.horizontal_wrapped(|ui| {
                for mode in [Mode::Interactive, Mode::High, Mode::Reference, Mode::Custom] {
                    ui.selectable_value(&mut self.mode, mode, mode.label());
                }
            });
            if self.mode == Mode::Custom {
                ui.label("Finest section wavelength spacing");
                ui.horizontal_wrapped(|ui| {
                    for n in [1,2,4,10,20,40] {
                        ui.selectable_value(&mut self.custom.spectral,n,format!("{} nm",10./n as f32));
                    }
                });
                ui.add(egui::Slider::new(&mut self.custom.spatial,1..=4).text("Spatial ×"));
                ui.add(egui::Slider::new(&mut self.custom.angular,1..=4).text("Angular ×"));
            }
            let budget = self.target(Quality::Full).sampling().unwrap_or(Budget::HIGH);
            ui.weak(format!("Adaptive limits · {} nm section · {}× spatial · {}× angular. Full field shares pupil and wavelength samples.",10./budget.spectral as f32,budget.spatial,budget.angular));
            if full_field {
                ui.checkbox(&mut self.gpu_raster, "GPU rasterization")
                    .on_hover_text("Accelerates the plate for Full-field layouts. The CPU traces the optical paths and can rasterize if GPU rendering is unavailable.");
            }
            ui.checkbox(&mut self.progressive,"Refine in stages").on_hover_text("Show a lower-sample plate at the selected size while the final pass renders.");
            ui.checkbox(&mut self.diagnose, "Convergence overlay");
            if self.diagnose {
                ui.add(egui::Slider::new(&mut self.threshold,0.001..=0.2).logarithmic(true).text("Linear Δ"));
                ui.weak("Orange marks changes in linear light between coarse and current samples, before denoising and sensor electronics. Exports exclude the overlay.");
            }
            ui.separator();
            ui.checkbox(&mut self.denoise, "Denoise (variance-guided)")
                .on_hover_text("Smooths noisy bokeh and diffuser regions using per-pixel sample variance. Sharp zero-variance pixels stay untouched. Stokes plate and ray traces remain raw.");
            if self.denoise {
                ui.add(egui::Slider::new(&mut self.denoise_strength, 0.25..=3.0).text("Strength"));
            }
            ui.checkbox(&mut self.dither, "Dither 8-bit output");
            if camera {
                ui.weak("The full-field sensor handles shot and read noise. Disable both in Camera & sensor to isolate sampling differences.");
            } else {
                self.noise_controls(ui);
            }
        });
    }

    fn noise_controls(&mut self, ui: &mut Ui) {
        ui.checkbox(&mut self.noise, "RGB sensor noise");
        if self.noise {
            ui.checkbox(&mut self.shot, "Photon shot noise");
            ui.add(
                egui::Slider::new(&mut self.well, 100.0..=200000.)
                    .logarithmic(true)
                    .text("Full well e⁻"),
            );
            ui.add(egui::Slider::new(&mut self.read, 0.0..=100.).text("Read RMS e⁻"));
            ui.add(egui::DragValue::new(&mut self.seed).prefix("Seed "));
            ui.weak("Independent RGB sensors. Preview and PNG include noise. Linear TIFF and Stokes stay clean.");
        }
    }

    pub fn finish(self, plate: &mut Plate, camera: bool, cancel: &AtomicBool) -> Option<()> {
        let noisy = self.noise && !camera;
        if !self.dither && !noisy {
            return Some(());
        }
        let mut rng = StdRng::seed_from_u64(self.seed);
        // Independent streams keep the same physical realization when
        // switching quantization modes. A shared threshold keeps grays neutral.
        let mut rounding = StdRng::seed_from_u64(0x7384c);
        for (linear, pixels) in plate.linear.rows().zip(plate.pixels.rows_mut()) {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            for (src, dst) in linear.zip(pixels) {
                let threshold = self.dither.then(|| rounding.random::<f32>());
                let rgb = src.0.map(|mut value| {
                    if noisy {
                        let mean = f64::from(value.max(0.)) * self.well;
                        let e = if self.shot {
                            imaging::shot_noise(mean, &mut rng)
                        } else {
                            mean
                        };
                        value = ((e.min(self.well) + self.read * imaging::gaussian(&mut rng))
                            / self.well) as f32;
                    }
                    quantize(value, plate.gamma, threshold)
                });
                dst.0[..3].copy_from_slice(&rgb);
            }
        }
        Some(())
    }

    pub fn overlay(
        self,
        ctx: &egui::Context,
        [w, h]: [u32; 2],
        difference: impl Fn(u32, u32) -> [f32; 3],
        cancel: &AtomicBool,
    ) -> Option<Delta> {
        let mut mask = RgbaImage::new(w, h);
        let mut changed = 0usize;
        for (y, row) in mask.rows_mut().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            for (x, color) in row.enumerate() {
                let err = difference(x as u32, y as u32)
                    .into_iter()
                    .map(f32::abs)
                    .fold(0., f32::max);
                if err > self.threshold {
                    changed += 1;
                    color.0 = [
                        255,
                        104,
                        8,
                        (80. + 45. * (err / self.threshold).log2()).min(215.) as u8,
                    ];
                }
            }
        }
        let texture = ctx.load_texture(
            "Plate convergence",
            display_image(ctx, &mask),
            TextureOptions::NEAREST,
        );
        Some(Delta {
            texture,
            percent: changed as f32 * 100. / (w as f32 * h as f32),
        })
    }
}

pub(super) struct Delta {
    pub texture: TextureHandle,
    pub percent: f32,
}

// Stochastic rounding in linear light between the adjacent output codes.
fn quantize(value: f32, gamma: bool, threshold: Option<f32>) -> u8 {
    let v = value.clamp(0., 1.);
    let code = if gamma {
        gamma_u8_from_linear_f32(v)
    } else {
        (255. * v).round() as u8
    };
    let Some(t) = threshold else { return code };
    let level = |c| {
        if gamma {
            linear_f32_from_gamma_u8(c)
        } else {
            f32::from(c) / 255.
        }
    };
    let lo = if level(code) > v {
        code.saturating_sub(1)
    } else {
        code
    };
    let hi = lo.saturating_add(1);
    if v - level(lo) > t * (level(hi) - level(lo)) {
        hi
    } else {
        lo
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dither_preserves_mean_linear_intensity_and_endpoints() {
        for gamma in [true, false] {
            let level = |c: u8| {
                if gamma {
                    linear_f32_from_gamma_u8(c)
                } else {
                    f32::from(c) / 255.
                }
            };
            for code in [0, 1, 12, 101, 189, 254] {
                let target = 0.75 * level(code) + 0.25 * level(code + 1);
                let mut mean = 0.;
                for i in 0..256 {
                    let c = quantize(target, gamma, Some((i as f32 + 0.5) / 256.));
                    assert!(c == code || c == code + 1);
                    mean += level(c) / 256.;
                }
                assert!((mean - target).abs() < 4e-6);
            }
            assert_eq!(quantize(0., gamma, Some(0.)), 0);
            assert_eq!(quantize(1., gamma, Some(0.9)), 255);
        }
    }

    #[test]
    fn seeded_sensor_matches_shot_plus_read_variance_and_preserves_hdr() {
        let options = Options {
            noise: true,
            dither: false,
            well: 1000.,
            read: 5.,
            ..Default::default()
        };
        let cancel = false.into();
        let mut linear = Rgb32FImage::from_pixel(256, 128, image::Rgb([0.25; 3]));
        linear[(0, 0)][2] = 2.;
        let mut plate = Plate::develop(linear.clone(), 1., 1., false, &cancel).unwrap();
        options.finish(&mut plate, false, &cancel).unwrap();
        let first = plate.pixels.clone();
        options.finish(&mut plate, false, &cancel).unwrap();
        assert_eq!(plate.linear, linear);
        assert_eq!(plate.pixels, first);
        let variance = first
            .pixels()
            .map(|p| (f64::from(p[0]) / 255. - 0.25).powi(2))
            .sum::<f64>()
            / 32768.;
        assert!((variance / (275. / 1e6) - 1.).abs() < 0.05);
    }
}
