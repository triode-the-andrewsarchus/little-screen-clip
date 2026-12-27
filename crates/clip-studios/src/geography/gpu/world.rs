pub(super) mod giants;
mod sunlight;
use super::super::{
    sky as assets,
    solar::{
        Id, SUN,
        world::{Backdrop, Frame, atmosphere, effect_radius},
    },
};
use egui_glow::glow::{self, HasContext};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

pub(super) const FULL_REGION: [f32; 4] = [1.0, 1.0, 0.0, 0.0];

pub(super) fn ray_region(canvas: egui::Rect, visible: egui::Rect) -> [f32; 4] {
    let center = visible.center() - canvas.center();
    [
        visible.width() / canvas.width(),
        visible.height() / canvas.height(),
        2.0 * center.x / canvas.width(),
        -2.0 * center.y / canvas.height(),
    ]
}

type TextureKey = (Id, [i32; 2], bool);
type CachedTexture = (glow::Texture, Weak<[u8]>);

#[derive(Default)]
pub(super) struct Renderer {
    program: Option<(glow::Program, glow::VertexArray)>,
    textures: HashMap<TextureKey, CachedTexture>,
}

impl Renderer {
    pub(super) unsafe fn draw(
        &mut self,
        gl: &glow::Context,
        info: &egui::PaintCallbackInfo,
        world: &Frame,
        region: [f32; 4],
    ) -> Result<bool, String> {
        // SAFETY: the callback has verified the owning context before entering.
        unsafe {
            let program = self.bind_program(
                gl,
                info,
                world.pose.axes.map(|axis| axis.map(|v| v as f32)),
                world.pose.half_fov(),
            )?;
            let clouds = world.id == 299 && !world.venus_radar;
            let texture = self.texture(gl, world.id, world.texture.as_ref().filter(|_| !clouds))?;
            let uniform = |name| gl.get_uniform_location(program, name);
            gl.uniform_4_f32_slice(uniform("u_ray_region").as_ref(), &region);
            gl.uniform_matrix_3_f32_slice(
                uniform("u_surface").as_ref(),
                false,
                world
                    .surface
                    .0
                    .map(|axis| axis.map(|v| v as f32))
                    .as_flattened(),
            );
            sunlight::bind(gl, program, world);
            gl.uniform_4_f32_slice(uniform("u_map").as_ref(), &world.map);
            gl.uniform_1_i32(uniform("u_unlit").as_ref(), i32::from(!world.lighting));
            gl.uniform_1_i32(uniform("u_background_only").as_ref(), 0);
            gl.uniform_1_i32(uniform("u_emissive").as_ref(), i32::from(world.id == SUN));
            gl.uniform_2_f32(
                uniform("u_solar_clock").as_ref(),
                world.day as f32,
                world.animation_seconds,
            );
            gl.uniform_1_i32(
                uniform("u_giant").as_ref(),
                if world.gas { world.id } else { 0 },
            );
            if world.gas {
                giants::bind(gl, program, world.day);
            }
            gl.uniform_3_f32_slice(uniform("u_sun_direction").as_ref(), &world.sun);
            gl.uniform_3_f32_slice(uniform("u_eye").as_ref(), &world.pose.eye.map(|v| v as f32));
            gl.uniform_3_f32_slice(uniform("u_color").as_ref(), &world.color);
            gl.uniform_4_f32_slice(uniform("u_material").as_ref(), &world.material);
            gl.uniform_1_f32(
                uniform("u_timeline_light").as_ref(),
                world.directional_light,
            );
            gl.uniform_1_i32(
                uniform("u_has_albedo").as_ref(),
                i32::from(texture.is_some()),
            );
            super::sky::bind(gl, program, "u_albedo", 0, texture);
            gl.uniform_1_i32(uniform("u_venus").as_ref(), i32::from(clouds));
            let air = atmosphere(world.id).filter(|_| !world.venus_radar);
            gl.uniform_1_i32(
                uniform("u_mola").as_ref(),
                i32::from(world.relief.is_some()),
            );
            if let Some(r) = &world.relief {
                gl.uniform_2_f32_slice(
                    uniform("u_shape_m").as_ref(),
                    &r.shape_m.unwrap_or_default(),
                );
                let base = self.cached(gl, (world.id, r.global.size, true), &r.global.pixels)?;
                super::sky::bind(gl, program, "u_mola_base", 1, Some(base));
                let mut bounds = [0.; 4];
                if let Some(tile) = &r.detail {
                    let patch = self.cached(gl, (world.id, tile.size, true), &tile.pixels)?;
                    super::sky::bind(gl, program, "u_mola_tile", 2, Some(patch));
                    bounds = tile.bounds();
                }
                gl.uniform_4_f32_slice(uniform("u_window").as_ref(), &bounds);
                gl.uniform_3_f32(
                    uniform("u_relief").as_ref(),
                    r.scale,
                    f32::from(r.color),
                    f32::from(r.contours),
                );
            }
            gl.uniform_1_i32(uniform("u_auroras").as_ref(), i32::from(world.auroras));
            let radius = effect_radius(world.id);
            gl.uniform_1_i32(
                uniform("u_effect").as_ref(),
                if radius > 1. { world.id } else { 0 },
            );
            gl.uniform_1_f32(uniform("u_extent").as_ref(), radius);
            gl.uniform_1_i32(
                uniform("u_air_body").as_ref(),
                air.as_ref().map_or(0, |_| world.id),
            );
            if let Some(air) = air {
                gl.uniform_2_f32(uniform("u_air_km").as_ref(), air.radius_km, air.depth_km);
            }
            gl.uniform_1_i32(uniform("u_band_count").as_ref(), world.bands.len() as i32);
            if !world.bands.is_empty() {
                gl.uniform_4_f32_slice(uniform("u_bands[0]").as_ref(), world.bands.as_flattened());
                // Epsilon apsidal precession (retrograde pole convention),
                // Adams arc motion and Q1R near the 3:1 spin/orbit resonance.
                // The starting longitudes are illustrative. Reduce in f64.
                let degrees_per_day = match world.id {
                    799 => -1.3625,
                    899 => 820.1118,
                    2_050_000 => 360. * 24. / (3. * 17.68),
                    _ => 0.,
                };
                let phase = (degrees_per_day * world.day).rem_euclid(360.).to_radians();
                gl.uniform_1_f32(uniform("u_arc_phase").as_ref(), phase as f32);
            }
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_vertex_array(None);
            Ok(false)
        }
    }

