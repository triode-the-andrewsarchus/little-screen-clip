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
    half: Vec2,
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
        self.project_thumbnail(orbit, [edge; 2], MAX_POINTS, MAX_PIXELS, cancel)
    }

    /// Render an interim orbit view at the strip's aspect ratio before the GPU
    /// renderer is ready. Bound both the depth sort and the covered pixels by
    /// the displayed area, even for scenes with millions of points.
    ///
    /// # Errors
    /// Returns an error on cancellation, invalid camera or a side outside 1..=1024.
    pub fn strip_thumbnail(
        &self,
        orbit: OrbitCamera,
        size: [u32; 2],
        cancel: &AtomicBool,
    ) -> Result<RgbaImage, SceneError> {
        let area = size[0].saturating_mul(size[1]) as usize;
        self.project_thumbnail(
            orbit,
            size,
            area.clamp(1024, MAX_POINTS),
            area.saturating_mul(48).min(MAX_PIXELS),
            cancel,
        )
    }

    fn project_thumbnail(
        &self,
        orbit: OrbitCamera,
        [width, height]: [u32; 2],
        max_points: usize,
        max_pixels: usize,
        cancel: &AtomicBool,
    ) -> Result<RgbaImage, SceneError> {
        if !(1..=1024).contains(&width) || !(1..=1024).contains(&height) {
            return Err(SceneError::Invalid("Invalid thumbnail edge".into()));
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(SceneError::Invalid("Thumbnail cancelled".into()));
        }
        let camera = orbit.camera(self, width as f32 / height as f32)?;
        let view = camera.view();
        let step = self.len().div_ceil(max_points).max(1);
        let mut points: Vec<_> = self
            .gaussians
            .iter()
            .step_by(step)
            .map(|g| (view.transform_point3(g.pos), g))
            .collect();
        // Right-handed view space has negative z in front of the camera.
        points.sort_unstable_by(|a, b| a.0.z.total_cmp(&b.0.z));
        let half = Vec2::new(width as f32, height as f32) * 0.5;
        let projection = Projection {
            view,
            half,
            focal: half.y / (camera.vertical_fov * 0.5).tan(),
            radius_limit: 0.5 * (max_pixels as f32 / points.len().max(1) as f32).sqrt(),
        };
        let mut image = RgbaImage::from_pixel(width, height, image::Rgba([18, 20, 24, 255]));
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
        let center = self.half + Vec2::new(pos.x, -pos.y) * factor;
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
        let span = |c: f32, variance: f32, extent: u32| {
            let r = (3. * variance.sqrt()).min(self.radius_limit);
            (c - r).floor() as u32..((c + r).ceil() as u32).min(extent)
        };
        let xs = span(center.x, xx, image.width());
        let ys = span(center.y, yy, image.height());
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
    let strip = |size| scene.strip_thumbnail(OrbitCamera::default(), size, &AtomicBool::new(false));
    for [w, h] in [[192, 108], [48, 120]] {
        let image = strip([w, h]).unwrap();
        assert_eq!(image.dimensions(), (w, h));
        assert!(image.get_pixel(w / 2, h / 2)[0] > 170);
    }
    // At two pixels tall even the center of the footprint is subpixel.
    let thin = strip([192, 2]).unwrap();
    assert!(thin.get_pixel(96, 1)[0] > 18);
    assert!(strip([0, 40]).is_err());
    assert!(strip([16, 1025]).is_err());
}
