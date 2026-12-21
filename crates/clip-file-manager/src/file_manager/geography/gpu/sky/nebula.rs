//! Each survey field is a tangent plane with a known angular extent and distance.
use super::sky;
use crate::file_manager::{geography::solar::world::Backdrop, gl_mesh::Mesh};
use eframe::glow::{self, HasContext};

pub(super) struct Fields {
    mesh: Mesh,
    texture: glow::Texture,
    count: i32,
    grid: [f32; 2],
}

impl Fields {
    pub(super) unsafe fn upload(
        gl: &glow::Context,
        catalog: &sky::deep_sky::Catalog,
        atlas: &sky::Texture,
    ) -> Result<Self, String> {
        let fields: Vec<_> = catalog
            .objects
            .iter()
            .filter_map(|object| {
                let tile = object.tile?;
                let [x, y, z] = object.direction();
                Some([x, y, z, object.pc, object.half_span(), f32::from(tile)])
            })
            .collect();
        // SAFETY: the renderer owns the current callback context and both resources.
        unsafe {
            let mesh = Mesh::new(gl, include_str!("nebula.vert"), include_str!("nebula.frag"))?;
            let texture = match super::upload(gl, atlas) {
                Ok(texture) => texture,
                Err(error) => {
                    mesh.destroy(gl);
                    return Err(error);
                }
            };
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                super::super::float_bytes(fields.as_flattened()),
                glow::STATIC_DRAW,
            );
            for (index, count, offset) in [(0, 4, 0), (1, 2, 16)] {
                gl.enable_vertex_attrib_array(index);
                gl.vertex_attrib_pointer_f32(index, count, glow::FLOAT, false, 24, offset);
                gl.vertex_attrib_divisor(index, 1);
            }
            Ok(Self {
                mesh,
                texture,
                count: fields.len() as i32,
                grid: atlas.size.map(|n| n as f32 / 1024.),
            })
        }
    }

    pub(super) unsafe fn paint(&self, gl: &glow::Context, view: &Backdrop) {
        // SAFETY: the owning callback verified the GL context.
        unsafe {
            let program = self.mesh.program;
            gl.use_program(Some(program));
            let loc = |name| gl.get_uniform_location(program, name);
            gl.uniform_matrix_3_f32_slice(
                loc("u_axes").as_ref(),
                false,
                view.inertial_axes().as_flattened(),
            );
            gl.uniform_2_f32_slice(loc("u_grid").as_ref(), &self.grid);
            gl.uniform_2_f32_slice(loc("u_fov").as_ref(), &view.fov);
            gl.uniform_3_f32_slice(loc("u_eye").as_ref(), &view.star_eye.unwrap_or_default());
            gl.uniform_3_f32_slice(loc("u_sun").as_ref(), &view.sun_inertial());
            gl.uniform_1_f32(loc("u_sun_radius").as_ref(), view.sun.1);
            super::bind(gl, program, "u_atlas", 0, Some(self.texture));
            gl.bind_vertex_array(Some(self.mesh.vao));
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, self.count);
        }
    }

    pub(super) unsafe fn destroy(self, gl: &glow::Context) {
        // SAFETY: resources are released on their owning current context.
        unsafe {
            gl.delete_texture(self.texture);
            self.mesh.destroy(gl);
        }
    }
}
