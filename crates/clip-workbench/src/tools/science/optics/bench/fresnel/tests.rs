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
            let out = p.incidence(dir, light, n, 0., 0, false).mirror(550.);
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
            let a = p.incidence(dir, s, normal, 0., 0, false).mirror(550.);
            let b = p
                .incidence(a.direction, a.light, normal, 0., 0, false)
                .mirror(550.);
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
