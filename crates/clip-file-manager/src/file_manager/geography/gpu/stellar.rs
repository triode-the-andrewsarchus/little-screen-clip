//! A selected local system composites over the already rendered catalog.
//! Only a resolved black hole needs a GPU copy of the sky for lensing.
use super::super::solar::world::Backdrop;
use crate::file_manager::gl_mesh::Mesh;
use clip_geography::sky::stellar::{Kind, MAX_BODIES, SOLAR_AU, Scene};
use eframe::glow::{self, HasContext};

#[derive(Default)]
pub(super) struct Renderer {
    mesh: Option<Mesh>,
    sky: super::snapshot::Snapshot,
}

#[derive(Default)]
struct Uniforms {
    disks: [[f32; 4]; MAX_BODIES],
    model: [[f32; 4]; MAX_BODIES],
    companion: [[f32; 4]; MAX_BODIES],
    appearance: [[f32; 4]; MAX_BODIES],
    planet_axis: [[f32; 4]; MAX_BODIES],
    lens: bool,
}

impl Uniforms {
    // Keep the terrain seed and pole independent of depth sorting. As in the
    // catalog orbit, angles are relative to the tangent plane at the system.
    fn planet(&mut self, scene: &Scene, index: usize, slot: usize) -> f32 {
        let sys = &scene.focus.system;
        let b = &sys.bodies[index];
        let look = b.appearance.unwrap_or_else(|| {
            // An older offline pack only has size and temperature.
            if b.radius > 2.7 * SOLAR_AU / 109.2 {
                [6., 0.4, 0.6, 0.]
            } else {
                [0., 0.24, 0., 0.]
            }
        });
        self.appearance[slot] = look;
        let [_, _, _, _, inc, node, _] = b.orbit.unwrap_or_default();
        let (si, ci) = inc.to_radians().sin_cos();
        let (sn, cn) = node.to_radians().sin_cos();
        let [x, y, z] = sys.inertial([si * sn, -si * cn, ci]).map(|v| v as f32);
        let seed = b
            .name
            .bytes()
            .fold(0u32, |a, c| a.wrapping_mul(31).wrapping_add(c.into()));
        self.planet_axis[slot] = [x, y, z, (seed % 65521) as f32];
        // Illustrative free rotation. The synchronous case gets its local
        // meridian directly from the host direction in the shader.
        let days = if look[0] >= 4. { 0.47 } else { 1.12 };
        (scene.day / days + f64::from(seed) / 4294967296.).rem_euclid(1.) as f32
    }

    fn for_scene(scene: &Scene, pixel: f32) -> Self {
        let mut data = Self::default();
        let sys = &scene.focus.system;
        for (j, i) in scene.nearest().into_iter().enumerate() {
            let b = &sys.bodies[i];
            let [x, y, z] = scene.rays[i].map(|v| v / scene.range(i));
            let angular = scene.angular(i);
            data.lens |=
                angular > pixel && matches!(b.kind, Kind::BlackHole | Kind::Jet | Kind::Dark);
            data.disks[j] = [x, y, z, angular];
            let spin = match b.kind {
                Kind::Pulsar | Kind::Magnetar => scene.phase.unwrap_or(0.),
                Kind::Planet => data.planet(scene, i, j),
                _ if b.spin > 0. => b.spin_phase(scene.day),
                _ => (scene.day / b.orbit.map_or(25.1, |o| o[2].min(25.1))).rem_euclid(1.) as f32,
            };
            data.model[j] = [b.kind as u8 as f32, b.radius / SOLAR_AU, b.temp, spin];
            let other = if i == 0 && sys.bodies.len() > 1 { 1 } else { 0 };
            let companion = sys.position(other, scene.day);
            let point = sys.position(i, scene.day);
            for k in 0..3 {
                data.companion[j][k] = ((companion[k] - point[k]) / f64::from(b.radius)) as f32;
            }
            data.companion[j][3] = b.profile;
            if b.kind == Kind::Shell && 2000. + scene.day / 365.25 < b.profile as f64 - 0.0001 {
                data.disks[j][3] = -1.;
            }
        }
        data
    }
}

impl Renderer {
    pub(super) unsafe fn draw(
        &mut self,
        gl: &glow::Context,
        info: &egui::PaintCallbackInfo,
        frame: &Backdrop,
        scene: &Scene,
    ) -> Result<(), String> {
        let size = info.viewport.size();
        let pixel = 2. * frame.fov[1] / size.y.max(1.);
        let data = Uniforms::for_scene(scene, pixel);
        // SAFETY: the caller owns this current GL context for the complete draw.
        unsafe {
            super::configure_viewport(gl, info);
            if self.mesh.is_none() {
                self.mesh = Some(Mesh::new(
                    gl,
                    include_str!("../sky.vert"),
                    &super::with_celestial(include_str!("../stellar.frag")),
                )?);
            }
            if data.lens {
                self.sky.capture(gl, info)?;
            }
            let Some(mesh) = &self.mesh else {
                return Ok(());
            };
            gl.use_program(Some(mesh.program));
            gl.bind_vertex_array(Some(mesh.vao));
            let loc = |n| gl.get_uniform_location(mesh.program, n);
            super::sky::bind(gl, mesh.program, "background", 0, self.sky.texture());
            gl.uniform_1_i32(loc("lens").as_ref(), i32::from(data.lens));
            gl.uniform_matrix_3_f32_slice(
                loc("axes").as_ref(),
                false,
                frame.inertial_axes().as_flattened(),
            );
            gl.uniform_2_f32_slice(loc("fov").as_ref(), &frame.fov);
            gl.uniform_2_f32_slice(loc("clock_time").as_ref(), &frame.clock);
            gl.uniform_1_f32(loc("pixel").as_ref(), pixel);
            let sys = &scene.focus.system;
            gl.uniform_1_f32(loc("host_temp").as_ref(), sys.bodies[0].temp);
            let [i, n] = sys.pole.unwrap_or([48., 35.]).map(f64::to_radians);
            let pole = sys.inertial([i.sin() * n.cos(), i.sin() * n.sin(), -i.cos()]);
            gl.uniform_3_f32_slice(loc("pole").as_ref(), &pole.map(|v| v as f32));
            gl.uniform_1_i32(loc("count").as_ref(), scene.rays.len() as i32);
            for (name, values) in [
                ("disks[0]", data.disks),
                ("model[0]", data.model),
                ("companion[0]", data.companion),
                ("appearance[0]", data.appearance),
                ("planet_axis[0]", data.planet_axis),
            ] {
                gl.uniform_4_f32_slice(loc(name).as_ref(), values.as_flattened());
            }
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_vertex_array(None);
        }
        Ok(())
    }

    pub(super) unsafe fn destroy(&mut self, gl: &glow::Context) {
        // SAFETY: destruction runs on the owning context.
        unsafe {
            if let Some(mesh) = self.mesh.take() {
                mesh.destroy(gl);
            }
            self.sky.destroy(gl);
        }
    }
}
