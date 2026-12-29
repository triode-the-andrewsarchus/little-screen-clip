//! Top view under a broad light and a narrow strip light. Derive the
//! shading normal from the same bow and dent profile as the wireframe.
//! Rendering runs on a worker. In the editor the cuts are an independent
//! layer so they can be moved without having to repaint the metal.
use super::super::model::{
    Plate,
    metalwork::{Pt, Sheet},
};
use egui::{Color32, ColorImage};
use std::f32::consts::TAU;

const TINT: [[f32; 3]; 4] = [
    [190., 133., 70.],
    [194., 111., 65.],
    [203., 162., 72.],
    [159., 157., 151.],
];

struct Lamp<'a> {
    sheet: &'a Sheet,
    tint: [f32; 3],
    pitch: f32,
    slopes: Vec<f32>,
}

impl Lamp<'_> {
    fn normal(&self, p: Pt, r: f32, axis: Pt) -> (Pt, f32) {
        let i = (r * (self.slopes.len() - 1) as f32).round() as usize;
        let mut n = axis * (-self.slopes[i]);
        let mut indent = Pt::zeros();
        for mark in self.sheet.impressions(p) {
            let half = mark.diameter_mm * 0.5;
            let delta = (p - Pt::from(mark.center)) * (self.sheet.radius_mm / half);
            let w = (1. - delta.norm_squared()).max(0.);
            indent -= delta * (6. * w * w * mark.depth_mm / half);
        }
        let edge = self.sheet.outline;
        if edge.waves > 0 && r > 0.64 {
            let height = |q: Pt| edge.lift(q.norm(), q.y.atan2(q.x));
            let slope = |d| (height(p + d) - height(p - d)) / (0.001 * self.sheet.radius_mm);
            n -= Pt::new(slope(Pt::new(0.0005, 0.)), slope(Pt::new(0., 0.0005)));
        }
        // A grazing strip picks out the leading and trailing slopes
        // of a small dent, even away from the main reflection.
        let local = (4.7 * indent.dot(&Pt::new(-0.62, -0.78))).clamp(-0.28, 0.34);
        (n + indent, local)
    }

    fn color(&self, p: Pt, r: f32, grain: f32) -> Color32 {
        let axis = p / r;
        let (n, dent) = self.normal(p, r, axis);
        let lathe = self.sheet.lathe.at(r);
        let polished = 0.2 + 0.8 * lathe.sqrt();
        let grain_axis = Pt::new(-axis.y, axis.x);
        let key = Pt::new(-0.33, -0.19);
        let glint = |light: Pt, width: f32| {
            let h = n - light;
            let across = grain_axis.dot(&h);
            let along = axis.dot(&h);
            1. / (1. + (across / width).powi(2) + (along / 0.36).powi(2))
        };
        let rim = glint(-key, 0.066);
        let strip = glint(key, 0.048);
        let light = glint(Pt::new(-0.13, 0.48), 0.12);
        let shade = 0.45 * n.dot(&key) * 1.8 - 0.125 * n.norm_squared();
        let mm = r * self.sheet.radius_mm;
        let rings = (mm * TAU / 1.24 + (0.7 * mm).sin() * 0.5).sin() * self.pitch
            + 0.53 * (mm * TAU / 3.4).cos()
            + 0.43 * (mm * TAU / 9.4).sin();
        let fine = grain * (0.113 - 0.063 * polished) + rings * (0.024 + 0.046 * polished);
        let bloom = 0.96 * strip + 0.66 * rim + 0.48 * light;
        let value =
            (0.54 + 0.10 * polished + dent + fine + shade + bloom * (0.52 + 0.43 * polished))
                .max(0.10);
        let white = 75. * (bloom - 0.32).max(0.).powi(2) * polished;
        let [r, g, b] = self.tint.map(|v| (v * value + white).round() as u8);
        Color32::from_rgb(r, g, b)
    }
}

pub(in super::super) fn render(
    plate: Plate,
    alloy: usize,
    sheet: &Sheet,
    side: usize,
    pierced: bool,
    cancel: &impl Fn() -> bool,
) -> Option<ColorImage> {
    let light = Lamp {
        sheet,
        tint: TINT[alloy],
        pitch: (side as f32 / (sheet.radius_mm * 4.) - 0.35).clamp(0., 1.),
        slopes: (0..=side)
            .map(|i| plate.section(i as f64 / side as f64)[1] as f32)
            .collect(),
    };
    let mut grain = 42u32;
    let mut image = ColorImage::filled([side; 2], Color32::TRANSPARENT);
    let axis = |i: usize| (2. * i as f32 + 1.) / side as f32 - 1.;
    for (y, row) in image.pixels_mut().chunks_exact_mut(side).enumerate() {
        if cancel() {
            return None;
        }
        for (x, px) in row.iter_mut().enumerate() {
            let p = Pt::new(axis(x), axis(y));
            let r = p.norm();
            if r < sheet.hub
                || r > 1.
                || (sheet.outline.sides != 0 && r > sheet.outline.radius(p.y.atan2(p.x)))
                || (pierced && sheet.cut_at(p).is_some())
            {
                continue;
            }
            grain = grain.wrapping_mul(1664525).wrapping_add(1013904223);
            *px = light.color(p, r, grain as i32 as f32 / 2147483648.);
        }
    }
    Some(image)
}
