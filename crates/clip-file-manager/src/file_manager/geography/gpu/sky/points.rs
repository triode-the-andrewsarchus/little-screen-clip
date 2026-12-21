//! Catalog star sprites. Each instance is a screen-aligned quad with a
//! continuous center, avoiding hardware point sprites' pixel snapping.
use crate::file_manager::gl_mesh::Mesh;
use clip_geography::sky::{
    binary,
    profiles::{Library, LightCurve},
};
use eframe::glow::{self, HasContext};
use std::sync::{Arc, Weak};

pub(super) struct Points {
    mesh: Mesh,
    base_count: i32,
    variables: Vec<LightCurve>,
    varying: Vec<[f32; 8]>,
    last_day: Option<f64>,
    members: Vec<(u32, i32)>,
    extra: Option<Weak<[[f32; 8]]>>,
}

impl Points {
    pub(super) unsafe fn upload(
        gl: &glow::Context,
        catalog: &clip_geography::sky::catalog::Catalog,
        profiles: &Library,
    ) -> Result<Self, String> {
        // Pack just the periodic subset contiguously for one small update
        // per changed simulation date. Static stars and Gaia remain resident.
        let mut variables = Vec::new();
        let mut varying = Vec::new();
        let mut vertices = Vec::new();
        let hosts: std::collections::HashSet<_> =
            catalog.systems.iter().filter_map(|s| s.hip).collect();
        let mut members = Vec::new();
        for star in catalog.stars() {
            let curve = star.hip.and_then(|id| profiles.periodic.get(&id));
            let index = if let Some(curve) = curve {
                variables.push(*curve);
                varying.push(star.render_vertex());
                varying.len() as i32 - 1
            } else {
                vertices.push(star.render_vertex());
                -(vertices.len() as i32)
            };
            if let Some(hip) = star
                .hip
                .filter(|id| hosts.contains(id) || binary::by_hip(*id).is_some())
            {
                members.push((hip, index));
            }
        }
        for (_, index) in &mut members {
            if *index < 0 {
                *index = varying.len() as i32 - 1 - *index;
            }
        }
        let vertices: Vec<_> = varying
            .iter()
            .copied()
            .chain(vertices)
            .chain([[0., 0., 0., -1., 1., 0.95, 0.83, 4.83]])
            .collect();
        // SAFETY: called on the owning sky callback with its context current.
        unsafe {
            let mesh = Mesh::new(
                gl,
                include_str!("stars.vert"),
                &super::super::with_celestial(include_str!("stars.frag")),
            )?;
            // The fixed catalog stays resident. Reserve the tail for the
            // current Gaia tiles so panning never recompiles the shaders.
            let capacity = vertices.len() + super::super::MAX_GAIA_POINTS;
            gl.buffer_data_size(
                glow::ARRAY_BUFFER,
                (capacity * 32) as i32,
                glow::DYNAMIC_DRAW,
            );
            gl.buffer_sub_data_u8_slice(
                glow::ARRAY_BUFFER,
                0,
                super::super::float_bytes(vertices.as_flattened()),
            );
            for location in 0..2 {
                gl.enable_vertex_attrib_array(location);
                gl.vertex_attrib_pointer_f32(
                    location,
                    4,
                    glow::FLOAT,
                    false,
                    32,
                    location as i32 * 16,
                );
                gl.vertex_attrib_divisor(location, 1);
            }
            Ok(Self {
                mesh,
                base_count: vertices.len() as i32,
                variables,
                varying,
                members,
                last_day: None,
                extra: None,
            })
        }
    }

