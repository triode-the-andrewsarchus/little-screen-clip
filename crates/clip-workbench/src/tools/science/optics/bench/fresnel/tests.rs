use super::super::{
    Kind::*,
    Part, V,
    branch::Mode,
    trace::{self, End, Path},
};
use super::*;
use nalgebra::{Rotation3, Unit};
use std::f64::consts::{FRAC_PI_4, PI};

fn beam(axis: f64, ellipticity: f64) -> Stokes {
    let mut src = Part::new(Source, 0.);
    src.light.degree = 1.;
    src.light.axis = axis;
    src.light.ellipticity = ellipticity;
    Stokes::emit(&src, 0., 550.)
}
fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}
fn compare(a: Stokes, b: Stokes) {
    for (v, w) in [a.i, a.q, a.u, a.v].into_iter().zip([b.i, b.q, b.u, b.v]) {
        close(v, w);
    }
}

#[test]
fn brewster_and_grazing_have_physical_limits() {
    let c = Coefficients::bare([1., 1.5], 1.5f64.atan().cos());
    close(c.r[1].norm(), 0.);
    close(c.r[0].re, -5. / 13.);
    close(c.t[1].re, 1.);
    let mut s = beam(0., 0.);
    s.depolarize_partial(1.);
    s.apply(c.r);
    close(s.q, s.i);
    for [a, b] in [[1., 1.5], [1.5, 1.], [1., 1.], [1.53, 1.61]] {
        for i in 0..=1000 {
            let c = Coefficients::bare([a, b], i as f64 / 1000.);
            for k in 0..2 {
                close(c.r[k].norm_sqr() + c.t[k].norm_sqr(), 1.);
            }
            let mut light = beam(i as f64, 22.);
            light.apply(c.r);
            assert!(light.polarized_fraction() <= 1. + 1e-10);
        }
    }
}

#[test]
fn tir_phase_and_conductor_normal_incidence_match_closed_forms() {
    let c = Coefficients::bare([1.5, 1.], FRAC_PI_4.cos());
    assert!(c.cos_t.is_none());
    let mut s = beam(45., 0.);
    s.apply(c.r);
    // For 45° in n=1.5 the relative phase is -2 atan(1/√9).
    close(s.i, 1.);
    close(s.u, 0.8);
    close(s.v, -0.6);
    let [rs, rp] = Coefficients::conductor(C::new(0.3, 3.2), 1.);
    close(
        rs.norm_sqr(),
        (0.7f64.powi(2) + 3.2f64.powi(2)) / (1.3f64.powi(2) + 3.2f64.powi(2)),
    );
    close((rs + rp).norm(), 0.);
}

#[test]
fn multiple_internal_returns_and_absorption_match_incoherent_slab_series() {
    let mut src = Part::new(Source, 0.);
    src.limits.threshold = 1e-12;
    let mut slab = Part::new(Slab, 40.);
    slab.thick = 10.;
    for tint in [255, 180] {
        slab.light.tint = [tint; 3];
        let mut forward = 0.;
        let mut reverse = 0.;
        let mut count = 0;
        trace::propagate(
            std::slice::from_ref(&slab),
            Path::launch(&src, src.launch(0.), 0., 550.),
            550.,
            |_, _, _| {},
            |end, p| {
                if matches!(end, End::Escaped) {
                    count += 1;
                    if p.ray.d.x > 0. {
                        forward += p.light.i;
                    } else {
                        reverse += p.light.i;
                    }
                }
            },
        );
        let n = slab.ior(550.);
        let r = ((n - 1.) / (n + 1.)).powi(2);
        let a = tint as f64 / 255.;
        let total = (1. - r).powi(2) * a / (1. - (r * a).powi(2));
        close(forward, total);
        close(reverse, r + r * a * total);
        assert!(count >= 6 && forward + reverse <= 1. + 1e-12);
    }
}

#[test]
fn cyclic_paths_stop_at_tree_limits_and_sampling_is_unbiased() {
    let mut src = Part::new(Source, 0.);
    src.limits.interactions = 7;
    let mut left = Part::new(Flat, -20.);
    left.angle = 0.;
    let mut right = left.clone();
    right.pos.x = 20.;
    let mut steps = 0;
    let dropped = trace::walk(
        &[left, right],
        Path::launch(&src, src.launch(0.), 0., 550.),
        550.,
        |_| steps += 1,
        |_, _| {},
    );
    assert_eq!((steps, dropped), (7, 1));
    src.limits.branches = 1;
    let mut exits = 0;
    trace::propagate(
        &[Part::new(Slab, 20.)],
        Path::launch(&src, src.launch(0.), 0., 550.),
        550.,
        |_, _, _| {},
        |_, _| exits += 1,
    );
    assert_eq!(exits, 1);
    let c = Coefficients::bare([1., 1.5], 0.5);
    let mut sum = [0.; 2];
    let n = 100_000;
    for i in 0..n {
        let [r, t] = Mode::Sample.weights(c, (i as f64 + 0.5) / n as f64, 1);
        for (j, s) in sum.iter_mut().enumerate() {
            *s += r * c.r[j].norm_sqr() + t * c.t[j].norm_sqr();
        }
    }
    for s in sum {
        assert!((s / n as f64 - 1.).abs() < 0.005);
    }
}

