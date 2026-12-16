//! Four linear analyzer readings determine I, Q and U independently in R, G and B.
//! Only the orientation relative to the first exposure is known.
use super::align;
use egui::ecolor::{gamma_u8_from_linear_f32, linear_from_gamma};
use image::{Rgb32FImage, RgbaImage};
use std::sync::atomic::{AtomicBool, Ordering};

pub type Color = [f32; 3];
fn luma([r, g, b]: Color) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

#[derive(Clone, Copy, PartialEq)]
pub struct Options {
    pub linear: bool,
    pub align: bool,
    pub calibrate: bool,
    pub protect: bool,
    pub reverse: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            linear: false,
            align: true,
            calibrate: false,
            protect: true,
            reverse: false,
        }
    }
}

#[derive(Default, Clone, Copy)]
pub struct Pixel {
    pub i: Color,
    pub q: Color,
    pub u: Color,
    pub confidence: f32,
}
impl Pixel {
    fn measure(values: [Color; 4], options: Options) -> Self {
        let mut p = Self::default();
        let [a, b, c, d] = values.map(luma);
        // Both orthogonal pairs must describe the same total light. Noise in
        // dark regions needs an absolute tolerance as well as a relative one.
        let residual = (a + c - b - d).abs() / (0.008 + 0.5 * (a + b + c + d));
        let quality = (1.25 - 4. * residual).clamp(0., 1.);
        p.confidence = quality * ((a + b + c + d) * 50.).min(1.);
        for k in 0..3 {
            let [a, b, c, d] = values.map(|rgb| rgb[k]);
            let i = 0.5 * (a + b + c + d);
            let q = a - c;
            let u = if options.reverse { d - b } else { b - d };
            let strength = q.hypot(u);
            let weight = if options.protect { p.confidence } else { 1. };
            let scale = weight * (i / strength.max(1e-9)).min(1.);
            p.i[k] = i;
            p.q[k] = q * scale;
            p.u[k] = u * scale;
        }
        p
    }
    pub fn analyze(&self, angle: f32) -> Color {
        let (s, c) = (2. * angle).to_radians().sin_cos();
        std::array::from_fn(|k| 0.5 * (self.i[k] + self.q[k] * c + self.u[k] * s))
    }
    pub fn strength_angle(&self) -> (f32, f32) {
        let (q, u) = (luma(self.q), luma(self.u));
        (
            (q.hypot(u) / luma(self.i).max(1e-8)).min(1.),
            (0.5 * u.atan2(q).to_degrees()).rem_euclid(180.),
        )
    }
    fn display(&self, view: View, angle: f32) -> [u8; 3] {
        use View::*;
        let rgb = match view {
            Total => self.i,
            Analyzer => self.analyze(angle),
            Strength => [self.strength_angle().0; 3],
            Angle => {
                let (s, a) = self.strength_angle();
                let [r, g, b, _] =
                    egui::Color32::from(egui::ecolor::Hsva::new(a / 180., 1., s, 1.)).to_array();
                return [r, g, b];
            }
            Minimum | Maximum => {
                let a = self.strength_angle().1 + if view == Minimum { 90. } else { 0. };
                self.analyze(a)
            }
            Confidence => [1. - self.confidence, self.confidence * 0.8, 0.08],
        };
        rgb.map(gamma_u8_from_linear_f32)
    }
}
#[derive(Clone, Copy, Default, PartialEq)]
pub enum View {
    Total,
    #[default]
    Analyzer,
    Strength,
    Angle,
    Minimum,
    Maximum,
    Confidence,
}
pub struct Map {
    pub pixels: Vec<Pixel>,
    pub size: [u32; 2],
    pub shifts: [[i32; 2]; 4],
    pub gain: [f32; 4],
}
impl Map {
    pub fn image(&self, view: View, angle: f32) -> RgbaImage {
        RgbaImage::from_fn(self.size[0], self.size[1], |x, y| {
            let [r, g, b] = self.pixels[(x + y * self.size[0]) as usize].display(view, angle);
            image::Rgba([r, g, b, 255])
        })
    }
    // Average Stokes components together, never wrapped polarization angles.
    pub fn reduced(&self, w: u32, h: u32) -> Vec<Pixel> {
        if [w, h] == self.size {
            return self.pixels.clone();
        }
        let [width, height] = self.size;
        let mut result = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let mut p = Pixel::default();
                let mut n = 0.;
                for sy in y * height / h..(y + 1) * height / h {
                    for sx in x * width / w..(x + 1) * width / w {
                        let sample = &self.pixels[(sy * width + sx) as usize];
                        for c in 0..3 {
                            p.i[c] += sample.i[c];
                            p.q[c] += sample.q[c];
                            p.u[c] += sample.u[c];
                        }
                        n += 1.;
                    }
                }
                for c in 0..3 {
                    p.i[c] /= n;
                    p.q[c] /= n;
                    p.u[c] /= n;
                }
                result.push(p);
            }
        }
        result
    }
}
pub fn reconstruct(
    images: [&Rgb32FImage; 4],
    options: Options,
    cancel: &AtomicBool,
) -> Result<Map, String> {
    let (w, h) = images[0].dimensions();
    if images.iter().any(|im| im.dimensions() != (w, h)) {
        return Err("Use the same image dimensions for all four angles.".into());
    }
    let frames = images.map(|im| {
        im.pixels()
            .map(|v| {
                if options.linear {
                    v.0
                } else {
                    v.0.map(linear_from_gamma)
                }
            })
            .collect::<Vec<_>>()
    });
    let shifts = if options.align {
        align::translations(&frames, w, h, cancel)
    } else {
        [[0; 2]; 4]
    };
    let bounds = |k: usize, n: u32| {
        let starts = shifts.map(|s| -s[k]);
        let low = starts.into_iter().max().unwrap();
        let high = n as i32 + starts.into_iter().min().unwrap();
        low..high
    };
    let (xs, ys) = (bounds(0, w), bounds(1, h));
    let size = [xs.len() as u32, ys.len() as u32];
    let mut rows = Vec::with_capacity(xs.len() * ys.len());
    for y in ys {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        for x in xs.clone() {
            let samples = std::array::from_fn(|i| {
                let [dx, dy] = shifts[i];
                frames[i][((y + dy) * w as i32 + x + dx) as usize]
            });
            rows.push(samples);
        }
    }
    let gain = if options.calibrate {
        align::gains(&rows)
    } else {
        [1.; 4]
    };
    let pixels = rows
        .into_iter()
        .map(|row| {
            let clipped = row.iter().flatten().any(|v| *v >= 0.999);
            let mut p = Pixel::measure(
                std::array::from_fn(|i| row[i].map(|x| x * gain[i])),
                options,
            );
            if clipped {
                p.confidence = 0.;
                if options.protect {
                    p.q = [0.; 3];
                    p.u = [0.; 3];
                }
            }
            p
        })
        .collect();
    Ok(Map {
        pixels,
        size,
        shifts,
        gain,
    })
}
