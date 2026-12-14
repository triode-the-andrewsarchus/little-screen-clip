mod pixels;
mod view;
use super::super::palette::artwork::{Artwork, Reference, texture};
use super::*;
use egui::{Context, TextureHandle};
use image::{Rgba, RgbaImage};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone)]
struct Source(Arc<RgbaImage>);
impl PartialEq for Source {
    fn eq(&self, rhs: &Self) -> bool {
        Arc::ptr_eq(&self.0, &rhs.0)
    }
}

#[derive(Default)]
struct Input {
    art: Option<Artwork>,
    files: Files,
    initial: bool,
}
impl Input {
    fn poll(&mut self, ui: &mut Ui, reference: Reference) {
        if !self.initial {
            self.files.reference(ui.ctx(), reference);
            self.initial = true;
        }
        if let Some(a) = self.files.poll_image(ui.ctx()) {
            self.art = Some(a);
        }
    }
    fn show(&mut self, ui: &mut Ui, item: Option<&crate::ClipItem>) {
        ui.horizontal_wrapped(|ui| {
            if let Some(a) = &self.art {
                ui.strong(format!("{} × {}", a.full.width(), a.full.height()));
            }
            self.files.image_input(ui, item, self.art.as_ref());
        });
        self.files.notice_ui(ui);
    }
}

#[derive(Default)]
pub(super) struct Studio {
    inputs: [Input; 2],
    active: usize,
    compare: view::View,
    vision: view::View,
    pixels: pixels::Studio,
    filter: Filter,
    preview: Cache<Request, TextureHandle>,
    metrics: Cache<[Source; 2], Stats>,
}

#[derive(Clone, PartialEq)]
enum Filter {
    Vision(usize, u8),
    Difference(u8),
}
impl Default for Filter {
    fn default() -> Self {
        Self::Vision(1, 100)
    }
}
#[derive(Clone)]
struct Request {
    a: Source,
    b: Option<Source>,
    filter: Filter,
    ctx: Context,
}
impl PartialEq for Request {
    fn eq(&self, r: &Self) -> bool {
        self.a == r.a && self.b == r.b && self.filter == r.filter
    }
}

// Full dichromacy endpoints from Machado, Oliveira and Fernandes (2009),
// DOI 10.1109/TVCG.2009.113. Interpolate with the original in linear light.
fn simulate([r, g, b, a]: [u8; 4], kind: usize, percent: u8) -> [u8; 4] {
    const MATRICES: [[[f32; 3]; 3]; 4] = [
        [
            [0.152286, 1.052583, -0.204868],
            [0.114503, 0.786281, 0.099216],
            [-0.003882, -0.048116, 1.051998],
        ],
        [
            [0.367322, 0.860646, -0.227968],
            [0.280085, 0.672501, 0.047413],
            [-0.011820, 0.042940, 0.968881],
        ],
        [
            [1.255528, -0.076749, -0.178779],
            [-0.078411, 0.930809, 0.147602],
            [0.004733, 0.691367, 0.303900],
        ],
        [[0.2126, 0.7152, 0.0722]; 3],
    ];
    let rgb = color::linear([r, g, b]);
    let t = f32::from(percent) * 0.01;
    let transform = std::array::from_fn(|i| {
        let [r, g, b] = MATRICES[kind][i];
        let v = r * rgb[0] + g * rgb[1] + b * rgb[2];
        rgb[i] + t * (v - rgb[i])
    });
    let [r, g, b] = color::bytes(color::encode(transform));
    [r, g, b, a]
}

impl Request {
    fn render(&self, cancel: &AtomicBool) -> Result<RgbaImage, String> {
        let mut out = RgbaImage::new(self.a.0.width(), self.a.0.height());
        for (y, line) in out.rows_mut().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            for (x, p) in line.enumerate() {
                let a = self.a.0.get_pixel(x as u32, y as u32).0;
                *p = Rgba(match self.filter {
                    Filter::Vision(kind, mix) => simulate(a, kind, mix),
                    Filter::Difference(gain) => {
                        let b = &self.b.as_ref().ok_or("Choose a second image")?.0;
                        let u = x as u64 * u64::from(b.width()) / u64::from(self.a.0.width());
                        let v = y as u64 * u64::from(b.height()) / u64::from(self.a.0.height());
                        let b = b.get_pixel(u as u32, v as u32).0;
                        let mut d = [255; 4];
                        for i in 0..3 {
                            d[i] = a[i]
                                .abs_diff(b[i])
                                .max(a[3].abs_diff(b[3]))
                                .saturating_mul(gain);
                        }
                        d
                    }
                });
            }
        }
        Ok(out)
    }
    fn texture(self, cancel: &AtomicBool) -> Result<TextureHandle, String> {
        let rendered = self.render(cancel)?;
        let longest = rendered.width().max(rendered.height());
        if longest <= 2048 {
            return Ok(texture(&self.ctx, &rendered));
        }
        let reduce = |n: u32| (n * 2048 / longest).max(1);
        Ok(texture(
            &self.ctx,
            &image::imageops::thumbnail(
                &rendered,
                reduce(rendered.width()),
                reduce(rendered.height()),
            ),
        ))
    }
}
struct Stats {
    changed: u64,
    mae: f64,
    peak: u8,
}
fn compare([a, b]: [Source; 2], cancel: &AtomicBool) -> Result<Stats, String> {
    if a.0.dimensions() != b.0.dimensions() {
        return Err("Compare equal-size images for metrics".into());
    }
    let mut sum = 0u64;
    let mut changed = 0u64;
    let mut peak = 0;
    for (n, (a, b)) in a.0.pixels().zip(b.0.pixels()).enumerate() {
        if n % 65536 == 0 && cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        changed += u64::from(a != b);
        for i in 0..4 {
            let delta = a[i].abs_diff(b[i]);
            sum += u64::from(delta);
            peak = peak.max(delta);
        }
    }
    Ok(Stats {
        changed,
        mae: sum as f64 / a.0.as_raw().len() as f64,
        peak,
    })
}