#[test]
fn rotated_frames_and_non_coplanar_periscope_match_reflected_electric_fields() {
    let p = Part::new(Flat, 0.);
    let normals = [
        Vec3::new(1., -1., 0.).normalize(),
        Vec3::new(0., 1., -1.).normalize(),
        Vec3::new(-1., 0., 1.).normalize(),
    ];
    for angle in [0., 0.43, 1.4, PI] {
        let rot = Rotation3::from_axis_angle(&Unit::new_normalize(Vec3::new(1., 2., 3.)), angle);
        let mut dir = rot * Vec3::x();
        let mut e = rot * (Vec3::z() * 0.8 + Vec3::y() * 0.6);
        let mut light = beam(super::angle(dir, e), 0.);
        for n in normals.map(|n| rot * n) {
            let out = p
                .incidence(dir, light, n, 0., 0, false)
                .mirror(&p, 550.)
                .reflected;
            e = 2. * e.dot(&n) * n - e;
            dir = out.direction;
            light = out.light;
            compare(light, beam(super::angle(dir, e), 0.));
        }
        close((dir - rot * Vec3::x()).norm(), 0.);
    }
}

#[test]
fn two_folds_preserve_ellipticity_even_near_normal_and_at_frame_poles() {
    let p = Part::new(Flat, 0.);
    let s = beam(31., -28.);
    for normal in [Vec3::x(), Vec3::z(), Vec3::new(0.4, 0.6, 0.52).normalize()] {
        for eps in [0., 1e-12, 1e-7, 0.3] {
            let dir = (normal + Vec3::y() * eps).normalize();
            let a = p
                .incidence(dir, s, normal, 0., 0, false)
                .mirror(&p, 550.)
                .reflected;
            let b = p
                .incidence(a.direction, a.light, normal, 0., 0, false)
                .mirror(&p, 550.)
                .reflected;
            compare(s, b.light);
        }
    }
}

#[test]
fn crossed_analyzers_obey_malus_and_wave_plates_rotate_the_sphere() {
    let mut p = Part::new(Polarizer, 1.);
    for angle in 0..=180 {
        p.light.axis = angle as f64;
        let mut s = beam(0., 0.);
        s.filter(&p, 0., 550.);
        close(s.i, p.light.axis.to_radians().cos().powi(2));
    }
    let mut plate = Part::new(Retarder, 10.);
    plate.light.axis = 0.;
    let mut s = beam(45., 0.);
    s.filter(&plate, 0., 550.);
    compare(s, beam(0., 45.));
    s.filter(&plate, 0., 550.);
    compare(s, beam(-45., 0.));
}

#[test]
fn ggx_visible_facets_are_finite_and_do_not_add_power() {
    let mut p = Part::new(Slab, 1.);
    p.finish.roughness = 0.55;
    let dir = V::new(0.05, 0.998).normalize().push(0.);
    for i in 0..1024 {
        let incoming = p.incidence(dir, beam(28., -31.), Vec3::x(), i as f64 / 1024., 0, false);
        assert!(incoming.facet.dot(&dir) > 0.);
        let glass = incoming.glass([1., 1.5], p.film, 550.);
        let t = glass.transmitted.unwrap();
        assert!(t.light.i + glass.reflected.light.i <= 1. + 1e-10);
    }
}

#[test]
fn plate_fixed_splitter_follows_the_same_axis_as_a_projected_analyzer_on_both_sides() {
    let mut splitter = Part::new(PolarSplit, 0.);
    splitter.finish.project_splitter = true;
    splitter.angle = 26.;
    let normal = splitter.axis().push(0.);
    for input in [
        normal,
        -normal,
        Vec3::new(0.7, 0.44, -0.55).normalize(),
        Vec3::new(-0.4, 0.71, 0.6).normalize(),
    ] {
        for axis in [0., 31., 90., 140.] {
            splitter.light.axis = axis;
            let mut polar = splitter.clone();
            polar.kind = Polarizer;
            let original = beam(76., -22.);
            let mut expected = original;
            expected.filter_at(&polar, [0.; 2], 550., input);
            // Projection does not preserve a 90° offset on the plate.
            // The rejected eigenvector is orthogonal *after* projection.
            let (s, c) = axis.to_radians().sin_cos();
            let rejected_axis = input.cross(&(-splitter.tangent() * s).push(c));
            let mut rejected = beam(super::angle(input, rejected_axis), 0.);
            rejected.scale(1. - expected.i);
            let bounce = rejected.reflected(input, normal);
            let mut pass = original;
            let side = splitter.split_ports(input, normal, &mut pass, 550.);
            compare(pass, expected);
            compare(side.light, bounce.light);
            close(pass.i + side.light.i, 1.);
            close((side.direction - bounce.direction).norm(), 0.);
        }
    }
}

