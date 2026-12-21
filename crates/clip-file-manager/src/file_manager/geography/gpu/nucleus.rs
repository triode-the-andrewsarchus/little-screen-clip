use super::super::solar::shape;
use crate::file_manager::gl_mesh::Mesh;
use eframe::glow::{self, HasContext};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Renderer {
    measured: Option<Arc<shape::Mesh>>,
    procedural: Option<(u32, f64)>,
    mesh: Option<Mesh>,
    count: i32,
}

impl Renderer {
    pub(super) unsafe fn draw(
        &mut self,
        gl: &glow::Context,
        info: &egui::PaintCallbackInfo,
        view: &shape::View,
    ) -> Result<bool, String> {
        let procedural = view
            .procedural_diameter
            .map(|diameter| (view.seed, diameter));
        let changed = match &view.mesh {
            Some(mesh) => self
                .measured
                .as_ref()
                .is_none_or(|current| !Arc::ptr_eq(current, mesh)),
            None => self.measured.is_some() || self.procedural != procedural,
        };
        // SAFETY: the paint callback verifies the current GL context.
        unsafe {
            if changed || self.mesh.is_none() {
                if let Some(mesh) = self.mesh.take() {
                    mesh.destroy(gl);
                }
                let data = match (&view.mesh, procedural) {
                    (Some(mesh), _) => Arc::clone(mesh),
                    (None, Some((seed, size))) => shape::procedural(seed, size),
                    _ => return Ok(false),
                };
                let mesh = Mesh::new(
                    gl,
                    include_str!("nucleus.vert"),
                    include_str!("nucleus.frag"),
                )?;
                gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    super::float_bytes(data.as_flattened()),
                    glow::STATIC_DRAW,
                );
                for slot in 0..2 {
                    gl.enable_vertex_attrib_array(slot);
                    gl.vertex_attrib_pointer_f32(slot, 3, glow::FLOAT, false, 24, slot as i32 * 12);
                }
                self.count = data.len() as i32;
                self.mesh = Some(mesh);
                self.measured = view.mesh.clone();
                self.procedural = procedural;
            }
            let program = super::begin_mesh(gl, info, self.mesh.as_ref())?;
            let loc = |name| gl.get_uniform_location(program, name);
            gl.uniform_matrix_3_f32_slice(loc("u_axes").as_ref(), false, view.axes.as_flattened());
            let size = info.viewport.size();
            let min = size.min_elem();
            gl.uniform_2_f32(
                loc("u_scale").as_ref(),
                view.radius_scale * min / size.x,
                view.radius_scale * min / size.y,
            );
            gl.uniform_1_f32(loc("u_spin").as_ref(), view.spin);
            gl.uniform_matrix_3_f32_slice(
                loc("u_body_basis").as_ref(),
                false,
                view.body_basis.as_flattened(),
            );
            gl.uniform_3_f32_slice(loc("u_sun").as_ref(), &view.sun);
            gl.draw_arrays(glow::TRIANGLES, 0, self.count);
            Ok(false)
        }
    }

    pub(super) unsafe fn destroy(&mut self, gl: &glow::Context) {
        if let Some(mesh) = self.mesh.take() {
            // SAFETY: destruction runs on the owning context.
            unsafe { mesh.destroy(gl) };
        }
    }
}
