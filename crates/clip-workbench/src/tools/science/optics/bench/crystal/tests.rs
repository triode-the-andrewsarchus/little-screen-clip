use super::super::{
    presets,
    trace::{self, End, Path},
};
use super::*;

#[test]
fn split_section_rays_have_the_analytic_displacement_and_conserve_energy_through_many_bounces() {
    let p = presets::make(2, 15);
    let source = &p.scene[0];
    let mut path = Path::launch(source, source.launch(0.), 0., p.nm);
    let input = path.light.i;
    let mut hits = vec![];
    let mut total = 0.;
    let mut segments = vec![];
    path.mode = Mode::Enumerate;
    trace::walk(
        &p.scene,
        path,
        p.nm,
        |s| segments.push(s),
        |end, p| {
            if let End::Plate(_) = end {
                hits.push((p.ray.p.y, p.light));
            }
            total += p.light.i;
        },
    );
    assert!((total / input - 1.).abs() < 2e-6, "{total}");
    assert!(hits.len() > 3);
    hits.sort_by(|a, b| b.1.i.total_cmp(&a.1.i));
    let [mut a, mut b] = [hits[0], hits[1]];
    if a.0 < b.0 {
        std::mem::swap(&mut a, &mut b);
    }
    assert!(
        a.0.abs() < 1e-10 && (b.0 + 5.28).abs() < 0.03,
        "{a:?} {b:?}"
    );
    assert!((a.1.q - a.1.i).abs() < 1e-10 && (b.1.q + b.1.i).abs() < 1e-10);
    let ordinary = segments.iter().find(|s| s.medium > 1.65).unwrap();
    assert!((ordinary.at(1.).1 - ordinary.opl - 48. * 1.6583434).abs() < 1e-5);
}

#[test]
fn sparse_sampling_tracks_oblique_polarized_internal_reflections_in_expectation() {
    let p = presets::make(2, 15);
    let block = p.scene.iter().find(|p| p.crystal.is_some()).unwrap();
    let d = Vec3::new(1., 0.45, -0.22).normalize();
    let c = Contact::new(block, 550., d, None).unwrap();
    let input = stokes([1., 0.5, 0.4, 0.6]);
    let count = 20000;
    let mut sums = [0.; 3];
    for i in 0..count {
        let mut arms = c
            .branch(input, Mode::Sample, i as f64 / count as f64, 1)
            .unwrap();
        let a = arms.next().unwrap();
        assert!(arms.next().is_none());
        let k = a.transit.map_or(0, |t| t.mode as usize + 1);
        sums[k] += a.out.light.i / count as f64;
    }
    for (sum, a) in sums.into_iter().zip(c.arms(input).unwrap()) {
        assert!((sum - a.stokes[0]).abs() < 0.012);
    }
}