#[test]
fn isotropic_redirect_does_not_spin_the_field_when_the_incidence_azimuth_changes() {
    use nalgebra::UnitQuaternion;
    let d = Vec3::new(1., 1e-5, 0.).normalize();
    let out = Vec3::new(1., 0., 1e-5).normalize();
    let angle = 37_f64.to_radians();
    let electric = reference(d) * angle.cos() + d.cross(&reference(d)) * angle.sin();
    let transported = UnitQuaternion::rotation_between(&d, &out).unwrap() * electric;
    let expected = beam(super::angle(out, transported), 13.);
    let incident = beam(37., 13.);
    let mut p = Part::new(Diffuser, 0.);
    p.finish.depolarize = 0.;
    p.diffuser_transmission = 1.;
    compare(p.diffuse_light(incident, d, out, false), expected);
    p.kind = Grating;
    p.grating_reflective = false;
    compare(p.grating_light(incident, d, out), expected);
    p.grating_reflective = true;
    let specular = incident.reflected(d, Vec3::x());
    compare(
        p.grating_light(incident, d, specular.direction),
        specular.light,
    );
}

#[test]
fn a_rotated_rayleigh_scatterer_projects_the_lab_electric_field() {
    use super::super::material::Distribution;
    let mut p = Part::new(Diffuser, 0.);
    p.finish.distribution = Distribution::Rayleigh;
    p.finish.depolarize = 0.;
    p.diffuser_transmission = 1.;
    for angle in [0., 0.7, 1.3, 2.5] {
        let rotation =
            Rotation3::from_axis_angle(&Unit::new_normalize(Vec3::new(1., 2., -2.)), angle);
        let from = rotation * Vec3::x();
        let e = rotation * Vec3::new(0., -0.6, 0.8);
        let input = beam(super::angle(from, e), 0.);
        for c in [-0.5_f64, 0., 0.3, 0.99] {
            let to = rotation * Vec3::new(c, (1. - c * c).sqrt(), 0.);
            let out = p.diffuse_light(input, from, to, false);
            let field = e - to * e.dot(&to);
            let mut expected = beam(super::angle(to, field), 0.);
            expected.scale(1.5 * field.norm_squared());
            compare(out, expected);
            let mut unpolarized = input;
            unpolarized.depolarize_partial(1.);
            let s = p.diffuse_light(unpolarized, from, to, false);
            close(s.i, 0.75 * (1. + c * c));
            close(s.polarized_fraction(), (1. - c * c) / (1. + c * c));
        }
    }
}

#[test]
fn scattered_power_and_cosine_moments_converge_for_both_diffuser_geometries() {
    use super::super::material::Distribution;
    let mut p = Part::new(Diffuser, 0.);
    p.diffuser_transmission = 0.83;
    p.finish.diffuse_s = 0.3;
    p.finish.diffuse_p = 0.85;
    p.finish.depolarize = 0.2;
    let d = Vec3::new(0.79, 0.23, 0.51).normalize();
    let n = 20_000;
    for (distribution, mean) in [
        (Distribution::Lambert, 2. / 3.),
        (Distribution::Rayleigh, 0.5),
    ] {
        p.finish.distribution = distribution;
        let mut moment = Vec3::zeros();
        let mut powers = [0.; 3];
        let inputs = [beam(0., 0.), beam(90., 0.), beam(0., 45.)];
        for j in 0..n {
            let target = p.scatter_3d(d, j as f64 / n as f64, 2);
            moment += target;
            for (power, state) in powers.iter_mut().zip(inputs) {
                let out = p.diffuse_light(state, d, target, false);
                assert!(out.i >= 0. && out.polarized_fraction() <= 1. + 1e-9);
                *power += out.i;
            }
        }
        assert!((moment / (n as f64) - Vec3::x() * mean).norm() < 0.011);
        for (power, expected) in powers.into_iter().zip([0.3, 0.85, 0.575]) {
            assert!((power / n as f64 - 0.83 * expected).abs() < 0.01);
        }
        for phase in [None, Some(0.05), Some(0.75)] {
            let from = V::new(1., -0.45).normalize();
            let dirs = p.fan(from, phase);
            let total = dirs.iter().map(|d| d.0).sum::<f64>();
            let power = dirs
                .iter()
                .map(|(w, to)| {
                    w * p
                        .diffuse_light(inputs[1], from.push(0.), to.push(0.), true)
                        .i
                })
                .sum::<f64>();
            close(power / total, 0.83 * 0.85);
        }
    }
}
