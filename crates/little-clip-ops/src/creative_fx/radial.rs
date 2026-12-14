//! Forward radial lens for interactive mesh previews and matching inverse PNG renders.
use super::is_cancelled;
use image::{Rgba, RgbaImage};
use rayon::prelude::*;
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RadialLens {
    /// Center in normalized source coordinates, from the top left.
    pub center: [f32; 2],
    pub k1: f32,
    pub k2: f32,
    /// Red and blue apply opposite shifts to the quadratic coefficient.
    pub lateral: f32,
    /// Magnification about the optical center after distortion.
    pub scale: f32,
}

impl Default for RadialLens {
    fn default() -> Self {
        Self {
            center: [0.5; 2],
            k1: 0.,
            k2: 0.,
            lateral: 0.,
            scale: 1.,
        }
    }
}

/// Coordinates are in the supplied rectangle, measured from its upper left
/// edge. The longest center-to-corner radius is one normalized unit.
#[derive(Clone, Copy)]
pub struct RadialMap {
    lens: RadialLens,
    origin: [f32; 2],
    radius: f32,
    limits: [f32; 3],
}

impl RadialLens {
    pub fn projection(self, width: f32, height: f32) -> RadialMap {
        let x = self.center[0] * width;
        let y = self.center[1] * height;
        let radius = x.max(width - x).hypot(y.max(height - y));
        RadialMap {
            lens: self,
            origin: [x, y],
            radius: radius.max(f32::EPSILON),
            limits: [-1., 0., 1.].map(|c| self.visible_radius(c)),
        }
    }

    /// Largest continuous source disk that projects without reversing direction.
    /// In s = r², the slope is 1 + 3 k₁ s + 5 k₂ s². Use the reciprocal
    /// form of the first positive root to avoid cancellation as k₂ → 0.
    /// A double root touches zero without reversing, so it needs no cut.
    pub fn visible_radius(self, channel: f32) -> f32 {
        let b = 3. * f64::from(self.k1 + self.lateral * channel);
        let disc = b * b - 20. * f64::from(self.k2);
        if disc <= 0. {
            return 1.;
        }
        let denominator = disc.sqrt() - b;
        if denominator > 2. {
            (2. / denominator).sqrt() as f32
        } else {
            1.
        }
    }

    fn valid(self) -> bool {
        [self.scale, self.k1, self.k2, self.lateral]
            .into_iter()
            .all(f32::is_finite)
            && self.scale > 0.
            && self.center.iter().all(|x| (0.0..=1.).contains(x))
    }

    /// True when all channels can be projected without any radial clipping.
    pub fn invertible(self) -> bool {
        self.valid() && [-1., 1.].into_iter().all(|c| self.visible_radius(c) == 1.)
    }

    pub fn render(self, src: &RgbaImage, cancel: &AtomicBool) -> Result<RgbaImage, String> {
        if !self.valid() {
            return Err("Check the lens center, coefficients and scale.".into());
        }
        if is_cancelled(Some(cancel)) {
            return Err("Cancelled".into());
        }
        if self.scale == 1. && self.k1 == 0. && self.k2 == 0. && self.lateral == 0. {
            return Ok(src.clone());
        }
        let (w, h) = src.dimensions();
        let map = self.projection(w as f32, h as f32);
        let mut out = RgbaImage::new(w, h);
        out.enumerate_rows_mut().par_bridge().for_each(|(y, row)| {
            if is_cancelled(Some(cancel)) {
                return;
            }
            for (x, _, p) in row {
                *p = map.pixel(src, x as f32 + 0.5, y as f32 + 0.5);
            }
        });
        if is_cancelled(Some(cancel)) {
            Err("Cancelled".into())
        } else {
            Ok(out)
        }
    }
}

impl RadialMap {
    fn factor(self, r2: f32, channel: f32) -> f32 {
        let k1 = self.lens.k1 + self.lens.lateral * channel;
        self.lens.scale * (1. + r2 * (k1 + r2 * self.lens.k2))
    }

    /// Channel is +1 for red, 0 for green or monochrome and −1 for blue.
    pub fn project(self, x: f32, y: f32, channel: f32) -> [f32; 2] {
        let [cx, cy] = self.origin;
        let (dx, dy) = (x - cx, y - cy);
        let factor = self.factor((dx * dx + dy * dy) / (self.radius * self.radius), channel);
        [cx + dx * factor, cy + dy * factor]
    }

    /// Radius in the same units as the source rectangle.
    pub fn clip_radius(self, channel: f32) -> f32 {
        self.radius * self.limits[(channel + 1.).clamp(0., 2.) as usize]
    }

    fn source(self, x: f32, y: f32, channel: f32) -> Option<[f32; 2]> {
        let [cx, cy] = self.origin;
        let (dx, dy) = (x - cx, y - cy);
        let target = (dx * dx + dy * dy).sqrt() / self.radius;
        let limit = self.limits[(channel + 1.).clamp(0., 2.) as usize];
        if target > limit * self.factor(limit * limit, channel) {
            return None;
        }
        // Bisection is stable even at the edge of a nearly folding lens.
        let (mut lo, mut hi) = (0., limit);
        for _ in 0..22 {
            let mid = (lo + hi) * 0.5;
            if mid * self.factor(mid * mid, channel) < target {
                lo = mid
            } else {
                hi = mid
            }
        }
        let factor = self.factor(lo * lo, channel);
        Some([cx + dx / factor, cy + dy / factor])
    }

