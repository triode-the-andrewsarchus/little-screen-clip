use super::{AtomicBool, ImageThumbnail, Volume, check};
use glam::{Quat, Vec3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub low: f32,
    pub high: f32,
}

impl Window {
    pub(super) fn auto(values: &[f32]) -> Result<([f32; 2], Self), String> {
        // Sample the distribution without copying and sorting the full volume.
        // Keep the exact range available even when the display clips outliers.
        let mut bounds = [f32::INFINITY, f32::NEG_INFINITY];
        let mut sample = Vec::new();
        let step = values.len().div_ceil(32768).max(1);
        for (i, &n) in values.iter().enumerate() {
            if n.is_finite() {
                bounds = [bounds[0].min(n), bounds[1].max(n)];
                if i % step == 0 {
                    sample.push(n);
                }
            }
        }
        let [mut low, mut high] = bounds;
        if !low.is_finite() || !(high - low).is_finite() {
            return Err("No usable intensity range".into());
        }
        if sample.len() > 256 {
            sample.sort_unstable_by(f32::total_cmp);
            let skip = sample.len() / 200;
            let a = sample[skip];
            let b = sample[sample.len() - 1 - skip];
            if b > a {
                [low, high] = [a, b];
            }
        }
        if low == high {
            // A constant plane remains visible without a division by zero.
            low -= 0.5;
            high += 0.5;
        }
        Ok((bounds, Self { low, high }))
    }

