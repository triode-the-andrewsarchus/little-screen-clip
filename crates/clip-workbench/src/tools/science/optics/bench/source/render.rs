//! A bounded strip of editable geometry is enough to generate a complete
//! output row. Color and polarization stay linear until presentation.
use super::{
    super::capture::solve::{Map, Pixel, luma},
    geometry::{Geometry, Inputs, Sample},
    model::{Design, Mode, Paint},
    shade::{Light, Shading},
};
use clip_optics::{archive::Origin, mask::paint::Raster};
use image::{Rgba, RgbaImage};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Default)]
struct Overlay {
    state: [f32; 3],
    opacity: f32,
}

#[derive(Clone, Copy)]
struct Texel {
    base: Sample,
    edited: Sample,
    overlay: Overlay,
}

impl Texel {
    fn apply(&mut self, paint: Paint, a: f32) {
        let blend = |x: f64, y: f64| x + (y - x) * f64::from(a);
        let s = &mut self.edited;
        let o = &mut self.overlay;
        match paint {
            Paint::Normal(d) => s.normal = s.normal.lerp(&d.vector(), a.into()).normalize(),
            Paint::Material(b) => s.layer = blend(s.layer, if b { 1. } else { 0. }),
            Paint::State(p) => {
                let normalized = p.components();
                for (x, v) in o.state.iter_mut().zip(normalized) {
                    *x += (v - *x) * a;
                }
                o.opacity += (1. - o.opacity) * a;
            }
            Paint::Restore => {
                s.normal = s.normal.lerp(&self.base.normal, a.into()).normalize();
                s.layer = blend(s.layer, self.base.layer);
                o.state = o.state.map(|v| v * (1. - a));
                o.opacity *= 1. - a;
            }
        }
    }

    fn expose(self, d: &Design, light: Light) -> Pixel {
        let sky = self.edited.sky;
        let mut p = Pixel {
            i: if d.mode == Mode::Rendered && !sky {
                light.i.map(|v| v as f32)
            } else {
                self.edited.intensity
            },
            ..Pixel::default()
        };
        let overlay = self.overlay;
        let background = d.background.components();
        for k in 0..3 {
            let state = if d.mode == Mode::Painted {
                background
            } else if light.i[k] > 1e-15 && !sky {
                [
                    (light.q[k] / light.i[k]) as f32,
                    (light.u[k] / light.i[k]) as f32,
                    0.,
                ]
            } else {
                [0.; 3]
            };
            let mixed: [f32; 3] = std::array::from_fn(|j| {
                p.i[k] * (overlay.state[j] + (1. - overlay.opacity) * state[j])
            });
            [p.q[k], p.u[k], p.v[k]] = mixed;
        }
        p
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Guide {
    Normal,
    Depth,
    Material,
    Specular,
    Body,
}

impl Guide {
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normals",
            Self::Depth => "Height",
            Self::Material => "Materials",
            Self::Specular => "Surface light",
            Self::Body => "Body light",
        }
    }

    fn color(self, s: Sample, p: Pixel, light: Light) -> Rgba<u8> {
        let linear = |v: f64| (v.clamp(0., 1.) * 255.).round() as u8;
        let [r, g, b] = match self {
            Self::Normal => [s.normal.x, s.normal.y, s.normal.z].map(|v| linear(0.5 + 0.5 * v)),
            Self::Depth => [linear(s.height); 3],
            Self::Material => [linear(s.layer), linear(s.layer), linear(s.layer)],
            Self::Specular | Self::Body => std::array::from_fn(|k| {
                let share = if s.sky {
                    0.
                } else {
                    (light.specular[k] / light.i[k].max(1e-15)).clamp(0., 1.)
                };
                let share = if self == Self::Specular {
                    share
                } else {
                    1. - share
                };
                egui::ecolor::gamma_u8_from_linear_f32(p.i[k] * share as f32)
            }),
        };
        Rgba([r, g, b, 255])
    }
}

pub(super) struct Output {
    pub map: Map,
    pub guides: Vec<(Guide, RgbaImage)>,
}

struct Render<'a> {
    d: &'a Design,
    geometry: Geometry<'a>,
    size: [u32; 2],
    shading: Shading,
    cancel: &'a AtomicBool,
}

