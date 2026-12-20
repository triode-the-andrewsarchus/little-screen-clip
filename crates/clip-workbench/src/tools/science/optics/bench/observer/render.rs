use super::*;
use clip_optics::sampling::{footprint, linear_rgba};
use egui::ecolor::gamma_u8_from_linear_f32;
use image::Rgba;
use std::sync::atomic::{AtomicBool, Ordering};

fn rgba(rgb: [f32; 3]) -> Rgba<u8> {
    let [r, g, b] = rgb.map(|v| gamma_u8_from_linear_f32(v.max(0.)));
    Rgba([r, g, b, 255])
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Cancelled".into())
    } else {
        Ok(())
    }
}

pub(super) fn lights(n: usize) -> Snapshot {
    let pixels = RgbaImage::from_fn(n as u32, n as u32, |x, y| {
        let u = x as f32 / n as f32;
        let v = y as f32 / n as f32;
        let mut value = [0.; 3];
        for (a, b, tint) in [
            (0.5, 0.5, [1., 1., 1.]),
            (0.32, 0.53, [1., 0.59, 0.28]),
            (0.67, 0.46, [0.65, 0.84, 1.]),
            (0.49, 0.72, [0.5, 0.12, 0.07]),
            (0.74, 0.28, [0.12, 0.3, 0.42]),
        ] {
            if (u - a).hypot(v - b) < 0.006 {
                value = tint;
            }
        }
        rgba(value)
    });
    Snapshot {
        pixels: Arc::new(pixels),
        flip: false,
    }
}

fn channels(
    image: &Snapshot,
    [w, h]: [usize; 2],
    cancel: &AtomicBool,
) -> Result<[Vec<f32>; 3], String> {
    let mut planes = [(); 3].map(|_| vec![0.; w * h]);
    for y in 0..h {
        check(cancel)?;
        for x in 0..w {
            footprint(
                [x as u32, y as u32],
                image.pixels.dimensions().into(),
                [w as u32, h as u32],
                |a, b, t| {
                    let pixel = linear_rgba(image.pixel(a, b).0);
                    for c in 0..3 {
                        planes[c][y * w + x] += pixel[c] * t as f32;
                    }
                },
            );
        }
    }
    Ok(planes)
}

impl Snapshot {
    fn sample(&self, [a, b]: [f64; 2]) -> [f32; 3] {
        let (w, h) = self.pixels.dimensions();
        let mut rgb = [0.; 3];
        for (i, weight) in clip_optics::sampling::bilinear(
            [w as usize, h as usize],
            (a - 0.5).clamp(0., (w - 1) as f64),
            (b - 0.5).clamp(0., (h - 1) as f64),
        ) {
            if weight == 0. {
                continue;
            }
            let value = linear_rgba(
                self.pixel((i % w as usize) as u32, (i / w as usize) as u32)
                    .0,
            );
            for c in 0..3 {
                rgb[c] += value[c] * weight as f32;
            }
        }
        rgb
    }
}

