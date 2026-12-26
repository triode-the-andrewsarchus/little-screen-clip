//! Instanced galaxy volumes and a Sun-centered interstellar extinction grid.
mod magellanic;
use super::sky::{
    cosmos::{GALACTIC, Galaxy},
    deep_sky::{Catalog, Object},
};
use crate::file_manager::{geography::solar::world::Backdrop, gl_mesh::Mesh};
use eframe::glow::{self, HasContext};

pub(in super::super) struct Cosmos {
    mesh: Mesh,
    disk: Option<glow::Texture>,
    dust: Option<glow::Texture>,
    pub(super) medium: Option<glow::Texture>,
    pub(in super::super) neighbors: Option<glow::Texture>,
    galaxies: Vec<[f32; 12]>,
    web_count: i32,
    group_count: i32,
    tracer_count: i32,
    cluster_count: i32,
    orbit_offset: i32,
}

impl Cosmos {
    pub(super) unsafe fn upload(gl: &glow::Context, catalog: &Catalog) -> Result<Self, String> {
        let mut galaxies: Vec<_> = catalog.objects.iter().filter_map(|o| instance(o)).collect();
        let halos: Vec<_> = galaxies
            .iter()
            .copied()
            .filter(|r| matches!(r[6], 0. | 5.))
            .map(|mut r| {
                let milky_way = r[6] == 0.;
                r[3] = if milky_way { 85_000. } else { 120_000. };
                r[6] = if milky_way { 21. } else { 22. };
                r
            })
            .collect();
        galaxies.extend(halos);
        magellanic::append(&mut galaxies);
        if catalog.volume.disk.is_none() {
            galaxies.clear();
        }
        galaxies.extend(catalog.objects.iter().filter_map(|o| gas_instance(o)));
        // SAFETY: the callback owns the context and the tightly packed 256³ volume.
        unsafe {
            let shared = include_str!("cosmos/disk.glsl");
            let mesh = Mesh::new(
                gl,
                &include_str!("cosmos.vert").replace("#include <disk>", shared),
                &include_str!("cosmos.frag")
                    .replace("#include <disk>", shared)
                    .replace("#include <spiral>", include_str!("cosmos/spiral.glsl")),
            )?;
            let local = super::super::float_bytes(galaxies.as_flattened());
            let web = super::super::float_bytes(catalog.volume.web.as_flattened());
            let tracers = super::super::float_bytes(&catalog.volume.tracers);
            let paths = super::super::float_bytes(&catalog.volume.globular);
            let tracer_offset = (local.len() + web.len()) as i32;
            let orbit_offset = tracer_offset + tracers.len() as i32;
            gl.buffer_data_size(
                glow::ARRAY_BUFFER,
                orbit_offset + paths.len() as i32,
                glow::STATIC_DRAW,
            );
            gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, 0, local);
            if !tracers.is_empty() {
                gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, tracer_offset, tracers);
                gl.vertex_attrib_pointer_f32(4, 4, glow::FLOAT, false, 16, tracer_offset);
                gl.vertex_attrib_divisor(4, 1);
            }
            if !paths.is_empty() {
                gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, orbit_offset, paths);
                gl.vertex_attrib_divisor(5, 1);
                gl.vertex_attrib_divisor(6, 1);
            }
            if !web.is_empty() {
                gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, local.len() as i32, web);
                gl.vertex_attrib_pointer_f32(3, 4, glow::FLOAT, false, 16, local.len() as i32);
                gl.vertex_attrib_divisor(3, 1);
            }
            for index in 0..3 {
                gl.enable_vertex_attrib_array(index);
                gl.vertex_attrib_pointer_f32(index, 4, glow::FLOAT, false, 48, 16 * index as i32);
                gl.vertex_attrib_divisor(index, 1);
            }
            let upload = |t| super::upload(gl, t);
            let disk = match catalog.volume.disk.as_ref().map(upload).transpose() {
                Ok(t) => t,
                Err(error) => {
                    mesh.destroy(gl);
                    return Err(error);
                }
            };
            let neighbors = match catalog.volume.neighbors.as_ref().map(upload).transpose() {
                Ok(t) => t,
                Err(error) => {
                    if let Some(t) = disk {
                        gl.delete_texture(t);
                    }
                    mesh.destroy(gl);
                    return Err(error);
                }
            };
            let upload_volume = |side, pixels: &Vec<u8>| {
                let texture = gl.create_texture().ok()?;
                gl.bind_texture(glow::TEXTURE_3D, Some(texture));
                for param in [
                    glow::TEXTURE_WRAP_S,
                    glow::TEXTURE_WRAP_T,
                    glow::TEXTURE_WRAP_R,
                ] {
                    gl.tex_parameter_i32(glow::TEXTURE_3D, param, glow::CLAMP_TO_EDGE as i32);
                }
                gl.tex_parameter_i32(
                    glow::TEXTURE_3D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::LINEAR as i32,
                );
                gl.tex_image_3d(
                    glow::TEXTURE_3D,
                    0,
                    glow::R8 as i32,
                    side,
                    side,
                    side,
                    0,
                    glow::RED,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(pixels)),
                );
                gl.bind_texture(glow::TEXTURE_3D, None);
                Some(texture)
            };
            let dust = catalog
                .volume
                .dust
                .as_ref()
                .and_then(|p| upload_volume(256, p));
            let medium = catalog
                .volume
                .medium
                .as_ref()
                .and_then(|p| upload_volume(320, p));
            Ok(Self {
                mesh,
                disk,
                medium,
                dust,
                neighbors,
                galaxies,
                tracer_count: (tracers.len() / 16) as i32,
                cluster_count: (paths.len() / (12 * super::sky::cosmos::ORBIT_FRAMES)) as i32,
                orbit_offset,
                web_count: catalog.volume.web.len() as i32,
                group_count: catalog.volume.web.partition_point(|v| v[3] >= 0.) as i32,
            })
        }
    }

    pub(super) unsafe fn paint(
        &self,
        gl: &glow::Context,
        view: &Backdrop,
        info: &egui::PaintCallbackInfo,
    ) {
        let distance = view.distance_pc();
        let viewport = info.viewport_in_pixels();
        // SAFETY: resources belong to the active renderer.
        unsafe {
            let program = self.mesh.program;
            gl.use_program(Some(program));
            gl.bind_vertex_array(Some(self.mesh.vao));
            let loc = |name| gl.get_uniform_location(program, name);
            gl.uniform_matrix_3_f32_slice(
                loc("u_axes").as_ref(),
                false,
                view.inertial_axes().as_flattened(),
            );
            gl.uniform_matrix_3_f32_slice(
                loc("u_galactic").as_ref(),
                false,
                GALACTIC.as_flattened(),
            );
            gl.uniform_2_f32_slice(loc("u_fov").as_ref(), &view.fov);
            gl.uniform_2_f32(
                loc("u_viewport").as_ref(),
                viewport.width_px as f32,
                viewport.height_px as f32,
            );
            gl.uniform_3_f32_slice(loc("u_eye").as_ref(), &view.star_eye.unwrap_or_default());
            gl.uniform_1_f32(loc("u_animation").as_ref(), view.clock[1]);
            gl.uniform_1_f32(loc("u_rotation").as_ref(), view.epoch.pattern);
            gl.uniform_1_f32(loc("u_myr").as_ref(), view.epoch.myr);
            gl.uniform_3_f32_slice(loc("u_m31_shift").as_ref(), &view.epoch.m31_shift);
            super::bind(gl, program, "u_density", 0, self.disk);
            super::bind(gl, program, "u_neighbors", 2, self.neighbors);
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_3D, self.medium);
            gl.uniform_1_i32(loc("u_dust").as_ref(), 1);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_COLOR);
            let mode = loc("u_mode");
            if distance > 15. && !self.galaxies.is_empty() {
                gl.uniform_1_i32(mode.as_ref(), 0);
                gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, self.galaxies.len() as i32);
            }
            for i in 0..3 {
                gl.disable_vertex_attrib_array(i);
            }
            if distance > 600. && self.neighbors.is_some() {
                self.nearby_stars(gl, view);
            }
            if self.disk.is_some() && (250.0..1_600_000.).contains(&distance) {
                self.structure(gl, view);
            }
            if distance > 1_000_000. && self.web_count > 0 {
                gl.enable_vertex_attrib_array(3);
                gl.uniform_1_i32(mode.as_ref(), 4);
                gl.draw_arrays_instanced(
                    glow::TRIANGLE_STRIP,
                    0,
                    4,
                    if distance < 55e6 {
                        self.group_count
                    } else {
                        self.web_count
                    },
                );
                gl.disable_vertex_attrib_array(3);
            }
            if distance < 4200. && self.dust.is_some() {
                gl.bind_texture(glow::TEXTURE_3D, self.dust);
                gl.uniform_1_i32(mode.as_ref(), 1);
                gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            }
            for i in 0..3 {
                gl.enable_vertex_attrib_array(i);
            }
            gl.bind_texture(glow::TEXTURE_3D, None);
            gl.active_texture(glow::TEXTURE0);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
        }
    }

    unsafe fn structure(&self, gl: &glow::Context, view: &Backdrop) {
        // SAFETY: the bounded catalog guarantees two complete, adjacent snapshots
        // at both endpoints. Only the offsets change while scrubbing.
        unsafe {
            let mode = gl.get_uniform_location(self.mesh.program, "u_mode");
            if view.distance_pc() < 180_000. {
                gl.uniform_1_i32(mode.as_ref(), 2);
                gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, 185_000);
            }
            if view.distance_pc() < 800. {
                return;
            }
            if self.tracer_count > 0 {
                gl.uniform_1_i32(mode.as_ref(), 5);
                gl.enable_vertex_attrib_array(4);
                gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, self.tracer_count);
                gl.disable_vertex_attrib_array(4);
            }
            if self.cluster_count > 0 && view.distance_pc() < 350_000. {
                let t = (1500. + view.epoch.myr * 0.5).clamp(0., 3000.);
                let index = (t as i32).min(2999);
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.mesh.buffer));
                for i in 0..2 {
                    let offset = self.orbit_offset + (index + i) * self.cluster_count * 12;
                    gl.vertex_attrib_pointer_f32(5 + i as u32, 3, glow::FLOAT, false, 12, offset);
                    gl.enable_vertex_attrib_array(5 + i as u32);
                }
                gl.bind_buffer(glow::ARRAY_BUFFER, None);
                gl.uniform_1_i32(mode.as_ref(), 6);
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.mesh.program, "u_step")
                        .as_ref(),
                    t - index as f32,
                );
                gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, self.cluster_count);
                gl.disable_vertex_attrib_array(5);
                gl.disable_vertex_attrib_array(6);
            }
        }
    }

    unsafe fn nearby_stars(&self, gl: &glow::Context, view: &Backdrop) {
        let eye = view.star_eye.unwrap_or_default();
        // Constant attributes broadcast one host to every sprite. Distant
        // galaxies need only the integrated light from the volume pass.
        unsafe {
            gl.uniform_1_i32(
                gl.get_uniform_location(self.mesh.program, "u_mode")
                    .as_ref(),
                3,
            );
            for row in &self.galaxies {
                if row[6] == 0. || (20.0..30.).contains(&row[6]) {
                    continue;
                }
                let shift = if row[7] < 0. {
                    view.epoch.m31_shift
                } else {
                    [0.; 3]
                };
                let [x, y, z]: [f32; 3] = std::array::from_fn(|i| row[i] + shift[i] - eye[i]);
                if x * x + y * y + z * z > (row[3] * 6.).powi(2) {
                    continue;
                }
                for (index, v) in row.as_chunks::<4>().0.iter().enumerate() {
                    gl.vertex_attrib_4_f32_slice(index as u32, v);
                }
                gl.draw_arrays_instanced(
                    glow::TRIANGLE_STRIP,
                    0,
                    4,
                    if row[6] >= 5. && row[6] <= 10. {
                        130_000
                    } else {
                        32_000
                    },
                );
            }
        }
    }

    pub(super) unsafe fn destroy(self, gl: &glow::Context) {
        // SAFETY: called on replacement or shutdown with the owning context current.
        unsafe {
            for texture in [self.disk, self.neighbors, self.dust, self.medium]
                .into_iter()
                .flatten()
            {
                gl.delete_texture(texture);
            }
            self.mesh.destroy(gl);
        }
    }
}