impl Render<'_> {
    fn tile(&self, top: u32, lines: u32) -> Result<Vec<Texel>, String> {
        let [w, h] = self.size;
        let tile = Raster {
            size: [w as usize, lines as usize],
            origin_px: [(w - 1) as f64 * 0.5, (h - 1) as f64 * 0.5 - top as f64],
            pitch_mm: self.d.height_mm / h as f64,
        };
        let mut samples = Vec::with_capacity((w * lines) as usize);
        for y in top..top + lines {
            if self.cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            for x in 0..w {
                let p = [(x as f64 + 0.5) / w as f64, (y as f64 + 0.5) / h as f64];
                let base = self.geometry.sample(p);
                samples.push(Texel {
                    base,
                    edited: base,
                    overlay: Overlay::default(),
                });
            }
        }
        if !self.d.marks.is_empty() {
            let mut weights = vec![0.; samples.len()];
            for m in &self.d.marks {
                m.shape.coverage(tile, &mut weights, self.cancel)?;
                for (sample, &a) in samples.iter_mut().zip(&weights) {
                    if a > 0. {
                        sample.apply(m.paint, a * m.amount)
                    }
                }
            }
        }
        Ok(samples)
    }

    fn expose_rows(
        &self,
        top: u32,
        pixels: &mut [Pixel],
        guides: &mut [(Guide, RgbaImage)],
        progress: &super::super::plate::Progress,
    ) -> Result<(), String> {
        let width = self.size[0] as usize;
        let tile = self.tile(top, (pixels.len() / width) as u32)?;
        for (row, (out, texels)) in pixels
            .chunks_exact_mut(width)
            .zip(tile.chunks_exact(width))
            .enumerate()
        {
            if self.cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            for (x, (pixel, texel)) in out.iter_mut().zip(texels).enumerate() {
                let s = texel.edited;
                let light = if self.d.mode == Mode::Painted || s.sky {
                    Light::default()
                } else {
                    self.shading.at(s.normal, s.layer, luma(s.intensity) as f64)
                };
                *pixel = texel.expose(self.d, light);
                for (guide, image) in guides.iter_mut() {
                    image[(x as u32, top + row as u32)] = guide.color(s, *pixel, light);
                }
            }
            progress.advance();
        }
        Ok(())
    }

    fn run(
        &self,
        preview: bool,
        progress: &super::super::plate::Progress,
    ) -> Result<Output, String> {
        let [w, h] = self.size;
        let d = self.d;
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact((w * h) as usize)
            .map_err(|e| e.to_string())?;
        let mut guides = vec![];
        if preview && d.mode != Mode::Painted {
            for guide in [
                Guide::Normal,
                Guide::Material,
                Guide::Depth,
                Guide::Specular,
                Guide::Body,
            ] {
                guides.push((guide, RgbaImage::new(w, h)));
            }
        }
        progress.begin("Source rows", h as usize);
        // Keep the complete set of geometry, paint and irradiance scratch
        // below 65,536 texels per worker even on wide original photographs.
        let lines = (65536 / w).clamp(1, 32);
        pixels.resize((w * h) as usize, Pixel::default());
        let strips = pixels.chunks_mut((w * lines) as usize).enumerate();
        if guides.is_empty() {
            clip_optics::try_tiles(strips, |(k, out)| {
                self.expose_rows(k as u32 * lines, out, &mut [], progress)
            })?;
        } else {
            for (k, out) in strips {
                self.expose_rows(k as u32 * lines, out, &mut guides, progress)?;
            }
        }
        let origin = match d.mode {
            Mode::Estimated => Origin::Estimated,
            Mode::Painted => Origin::Painted,
            Mode::Rendered => Origin::Generated,
        };
        let mut map = Map::new(self.size, pixels, origin);
        map.pitch_mm = Some(d.height_mm / h as f64);
        Ok(Output { map, guides })
    }
}

pub(super) fn dimensions(d: &Design, inputs: &Inputs) -> Result<[u32; 2], String> {
    if d.mode == Mode::Rendered {
        return Ok([d.width, 3 * d.width / 4]);
    }
    let im = inputs.photo.as_ref().ok_or("Open a source photograph.")?;
    let (w, h) = im.dimensions();
    super::super::capture::check_dimensions((w, h))?;
    Ok([w, h])
}

pub(super) fn draft_size(size: [u32; 2]) -> [u32; 2] {
    let scale = (512. / f64::from(size[0].max(size[1]))).min(1.);
    size.map(|v| (v as f64 * scale).round().max(2.) as u32)
}

pub(super) fn render(
    d: &Design,
    inputs: &Inputs,
    preview: bool,
    progress: &super::super::plate::Progress,
    cancel: &AtomicBool,
) -> Result<Output, String> {
    if !d.valid() {
        return Err("Check surface, light and stroke limits.".into());
    }
    let mut size = dimensions(d, inputs)?;
    if preview {
        size = draft_size(size);
    }
    let geometry = Geometry::new(d, inputs, size)?;
    let job = Render {
        d,
        size,
        geometry,
        shading: Shading::new(d),
        cancel,
    };
    job.run(preview, progress)
}
