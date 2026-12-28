//! Adapt the star-cleaned sky independently of the objects composited above it.
use super::{sky, world::Backdrop};
use std::f32::consts::{PI, TAU};

#[derive(Default)]
pub(super) struct Adaptation {
    gain: f32,
}

impl Adaptation {
    pub fn update(&mut self, response: &egui::Response, sky_only: bool, view: &mut Backdrop) {
        let aperture = view.fov[0].min(view.fov[1]);
        let zoom = ((0.29 - aperture) / 0.20).clamp(0., 1.);
        if !sky_only || zoom == 0. || view.sky_opacity() == 0. {
            self.gain = 0.;
            return;
        }
        let Some(assets) = view.assets.as_deref() else {
            return;
        };
        let Some(base) = &assets.diffuse else { return };
        // A base-only installation still has a star-cleaned metering map.
        // Match paint_space, which binds the strip with the point catalog.
        let band = assets
            .milky_way
            .as_ref()
            .filter(|_| view.catalog_points && assets.star_catalog().is_some());
        let rect = response.rect;
        let camera = view.star_view(rect);
        // Meter the upper middle of the field. An isolated bright knot or
        // black dust lane shouldn't change the exposure of the entire frame.
        let levels = std::array::from_fn(|i| {
            let offset = egui::vec2((i % 9) as f32 - 4., (i / 9) as f32 - 4.);
            let direction = camera.ray(offset * rect.size() / 9.);
            background(base, band, direction)
        });
        let target = metered_gain(levels);
        let dt = response.ctx.input(|i| i.unstable_dt);
        self.advance(target, dt);
        if self.gain != target {
            response.ctx.request_repaint();
        }
        view.sky_gain = self.gain * zoom * zoom * (3. - 2. * zoom);
    }

    fn advance(&mut self, target: f32, dt: f32) {
        // Adapt to bright fields faster. Cap the first step after sitting idle.
        let seconds = if target > self.gain { 0.48 } else { 0.20 };
        self.gain += (target - self.gain) * (1. - (-dt.clamp(0., 0.05) / seconds).exp());
        if (target - self.gain).abs() < 0.003 {
            self.gain = target;
        }
    }
}

fn metered_gain(mut levels: [f32; 81]) -> f32 {
    let y = *levels.select_nth_unstable_by(64, f32::total_cmp).1;
    // Invert the highlight shoulder in world.frag. Aim for ~15/255 after
    // the display curve and chart dimming, limiting amplification of noise.
    const TARGET: f32 = 0.18;
    ((TARGET - y) / (y.max(0.001) * (1. - TARGET / 0.35))).clamp(0., 4.5)
}

// Same sky projections and Galactic feather as celestial.glsl. Sample
// CPU-resident textures so metering needs no GPU readback or extra pass.
fn background(base: &sky::Texture, band: Option<&sky::Texture>, ray: [f32; 3]) -> f32 {
    let wide = sample(base, ray, PI);
    let Some(band) = band else { return wide };
    let galactic =
        sky::cosmos::GALACTIC.map(|axis| axis[0] * ray[0] + axis[1] * ray[1] + axis[2] * ray[2]);
    let height = PI * 0.375;
    let latitude = galactic[2].clamp(-1., 1.).asin().abs() / height;
    let weight = ((0.49 - latitude) / 0.17).clamp(0., 1.);
    if weight == 0. {
        return wide;
    }
    wide + (sample(band, galactic, height) - wide) * weight * weight * (3. - 2. * weight)
}

fn sample(map: &sky::Texture, [x, y, z]: [f32; 3], span: f32) -> f32 {
    let [w, h] = map.size;
    let u = (0.5 - y.atan2(x) / TAU) * w as f32 - 0.5;
    let v = (0.5 - z.clamp(-1., 1.).asin() / span) * h as f32 - 0.5;
    let (col, row) = (u.floor() as i32, v.floor() as i32);
    let pixel = |i: i32, j: i32| {
        let start = ((j.clamp(0, h - 1) * w + i.rem_euclid(w)) * 3) as usize;
        let rgb = &map.pixels[start..start + 3];
        (0.2126 * f32::from(rgb[0]) + 0.7152 * f32::from(rgb[1]) + 0.0722 * f32::from(rgb[2]))
            / 255.
    };
    let line = |r| {
        let a = pixel(col, r);
        a + (pixel(col + 1, r) - a) * (u - col as f32)
    };
    let top = line(row);
    top + (line(row + 1) - top) * (v - row as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_is_bounded_and_ignores_isolated_bright_spots() {
        assert_eq!(metered_gain([0.; 81]), 4.5);
        let mut dark = [0.08; 81];
        let before = metered_gain(dark);
        dark[1..9].fill(1.);
        assert_eq!(metered_gain(dark), before);
        assert!(before > 1.);
        assert_eq!(metered_gain([0.25; 81]), 0.);
    }

    #[test]
    fn idle_time_does_not_skip_the_fade_and_bright_fields_recover() {
        let mut eye = Adaptation::default();
        eye.advance(4., 30.);
        assert!(eye.gain > 0. && eye.gain < 0.5);
        for _ in 0..240 {
            eye.advance(4., 1. / 60.);
        }
        assert_eq!(eye.gain, 4.);
        for _ in 0..100 {
            eye.advance(0., 1. / 60.);
        }
        assert_eq!(eye.gain, 0.);
    }

    #[test]
    fn meter_wraps_longitude_and_selects_the_galactic_strip() {
        let base = sky::Texture {
            size: [2, 1],
            pixels: vec![0, 0, 0, 100, 100, 100].into(),
        };
        let band = sky::Texture {
            size: [1, 1],
            pixels: vec![255; 3].into(),
        };
        let [center, _, pole] = sky::cosmos::GALACTIC;
        assert!((sample(&base, [-1., 0., 0.], PI) - 50. / 255.).abs() < 0.001);
        assert!((background(&base, Some(&band), center) - 1.).abs() < 0.001);
        assert_eq!(
            background(&base, Some(&band), pole),
            background(&base, None, pole)
        );
    }
}
