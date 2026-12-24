//! The map and the photograph use normalized pixel centers. Height increases
//! toward the viewer. An RGB normal map stores XYZ with green pointing up.
use super::{
    super::{capture::solve::luma, lens::Vec3},
    model::{Design, Groups, Mode, Relief},
};
use image::RgbaImage;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) struct Sample {
    pub intensity: [f32; 3],
    pub normal: Vec3,
    pub layer: f64,
    pub height: f64,
    pub sky: bool,
}

#[derive(Default, Clone)]
pub(super) struct Inputs {
    pub photo: Option<Arc<RgbaImage>>,
    pub preview: Option<Arc<image::Rgb32FImage>>,
    pub depth: Option<Arc<clip_optics::depth::Map>>,
    pub relief: Option<Arc<RgbaImage>>,
    pub groups: Option<Arc<RgbaImage>>,
}

fn coordinates([x, y]: [f64; 2], w: u32, h: u32) -> (u32, u32) {
    let at = |v: f64, n: u32| ((v * n as f64) as u32).min(n - 1);
    (at(x, w), at(y, h))
}

fn texture(img: &RgbaImage, p: [f64; 2]) -> [f64; 3] {
    let [r, g, b, _] = img[coordinates(p, img.width(), img.height())].0;
    [r, g, b].map(|v| v as f64 / 255.)
}

fn luminance(v: [f64; 3]) -> f64 {
    v[0] * 0.2126 + v[1] * 0.7152 + v[2] * 0.0722
}

fn smooth(x: f64) -> f64 {
    let t = (0.5 + x * 12.).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub(super) struct Geometry<'a> {
    d: &'a Design,
    inputs: &'a Inputs,
    linear: [f32; 256],
    aspect: f64,
    step: f64,
}

impl<'a> Geometry<'a> {
    pub fn new(d: &'a Design, inputs: &'a Inputs, [w, h]: [u32; 2]) -> Result<Self, String> {
        if d.mode != Mode::Rendered && inputs.photo.is_none() {
            return Err("Open a source photo or choose a rendered scene.".into());
        }
        if d.mode == Mode::Estimated {
            if matches!(d.relief, Relief::Depth | Relief::Normals) && inputs.relief.is_none() {
                return Err("Load a depth or RGB normal map for this surface.".into());
            }
            if d.relief == Relief::Neural && inputs.depth.is_none() {
                return Err("Estimate depth for this photo first.".into());
            }
            if d.groups == Groups::Mask && inputs.groups.is_none() {
                return Err("Load a grayscale mask. White selects the second surface.".into());
            }
        }
        Ok(Self {
            d,
            inputs,
            linear: std::array::from_fn(|i| egui::ecolor::linear_f32_from_gamma_u8(i as u8)),
            aspect: w as f64 / h as f64,
            step: d.smoothing.max(1. / h as f64),
        })
    }

    fn photo(&self, p: [f64; 2]) -> [f32; 3] {
        if let Some(img) = &self.inputs.preview {
            return img[coordinates(p, img.width(), img.height())].0;
        }
        let Some(img) = self.inputs.photo.as_ref() else {
            return [0.; 3];
        };
        let [r, g, b, a] = img[coordinates(p, img.width(), img.height())].0;
        [r, g, b].map(|v| self.linear[v as usize] * a as f32 / 255.)
    }

    fn height(&self, p: [f64; 2]) -> f64 {
        let inputs = &self.inputs;
        match self.d.relief {
            Relief::Neural => inputs.depth.as_ref().map_or(0., |img| {
                let [w, h] = img.size();
                let (x, y) = coordinates(p, w, h);
                f64::from(img.relief(img.pixels()[(y * w + x) as usize][0], 0.5))
            }),
            Relief::Depth => inputs
                .relief
                .as_ref()
                .map_or(0., |img| luminance(texture(img, p))),
            Relief::Luminance => luma(self.photo(p)) as f64,
            _ => 0.5,
        }
    }

    fn normal(&self, [x, y]: [f64; 2]) -> Vec3 {
        match self.d.relief {
            Relief::Plane => self.d.normal.vector(),
            Relief::Normals => {
                let Some(ref img) = self.inputs.relief else {
                    return Vec3::z();
                };
                let [a, b, c] = texture(img, [x, y]).map(|v| 2. * v - 1.);
                Vec3::new(a, b, c.max(1e-5)).normalize()
            }
            _ => {
                let dx = self.step / self.aspect;
                let dy = self.step;
                let k = self.d.slope / (2. * self.step);
                let a = self.height([x - dx, y]) - self.height([x + dx, y]);
                let b = self.height([x, y + dy]) - self.height([x, y - dy]);
                Vec3::new(k * a, k * b, 1.).normalize()
            }
        }
    }

    fn group(&self, p: [f64; 2], rgb: [f32; 3]) -> f64 {
        let d = self.d;
        let weight = match d.groups {
            Groups::Uniform => 0.,
            Groups::Brightness => smooth(luma(rgb) as f64 - d.threshold),
            Groups::Mask => self
                .inputs
                .groups
                .as_ref()
                .map_or(0., |img| luminance(texture(img, p))),
            Groups::Color => {
                let seed = d.seed.map(|v| self.linear[v as usize] as f64);
                let normalize = |v: [f64; 3]| v.map(|c| c / v.iter().sum::<f64>().max(0.015));
                let a = normalize(rgb.map(f64::from));
                let b = normalize(seed);
                let distance = (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2]);
                smooth(d.threshold - distance)
            }
        };
        if d.invert { 1. - weight } else { weight }
    }

    pub fn sample(&self, p: [f64; 2]) -> Sample {
        if self.d.mode == Mode::Rendered {
            return scene((p[0] - 0.5) * self.aspect, 0.5 - p[1]);
        }
        let intensity = self.photo(p);
        if self.d.mode == Mode::Painted {
            return Sample {
                intensity,
                normal: Vec3::z(),
                layer: 0.,
                height: 0.,
                sky: false,
            };
        }
        Sample {
            intensity,
            normal: self.normal(p),
            layer: self.group(p, intensity),
            height: self.height(p),
            sky: false,
        }
    }
}

fn scene(x: f64, y: f64) -> Sample {
    // Two spheres over a checkerboard and a graded sky. The frontmost
    // hemisphere is sampled analytically, producing a precise normal field.
    for (cx, cy, r, layer) in [(-0.29, 0.02, 0.33, 0.), (0.31, -0.057, 0.25, 1.)] {
        let (a, b) = ((x - cx) / r, (y - cy) / r);
        let z = 1. - a * a - b * b;
        if z >= 0. {
            return Sample {
                intensity: [0.; 3],
                normal: Vec3::new(a, b, z.sqrt()),
                layer,
                height: 0.35 + r * z.sqrt(),
                sky: false,
            };
        }
    }
    if y < -0.19 {
        let grid = ((x * 6.).floor() as i32 + (y * 13.).floor() as i32).rem_euclid(2);
        return Sample {
            intensity: [0.; 3],
            normal: Vec3::new(0., 0.94, 0.34).normalize(),
            layer: 0.16 * grid as f64,
            height: (-0.19 - y) * 0.9,
            sky: false,
        };
    }
    let v = (0.33 - 0.49 * y) as f32;
    Sample {
        intensity: [0.36 * v, 0.55 * v, v],
        normal: Vec3::z(),
        layer: 0.,
        height: 0.,
        sky: true,
    }
}
