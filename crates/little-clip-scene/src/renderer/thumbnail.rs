//! A passive scene card must not wait for device creation or shader compilation.
//! Project base colors and oriented footprints through the normal orbit camera.
//! The desktop viewer keeps the full, view-dependent GPU renderer.
use super::*;
use gs::core::{Gaussian, glam::Mat4};

const MAX_POINTS: usize = 96_000;
const MAX_PIXELS: usize = 12_000_000;

struct Projection {
    view: Mat4,
    focal: f32,
    half: f32,
    radius_limit: f32,
}

impl SplatScene {
    /// Render a square, CPU-only orbit thumbnail with a bounded sampling budget.
    ///
    /// # Errors
    /// Returns an error on cancellation, invalid camera or an edge outside 1..=1024.
    pub fn thumbnail(
        &self,
        orbit: OrbitCamera,
        edge: u32,
        cancel: &AtomicBool,
    ) -> Result<RgbaImage, SceneError> {
        if !(1..=1024).contains(&edge) {
            return Err(SceneError::Invalid("Invalid thumbnail edge".into()));
        }
        let camera = orbit.camera(self, 1.)?;
        let view = camera.view();
        let step = self.len().div_ceil(MAX_POINTS).max(1);
        let mut points: Vec<_> = self
            .gaussians
            .iter()
            .step_by(step)
            .map(|g| (view.transform_point3(g.pos), g))
            .collect();
        // Right-handed view space has negative z in front of the camera.
        points.sort_unstable_by(|a, b| a.0.z.total_cmp(&b.0.z));
        let half = edge as f32 * 0.5;
        let projection = Projection {
            view,
            half,
            focal: half / (camera.vertical_fov * 0.5).tan(),
            radius_limit: 0.5 * (MAX_PIXELS as f32 / points.len().max(1) as f32).sqrt(),
        };
        let mut image = RgbaImage::from_pixel(edge, edge, image::Rgba([18, 20, 24, 255]));
        for (pos, g) in points {
            if cancel.load(Ordering::Relaxed) {
                return Err(SceneError::Invalid("Thumbnail cancelled".into()));
            }
            if pos.z < -camera.z.start {
                projection.blend(&mut image, pos, g);
            }
        }
        if self.linear_color {
            encode_linear_rgb_to_srgb(image.as_mut());
        }
        Ok(image)
    }
}

impl Projection {
    fn blend(&self, image: &mut RgbaImage, pos: Vec3, g: &Gaussian) {
        let factor = self.focal / -pos.z;
        let center = Vec2::splat(self.half) + Vec2::new(pos.x, -pos.y) * factor;
        // Project the three rotated scale axes with the perspective Jacobian.
        // A small subpixel footprint keeps distant points visible.
        let mut xx = 0.3;
        let mut yy = 0.3;
        let mut xy = 0.;
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            let v = self.view.transform_vector3(g.rot * (axis * g.scale));
            let d = (v - pos * (v.z / pos.z)) * factor;
            xx += d.x * d.x;
            yy += d.y * d.y;
            xy -= d.x * d.y;
        }
        let det = xx * yy - xy * xy;
        if !det.is_finite() || det <= 0. || !center.is_finite() {
            return;
        }
        let span = |c: f32, variance: f32| {
            let r = (3. * variance.sqrt()).min(self.radius_limit);
            (c - r).floor() as u32..((c + r).ceil() as u32).min(image.width())
        };
        let xs = span(center.x, xx);
        let ys = span(center.y, yy);
        let rgba = g.color.to_array();
        for y in ys {
            let dy = y as f32 + 0.5 - center.y;
            for x in xs.clone() {
                let dx = x as f32 + 0.5 - center.x;
                let power = (yy * dx * dx + xx * dy * dy - 2. * xy * dx * dy) / det;
                if power > 9. {
                    continue;
                }
                let weight = f32::from(rgba[3]) / 255. * (-0.5 * power).exp();
                let pixel = image.get_pixel_mut(x, y);
                for (channel, base) in pixel.0[..3].iter_mut().zip(rgba) {
                    let old = f32::from(*channel);
                    *channel = (old + weight * (f32::from(base) - old)).round() as u8;
                }
            }
        }
    }
}

#[test]
fn thumbnail_projects_visible_color_and_honors_cancellation() {
    use gs::core::glam::{Quat, U8Vec4};
    let scene = SplatScene::from_gaussians(vec![Gaussian {
        pos: Vec3::ZERO,
        rot: Quat::IDENTITY,
        scale: Vec3::ONE,
        color: U8Vec4::new(255, 0, 0, 255),
        sh: Default::default(),
    }])
    .unwrap();
    let render = |cancel| scene.thumbnail(OrbitCamera::default(), 80, &AtomicBool::new(cancel));
    let image = render(false).unwrap();
    assert!(image.get_pixel(40, 40)[0] > 200);
    assert_eq!(image.get_pixel(0, 0)[0], 18);
    assert!(render(true).is_err());
}