    fn level(&self, v: f32) -> f32 {
        if self.low >= self.high {
            return f32::from(v > self.low);
        }
        ((v - self.low) / (self.high - self.low)).clamp(0., 1.)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Display {
    pub window: Window,
    pub invert: bool,
    pub labels: bool,
    pub frame: usize,
    /// Integer percentage for reproducible label blending. Region zero
    /// means all non-background labels.
    pub opacity: u8,
    pub region: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plane {
    Axial,
    Coronal,
    Sagittal,
}

impl Plane {
    pub const ALL: [Self; 3] = [Self::Axial, Self::Coronal, Self::Sagittal];
    /// Horizontal, upward and fixed axes in the oriented grid.
    pub fn axes(self) -> [usize; 3] {
        match self {
            Self::Axial => [0, 1, 2],
            Self::Coronal => [0, 2, 1],
            Self::Sagittal => [1, 2, 0],
        }
    }

    pub fn name(self, anatomical: bool) -> &'static str {
        match (anatomical, self) {
            (true, Self::Axial) => "Axial",
            (true, Self::Coronal) => "Coronal",
            (true, Self::Sagittal) => "Sagittal",
            (false, Self::Axial) => "XY",
            (false, Self::Coronal) => "XZ",
            (false, Self::Sagittal) => "YZ",
        }
    }

    pub fn axis_labels(self) -> [&'static str; 4] {
        match self {
            Self::Axial => ["L", "R", "A", "P"],
            Self::Coronal => ["L", "R", "S", "I"],
            Self::Sagittal => ["P", "A", "S", "I"],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projection {
    pub yaw: f32,
    pub pitch: f32,
    pub cutoff: f32,
    pub zoom: f32,
    pub maximum: bool,
}

impl Default for Projection {
    fn default() -> Self {
        Self {
            yaw: 0.5,
            pitch: 0.3,
            cutoff: 0.30,
            zoom: 1.,
            maximum: false,
        }
    }
}

impl Volume {
    pub fn initial(&self) -> Display {
        Display {
            window: self.window,
            invert: self.inverted,
            frame: 0,
            opacity: if self.mask.is_some() { 60 } else { 0 },
            region: 0,
            labels: self.labels,
        }
    }

    pub fn slice(
        &self,
        plane: Plane,
        at: usize,
        style: Display,
        cancel: &AtomicBool,
    ) -> Result<ImageThumbnail, String> {
        let [u, v, w] = plane.axes();
        let [width, height, n] = plane.axes().map(|i| self.grid.size[i]);
        if at >= n || style.frame >= self.frames {
            return Err("Slice outside volume".into());
        }
        let mut image = thumbnail(width, height);
        let mut p = [0; 3];
        p[w] = at;
        for y in 0..height {
            check(cancel)?;
            p[v] = height - 1 - y;
            for x in 0..width {
                p[u] = x;
                let offset = (y * width + x) * 4;
                let color = self.pixel(p, style);
                image.premultiplied_rgba[offset..offset + 3].copy_from_slice(&color);
            }
        }
        Ok(image)
    }

    fn pixel(&self, p: [usize; 3], style: Display) -> [u8; 3] {
        let Some(n) = self.value(p, style.frame) else {
            return [0; 3];
        };
        let level = style.intensity(n);
        let overlay = style.region_tint(self, p);
        self.tint(p, n, level, style, overlay)
            .to_array()
            .map(|v| (v * 255.).round() as u8)
    }

    fn tint(
        &self,
        p: [usize; 3],
        n: f32,
        level: f32,
        style: Display,
        overlay: Option<Vec3>,
    ) -> Vec3 {
        let rgb = if style.labels {
            Some(label(n))
        } else {
            self.color_at(p, style.frame)
        };
        let base = rgb.map_or(Vec3::splat(level), |rgb| {
            Vec3::from_array(rgb.map(f32::from)) / 255.
        });
        overlay.map_or(base, |color| {
            base.lerp(color, f32::from(style.opacity.min(100)) * 0.01)
        })
    }

    pub fn single_plane(&self) -> Option<Plane> {
        Plane::ALL
            .into_iter()
            .find(|p| self.grid.size[p.axes()[2]] == 1)
    }

    pub(super) fn poster(&self, cancel: &AtomicBool) -> Result<ImageThumbnail, String> {
        let mut image = thumbnail(320, 180);
        let display = self.initial();
        let single = self.single_plane();
        for (i, plane) in Plane::ALL.into_iter().enumerate() {
            let plane = single.unwrap_or(plane);
            let [u, v, w] = plane.axes();
            let limits = match i {
                0 if single.is_some() => [0, 0, 320, 180],
                0 => [0, 0, 202, 180],
                1 => [204, 0, 116, 89],
                _ => [204, 91, 116, 89],
            };
            let extent = self.grid.extent();
            let slice = self.slice(plane, self.grid.size[w] / 2, display, cancel)?;
            fit(&mut image, limits, &slice, [extent[u], extent[v]]);
            if single.is_some() {
                break;
            }
        }
        Ok(image)
    }

    /// Cast orthographic rays in physical space. The number of steps along a
    /// ray is bounded independently of source resolution or voxel anisotropy.
    pub fn project(
        &self,
        camera: Projection,
        style: Display,
        edge: usize,
        cancel: &AtomicBool,
    ) -> Result<ImageThumbnail, String> {
        if style.frame >= self.frames {
            return Err("Frame outside volume".into());
        }
        let edge = edge.clamp(32, 256);
        let mut image = thumbnail(edge, edge);
        let view = View::new(self, camera, style);
        for y in 0..edge {
            check(cancel)?;
            let t = 0.5 - (y as f32 + 0.5) / edge as f32;
            for x in 0..edge {
                let s = (x as f32 + 0.5) / edge as f32 - 0.5;
                let rgb = view.cast(self, s, t);
                let index = (y * edge + x) * 4;
                image.premultiplied_rgba[index..index + 3].copy_from_slice(&rgb);
            }
        }
        Ok(image)
    }
}

struct View {
    half: Vec3,
    field: f32,
    scale: Vec3,
    turn: Quat,
    dir: Vec3,
    inverse: Vec3,
    camera: Projection,
    style: Display,
    samples: f32,
}

impl View {
    fn new(v: &Volume, camera: Projection, style: Display) -> Self {
        let turn = Quat::from_rotation_z(camera.yaw) * Quat::from_rotation_x(-camera.pitch);
        let half = Vec3::from_array(v.grid.extent()).normalize() * 0.5;
        let dir = turn * Vec3::Y;
        // Fit the actual projected box, including long thin slabs.
        let width = |axis: Vec3| (turn * axis).abs().dot(half) * 2.;
        let field = width(Vec3::X).max(width(Vec3::Z)) / camera.zoom.clamp(0.5, 8.);
        let inverse = dir.map(|n| if n.abs() < 1e-7 { 1e7 } else { n.recip() });
        let dims = Vec3::from_array(v.grid.size.map(|n| n as f32));
        Self {
            half,
            field,
            scale: dims / (2. * half),
            turn,
            dir,
            inverse,
            camera,
            style,
            samples: dims.length().clamp(64., 176.),
        }
    }

    fn cast(&self, v: &Volume, x: f32, z: f32) -> [u8; 3] {
        let origin = self.turn * Vec3::new(x, 0., z) * self.field;
        let a = (-self.half - origin) * self.inverse;
        let b = (self.half - origin) * self.inverse;
        let near = a.min(b).max_element();
        let far = a.max(b).min_element();
        if near >= far {
            return [0; 3];
        }
        let count = ((far - near) * self.samples).ceil().clamp(1., 176.) as usize;
        let step = (far - near) / count as f32;
        let mut sample = (origin + self.dir * (near + step * 0.5) + self.half) * self.scale;
        let delta = self.dir * step * self.scale;
        let mut light = Vec3::ZERO;
        let mut opacity = 0.;
        let mut peak = -1.;
        for _ in 0..count {
            let xyz = sample.to_array().map(|n| n as usize);
            sample += delta;
            let Some(n) = v.value(xyz, self.style.frame) else {
                continue;
            };
            let level = self.style.intensity(n);
            let overlay = self.style.region_tint(v, xyz);
            let density = if overlay.is_some() {
                1.
            } else if self.style.labels {
                f32::from(n != 0.)
            } else {
                level
            };
            if density <= self.camera.cutoff {
                continue;
            }
            if self.camera.maximum {
                if density > peak {
                    peak = density;
                    light = v.tint(xyz, n, level, self.style, overlay);
                }
            } else {
                let a =
                    ((density - self.camera.cutoff) * step * 52.).clamp(0., 1.) * (1. - opacity);
                light += v.tint(xyz, n, level, self.style, overlay) * a;
                opacity += a;
                if opacity >= 0.992 {
                    break;
                }
            }
        }
        light.to_array().map(|n| (n * 255.).round() as u8)
    }
}
impl Display {
    fn intensity(self, n: f32) -> f32 {
        let level = self.window.level(n);
        if self.invert { 1. - level } else { level }
    }
    fn region_tint(self, v: &Volume, p: [usize; 3]) -> Option<Vec3> {
        if self.opacity == 0 {
            return None;
        }
        let id = v.mask.as_ref()?.at(p)?;
        (self.region == 0 || self.region == id)
            .then(|| Vec3::from_array(label(f32::from(id)).map(f32::from)) / 255.)
    }
}

fn label(n: f32) -> [u8; 3] {
    if n == 0. {
        return [0; 3];
    }
    let index = (n as i32 as u32).wrapping_mul(0x9e3779b9);
    [0, 8, 16].map(|bits| 80 + ((index >> bits) & 0xaf) as u8)
}

fn thumbnail(width: usize, height: usize) -> ImageThumbnail {
    let mut data = vec![0; width * height * 4];
    for a in data.iter_mut().skip(3).step_by(4) {
        *a = 255;
    }
    ImageThumbnail {
        width: width as u32,
        height: height as u32,
        premultiplied_rgba: data,
    }
}

fn fit(
    dst: &mut ImageThumbnail,
    [left, top, w, h]: [usize; 4],
    src: &ImageThumbnail,
    [x, y]: [f32; 2],
) {
    let scale = (w as f32 / x).min(h as f32 / y);
    let width = ((x * scale).round() as usize).clamp(1, w);
    let height = ((y * scale).round() as usize).clamp(1, h);
    for j in 0..height {
        for i in 0..width {
            let from = (j * src.height as usize / height * src.width as usize
                + i * src.width as usize / width)
                * 4;
            let to =
                ((j + top + (h - height) / 2) * dst.width as usize + left + i + (w - width) / 2)
                    * 4;
            dst.premultiplied_rgba[to..to + 4]
                .copy_from_slice(&src.premultiplied_rgba[from..from + 4]);
        }
    }
}