    fn pixel(self, src: &RgbaImage, x: f32, y: f32) -> Rgba<u8> {
        let mut rgb = [0.; 3];
        let mut alpha = 0f32;
        for (i, channel) in [1., 0., -1.].into_iter().enumerate() {
            if let Some([sx, sy]) = self.source(x, y, channel) {
                let (light, coverage) = sample(src, sx, sy, i);
                rgb[i] = light;
                alpha = alpha.max(coverage);
            }
        }
        if alpha < 0.5 {
            return Rgba([0; 4]);
        }
        let [r, g, b] = rgb.map(|v| (v / alpha).round() as u8);
        Rgba([r, g, b, alpha.round() as u8])
    }
}

// Interpolate coverage and premultiplied light together. Straight RGBA
// interpolation would introduce invisible RGB from transparent pixels.
fn sample(src: &RgbaImage, x: f32, y: f32, channel: usize) -> (f32, f32) {
    if x < 0. || y < 0. || x >= src.width() as f32 || y >= src.height() as f32 {
        return (0., 0.);
    }
    let axis = |v: f32, len: u32| {
        let v = (v - 0.5).max(0.);
        [
            (v as u32, 1. - v.fract()),
            ((v as u32 + 1).min(len - 1), v.fract()),
        ]
    };
    let (mut light, mut alpha) = (0., 0.);
    for (y, fy) in axis(y, src.height()) {
        for (x, fx) in axis(x, src.width()) {
            let p = src.get_pixel(x, y);
            let coverage = f32::from(p[3]) * fx * fy;
            light += coverage * f32::from(p[channel]);
            alpha += coverage;
        }
    }
    (light, alpha)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rectangular_off_center_map_round_trips_all_channels() {
        let lens = RadialLens {
            center: [0.29, 0.65],
            k1: -0.18,
            k2: 0.12,
            lateral: 0.022,
            scale: 1.23,
        };
        assert!(lens.invertible());
        let p = lens.projection(3190., 1930.);
        for input in [[0.5, 0.5], [1000., 1400.], [3189.5, 0.5], [925.1, 1254.5]] {
            for c in [-1., 0., 1.] {
                let [x, y] = p.project(input[0], input[1], c);
                let [a, b] = p.source(x, y, c).unwrap();
                assert!((input[0] - a).abs() < 0.003 && (input[1] - b).abs() < 0.003);
            }
        }
    }
    #[test]
    fn folds_keep_the_inner_branch_and_cancellation_still_stops_exports() {
        let mut lens = RadialLens::default();
        let src = RgbaImage::from_pixel(161, 121, Rgba([151, 82, 42, 255]));
        assert!(lens.render(&src, &AtomicBool::new(true)).is_err());
        lens.k1 = -0.31;
        lens.lateral = 0.05;
        let cancel = AtomicBool::new(false);
        let image = lens.render(&src, &cancel).unwrap();
        assert_eq!(image[(80, 60)], src[(80, 60)]);
        assert_eq!(image[(0, 0)][3], 0);
        assert!(lens.visible_radius(-1.) < 1.);
        assert_eq!(lens.visible_radius(1.), 1.);
        lens.k1 = -2.;
        lens.k2 = 1.6;
        assert!(!lens.invertible()); // Both endpoints have positive slope.
        let image = lens.render(&src, &cancel).unwrap();
        assert_eq!(image[(80, 60)], src[(80, 60)]);
        assert_eq!(image[(120, 60)][3], 0); // outer, rising branch would paint here.
        lens.k2 = f32::NAN;
        assert!(lens.render(&src, &cancel).is_err());
    }
    #[test]
    fn inverse_at_a_fold_chooses_only_the_inner_image_in_each_channel() {
        let lens = RadialLens {
            center: [0.18, 0.41],
            k1: -0.45,
            k2: -0.25,
            lateral: 0.06,
            scale: 1.3,
        };
        let map = lens.projection(1000., 800.);
        for c in [-1., 0., 1.] {
            let r = map.clip_radius(c);
            let [cx, cy] = map.origin;
            let [x, y] = map.project(cx + r, cy, c);
            assert!(map.source(x + 0.05, y, c).is_none());
            let [x, y] = map.project(cx + r * 1.08, cy, c);
            let restored = map.source(x, y, c).unwrap();
            assert!(restored[0] < cx + r);
            assert!((map.project(restored[0], restored[1], c)[0] - x).abs() < 0.001);
        }
        let linear = RadialLens {
            k1: -0.45,
            k2: 0.,
            lateral: 0.,
            ..lens
        };
        assert!((linear.visible_radius(0.) - 1. / 1.35_f32.sqrt()).abs() < 1e-6);
    }
    #[test]
    fn identity_preserves_hidden_color_and_radial_edges_are_transparent() {
        let src = RgbaImage::from_fn(31, 17, |x, _| {
            if x == 8 {
                Rgba([255, 0, 0, 0])
            } else {
                Rgba([0, 240, 0, 255])
            }
        });
        let lens = RadialLens::default();
        let cancel = AtomicBool::new(false);
        assert_eq!(lens.render(&src, &cancel).unwrap(), src);
        let out = RadialLens { k1: -0.28, ..lens }
            .render(&src, &cancel)
            .unwrap();
        assert_eq!(out.dimensions(), src.dimensions());
        assert_eq!(out[(0, 0)][3], 0);
        assert_eq!(out[(15, 8)], src[(15, 8)]);
        assert!(out.pixels().all(|p| p[0] == 0));
    }
}
