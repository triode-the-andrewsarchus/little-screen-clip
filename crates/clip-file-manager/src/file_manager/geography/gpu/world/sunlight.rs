//! Sun and potential eclipse casters in J2000 ecliptic kilometers.
use super::Frame;
use crate::file_manager::geography::solar::{self, Body, SUN};
use eframe::glow::{self, HasContext};

const LIMIT: usize = 12;

fn blockers(target: &Body, day: f64, sun: [f64; 3]) -> Vec<[f32; 4]> {
    let Some(parent) = target.parent else {
        return vec![];
    };
    let host = if parent == SUN { target.id } else { parent };
    let offset = if host == target.id {
        [0.; 3]
    } else {
        target.at(day)
    };
    let d = sun.iter().map(|x| x * x).sum::<f64>().sqrt();
    let dir = sun.map(|x| x / d);
    let receiver = target.radius.unwrap_or(5.);
    let mut hits = Vec::new();
    for other in solar::body(host).into_iter().chain(solar::satellites(host)) {
        if other.id == target.id {
            continue;
        }
        let Some(radius) = other.radius else { continue };
        let pos = if other.id == host {
            [0.; 3]
        } else {
            other.at(day)
        };
        let delta = std::array::from_fn::<_, 3, _>(|i| pos[i] - offset[i]);
        let depth = delta.iter().zip(dir).map(|(x, y)| x * y).sum::<f64>();
        if depth <= 0. || depth >= d {
            continue;
        }
        let reach = 1.5 * receiver + radius + depth * 695700. / d;
        let miss = delta
            .iter()
            .zip(dir)
            .map(|(x, y)| (x - depth * y).powi(2))
            .sum::<f64>();
        if miss <= reach * reach {
            let [x, y, z] = delta.map(|x| x as f32);
            hits.push([x, y, z, radius as f32]);
        }
    }
    hits.sort_unstable_by(|a, b| b[3].total_cmp(&a[3]));
    hits.truncate(LIMIT);
    hits
}

pub(super) unsafe fn bind(gl: &glow::Context, program: glow::Program, frame: &Frame) {
    let loc = |name| unsafe { gl.get_uniform_location(program, name) };
    let axes = if frame.relief.is_some() {
        [1.; 3]
    } else {
        frame.ratios
    };
    // SAFETY: the owning renderer has bound its world shader.
    unsafe {
        gl.uniform_3_f32_slice(loc("u_shape").as_ref(), &axes.map(|v| v as f32));
        gl.uniform_1_i32(loc("u_world_id").as_ref(), frame.id);
        gl.uniform_1_f32(
            loc("u_radius_km").as_ref(),
            (frame.pose.radius_m / 1000.) as f32,
        );
        let pole = solar::magnetic::pole(frame.id)
            .filter(|_| frame.gas)
            .unwrap_or_default();
        gl.uniform_3_f32_slice(loc("u_pole").as_ref(), &pole.map(|v| v as f32));
        gl.uniform_1_i32(loc("u_casters").as_ref(), 0);
        let Some(target) = solar::body(frame.id).filter(|b| b.id != SUN && frame.lighting) else {
            return;
        };
        let sun = solar::position_au(target, frame.day).map(|v| -v * solar::AU_KM);
        let candidates = blockers(target, frame.day, sun);
        if candidates.is_empty() {
            return;
        }
        gl.uniform_3_f32_slice(loc("u_sun_km").as_ref(), &sun.map(|v| v as f32));
        gl.uniform_1_i32(loc("u_casters").as_ref(), candidates.len() as i32);
        gl.uniform_4_f32_slice(loc("u_occulter[0]").as_ref(), candidates.as_flattened());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn eclipse_pairs_work_in_both_directions() {
        let io = solar::body(501).unwrap();
        let jupiter = solar::body(599).unwrap();
        let sun = io.at(10.).map(|v| v * 1900.);
        assert!(
            blockers(jupiter, 10., sun)
                .iter()
                .any(|r| r[3] == io.radius.unwrap() as f32)
        );
        assert!(
            blockers(io, 10., sun.map(|x| -x))
                .iter()
                .any(|r| r[3] == jupiter.radius.unwrap() as f32)
        );
        assert!(
            blockers(jupiter, 10., sun.map(|x| -x))
                .iter()
                .all(|r| r[3] != io.radius.unwrap() as f32)
        );
    }
}