    pub(super) unsafe fn paint(
        &mut self,
        gl: &glow::Context,
        info: &egui::PaintCallbackInfo,
        view: &super::super::super::solar::world::Backdrop,
        medium: Option<glow::Texture>,
    ) {
        let pixel_rect = info.viewport_in_pixels();
        let eye = view.star_eye.unwrap_or_default();
        // SAFETY: objects are bound on the context that created them.
        unsafe {
            if !self.varying.is_empty() && self.last_day != Some(view.day) {
                for (vertex, curve) in self.varying.iter_mut().zip(&self.variables) {
                    vertex[7] = curve.magnitude(view.day);
                }
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.mesh.buffer));
                gl.buffer_sub_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    0,
                    super::super::float_bytes(self.varying.as_flattened()),
                );
                self.last_day = Some(view.day);
            }
            let mut count = self.base_count;
            if let Some(extra) = &view.deep_stars {
                let source = Arc::downgrade(extra);
                let length = extra.len().min(super::super::MAX_GAIA_POINTS);
                if self.extra.as_ref().is_none_or(|old| !old.ptr_eq(&source)) {
                    gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.mesh.buffer));
                    gl.buffer_sub_data_u8_slice(
                        glow::ARRAY_BUFFER,
                        self.base_count * 32,
                        super::super::float_bytes(extra[..length].as_flattened()),
                    );
                    self.extra = Some(source);
                }
                count += length as i32;
            }
            gl.use_program(Some(self.mesh.program));
            let uniform = |name| gl.get_uniform_location(self.mesh.program, name);
            gl.uniform_matrix_3_f32_slice(
                uniform("u_axes").as_ref(),
                false,
                view.inertial_axes().as_flattened(),
            );
            gl.active_texture(glow::TEXTURE3);
            gl.bind_texture(glow::TEXTURE_3D, medium);
            gl.uniform_1_i32(uniform("u_extinction").as_ref(), 3);
            gl.uniform_1_i32(uniform("u_absorb").as_ref(), i32::from(medium.is_some()));
            gl.uniform_matrix_3_f32_slice(
                uniform("u_galactic").as_ref(),
                false,
                clip_geography::sky::cosmos::GALACTIC.as_flattened(),
            );
            gl.uniform_2_f32_slice(uniform("u_fov").as_ref(), &view.fov);
            gl.uniform_3_f32_slice(uniform("u_eye").as_ref(), &eye);
            gl.uniform_2_f32(
                uniform("u_viewport").as_ref(),
                pixel_rect.width_px as f32,
                pixel_rect.height_px as f32,
            );
            gl.uniform_1_f32(uniform("u_pixel_ratio").as_ref(), info.pixels_per_point);
            gl.uniform_1_f32(uniform("u_exposure").as_ref(), view.star_exposure());
            gl.uniform_1_f32(uniform("u_detail_cutoff").as_ref(), view.detail_cutoff);
            gl.uniform_2_f32_slice(uniform("u_solar_clock").as_ref(), &view.clock);
            gl.uniform_3_f32_slice(uniform("u_sun").as_ref(), &view.sun_inertial());
            gl.uniform_1_f32(uniform("u_sun_radius").as_ref(), view.sun.1);
            let mut hidden = [-1; 2];
            let mut disks = [[0.; 4]; 2];
            if let Some(id) = view.stellar.as_ref().and_then(|s| s.focus.system.hip) {
                hidden[0] = self
                    .members
                    .iter()
                    .find(|(hip, _)| *hip == id)
                    .map_or(-1, |(_, i)| *i);
            }
            if let Some(scene) = view.binary {
                for (i, c) in scene.focus.pair.components.iter().enumerate() {
                    hidden[i] = self
                        .members
                        .iter()
                        .find(|(hip, _)| Some(*hip) == c.hip)
                        .map_or(-1, |(_, id)| *id);
                    let [x, y, z] = scene.rays[i];
                    let r = x.hypot(y).hypot(z).max(1e-20);
                    disks[i] = [x / r, y / r, z / r, scene.angular[i]];
                }
            }
            gl.uniform_2_i32(uniform("u_hidden").as_ref(), hidden[0], hidden[1]);
            gl.uniform_4_f32_slice(uniform("u_disks[0]").as_ref(), disks.as_flattened());
            let (target, ray) = view.star_target.unwrap_or_default();
            let ray = if view.star_tint.is_some() {
                [0.0; 3]
            } else {
                ray
            };
            gl.uniform_4_f32_slice(uniform("u_target").as_ref(), &target);
            gl.uniform_3_f32_slice(uniform("u_target_ray").as_ref(), &ray);
            gl.bind_vertex_array(Some(self.mesh.vao));
            // The shader has already tone mapped each point. Screen blending
            // keeps overlapping stars in globular cores from clipping to white.
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_COLOR);
            gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, count);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.bind_texture(glow::TEXTURE_3D, None);
            gl.active_texture(glow::TEXTURE0);
        }
    }

    pub(super) unsafe fn destroy(self, gl: &glow::Context) {
        // SAFETY: deletion stays on the owning current context.
        unsafe { self.mesh.destroy(gl) }
    }
}