fn report(ui: &mut Ui, metrics: &mut Cache<[Source; 2], Stats>, a: &Artwork, b: &Artwork) {
    if a.full.dimensions() == b.full.dimensions() {
        if let Some(s) = metrics.get(
            ui,
            false,
            [Source(a.full.clone()), Source(b.full.clone())],
            compare,
        ) {
            ui.label(format!(
                "{} changed pixels · RGBA mean absolute error {:.3} / 255 · peak {} / 255",
                s.changed, s.mae, s.peak
            ));
        } else {
            ui.weak("Calculating pixel differences…");
        }
    } else {
        ui.weak("Dimensions differ · B is stretched to A for a visual comparison. Metrics require matching sizes.");
    }
}
impl Studio {
    pub(super) fn open(&mut self, ctx: &Context, index: usize, path: std::path::PathBuf) {
        let input = &mut self.inputs[if index == 3 { self.active } else { 0 }];
        input.initial = true;
        input.files.open_path(ctx, path);
    }
    fn input(&mut self, ui: &mut Ui, index: usize, item: Option<&crate::ClipItem>) {
        self.inputs[0].poll(
            ui,
            if index == 3 {
                Reference::Cat
            } else {
                Reference::Synth
            },
        );
        let active = if index == 3 {
            self.inputs[1].poll(ui, Reference::Pedals);
            ui.horizontal_wrapped(|ui| {
                ui.label("Load into");
                choices(ui, &mut self.active, &["Image A", "Image B"]);
                if ui.button("Swap").clicked() {
                    self.inputs.swap(0, 1);
                }
                for (i, slot) in self.inputs.iter().enumerate() {
                    if let Some(a) = &slot.art {
                        ui.weak(format!(
                            "{} · {} × {}",
                            if i == 0 { "A" } else { "B" },
                            a.full.width(),
                            a.full.height()
                        ));
                    }
                }
            });
            self.active
        } else {
            0
        };
        self.inputs[active].show(ui, item);
        ui.separator();
    }
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        index: usize,
        height: f32,
        item: Option<&crate::ClipItem>,
        files: &mut Files,
    ) {
        let start = ui.cursor().top();
        self.input(ui, index, item);
        let Some(a) = self.inputs[0].art.as_ref() else {
            return;
        };
        let remaining = height - (ui.cursor().top() - start);
        if index == 4 {
            self.pixels.show(ui, a, remaining, files);
            return;
        }
        let mut request = Request {
            a: Source(a.full.clone()),
            b: None,
            filter: self.filter.clone(),
            ctx: ui.ctx().clone(),
        };
        let (viewer, b) = if index == 1 {
            if let Filter::Vision(kind, mix) = &mut self.filter {
                ui.horizontal_wrapped(|ui| {
                    choices(
                        ui,
                        kind,
                        &["Protanopia", "Deuteranopia", "Tritanopia", "Grayscale"],
                    );
                    ui.add(egui::Slider::new(mix, 0..=100).suffix("%").text("Blend"));
                });
            }
            request.filter = self.filter.clone();
            (&mut self.vision, None)
        } else {
            let Some(b) = self.inputs[1].art.as_ref() else {
                return;
            };
            request.b = Some(Source(b.full.clone()));
            report(ui, &mut self.metrics, a, b);
            (&mut self.compare, Some(b))
        };
        viewer.controls(ui, b.is_some());
        let result = b.is_none() || viewer.diff();
        if b.is_some() {
            request.filter = Filter::Difference(viewer.gain);
        }
        let target = if result {
            let key = request.clone();
            self.preview
                .get(ui, false, key, Request::texture)
                .cloned()
                .or_else(|| {
                    self.preview
                        .updating()
                        .filter(|(k, _)| k.a == request.a && k.b == request.b)
                        .map(|(_, t)| t.clone())
                })
        } else {
            b.map(|b| b.original.clone())
        };
        let h = (height - (ui.cursor().top() - start) - 78.).clamp(175., 850.);
        viewer.canvas(ui, a, b, target.as_ref(), h, &request.filter);
        if result {
            files.png_export(
                ui,
                if b.is_some() {
                    "difference.png"
                } else {
                    "simulation.png"
                },
                move |cancel| request.render(cancel),
            );
        }
        if index == 1 {
            ui.weak("Machado simulation · blend adjusts the overlay strength. PNG uses the full source resolution.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transforms_preserve_neutrals_and_transparency() {
        for kind in 0..4 {
            assert_eq!(simulate([89, 89, 89, 125], kind, 100), [89, 89, 89, 125]);
            assert_eq!(simulate([9, 0, 124, 255], kind, 0), [9, 0, 124, 255]);
        }
    }
    #[test]
    fn rgba_difference_sees_alpha() {
        let a = Source(Arc::new(RgbaImage::from_pixel(
            2,
            2,
            Rgba([15, 16, 17, 255]),
        )));
        let mut b = a.clone();
        Arc::make_mut(&mut b.0).get_pixel_mut(0, 1)[3] = 239;
        let stats = compare([a, b], &AtomicBool::new(false)).unwrap();
        assert_eq!(stats.changed, 1);
        assert_eq!(stats.peak, 16);
        assert_eq!(stats.mae, 1.);
    }
}
