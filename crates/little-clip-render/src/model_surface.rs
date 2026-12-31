//! Depth-tested opaque thumbnails for worker-side model orbits.
use crate::ScreenRenderer;
use clip_kernels::mesh::Visibility;
use little_clip_core::model3d::{Model3d, Triangle, Vec3};
use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};
use tiny_skia::Pixmap;

pub(super) const TILT: f32 = 0.35;

// Fit the whole sweep, including the projected depth. Keep the same scale
// when the provisional STEP outlines give way to the finished surface.
pub(super) fn orbit_scale(mesh: &Model3d, width: f32, height: f32) -> f32 {
    let (span, tall) = if mesh.format.z_up() {
        (mesh.size.x.hypot(mesh.size.y), mesh.size.z)
    } else {
        (mesh.size.x.hypot(mesh.size.z), mesh.size.y)
    };
    let vertical = tall * TILT.cos() + span * TILT.sin();
    0.91 * (width / span.max(0.001)).min(height / vertical.max(0.001))
}

struct Camera {
    right: Vec3,
    up: Vec3,
    toward: Vec3,
}

impl Camera {
    fn new(mesh: &Model3d, yaw: f32) -> Self {
        let (sy, cy) = yaw.sin_cos();
        let (sx, cx) = TILT.sin_cos();
        let axis = |x, y, z: f32| {
            if mesh.format.z_up() {
                Vec3::new(x, -z, y)
            } else {
                Vec3::new(x, y, z)
            }
        };
        Self {
            right: axis(cy, 0., sy),
            up: axis(sx * sy, cx, -sx * cy),
            toward: axis(-cx * sy, sx, cx * cy),
        }
    }

    fn rotate(&self, v: Vec3) -> Vec3 {
        Vec3::new(v.dot(self.right), v.dot(self.up), v.dot(self.toward))
    }

    fn visible(
        &self,
        mesh: &Model3d,
        width: usize,
        height: usize,
        token: &AtomicBool,
    ) -> Option<Visibility> {
        let (w, h) = (width as f32, height as f32);
        let scale = orbit_scale(mesh, w, h);
        let project = |point: Vec3| {
            let v = self.rotate(point - mesh.center);
            [w * 0.5 + v.x * scale, h * 0.5 - v.y * scale, v.z]
        };
        let n = mesh.triangles.len();
        // Each independent layer owns four depth/face pairs per pixel.
        // Bound all layers in one view to 32 MiB, including large canvas tiles.
        let layers = match n {
            0..12_000 => 1,
            12_000..96_000 => 4,
            _ => 8,
        }
        .min((1 << 20) / (width * height));
        let portion = n.div_ceil(layers);
        // Typical closed surfaces touch each sample very few times. Leave
        // headroom for uneven splits and long thin faces, but cap overdraw.
        let work = (width * height * 4 * 128 + (1 << 20) * layers).min(32 << 20) / layers;
        let draw = |(i, source): (usize, &[Triangle])| {
            let mut buffer = Visibility::new(width, height, work)?;
            for (idx, t) in source.iter().enumerate() {
                if idx % 4096 == 0 && token.load(Ordering::Relaxed) {
                    return None;
                }
                let pts = [project(t.v1), project(t.v2), project(t.v3)];
                if !buffer.triangle(pts, (i * portion + idx) as u32) {
                    return None;
                }
            }
            Some(buffer)
        };
        if layers == 1 {
            return draw((0, &mesh.triangles));
        }
        mesh.triangles
            .par_chunks(portion)
            .enumerate()
            .map(draw)
            .try_reduce_with(|mut a, b| {
                a.merge(&b);
                Some(a)
            })
            .flatten()
    }
}

impl ScreenRenderer {
    /// Maximum number of faces visited for one depth-tested preview.
    pub const SURFACE_TRIANGLE_LIMIT: usize = 1_000_000;

    /// Shade a complete orbit surface over an opaque background. A false
    /// result leaves the pixmap untouched for cancellation or a bounded
    /// wireframe fallback when the dimensions or overdraw exceed the budget.
    pub fn draw_model_surface(
        &self,
        pixels: &mut Pixmap,
        mesh: &Model3d,
        yaw: f32,
        token: &AtomicBool,
    ) -> bool {
        let (width, height) = (pixels.width() as usize, pixels.height() as usize);
        if mesh.triangles.is_empty()
            || mesh.triangles.len() > Self::SURFACE_TRIANGLE_LIMIT
            || !Visibility::supports_size(width, height)
            || token.load(Ordering::Relaxed)
        {
            return false;
        }
        let camera = Camera::new(mesh, yaw);
        let Some(buffer) = camera.visible(mesh, width, height, token) else {
            return false;
        };
        let color = self.color_from_hex(&self.palette.harmonies.base);
        let base = [color.red(), color.green(), color.blue()];
        let light = Vec3::new(0.4, 0.7, 0.6).normalize();
        buffer.resolve(pixels.data_mut().as_chunks_mut::<4>().0, |idx| {
            let t = &mesh.triangles[idx as usize];
            let normal = camera.rotate(t.normal).facing_viewer();
            let brightness = 0.25 + 0.75 * light.dot(normal).clamp(0., 1.);
            let rgb = t.color.map_or(base, |[r, g, b, _]| [r, g, b]);
            rgb.map(|c| (c * brightness * 255.) as u8)
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_oversized_and_overdrawn_surfaces_leave_the_background_intact() {
        let mut model = Model3d::load_bytes(
            b"v 0 0 0\nv 1 0 0\nv 1 1 0\nf 1 2 3\n",
            "obj",
            "test".into(),
        )
        .unwrap();
        let renderer = ScreenRenderer::fallback(Default::default());
        let mut small = Pixmap::new(64, 64).unwrap();
        let mut large = Pixmap::new(1025, 1024).unwrap();
        assert!(!renderer.draw_model_surface(&mut small, &model, 0., &true.into()));
        assert!(!renderer.draw_model_surface(&mut large, &model, 0., &false.into()));
        model.triangles.resize(1_200, model.triangles[0]);
        assert!(!renderer.draw_model_surface(&mut small, &model, 0., &false.into()));
        assert!(small.data().iter().chain(large.data()).all(|&v| v == 0));
    }
}