// IDs 5–10 follow the face-on atlas order in sky/cosmos/disks.rs.
fn morphology(name: &str, kind: &str, stream: bool) -> f32 {
    match name {
        "Sagittarius dSph" => 4.,
        "Andromeda Galaxy" => 5.,
        "Triangulum Galaxy" => 6.,
        "Large Magellanic Cloud" => 7.,
        "Small Magellanic Cloud" => 8.,
        "Leo A" => 9.,
        "NGC 300" => 10.,
        "M32" => 11.,
        "NGC 205" => 12.,
        "Sextans A" => 13.,
        "NGC 55" | "NGC 3109" => 14.,
        "IC 10" => 15.,
        _ if stream => 16.,
        _ if kind.contains("Irr") && kind.contains("Sph") => 17.,
        _ if kind.contains("Irr") => 2.,
        _ if kind.starts_with("dE") => 18.,
        _ => 3.,
    }
}

fn gas_instance(o: &Object) -> Option<[f32; 12]> {
    let [x, y, z] = o.direction().map(|v| v * o.pc);
    let r = o.radius?;
    if let Some(k) = o.plasma {
        return Some([
            x,
            y,
            z,
            r,
            0.,
            0.,
            25. + k as f32,
            r / 1000.,
            0.,
            0.,
            0.,
            0.,
        ]);
    }
    let cube = o.medium.as_ref()?;
    let [a, b, c] = cube.offset.map(f32::from);
    let [w, h, d] = cube.size.map(f32::from);
    let half = 0.5 * w.hypot(h).hypot(d);
    let kind = if o.pc == 0. { 24. } else { 23. };
    Some([x, y, z, half * cube.scale, a, b, kind, c, w, h, d, half])
}