impl Settings {
    pub(super) fn render(
        self,
        ctx: &egui::Context,
        input: Option<Snapshot>,
        cancel: &AtomicBool,
    ) -> Result<Output, String> {
        let input = input.unwrap_or_else(|| lights(512));
        if let Some(panel) = self.panel {
            return self.microscope(ctx, &input, panel, cancel);
        }
        let (width, height) = input.pixels.dimensions();
        let scale = (self.resolution as f64 / width.max(height) as f64).min(1.);
        let w = (width as f64 * scale).round().max(1.) as usize;
        let h = (height as f64 * scale).round().max(1.) as usize;
        let mut planes = channels(&input, [w, h], cancel)?;
        let mut psf = vec![[0.; 3]; 256 * 256];
        let step = self.field_deg.to_radians() / w as f64;
        let mut loss = 0.0f64;
        let mut alias = false;
        let mut area = 0.;
        for (c, nm) in [640., 550., 460.].into_iter().enumerate() {
            let s = if self.broadband {
                self.pupil.band(self.resolution, nm, cancel)?
            } else {
                self.pupil.diffraction(self.resolution, nm, cancel)?
            };
            check(cancel)?;
            area = s.area;
            alias |= s.max_step > 0.5;
            loss = loss.max(s.blur(&mut planes[c], [w, h], step)?);
            // Resample every color to a common angular grid of λgreen/(3D).
            let peak = s.energy.iter().copied().fold(0., f64::max);
            for (i, v) in psf.iter_mut().enumerate() {
                let at = |k| s.side as f64 / 2. + (k as f64 - 128.) * 550. / nm;
                let t = clip_optics::sampling::bilinear([s.side; 2], at(i % 256), at(i / 256))
                    .map(|(j, w)| w * s.energy[j])
                    .sum::<f64>()
                    / peak;
                v[c] = if self.log {
                    ((1e5 * t).ln_1p() / 1e5f64.ln_1p()).powf(2.2) as f32
                } else {
                    t as f32
                };
            }
        }
        check(cancel)?;
        let gain = 2f32.powf(self.exposure) * if self.normalize { 1. } else { area as f32 };
        let img = RgbaImage::from_fn(w as u32, h as u32, |x, y| {
            let v = gain * self.coverage(x as f64 / w as f64, y as f64 / h as f64);
            rgba(std::array::from_fn(|c| {
                planes[c][y as usize * w + x as usize] * v
            }))
        });
        let spot = RgbaImage::from_fn(256, 256, |x, y| rgba(psf[(y * 256 + x) as usize]));
        Ok(Output {
            source_size: [width, height],
            image: Picture::new(ctx, img),
            pupil: Some(Picture::new(ctx, self.pupil_image())),
            spot: Some(Picture::new(ctx, spot)),
            report: format!(
                "{} × {}   ·   {:.4}″/px   ·   {:.1}% open area   ·   λ/D = {:.4}″ at 550 nm",
                w,
                h,
                step.to_degrees() * 3600.,
                100. * area,
                (0.00055 / self.pupil.diameter_mm).to_degrees() * 3600.
            ),
            warning: self.warnings(alias, loss),
        })
    }

    fn warnings(self, alias: bool, loss: f64) -> String {
        let mut notes = String::new();
        if alias {
            notes.push_str("Phase undersampled. Check phase steps or increase resolution. ");
        }
        if loss > 0.01 {
            notes.push_str(&format!(
                "Cropped up to {:.2}% of PSF energy and normalized the remainder. ",
                100. * loss
            ));
        }
        if self.pupil.shape == Shape::Segments
            && self.pupil.gap > 0.
            && self.pupil.gap * (self.resolution as f64) < 6.
        {
            notes.push_str("Segment gaps span fewer than two pupil samples. ");
        }
        notes
    }

    fn pupil_image(self) -> RgbaImage {
        RgbaImage::from_fn(256, 256, |x, y| {
            let [u, v] = [x, y].map(|k| (k as f64 + 0.5) / 256. - 0.5);
            let Some(opd) = self.pupil.sample(u, v) else {
                return Rgba([4, 7, 12, 255]);
            };
            if self.pupil.shape == Shape::Eye || opd != 0. {
                return Rgba(super::super::visual::phase_color(
                    clip_optics::field::phasor(opd / 550.),
                    0.,
                ));
            }
            Rgba([211, 228, 239, 255])
        })
    }

    // Stylized binocular field silhouette, independent of pupil diffraction.
    fn coverage(self, x: f64, y: f64) -> f32 {
        if !self.field_stop || self.pupil.shape != Shape::Eye {
            return 1.;
        }
        let x = 2. * x - 1.;
        let y = 2. * y - 1.;
        let top = 0.83 - 0.09 * (-12. * x * x).exp();
        let radius = x.hypot(y / if y < 0. { top } else { 0.94 });
        ((1. - radius) * 25.).clamp(0., 1.) as f32
    }

    fn emission(
        self,
        input: &Snapshot,
        panel: Panel,
        x: f64,
        y: f64,
        scale: f64,
        gain: f32,
    ) -> [f32; 3] {
        let repeats = self.mask_repeats(panel);
        let e = panel.emitter(x * repeats, y * repeats, self.fill);
        let coverage = (0.5 + scale * e.edge / repeats).clamp(0., 1.) as f32;
        if coverage == 0. {
            return [0.; 3];
        }
        let (center, beam) = if panel.crt() {
            (
                [x, y.floor() + 0.5],
                clip_optics::observer::panel::raster(y, self.beam_width),
            )
        } else {
            (e.center, 1.)
        };
        panel
            .light(e.channel, input.sample(center), self.fourth)
            .map(|v| v * gain * coverage * beam)
    }

