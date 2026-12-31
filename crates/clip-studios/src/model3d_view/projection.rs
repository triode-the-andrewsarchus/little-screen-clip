//! A common camera for the depth-buffered viewer, projected marks and inline views.
use super::{
    INLINE_MODEL3D_TRIANGLE_BUDGET, Model3d, ModelFormat, UpAxis, Vec3, gpu, scene, spatial,
    triangle_sample_step,
};
use egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2, epaint};
use little_clip_core::config::Model3dConfig;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) struct View {
    pub rect: Rect,
    pub pan: Vec2,
    pub zoom: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub wireframe: bool,
    pub axis: UpAxis,
    pub accent: Color32,
}

#[derive(Clone, Copy)]
pub(super) struct Camera {
    pub view: View,
    pub scale: f32,
    pub right: Vec3,
    pub up: Vec3,
    pub toward: Vec3,
}

impl View {
    pub(super) fn camera(self, mesh: &Model3d, full: bool) -> Camera {
        let (sy, cy) = self.yaw.sin_cos();
        let (sx, cx) = self.pitch.sin_cos();
        let axis = |x, y, z: f32| match self.axis {
            UpAxis::YUp => Vec3::new(x, y, z),
            UpAxis::ZUp => Vec3::new(x, -z, y),
        };
        // Keep these models inside the viewport through a complete orbit.
        let format = mesh.format;
        let fit = if full
            && (format.is_spatial()
                || format.is_step()
                || matches!(format, ModelFormat::ThreeMf | ModelFormat::Obj))
        {
            0.90 / mesh.size.length().max(0.001)
        } else {
            0.4 / mesh.max_dimension.max(0.001)
        };
        Camera {
            view: self,
            scale: self.rect.width().min(self.rect.height()) * fit * self.zoom,
            right: axis(cy, 0., sy),
            up: axis(sy * sx, cx, -cy * sx),
            toward: axis(-sy * cx, sx, cy * cx),
        }
    }

    pub(super) fn paint(
        self,
        mesh: &Arc<Model3d>,
        painter: &Painter,
        config: Option<&Model3dConfig>,
        spatial: Option<(&spatial::Controls, bool)>,
    ) {
        if !self.rect.is_positive() || !self.rect.intersects(painter.clip_rect()) {
            return;
        }
        let camera = self.camera(mesh, spatial.is_some());
        let budget = if spatial.is_some() {
            let defaults = Model3dConfig::default();
            let config = config.unwrap_or(&defaults);
            if gpu::paint(painter, mesh, camera, config) {
                return;
            }
            config.workbench_triangle_limit
        } else {
            INLINE_MODEL3D_TRIANGLE_BUDGET
        };
        if !mesh.details.marks.is_empty() {
            spatial::ProjectedMarks {
                controls: spatial.map(|(state, _)| state),
                moving: spatial.is_some_and(|(_, moving)| moving),
                zoom: self.zoom,
                budget,
            }
            .paint(mesh, painter, self.accent, |v| {
                camera.project(*v - mesh.center)
            });
        }
        let selection = scene::Selection::new(mesh, spatial.map(|(controls, _)| &controls.scene));
        if !selection.range.is_empty() {
            camera.paint_faces(painter, mesh, selection, budget);
        }
    }
}

impl Camera {
    fn project(&self, offset: Vec3) -> (Pos2, f32) {
        let center = self.view.rect.center() + self.view.pan;
        let delta = Vec2::new(offset.dot(self.right), -offset.dot(self.up));
        (center + delta * self.scale, offset.dot(self.toward))
    }

    fn paint_faces(
        &self,
        painter: &Painter,
        model: &Model3d,
        selection: scene::Selection<'_>,
        budget: usize,
    ) {
        let step = triangle_sample_step(selection.range.len(), budget);
        let clip = painter.clip_rect().expand(1.);
        let visible = selection.range.clone().step_by(step).filter_map(|index| {
            let t = &model.triangles[index];
            let [(a, za), (b, zb), (c, zc)] =
                [t.v1, t.v2, t.v3].map(|p| self.project(p - model.center));
            let points = [a, b, c];
            clip.intersects(Rect::from_points(&points))
                .then_some((za + zb + zc, points, index))
        });
        if self.view.wireframe {
            let stroke = Stroke::new(1., self.view.accent);
            for (_, [a, b, c], _) in visible {
                painter.line_segment([a, b], stroke);
                painter.line_segment([b, c], stroke);
                painter.line_segment([c, a], stroke);
            }
            return;
        }

        let mut faces = Vec::with_capacity(selection.range.len().div_ceil(step));
        faces.extend(visible);
        faces.sort_by(|a, b| a.0.total_cmp(&b.0));
        let light = Vec3::new(0.4, 0.7, 0.6).normalize();
        let mut shape = epaint::Mesh::with_texture(selection.texture);
        shape.reserve_triangles(faces.len());
        shape.reserve_vertices(3 * faces.len());
        for (_, points, index) in faces {
            let n = model.triangles[index].normal;
            let norm =
                Vec3::new(n.dot(self.right), n.dot(self.up), n.dot(self.toward)).facing_viewer();
            let intensity = 0.25 + norm.dot(light).clamp(0., 1.) * 0.75;
            let (material, uv) = selection.surface(index);
            let tint = material.unwrap_or_else(|| self.view.accent.to_normalized_gamma_f32());
            let [r, g, b, _] = tint.map(|c| (c * 255. * intensity) as u8);
            let color = Color32::from_rgb(r, g, b);
            let start = shape.vertices.len() as u32;
            for (pos, uv) in points.into_iter().zip(uv) {
                shape.vertices.push(epaint::Vertex { pos, uv, color });
            }
            shape.add_triangle(start, start + 1, start + 2);
        }
        painter.add(egui::Shape::mesh(shape));
    }
}
