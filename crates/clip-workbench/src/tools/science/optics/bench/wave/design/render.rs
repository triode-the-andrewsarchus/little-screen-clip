use super::*;
use clip_optics::{
    field::phasor,
    relay::design::{self, Solution},
};
use egui::{ColorImage, TextureOptions, ecolor::gamma_u8_from_linear_f32};
use std::sync::atomic::Ordering;

impl Goal {
    fn pattern(self, [x, y]: [f64; 2]) -> f64 {
        let [u, v] = self.center;
        let (dx, dy) = (x - u, y - v);
        let gauss = |a: f64| (-0.5 * (a / self.width).powi(2)).exp();
        if self.pattern == Pattern::Ring {
            return gauss(dx.hypot(dy) - self.radius);
        }
        let row = |t: f64| gauss(t - self.radius) + gauss(t) + gauss(t + self.radius);
        row(dx) * row(dy)
    }
    fn border(self, n: usize) -> usize {
        if self.loose {
            (self.inset * n as f64).round() as usize
        } else {
            0
        }
    }
}

impl Request {
    fn target(&self, cancel: &AtomicBool) -> Result<Vec<Option<f64>>, String> {
        let n = self.output.side();
        let border = self.goal.border(n);
        let grid = Grid::new(n, 1. / n as f64, self.output.nm())?;
        let mut target = match self.goal.pattern {
            Pattern::Paint => self
                .drawing
                .fixed(grid, None, cancel)?
                .samples()
                .iter()
                .map(|z| Some(z.norm_sqr()))
                .collect(),
            Pattern::Photo => {
                let img = self
                    .photo
                    .as_ref()
                    .ok_or("Open a target photograph first.")?;
                let small = source::linear_image(img, n - 2 * border);
                let dx = (n - small.width() as usize) / 2;
                let dy = (n - small.height() as usize) / 2;
                let mut target = vec![Some(0.); grid.size()];
                for (x, y, p) in small.enumerate_pixels() {
                    target[dx + x as usize + n * (dy + y as usize)] =
                        Some(source::channel(p.0, None));
                }
                target
            }
            _ => (0..grid.size())
                .map(|i| Some(self.goal.pattern(grid.xy(i))))
                .collect(),
        };
        if border > 0 {
            let active = border..n - border;
            for (k, p) in target.iter_mut().enumerate() {
                if !active.contains(&(k % n)) || !active.contains(&(k / n)) {
                    *p = None;
                }
            }
        }
        Ok(target)
    }

    fn pupil(&self, cancel: &AtomicBool) -> Result<(Field, f64), String> {
        let spectrum = self.spectrum.field();
        // Replace the old image layer. Preserve the actual aperture,
        // formulas, adaptive phase and painted strokes underneath it.
        let mut field = self
            .settings
            .pupil_mask(self.object.field(), spectrum, None, cancel)?;
        if !clip_optics::mask::plate::Plate::aligned(field.grid()).valid() {
            return Err(
                "The Fourier plane is outside the image plate's physical size range.".into(),
            );
        }
        let (mut peak, mut total) = (0_f64, 0.);
        for (z, &v) in field.samples_mut().iter_mut().zip(spectrum.samples()) {
            *z *= v;
            let e = z.norm_sqr();
            total += e;
            peak = peak.max(e);
        }
        Ok((field, peak / total.max(f64::MIN_POSITIVE)))
    }

    pub(super) fn render(
        self,
        ctx: &Context,
        progress: &Progress,
        cancel: &AtomicBool,
    ) -> Result<Outcome, String> {
        let mut target = self.target(cancel)?;
        let (field, peak_fraction) = self.pupil(cancel)?;
        let sol = design::design(&field, &target, self.goal.options, cancel, |_, _| {
            progress.advance()
        })?;
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        progress.begin("Preparing the plate", 0);
        let total: f64 = target.iter().flatten().sum();
        let efficiency = sol.history[sol.best].efficiency;
        if efficiency <= 1e-24 {
            return Err(
                "No light reached the target box. Widen the box or try a different starting phase."
                    .into(),
            );
        }
        for p in target.iter_mut().flatten() {
            *p = (*p / total) * efficiency;
        }
        let images = textures(ctx, &sol, &target);
        let n = self.output.side() as u32;
        let raw = RgbaImage::from_fn(n, n, |x, y| {
            let z = sol.codes[(x + n * y) as usize];
            image::Rgba([z, z, z, 255])
        });
        Ok(Outcome {
            output: self.output,
            plate: sol.plate(),
            codes: ImageArtwork::new(ctx, raw),
            images,
            history: sol.history,
            best: sol.best,
            target,
            power: sol.power,
            peak_fraction,
        })
    }
}

fn textures(ctx: &Context, sol: &Solution, target: &[Option<f64>]) -> [TextureHandle; 4] {
    let side = sol.grid.side();
    let peak = target
        .iter()
        .flatten()
        .copied()
        .fold(f64::MIN_POSITIVE, f64::max);
    let byte = |x: f64| gamma_u8_from_linear_f32((x / peak).clamp(0., 1.) as f32);
    let gray = |v| egui::Color32::from_gray(byte(v));
    let background = egui::Color32::from_rgb(18, 26, 35);
    let palette: [_; 256] = std::array::from_fn(|code| {
        let [r, g, b, _] = display::phase_color(phasor(code as f64 / 256.), 0.);
        egui::Color32::from_rgb(r, g, b)
    });
    std::array::from_fn(|view| {
        let pixels = (0..sol.grid.size())
            .map(|k| {
                let measured = sol.power[k];
                match view {
                    0 => target[k].map_or(background, gray),
                    1 => gray(measured),
                    2 => palette[usize::from(sol.codes[k])],
                    _ => target[k].map_or(background, |desired| {
                        let d = measured - desired;
                        egui::Color32::from_rgb(byte(d), byte(d.abs() * 0.16), byte(-d))
                    }),
                }
            })
            .collect();
        ctx.load_texture(
            "Phase design",
            ColorImage::new([side; 2], pixels),
            TextureOptions::NEAREST,
        )
    })
}