fn survey_morphology(kind: &str) -> f32 {
    match kind {
        "Flocculent spiral" => 30.,
        "Multi-armed spiral" => 31.,
        "Grand-design spiral" => 32.,
        "Lenticular" => 33.,
        "Spiral" => 34.,
        _ => 35.,
    }
}

fn light_profile(g: &Galaxy, magnitude: Option<f32>, kind: f32) -> [f32; 4] {
    let ratio = g
        .axis_ratio
        .unwrap_or_else(|| g.inclination.to_radians().cos())
        .clamp(0.10, 1.);
    // S⁴G disks use the measured bar family and relative half-light
    // radius. Dwarf profiles use surface brightness and gas fraction.
    if let Some(bar) = g.bar.filter(|_| (30.0..35.).contains(&kind)) {
        return [
            0.9,
            bar,
            g.half_light.unwrap_or(g.radius * 0.3) / g.radius,
            ratio,
        ];
    }
    let mean = g
        .mean_v
        .or_else(|| {
            Some(
                magnitude?
                    + 21.572
                    + 2.5 * (2. * std::f32::consts::PI * g.half_light?.powi(2) * ratio).log10(),
            )
        })
        .unwrap_or(23.);
    // Compress the range of surface brightness so faint satellites remain inspectable.
    let light = 10_f32.powf((22. - mean) * 0.105).clamp(0.14, 1.65);
    let concentration = (mean - g.central_v.unwrap_or(mean - 1.1)).clamp(0., 6.);
    let gas = match (g.hi_mass, g.stellar_mass) {
        (Some(h), Some(stars)) if h + stars > 0. => (h / (h + stars)).clamp(0., 1.),
        _ => 0.22,
    };
    [light, concentration, gas, ratio]
}