    pub(super) unsafe fn backdrop(
        &mut self,
        gl: &glow::Context,
        info: &egui::PaintCallbackInfo,
        view: &Backdrop,
        stars: Option<glow::Texture>,
        band: Option<glow::Texture>,
    ) -> Result<(), String> {
        // SAFETY: the callback verified the owning GL context.
        unsafe {
            let program = self.bind_program(gl, info, view.axes, view.fov)?;
            let loc = |name| gl.get_uniform_location(program, name);
            gl.uniform_4_f32_slice(loc("u_ray_region").as_ref(), &FULL_REGION);
            gl.uniform_1_i32(loc("u_background_only").as_ref(), 1);
            gl.uniform_3_f32_slice(loc("u_solar_eye").as_ref(), &view.solar_eye);
            gl.uniform_4_f32_slice(loc("u_dust_chart").as_ref(), &view.dust_chart);
            gl.uniform_1_i32(loc("u_has_stars").as_ref(), i32::from(stars.is_some()));
            gl.uniform_3_f32_slice(loc("u_sun_direction").as_ref(), &view.sun.0);
            gl.uniform_1_f32(loc("u_sun_radius").as_ref(), view.sun.1);
            gl.uniform_1_i32(
                loc("u_tinted_star").as_ref(),
                i32::from(view.star_tint.is_some()),
            );
            gl.uniform_3_f32_slice(
                loc("u_star_tint").as_ref(),
                &view.star_tint.unwrap_or([1.0; 3]),
            );
            gl.uniform_4_f32_slice(loc("u_surface_star").as_ref(), &view.surface);
            gl.uniform_1_f32(loc("u_star_spin").as_ref(), view.spin);
            gl.uniform_1_i32(loc("u_binary").as_ref(), i32::from(view.binary.is_some()));
            gl.uniform_1_i32(loc("u_vega").as_ref(), i32::from(view.vega));
            if view.vega
                && let Some((target, offset)) = view.star_target
            {
                let [x, y, z] = offset.map(|v| v * target[3] * assets::cosmos::AU_PER_PC as f32);
                gl.uniform_3_f32(
                    loc("u_vega_au").as_ref(),
                    x,
                    0.917482 * y + 0.397777 * z,
                    -0.397777 * y + 0.917482 * z,
                );
            }
            if let Some(scene) = view.binary {
                let mut donor = [0.; 4];
                if scene.focus.pair.name == "Algol" {
                    let [a, b] = scene.focus.pair.positions(view.day);
                    let [x, y, z] = std::array::from_fn(|i| {
                        (a[i] - b[i])
                            / (scene.focus.pair.components[1].radius * assets::stellar::SOLAR_AU)
                    });
                    donor = [
                        x,
                        0.917482 * y + 0.397777 * z,
                        -0.397777 * y + 0.917482 * z,
                        (2 - scene.near()) as f32,
                    ];
                }
                gl.uniform_4_f32_slice(loc("u_donor").as_ref(), &donor);
                let mut disks = [[0.; 4]; 2];
                let mut colors = [[0.; 4]; 2];
                let mut surfaces = [[0.; 4]; 2];
                let front = scene.near();
                for (j, i) in [front, 1 - front].into_iter().enumerate() {
                    let c = scene.focus.pair.components[i];
                    let [x, y, z] = scene.direction(i);
                    let [r, g, b] = assets::catalog::display_color(Some(c.bv));
                    disks[j] = [x, y, z, scene.angular[i]];
                    colors[j] = [r, g, b, assets::profiles::rotation(c.hip, view.day)];
                    surfaces[j] =
                        assets::profiles::surface(c.hip, c.radius, c.temperature, view.day);
                }
                gl.uniform_4_f32_slice(loc("u_pair_disk[0]").as_ref(), disks.as_flattened());
                gl.uniform_4_f32_slice(loc("u_pair_color[0]").as_ref(), colors.as_flattened());
                gl.uniform_4_f32_slice(loc("u_pair_surface[0]").as_ref(), surfaces.as_flattened());
            }
            gl.uniform_2_f32_slice(loc("u_solar_clock").as_ref(), &view.clock);
            gl.uniform_1_f32(loc("u_timeline_light").as_ref(), view.directional_light);
            gl.uniform_1_f32(loc("u_star_trail").as_ref(), view.star_trail);
            gl.uniform_1_f32(
                loc("u_sky_brightness").as_ref(),
                view.brightness * view.sky_opacity(),
            );
            gl.uniform_1_f32(loc("u_sky_gain").as_ref(), view.sky_gain);
            gl.uniform_1_i32(loc("u_has_band").as_ref(), i32::from(band.is_some()));
            super::sky::bind(gl, program, "u_band", 1, band);
            super::sky::bind(gl, program, "u_stars", 0, stars);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_vertex_array(None);
        }
        Ok(())
    }

