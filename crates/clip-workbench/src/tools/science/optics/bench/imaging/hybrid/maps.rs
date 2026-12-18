use super::super::super::visual::{log_intensity, phase_color};
use super::{
    Display, Page, Photo,
    measure::{Bundle, Focus},
    targets,
};
use clip_optics::{
    C,
    field::{Field, Grid},
};
use egui::{
    Color32, ColorImage, Context, Rect, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use image::{Rgba, RgbaImage};
use std::sync::{Arc, atomic::AtomicBool};

struct Map {
    name: &'static str,
    tex: TextureHandle,
    image: Arc<RgbaImage>,
}

impl Map {
    fn new(ctx: &Context, name: &'static str, image: RgbaImage) -> Self {
        let n = image.width() as usize;
        let tex = ctx.load_texture(
            name,
            ColorImage::from_rgba_unmultiplied([n, n], &image),
            TextureOptions::NEAREST,
        );
        Self {
            name,
            tex,
            image: Arc::new(image),
        }
    }
}

fn gray(t: f64) -> Rgba<u8> {
    let v = (255. * t.clamp(0., 1.)).round() as u8;
    Rgba([v, v, v, 255])
}

fn raster(g: Grid, f: impl Fn(usize) -> Rgba<u8>) -> RgbaImage {
    let n = g.side() as u32;
    RgbaImage::from_fn(n, n, |x, y| f((x + n * y) as usize))
}

fn intensity(field: &Field, log: bool) -> RgbaImage {
    let peak = field.samples().iter().map(|z| z.re).fold(1e-20, f64::max);
    raster(field.grid(), |k| {
        let t = field.samples()[k].re / peak;
        gray(if log { log_intensity(t, 1e4) } else { t.sqrt() })
    })
}

fn signed(values: &[f64], g: Grid) -> RgbaImage {
    let max = values.iter().map(|v| v.abs()).fold(1e-8, f64::max);
    raster(g, |k| {
        let a = values[k] / max;
        if !a.is_finite() {
            return Rgba([12, 16, 20, 255]);
        }
        let t = (200. * a.abs().min(1.)).round() as u8;
        let (mut r, mut b) = (239, 239 - t);
        if a < 0. {
            std::mem::swap(&mut r, &mut b);
        }
        Rgba([r, 232 - t, b, 255])
    })
}

pub(super) struct Gallery {
    page: Page,
    maps: Vec<Map>,
}

impl Gallery {
    pub fn prepare(
        ctx: &Context,
        d: Display,
        b: &Bundle,
        f: &Focus,
        photo: Option<&Photo>,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let mut maps = vec![];
        let mut add = |label, image| maps.push(Map::new(ctx, label, image));
        let g = f.field.grid();
        let phase = |z: C| Rgba(phase_color(z, 1e-16));
        match d.page {
            Page::Psf => {
                for (name, psf) in [
                    ("Geometric", &f.geo.psf),
                    ("Diffraction limit", &b.ideal.psf),
                    ("With aberrations", &f.wave.psf),
                ] {
                    add(name, intensity(psf, d.log));
                }
            }
            Page::Pupil => {
                let amp = f
                    .field
                    .samples()
                    .iter()
                    .map(|z| z.norm())
                    .fold(1e-12, f64::max);
                add(
                    "Pupil amplitude",
                    raster(g, |k| gray(f.field.samples()[k].norm() / amp)),
                );
                add("Wrapped phase", raster(g, |k| phase(f.field.samples()[k])));
                add("Path difference", signed(&f.opd, g));
            }
            Page::Transfer => {
                add("Ideal MTF", raster(g, |k| gray(b.ideal.otf[k].norm())));
                add("Optical MTF", raster(g, |k| gray(f.wave.otf[k].norm())));
                add("Optical phase", raster(g, |k| phase(f.wave.otf[k])));
            }
            Page::Images => {
                let images = targets::compare(b, f, d.sensor, photo, cancel)?;
                for (title, image) in ["Geometric", "Diffraction limit", "With aberrations"]
                    .into_iter()
                    .zip(images)
                {
                    add(title, image);
                }
            }
            Page::Survey | Page::Fans => {}
        }
        Ok(Self { page: d.page, maps })
    }

    pub fn show(&self, ui: &mut Ui, h: f32, focus: &Focus, zoom: usize, selected: &mut usize) {
        if self.maps.is_empty() {
            return;
        }
        let edge = ((ui.available_width() - ui.spacing().item_spacing.x * 2.) / 3.)
            .min(h.max(100.) * 0.5)
            .max(20.);
        let n = self.maps[0].image.width() as usize;
        let extent = if self.page == Page::Psf {
            (n / zoom).max(16).min(n)
        } else {
            n
        };
        let uv = Rect::from_center_size(pos2(0.5, 0.5), vec2(1., 1.) * (extent as f32 / n as f32));
        let mut hover = None;
        let mut panes = vec![];
        ui.horizontal(|ui| {
            for (i, map) in self.maps.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.set_width(edge);
                    if ui.selectable_label(*selected == i, map.name).clicked() {
                        *selected = i;
                    }
                    let (rect, res) = ui.allocate_exact_size(vec2(edge, edge), Sense::click());
                    if res.clicked() {
                        *selected = i;
                    }
                    ui.painter().image(map.tex.id(), rect, uv, Color32::WHITE);
                    if let Some(at) = res.hover_pos() {
                        hover = Some((at - rect.min) / rect.size());
                    }
                    panes.push(rect);
                });
            }
        });
        if let Some(pt) = hover {
            for rect in panes {
                let at = rect.min + pt * rect.size();
                ui.painter()
                    .circle_stroke(at, 5., (1.4, Color32::from_rgb(255, 179, 46)));
            }
            let pos = uv.min + pt * uv.size();
            let index = |x: f32| ((x * n as f32) as usize).min(n - 1);
            self.readout(ui, index(pos.x) + index(pos.y) * n, focus);
        }
    }

    pub fn selected(&self, k: usize) -> Option<Arc<RgbaImage>> {
        self.maps.get(k).map(|p| p.image.clone())
    }

    fn readout(&self, ui: &mut Ui, k: usize, f: &Focus) {
        let [x, y] = f.wave.psf.grid().xy(k);
        let value = match self.page {
            Page::Psf => format!(
                "({:.2}, {:.2}) µm · Geometric {:.5} · Wave {:.5}",
                x * 1000.,
                y * 1000.,
                f.geo.psf.samples()[k].re,
                f.wave.psf.samples()[k].re
            ),
            Page::Pupil => {
                if !f.opd[k].is_finite() {
                    ui.weak("Outside illuminated pupil");
                    return;
                }
                let z = f.field.samples()[k];
                format!(
                    "Amplitude {:.4} · Phase {:+.2}° · OPD {:+.5} µm",
                    z.norm(),
                    z.arg().to_degrees(),
                    f.opd[k]
                )
            }
            Page::Transfer => {
                let [fx, fy] = f.wave.psf.grid().frequency(k);
                let z = f.wave.otf[k];
                format!(
                    "({fx:.2}, {fy:.2}) lp/mm · OTF {:.4} {:+.4}i · MTF {:.4}",
                    z.re,
                    z.im,
                    z.norm()
                )
            }
            Page::Images => format!(
                "Display gray · {} / {} / {}",
                self.maps[0].image.as_raw()[4 * k],
                self.maps[1].image.as_raw()[4 * k],
                self.maps[2].image.as_raw()[4 * k]
            ),
            _ => return,
        };
        ui.monospace(value);
    }
}