    fn mask_repeats(self, panel: Panel) -> f64 {
        match panel {
            Panel::Grille | Panel::Slot | Panel::Shadow => self.repeats,
            _ => 1.,
        }
    }

    // Permute the vertical strata so a single output pixel samples all
    // twelve horizontal positions without a 12 by 12 grid.
    fn panel_sample(
        self,
        input: &Snapshot,
        panel: Panel,
        x: f64,
        y: f64,
        scale: f64,
        gain: f32,
    ) -> [f32; 3] {
        if !self.average || scale >= 8. * self.mask_repeats(panel) {
            return self.emission(input, panel, x, y, scale, gain);
        }
        let mut sum = [0.; 3];
        let delta = |i: usize| ((i as f64 + 0.5) / 12. - 0.5) / scale;
        for i in 0..12 {
            let (u, v) = (x + delta(i), y + delta((i * 5) % 12));
            if u >= 0.
                && v >= 0.
                && u < input.pixels.width() as f64
                && v < input.pixels.height() as f64
            {
                let sample = self.emission(input, panel, u, v, scale * 12f64.sqrt(), gain / 12.);
                for c in 0..3 {
                    sum[c] += sample[c];
                }
            }
        }
        sum
    }

    fn microscope(
        self,
        ctx: &egui::Context,
        input: &Snapshot,
        panel: Panel,
        cancel: &AtomicBool,
    ) -> Result<Output, String> {
        let n = self.resolution as u32;
        let mut output = RgbaImage::new(n, n);
        let (w, h) = input.pixels.dimensions();
        let scale = self.zoom * n as f64 / 512.;
        let gain = 2f32.powf(self.exposure);
        let width = n as f64 / scale;
        for (y, row) in output.rows_mut().enumerate() {
            check(cancel)?;
            for (x, pixel) in row.enumerate() {
                let [u, v] = [x, y].map(|k| (k as f64 + 0.5) / scale - width / 2.);
                let (x, y) = (u + self.center[0] * w as f64, v + self.center[1] * h as f64);
                let rgb = if x >= 0. && x < w as f64 && y >= 0. && y < h as f64 {
                    self.panel_sample(input, panel, x, y, scale, gain)
                } else {
                    [0.; 3]
                };
                *pixel = rgba(rgb);
            }
        }
        Ok(Output {
            source_size: [w, h],
            image: Picture::new(ctx, output),
            pupil: None,
            spot: None,
            warning: if !self.average && scale < 4. * self.mask_repeats(panel) {
                "Fine emitters can alias or lose colors. Try Average fine detail.".into()
            } else {
                String::new()
            },
            report: format!(
                "{width:.2} logical pixels across   ·   {:.2} µm   ·   {:.2} µm/sample",
                width * self.pitch * self.mask_repeats(panel),
                self.pitch * self.mask_repeats(panel) / scale
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn averaged_stripes_recover_all_primaries_at_one_sample_per_pixel() {
        let input = Snapshot {
            pixels: Arc::new(RgbaImage::from_pixel(4, 4, Rgba([255; 4]))),
            flip: false,
        };
        let mut s = Settings::default();
        let raw = s.panel_sample(&input, Panel::Stripe, 1.5, 1.5, 1., 1.);
        assert!(raw[0] == 0. && raw[1] > 0. && raw[2] == 0.);
        s.average = true;
        let rgb = s.panel_sample(&input, Panel::Stripe, 1.5, 1.5, 1., 1.);
        assert!(rgb.iter().all(|&v| v > 0.1 && v < 0.4));
    }

    #[test]
    fn flipped_detector_pixels_and_linear_light_box_averages_agree() {
        let mut pixels = RgbaImage::new(2, 2);
        pixels[(0, 1)] = Rgba([255, 128, 0, 255]);
        let input = Snapshot {
            pixels: Arc::new(pixels),
            flip: true,
        };
        let [r, g, b] = channels(&input, [1, 2], &false.into()).unwrap();
        assert_eq!(r, [0.5, 0.]);
        assert!((g[0] - 0.10793).abs() < 1e-4);
        assert_eq!(b, [0., 0.]);
    }
}