    unsafe fn bind_program(
        &mut self,
        gl: &glow::Context,
        info: &egui::PaintCallbackInfo,
        axes: [[f32; 3]; 3],
        fov: [f32; 2],
    ) -> Result<glow::Program, String> {
        // SAFETY: shader objects are created and bound only on their owning context.
        unsafe {
            let (program, vao) = match self.program {
                Some(program) => program,
                None => {
                    let vao = gl.create_vertex_array()?;
                    let program = match super::program(
                        gl,
                        include_str!("../sky.vert"),
                        &super::with_celestial(include_str!("../world.frag")),
                    ) {
                        Ok(program) => program,
                        Err(error) => {
                            gl.delete_vertex_array(vao);
                            return Err(error);
                        }
                    };
                    self.program = Some((program, vao));
                    (program, vao)
                }
            };
            super::configure_viewport(gl, info);
            gl.use_program(Some(program));
            gl.bind_vertex_array(Some(vao));
            let loc = |name| gl.get_uniform_location(program, name);
            gl.uniform_matrix_3_f32_slice(loc("u_axes").as_ref(), false, axes.as_flattened());
            gl.uniform_2_f32_slice(loc("u_fov").as_ref(), &fov);
            Ok(program)
        }
    }

    pub(super) unsafe fn texture(
        &mut self,
        gl: &glow::Context,
        id: Id,
        image: Option<&assets::Texture>,
    ) -> Result<Option<glow::Texture>, String> {
        let Some(image) = image else { return Ok(None) };
        // SAFETY: the active context is owned by the callback.
        unsafe { self.cached(gl, (id, image.size, false), &image.pixels) }.map(Some)
    }

    unsafe fn cached(
        &mut self,
        gl: &glow::Context,
        key: TextureKey,
        pixels: &Arc<[u8]>,
    ) -> Result<glow::Texture, String> {
        let source = Arc::downgrade(pixels);
        if let Some((texture, saved)) = self.textures.get(&key)
            && source.ptr_eq(saved)
        {
            return Ok(*texture);
        }
        // SAFETY: texture objects are owned by the verified current context.
        unsafe {
            self.textures.retain(|existing, (texture, saved)| {
                let keep = *existing != key && saved.strong_count() != 0;
                if !keep {
                    gl.delete_texture(*texture)
                };
                keep
            });
            let texture = super::sky::upload_pixels(gl, key.1, pixels, key.2)?;
            self.textures.insert(key, (texture, source));
            Ok(texture)
        }
    }

    pub(super) unsafe fn destroy(&mut self, gl: &glow::Context) {
        // SAFETY: caller has kept the owning OpenGL context current.
        unsafe {
            if let Some((program, vao)) = self.program.take() {
                gl.delete_program(program);
                gl.delete_vertex_array(vao);
            }
            for (_, (texture, _)) in self.textures.drain() {
                gl.delete_texture(texture);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cropped_globe_keeps_original_projection_at_the_screen_corner() {
        let full = egui::Rect::from_min_max(egui::pos2(-40.0, -20.0), egui::pos2(60.0, 80.0));
        let crop = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(60.0, 80.0));
        let [sx, sy, dx, dy] = ray_region(full, crop);
        assert!((dx - sx + 0.2).abs() < 1e-6);
        assert!((dy + sy - 0.6).abs() < 1e-6);
        assert!((dx + sx - 1.0).abs() < 1e-6);
        assert!((dy - sy + 1.0).abs() < 1e-6);
    }
}
