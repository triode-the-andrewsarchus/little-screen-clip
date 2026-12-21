use super::{schedule_paint, sky, with_map_gl_cleanup};
use crate::file_manager::{geography::solar::spacecraft::Model, gl_mesh::Mesh};
use eframe::{
    egui,
    glow::{self, HasContext},
};
use std::sync::{Arc, Weak};

#[derive(Default)]
pub(super) struct Renderer {
    model: Weak<Model>,
    mesh: Option<Mesh>,
    atlas: Option<glow::Texture>,
    shadow: Option<glow::Texture>,
}

#[derive(Clone, Copy)]
pub(in crate::file_manager::geography) struct Surface {
    pub eye: [f32; 3],
    pub axes: [[f32; 3]; 3],
    pub half_fov: [f32; 2],
}

impl Surface {
    /// Express the lunar camera in the lander's local east, up, south basis.
    /// Subtract in f64 before passing the near-field view to OpenGL.
    pub fn tranquility(
        pose: little_clip_core::geography::basemap::perspective::Perspective,
        height: f64,
    ) -> Self {
        use little_clip_core::geography::basemap::perspective::unit;
        let [lat, lon] = clip_geography::solar::missions::TRANQUILITY_BASE;
        let up = unit(lat, lon);
        let basis = [unit(0., lon + 90.), up, unit(lat - 90., lon)];
        let local = |v: [f64; 3]| {
            basis.map(|axis| axis.iter().zip(v).map(|(a, b)| a * b).sum::<f64>() as f32)
        };
        // 7.0 m high, 1.254 normalized model units from pads to antenna.
        let eye = local(std::array::from_fn(|i| {
            ((pose.eye[i] - up[i]) * pose.radius_m - up[i] * height) * (1.254 / 7.0)
        }));
        Self {
            eye,
            axes: pose.axes.map(local),
            half_fov: pose.half_fov(),
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::file_manager::geography) struct View {
    pub landed: bool,
    pub surface: Option<Surface>,
    pub angles: [f32; 2],
    pub zoom: f32,
    pub pan: egui::Vec2,
}

pub(in crate::file_manager::geography) fn paint(
    ui: &egui::Ui,
    rect: egui::Rect,
    model: Arc<Model>,
    view: View,
) -> Result<(), String> {
    schedule_paint(
        ui.painter_at(rect),
        rect,
        None,
        move |renderer, gl, info| {
            // SAFETY: schedule_paint verifies the owning context.
            unsafe {
                with_map_gl_cleanup(gl, || {
                    renderer.spacecraft.draw(gl, info, &model, view, None)
                })
            }
        },
    )
}

impl Renderer {
    unsafe fn upload(&mut self, gl: &glow::Context, model: &Arc<Model>) -> Result<(), String> {
        if self.model.ptr_eq(&Arc::downgrade(model)) {
            return Ok(());
        }
        // SAFETY: the current renderer owns the program, buffers and texture.
        unsafe {
            self.destroy(gl);
            let mesh = Mesh::new(
                gl,
                include_str!("spacecraft.vert"),
                include_str!("spacecraft.frag"),
            )?;
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                super::float_bytes(&model.vertices),
                glow::STATIC_DRAW,
            );
            for (slot, size, start) in [(0, 3, 0), (1, 3, 12), (2, 2, 24), (3, 4, 32)] {
                gl.enable_vertex_attrib_array(slot);
                gl.vertex_attrib_pointer_f32(slot, size, glow::FLOAT, false, 48, start);
            }
            self.mesh = Some(mesh);
            self.atlas = model
                .atlas
                .as_ref()
                .map(|texture| sky::upload(gl, texture))
                .transpose()?;
            self.model = Arc::downgrade(model);
        }
        Ok(())
    }

    pub(super) unsafe fn draw(
        &mut self,
        gl: &glow::Context,
        info: &egui::PaintCallbackInfo,
        model: &Arc<Model>,
        view: View,
        illustration: Option<f32>,
    ) -> Result<bool, String> {
        // SAFETY: the map callback has made the owning GL context current.
        unsafe {
            self.upload(gl, model)?;
            let program = super::begin_mesh(gl, info, self.mesh.as_ref())?;
            let loc = |name| gl.get_uniform_location(program, name);
            gl.uniform_1_f32(loc("u_illustration").as_ref(), illustration.unwrap_or(-1.));
            let size = info.viewport.size();
            let scale = size.min_elem() * view.zoom;
            gl.uniform_2_f32(loc("u_scale").as_ref(), scale / size.x, scale / size.y);
            gl.uniform_2_f32(
                loc("u_pan").as_ref(),
                2. * view.pan.x / size.x,
                -2. * view.pan.y / size.y,
            );
            gl.uniform_2_f32_slice(loc("u_angles").as_ref(), &view.angles);
            gl.uniform_1_f32(loc("u_columns").as_ref(), model.columns.max(1) as f32);
            sky::bind(gl, program, "u_atlas", 0, self.atlas);
            let count = (model.vertices.len() / 12) as i32;
            let pass = loc("u_pass");
            if illustration.is_some() {
                if self.shadow.is_none() {
                    gl.uniform_1_i32(pass.as_ref(), 4);
                    self.shadow = Some(starlight_depth(gl, count)?);
                    super::configure_viewport(gl, info);
                    gl.enable(glow::DEPTH_TEST);
                }
                sky::bind(gl, program, "u_shadow", 1, self.shadow);
                gl.active_texture(glow::TEXTURE0);
            }
            gl.uniform_1_i32(loc("u_on_map").as_ref(), i32::from(view.surface.is_some()));
            if view.landed {
                gl.uniform_1_f32(loc("u_floor").as_ref(), model.floor);
                if let Some(surface) = view.surface {
                    gl.uniform_3_f32_slice(loc("u_site_eye").as_ref(), &surface.eye);
                    gl.uniform_matrix_3_f32_slice(
                        loc("u_site_axes").as_ref(),
                        false,
                        surface.axes.as_flattened(),
                    );
                    gl.uniform_2_f32_slice(loc("u_half_fov").as_ref(), &surface.half_fov);
                } else {
                    gl.uniform_1_i32(pass.as_ref(), 1); // Lunar surface and sky
                    gl.draw_arrays(glow::TRIANGLES, 0, 3);
                }
                gl.uniform_1_i32(pass.as_ref(), 2); // Projected silhouette
                gl.draw_arrays(glow::TRIANGLES, 0, count);
            }
            gl.uniform_1_i32(pass.as_ref(), if view.landed { 3 } else { 0 });
            gl.draw_arrays(glow::TRIANGLES, 0, count);
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
        Ok(false)
    }

    pub(super) unsafe fn destroy(&mut self, gl: &glow::Context) {
        // SAFETY: destruction runs on the owning context.
        unsafe {
            let Self {
                mesh,
                atlas,
                shadow,
                ..
            } = std::mem::take(self);
            for texture in [atlas, shadow].into_iter().flatten() {
                gl.delete_texture(texture);
            }
            if let Some(mesh) = mesh {
                mesh.destroy(gl);
            }
        }
    }
}

// One immutable depth map per illuminated model. The temporary framebuffer
// never replaces egui's target outside this pass.
unsafe fn starlight_depth(gl: &glow::Context, count: i32) -> Result<glow::Texture, String> {
    const SIDE: i32 = 2048;
    // SAFETY: the caller bound the model VAO and shader on this context.
    unsafe {
        let depth = gl.create_texture()?;
        let target = gl
            .create_framebuffer()
            .inspect_err(|_| gl.delete_texture(depth))?;
        let previous = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
        let scissor = gl.is_enabled(glow::SCISSOR_TEST);
        gl.active_texture(glow::TEXTURE1);
        gl.bind_texture(glow::TEXTURE_2D, Some(depth));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::DEPTH_COMPONENT24 as i32,
            SIDE,
            SIDE,
            0,
            glow::DEPTH_COMPONENT,
            glow::UNSIGNED_INT,
            glow::PixelUnpackData::Slice(None),
        );
        for filter in [glow::TEXTURE_MIN_FILTER, glow::TEXTURE_MAG_FILTER] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, filter, glow::NEAREST as i32);
        }
        gl.bind_texture(glow::TEXTURE_2D, None);
        gl.active_texture(glow::TEXTURE0);
        gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(target));
        gl.framebuffer_texture_2d(
            glow::DRAW_FRAMEBUFFER,
            glow::DEPTH_ATTACHMENT,
            glow::TEXTURE_2D,
            Some(depth),
            0,
        );
        gl.draw_buffer(glow::NONE);
        let complete =
            gl.check_framebuffer_status(glow::DRAW_FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
        if complete {
            gl.disable(glow::SCISSOR_TEST);
            gl.viewport(0, 0, SIDE, SIDE);
            gl.clear(glow::DEPTH_BUFFER_BIT);
            gl.draw_arrays(glow::TRIANGLES, 0, count);
            if scissor {
                gl.enable(glow::SCISSOR_TEST);
            }
        }
        gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, previous);
        gl.delete_framebuffer(target);
        if !complete {
            gl.delete_texture(depth);
            return Err("Incomplete spacecraft shadow buffer".into());
        }
        Ok(depth)
    }
}
