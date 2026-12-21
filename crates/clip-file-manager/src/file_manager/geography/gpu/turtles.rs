//! Lazily compile the stack and the illustrated poem on their first appearance.
use super::{
    configure_viewport, schedule_paint, sky, snapshot::Snapshot, spacecraft, with_map_gl_cleanup,
    world,
};
use crate::file_manager::gl_mesh::Mesh;
use eframe::glow::{self, HasContext};

#[derive(Default)]
pub(super) struct Renderer {
    mesh: Option<Mesh>,
    epilogue: Option<Mesh>,
    web: Snapshot,
}

pub(in crate::file_manager::geography) struct DescentFrame {
    pub depth: f32,
    pub seconds: f32,
    pub light: f32,
    pub stanza: i32,
    pub voyager: Option<std::sync::Arc<super::super::solar::spacecraft::Model>>,
    pub jupiter: Option<super::super::sky::Texture>,
}

pub(in crate::file_manager::geography) fn paint_turtles(
    ui: &egui::Ui,
    rect: egui::Rect,
    frame: DescentFrame,
) -> Result<(), String> {
    schedule_paint(
        ui.painter_at(rect),
        rect,
        None,
        move |renderer, gl, info| {
            // SAFETY: schedule_paint verifies the owning GL context for this callback.
            unsafe {
                with_map_gl_cleanup(gl, || {
                    let clouds = renderer.world.texture(gl, 599, frame.jupiter.as_ref())?;
                    let captured =
                        renderer
                            .turtles
                            .draw(gl, info, &frame, &renderer.sky, clouds)?;
                    if frame.stanza == 3
                        && let Some(model) = &frame.voyager
                    {
                        let t = frame.seconds * 0.123;
                        let short = info.viewport.size().min_elem();
                        let view = spacecraft::View {
                            landed: false,
                            surface: None,
                            angles: [0.7 + 0.52 * t.sin(), 0.32 + 0.24 * t.cos()],
                            zoom: 1.53,
                            pan: egui::vec2(-0.052 + 0.055 * t.cos(), 0.174 + 0.028 * t.sin())
                                * short,
                        };
                        renderer
                            .spacecraft
                            .draw(gl, info, model, view, Some(frame.light))?;
                    }
                    Ok(captured)
                })
            }
        },
    )
}

impl Renderer {
    unsafe fn draw(
        &mut self,
        gl: &glow::Context,
        info: &egui::PaintCallbackInfo,
        frame: &DescentFrame,
        sky: &sky::SkyRenderer,
        clouds: Option<glow::Texture>,
    ) -> Result<bool, String> {
        // SAFETY: all objects live on this callback's current context.
        unsafe {
            configure_viewport(gl, info);
            let illustrated = (1..=6).contains(&frame.stanza);
            let slot = if illustrated {
                &mut self.epilogue
            } else {
                &mut self.mesh
            };
            if slot.is_none() {
                let source = if illustrated {
                    include_str!("../epilogue.frag")
                } else {
                    include_str!("../turtles.frag")
                };
                let source = super::with_celestial(source)
                    .replace("#include <disk>", include_str!("sky/cosmos/disk.glsl"))
                    .replace("#include <spiral>", include_str!("sky/cosmos/spiral.glsl"))
                    .replace("#include <stardust>", include_str!("../stardust.glsl"));
                *slot = Some(Mesh::new(gl, include_str!("../sky.vert"), &source)?);
            }
            if frame.depth == 0. {
                self.web.capture(gl, info)?;
                // capture leaves the copy bound. Filter the receding web once,
                // without rendering the entire survey again on every step.
                gl.generate_mipmap(glow::TEXTURE_2D);
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::LINEAR_MIPMAP_LINEAR as i32,
                );
                return Ok(true);
            }
            let Some(mesh) = slot.as_ref() else {
                return Ok(false);
            };
            gl.use_program(Some(mesh.program));
            gl.bind_vertex_array(Some(mesh.vao));
            let loc = |n| gl.get_uniform_location(mesh.program, n);
            sky::bind(gl, mesh.program, "u_band", 3, sky.milky_way);
            gl.uniform_1_i32(
                loc("u_has_band").as_ref(),
                i32::from(sky.milky_way.is_some()),
            );
            if illustrated {
                sky::bind(gl, mesh.program, "background", 0, self.web.texture());
                let atlas = sky.cosmos.as_ref().and_then(|c| c.neighbors);
                sky::bind(gl, mesh.program, "u_neighbors", 1, atlas);
                sky::bind(gl, mesh.program, "marble", 4, sky.blue_marble);
                gl.uniform_1_i32(
                    loc("has_marble").as_ref(),
                    i32::from(sky.blue_marble.is_some()),
                );
                sky::bind(gl, mesh.program, "jupiter", 2, clouds);
                gl.uniform_1_i32(loc("has_atlas").as_ref(), i32::from(atlas.is_some()));
                gl.uniform_1_i32(loc("mapped").as_ref(), i32::from(clouds.is_some()));
                gl.uniform_1_i32(
                    loc("has_model").as_ref(),
                    i32::from(frame.voyager.is_some()),
                );
                if frame.stanza == 5 {
                    world::giants::bind(gl, mesh.program, 8771. + f64::from(frame.seconds) * 0.42);
                }
            } else {
                sky::bind(gl, mesh.program, "web", 0, self.web.texture());
            }
            let v = info.viewport_in_pixels();
            gl.uniform_2_f32(
                loc("viewport").as_ref(),
                v.width_px as f32,
                v.height_px as f32,
            );
            gl.uniform_1_f32(loc("depth").as_ref(), frame.depth);
            gl.uniform_1_f32(loc("seconds").as_ref(), frame.seconds);
            gl.uniform_1_f32(loc("light").as_ref(), frame.light);
            gl.uniform_1_i32(loc("stanza").as_ref(), frame.stanza);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
        Ok(false)
    }

    pub(super) unsafe fn destroy(&mut self, gl: &glow::Context) {
        // SAFETY: called during teardown on the owning context.
        unsafe {
            for mesh in [self.mesh.take(), self.epilogue.take()]
                .into_iter()
                .flatten()
            {
                mesh.destroy(gl);
            }
            self.web.destroy(gl);
        }
    }
}