fn instance(o: &Object) -> Option<[f32; 12]> {
    let g = o.galaxy.as_ref()?;
    let name = o.names.first()?;
    let kind = if g.primary {
        0.
    } else if g.bar.is_some() {
        survey_morphology(&g.morph)
    } else {
        morphology(name, &g.morph, g.stream)
    };
    let [x, y, z] = o.direction().map(|v| v * o.pc);
    // Stable across catalog order, installed cluster packs and rebuilds.
    let hash = name.bytes().fold(2166136261u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(16777619)
    });
    let phase = 1. + (hash % 1_000_000) as f32 * 0.001;
    let seed = if o.in_m31_group() { -phase } else { phase };
    let [light, structure, scale, ratio] = light_profile(g, o.mag, kind);
    let tilt = if (4.0..=10.).contains(&kind) || (30.0..35.).contains(&kind) {
        g.inclination.to_radians()
    } else {
        0.
    };
    Some([
        x,
        y,
        z,
        g.radius,
        g.pa.to_radians(),
        tilt,
        kind,
        seed,
        light,
        structure,
        scale,
        ratio,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profiles_are_identity_stable_and_respond_to_photometry() {
        let mut o:Object=serde_json::from_str(r#"{"names":["Leo A"],"kind":"Galaxy","ra":149.86,"dec":30.75,"pc":798000,"span":0.28,"galaxy":{"radius":1996,"pa":114,"inclination":53,"morph":"dIrr","primary":false,"mean_v":24.4,"axis_ratio":0.6}}"#).unwrap();
        let leo = instance(&o).unwrap();
        assert_eq!(leo[6], 9.);
        assert_eq!(leo[11], 0.6);
        o.galaxy.as_mut().unwrap().mean_v = Some(27.);
        let dim = instance(&o).unwrap();
        assert!(dim[8] < leo[8]);
        assert_eq!(leo[7], dim[7]);
        o.names[0] = "Large Magellanic Cloud".into();
        assert_eq!(instance(&o).unwrap()[6], 7.);
        o.names[0] = "Leo T".into();
        assert_ne!(instance(&o).unwrap()[7], leo[7]);
    }
}
