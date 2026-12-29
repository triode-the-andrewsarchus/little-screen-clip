use super::{
    acoustics::{HIGH, LOW, Model, SPEED},
    design::{Driver, Project},
    geometry::Geometry,
};
use std::f64::consts::{SQRT_2, TAU};

fn resolved(p: &Project) -> Model {
    Model::new(p, p.size().unwrap()).unwrap()
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-7 * a.abs().max(1.), "{a} and {b}");
}
#[test]
fn sealed_reference_and_vent_tuning() {
    let mut p = Project {
        vented: false,
        driver: Driver {
            fs: 40.,
            qts: 0.5,
            qes: 0.56,
            vas: 50.,
            ..Driver::default()
        },
        net: 50.,
        ..Project::default()
    };
    let m = resolved(&p);
    near(m.qtc, 1. / SQRT_2);
    near(m.fc, 40. * SQRT_2);
    near(m.response(m.fc).db, -10. * 2_f64.log10());
    assert!((m.curve().f3.unwrap() - 56.64).abs() < 0.1);
    assert_eq!(m.response(40.).velocity, 0.);
    near(
        m.response(m.fc).impedance,
        m.impedance_dc * (1. + m.qms / p.driver.qes),
    );
    p.vented = true;
    p.fb = 40.;
    let s = p.size().unwrap();
    let le = (s.length + 0.732 * p.vent.diameter) * 1e-3;
    let fb = SPEED / TAU * (p.vent.area(p.vent.opening()) / (0.05 * le)).sqrt();
    near(fb, 40.);
    let m = resolved(&p);
    assert!(m.response(fb).excursion < m.response(15.).excursion);
    assert!(m.response(fb).velocity > 0.);
}

#[test]
fn zero_inductance_matches_normalized_fourth_order_transfer_function() {
    // The equivalent circuit should agree with the polynomial formulation
    // even though the former calculates impedance and absolute pressure.
    use num_complex::Complex64 as C;
    let p = Project::default();
    let m = resolved(&p);
    let d = p.driver;
    let h = p.fb / d.fs;
    let alpha = d.vas / p.net;
    let ql = p.vent.ql;
    for hz in [5., 12.34, 20., 27., 31., 48., 100., 207., 300.] {
        let s = C::new(0., hz / d.fs);
        let coefficients = [
            1.,
            1. / d.qts + h / ql,
            1. + alpha + h * h + h / (d.qts * ql),
            h * h / d.qts + h / ql,
            h * h,
        ];
        let den = coefficients.into_iter().fold(C::ZERO, |y, c| s * y + c);
        let response = s.powu(4) / den;
        near(m.response(hz).db, 20. * response.norm().log10());
    }
}

#[test]
fn identical_drivers_same_power_per_cone_double_pressure_and_series_flips_impedance() {
    let mut p = Project::default();
    let single = resolved(&p);
    p.set_count(2, true);
    p.amp.power *= 2.;
    let parallel = resolved(&p);
    p.series = 2;
    let series = resolved(&p);
    near(single.input_rms, parallel.input_rms);
    near(series.input_rms, 2. * single.input_rms);
    for hz in [LOW, 25., 31., 50., HIGH] {
        let a = single.response(hz);
        let b = parallel.response(hz);
        let c = series.response(hz);
        near(a.db, b.db);
        near(b.spl, a.spl + 20. * 2_f64.log10());
        near(c.spl, b.spl);
        near(a.velocity, b.velocity);
        near(a.excursion, c.excursion);
        near(a.impedance, 2. * b.impedance);
        near(c.impedance, 4. * b.impedance);
    }
}

#[test]
fn butterworth_cutoff_and_linear_scaling() {
    let mut p = Project::default();
    let base = resolved(&p);
    for fourth in [true, false] {
        p.amp.high_pass = true;
        p.amp.fourth_order = fourth;
        let m = resolved(&p);
        let fc = p.amp.cutoff;
        near(
            m.response(fc).db - base.response(fc).db,
            -10. * 2_f64.log10(),
        );
        assert!(m.curve().peak < base.curve().peak);
        assert!(m.response(fc).delay > base.response(fc).delay);
    }
    p.amp.high_pass = false;
    p.amp.power = base.curve().excursion_power();
    near(resolved(&p).curve().peak, p.driver.xmax);
    p.driver.le = 1.5;
    p.amp.resistance = 0.5;
    let l = resolved(&p);
    assert!(l.response(1000.).impedance > base.response(1000.).impedance);
    assert!(l.qtc > base.qtc);
}

#[test]
fn slot_and_round_port_models_solve_in_both_directions() {
    for slot in [false, true] {
        for vented in [false, true] {
            let mut p = Project {
                vented,
                extra: 1.25,
                ..Project::default()
            };
            p.vent.slot = slot;
            p.set_count(2, true);
            let s = p.size().unwrap();
            let baffle = p.wall;
            if vented {
                near(s.length, p.vent.length(p.net, p.fb));
                near(
                    s.vents,
                    p.vent.area(p.vent.outside(baffle)) * (s.length - baffle),
                );
            } else {
                near(s.vents, 0.);
            }
            near(s.gross, p.net + s.vents + s.drivers + p.extra);
            p.set_fixed(true).unwrap();
            let reverse = p.size().unwrap();
            near(reverse.net, s.net);
            near(reverse.fb, s.fb);
            near(reverse.depth, s.depth);
            p.set_fixed(false).unwrap();
            near(p.net, s.net);
        }
    }
}

#[test]
fn layouts_keep_all_woofers_distinct_and_export_the_actual_holes() {
    for n in 1..=8 {
        let mut p = Project::default();
        p.set_count(n, true);
        let size = p.size().unwrap();
        let g = Geometry::new(&p, size);
        assert_eq!(g.openings.len(), n * 2);
        assert!(g.faults(&p).is_empty(), "{}: {:?}", n, g.faults(&p));
        assert_eq!(g.svg().matches("<circle ").count(), 2 * n);
        assert!(g.stock_csv().contains("Round tube"));
        assert_eq!(g.panels().iter().map(|p| p.count).sum::<usize>(), 6);
        assert!(g.openings.iter().all(|o| o.contains(o.center)));
    }
}

#[test]
fn collisions_and_impossible_boxes_are_reported() {
    let mut p = Project::default();
    p.set_count(2, true);
    let s = p.size().unwrap();
    p.offsets[0][0] = (p.width - 2. * p.wall) / 2.;
    let g = Geometry::new(&p, s);
    assert!(g.faults(&p).iter().any(|w| w.contains("separation")));
    p.driver.qes = p.driver.qts;
    assert!(Model::new(&p, s).is_err());
    p.width = 2. * p.wall;
    assert!(p.size().is_err());
    p.width = 350.;
    p.fixed = true;
    p.depth = 2. * p.wall;
    assert!(p.size().is_err());
}

#[test]
fn project_round_trips_and_rejects_invalid_wiring_dimensions_and_limits() {
    let mut p = Project::default();
    p.set_count(4, true);
    p.series = 2;
    p.vent.slot = true;
    p.offsets[0] = [2.125, -6.];
    p.amp.high_pass = true;
    p.amp.resistance = 0.27;
    let json = serde_json::to_string_pretty(&p).unwrap();
    assert_eq!(Project::read(&json).unwrap(), p);
    for key in ["count", "series", "columns", "wall", "width", "height"] {
        let mut bad = serde_json::to_value(p).unwrap();
        bad[key] = 0.into();
        assert!(Project::read(&bad.to_string()).is_err(), "{key}");
    }
    for bad in [
        json.replace("\"series\": 2", "\"series\": 3"),
        json.replace("\"fs\": 27.0", "\"fs\": 1e255"),
        json.replace("\"width\": 180.0", "\"width\": -1.0"),
        json.replace("\"cutout\": 232.0", "\"cutout\": 1.0"),
        json.repeat(26),
    ] {
        assert!(Project::read(&bad).is_err());
    }
}

#[test]
fn sealed_target_includes_wiring_resistance_and_driver_count() {
    let mut p = Project {
        vented: false,
        ..Project::default()
    };
    p.set_count(4, true);
    for n in [1, 2, 4] {
        p.series = n;
        p.amp.resistance = 0.2;
        p.net = p.sealed_volume(1. / SQRT_2).unwrap();
        let m = resolved(&p);
        near(m.qtc, 1. / SQRT_2);
        let mid = m.response(m.fc).db;
        near(
            mid + 20. * (1. + p.amp.resistance / m.impedance_dc).log10(),
            -10. * 2_f64.log10(),
        );
    }
    p.amp.resistance = 100.;
    assert!(p.sealed_volume(1. / SQRT_2).is_none());
}

#[test]
fn rendered_assembly_has_depth_distinct_views_and_an_interruptible_cutaway() {
    use super::render::{Camera, Finish, render};
    let mut p = Project::default();
    p.set_count(2, true);
    p.vent.slot = true;
    p.fit();
    let g = Geometry::new(&p, p.size().unwrap());
    let mut view = Camera::default();
    let before = render(&g, view, Finish::Walnut, [360, 300], &false.into()).unwrap();
    assert_eq!(before[(0, 0)], egui::Color32::TRANSPARENT);
    assert_ne!(before[(180, 150)], egui::Color32::TRANSPARENT);
    view.reset(true);
    view.explode = 0.65;
    let cutaway = render(&g, view, Finish::Birch, [360, 300], &false.into()).unwrap();
    let count = |image: &egui::ColorImage| image.pixels().iter().filter(|c| c.a() == 255).count();
    assert!(count(&cutaway) > 3000);
    assert!(count(&cutaway) < count(&before));
    assert!(render(&g, view, Finish::Graphite, [330, 220], &true.into()).is_err());
}

#[test]
fn log_sweep_is_invertible_and_equivalent_wiring_matches_with_series_parallel() {
    use super::acoustics::{N, fraction, freq};
    let mut p = Project::default();
    p.set_count(4, true);
    p.series = 2;
    let model = resolved(&p);
    near(model.impedance_dc, p.driver.re);
    for i in 0..=N {
        let t = i as f64 / N as f64;
        near(fraction(freq(t)), t);
    }
    let curve = model.curve();
    assert_eq!(curve.csv().lines().count(), N + 2);
    for pass in [0.2, 0.5, 0.75] {
        let i = (pass * N as f64) as usize;
        let actual = model.response(freq(i as f64 / N as f64));
        near(curve.points[i].db, actual.db);
        assert!((curve.points[i].delay - actual.delay).abs() < 0.07);
    }
}

#[test]
fn profiles_and_braces_preserve_the_selected_air_volume() {
    use super::design::{Brace, Shape};
    for shape in [
        Shape::Rectangle,
        Shape::Wedge,
        Shape::Wedge2,
        Shape::Hexagon,
    ] {
        for brace in [Brace::None, Brace::Window, Brace::Cross, Brace::Shelf] {
            let mut p = Project {
                brace,
                ..Default::default()
            };
            p.set_shape(shape);
            p.fit();
            let s = p.size().unwrap();
            near(s.gross, s.net + s.drivers + s.vents + s.braces);
            assert_eq!(s.braces > 0., brace != Brace::None);
            let g = Geometry::new(&p, s);
            let section = if shape == Shape::Hexagon {
                (g.height - 2. * g.wall).powi(2) * 3f64.sqrt() / 2.
            } else {
                (g.width - 2. * g.wall) * (g.height - 2. * g.wall)
            };
            let mut sum = 0.;
            for i in 0..1000 {
                let y = g.wall + (g.height - 2. * g.wall) * (i as f64 + 0.5) / 1000.;
                sum += g.depth - g.wall - shape.inset(g.height, y, g.wall);
            }
            assert!((s.gross - sum * section * 1e-9).abs() < 1e-4);
            p.set_fixed(true).unwrap();
            near(p.size().unwrap().net, s.net);
            assert_eq!(
                Project::read(&serde_json::to_string(&p).unwrap())
                    .unwrap()
                    .shape,
                shape
            );
        }
    }
}

#[test]
fn opposed_pairs_share_one_airspace_and_mirror_side_cutouts() {
    use super::design::Shape;
    let mut p = Project {
        opposed: true,
        ..Default::default()
    };
    p.set_count(1, true);
    assert_eq!((p.count, p.face_count()), (2, 1));
    p.offsets[0][0] = 3.;
    let g = Geometry::new(&p, p.size().unwrap());
    assert!(g.faults(&p).is_empty());
    near(g.rear_gap(true), g.width - 2. * g.basket);
    assert_eq!(g.svg().matches("<circle ").count(), 4);
    assert!(g.svg().contains(&format!(
        "cx=\"{}\"",
        g.depth - g.wall - g.openings[0].center[0]
    )));
    p.fixed = true;
    p.width = p.driver.depth * 2.;
    assert!(
        Geometry::new(&p, p.size().unwrap())
            .faults(&p)
            .iter()
            .any(|s| s.contains("Opposed"))
    );
    p.set_shape(Shape::Wedge);
    assert!(p.opposed);
}

#[test]
fn hexagon_checks_slanted_edges_and_has_six_equal_sides() {
    use super::design::Shape;
    let mut p = Project::default();
    p.set_shape(Shape::Hexagon);
    p.fit();
    let g = Geometry::new(&p, p.size().unwrap());
    let points = g.profile(0.);
    for pair in points.windows(2) {
        near(
            (pair[0][0] - pair[1][0]).hypot(pair[0][1] - pair[1][1]),
            g.width / 2.,
        );
    }
    assert!(g.openings.iter().all(|o| o.inside(&p)));
    let mut port = *g.openings.last().unwrap();
    port.center[0] = p.wall + port.outer[0] / 2. + 3.;
    assert!(!port.inside(&p));
}

#[test]
fn hex_fit_clears_slopes_for_multidriver_arrays_and_slots() {
    for n in 1..=8 {
        for slot in [false, true] {
            let mut p = Project::default();
            p.set_shape(super::design::Shape::Hexagon);
            p.vent.slot = slot;
            p.set_count(n, true);
            let g = Geometry::new(&p, p.size().unwrap());
            for o in &g.openings {
                assert!(o.inside(&p), "{n} {} {:?}", slot, o);
            }
        }
    }
}

fn field(p: &Project, angle: f64) -> super::acoustics::Curve {
    let g = Geometry::new(p, p.size().unwrap());
    resolved(p)
        .spatial(p, &g, angle, 15., &false.into())
        .unwrap()
}
#[test]
fn cavity_modes_and_low_frequency_compliance_match_a_sealed_cube() {
    let p = Project {
        vented: false,
        fixed: true,
        width: 536.,
        height: 536.,
        depth: 536.,
        ..Project::default()
    };
    let c = field(&p, 0.);
    for f in c.modes {
        assert!(
            (f - SPEED).abs() < 1.,
            "first axial modes of a 500 mm cube: {f}"
        );
    }
    let reference = resolved(&p).response(5.);
    let a = c.points[0];
    assert!((a.db - reference.db).abs() < 0.05);
    assert!((a.spl - reference.spl + 6.0206).abs() < 0.05);
    assert!((a.impedance - reference.impedance).abs() < 0.001);
}
#[test]
fn shapes_braces_and_position_change_the_equal_volume_solution() {
    use super::design::{Brace, Shape};
    let mut p = Project {
        net: 95.,
        vented: false,
        ..Default::default()
    };
    let initial = field(&p, 0.);
    let last = initial.points.last().unwrap();
    for shape in [Shape::Wedge, Shape::Wedge2, Shape::Hexagon] {
        p.set_shape(shape);
        if shape == Shape::Hexagon {
            p.fit();
        }
        let c = field(&p, 0.);
        near(c.model.volume, 95.);
        assert!((c.points.last().unwrap().db - last.db).abs() > 0.01);
        assert!((c.modes[0] - initial.modes[0]).abs() > 0.1);
    }
    p = Project {
        net: 95.,
        vented: false,
        ..Default::default()
    };
    p.offsets[0][1] = 60.;
    let moved = field(&p, 0.);
    assert!((moved.points.last().unwrap().impedance - last.impedance).abs() > 1e-5);
    p.brace = Brace::Window;
    let braced = field(&p, 0.);
    assert!((braced.modes[0] - moved.modes[0]).abs() > 1.);
    near(braced.model.volume, 95.);
}
#[test]
fn opposed_pair_radiates_symmetrically_to_sides_and_interferes_off_axis() {
    let mut p = Project {
        opposed: true,
        vented: false,
        ..Default::default()
    };
    p.set_count(2, true);
    p.width = 500.;
    let front = field(&p, 0.);
    let left = field(&p, -90.);
    let right = field(&p, 90.);
    let at = |c: &super::acoustics::Curve| *c.points.last().unwrap();
    assert!((at(&left).db - at(&right).db).abs() < 0.05);
    assert!((at(&left).db - at(&front).db).abs() > 0.5);
    near(at(&left).excursion, at(&front).excursion);
}
#[test]
fn front_port_position_changes_response_and_long_ducts_are_rejected() {
    let mut p = Project::default();
    let c = field(&p, 0.);
    p.offsets[super::MAX_DRIVERS][0] = 85.;
    let moved = field(&p, 0.);
    assert!(
        (c.points.last().unwrap().velocity - moved.points.last().unwrap().velocity).abs() > 1e-5
    );
    for fixed in [false, true] {
        p.fb = 22.;
        p.fixed = fixed;
        p.length = 560.;
        let g = Geometry::new(&p, p.size().unwrap());
        assert!(g.rear_gap(false) < 0.);
        assert!(
            resolved(&p)
                .spatial(&p, &g, 0., 15., &false.into())
                .is_err()
        );
        let next = Geometry::fit_depth(&p).unwrap();
        let better = Geometry::new(&next, next.size().unwrap());
        assert!(better.rear_gap(false) >= p.vent.diameter);
        if fixed {
            near(next.length, p.length);
        } else {
            near(next.fb, p.fb);
        }
    }
    assert!(
        resolved(&p)
            .spatial(
                &p,
                &Geometry::new(&p, p.size().unwrap()),
                0.,
                15.,
                &true.into()
            )
            .is_err()
    );
}

#[test]
fn side_layout_fits_all_profiles_and_front_ports_stay_on_the_front() {
    use super::design::{Brace, Shape};
    for shape in [
        Shape::Rectangle,
        Shape::Wedge,
        Shape::Wedge2,
        Shape::Hexagon,
    ] {
        let mut p = Project {
            opposed: true,
            brace: Brace::Window,
            ..Project::default()
        };
        p.set_shape(shape);
        p.set_count(2, true);
        let g = Geometry::new(&p, p.size().unwrap());
        assert!(g.faults(&p).is_empty(), "{shape:?} {:?}", g.faults(&p));
        let svg = g.svg();
        let (front, sides) = svg.split_once("Right side").unwrap();
        assert_eq!(front.matches("<circle ").count(), 2);
        assert_eq!(sides.matches("<circle ").count(), 2);
        assert!(sides.contains("Left side"));
        let c = field(&p, 0.);
        assert!(
            c.points
                .iter()
                .all(|v| v.db.is_finite() && v.delay.is_finite())
        );
    }
}

#[test]
fn preview_limits_both_duct_shapes_at_the_inside_of_the_slope() {
    use super::{
        design::Shape,
        render::{Camera, Finish, render},
    };
    for slot in [true, false] {
        let mut p = Project {
            fixed: true,
            depth: 425.,
            length: 640.,
            shape: Shape::Wedge,
            ..Default::default()
        };
        p.vent.slot = slot;
        let g = Geometry::new(&p, p.size().unwrap());
        let o = *g.openings.last().unwrap();
        let mut clipped = g.clone();
        clipped.length = g.limit(o);
        assert!(clipped.length > p.wall && clipped.length < p.depth - p.wall);
        let view = Camera {
            open: true,
            yaw: 1.4,
            ..Camera::default()
        };
        let draw = |body| render(body, view, Finish::Walnut, [360, 300], &false.into()).unwrap();
        assert_eq!(draw(&g).pixels(), draw(&clipped).pixels());
    }
}

#[test]
fn low_cutoff_ignores_the_upper_duct_notch() {
    let p = Project {
        fixed: true,
        depth: 685.,
        length: 587.,
        ..Default::default()
    };
    let curve = field(&p, 0.);
    let f3 = curve.f3.unwrap();
    assert!((10.0..60.).contains(&f3), "{f3}");
    assert!(curve.f10.unwrap() < f3);
}

#[test]
fn opposed_hex_import_rotates_older_front_and_back_projects() {
    let old = Project {
        opposed: true,
        shape: super::design::Shape::Hexagon,
        count: 2,
        width: 600.,
        height: 600. * super::cabinet::COS30,
        ..Default::default()
    };
    let p = Project::read(&serde_json::to_string(&old).unwrap()).unwrap();
    near(p.width, old.height);
    near(p.height, old.width);
    assert_eq!(
        Project::read(&serde_json::to_string(&p).unwrap()).unwrap(),
        p
    );
}

#[test]
fn routed_port_clearance_does_not_use_straight_projection() {
    let mut p = Project {
        fixed: true,
        depth: 425.,
        length: 585.,
        ..Default::default()
    };
    p.interior.bends = 1;
    p.interior.turn = 310.;
    let g = Geometry::new(&p, p.size().unwrap());
    assert!(g.faults(&p).is_empty(), "{:?}", g.faults(&p));
    let o = *g.openings.last().unwrap();
    let path = g.route(o);
    near(path.legs().map(|s| s.length()).sum(), p.length);
    assert!(g.in_duct(o.center[0], 200., 310.));
    assert!(!g.in_duct(o.center[0], o.center[1], 380.));
    assert!(field(&p, 0.).speed.is_finite());
    p.interior.turn = 416.;
    assert!(!Geometry::new(&p, p.size().unwrap()).faults(&p).is_empty());
}

#[test]
fn double_return_has_three_legs_and_slot_stock_includes_miters() {
    let mut p = Project {
        fixed: true,
        depth: 480.,
        length: 680.,
        ..Default::default()
    };
    p.interior.bends = 2;
    p.interior.turn = 350.;
    p.interior.rise = 190.;
    for slot in [false, true] {
        p.vent.slot = slot;
        let g = Geometry::new(&p, p.size().unwrap());
        assert!(g.faults(&p).is_empty(), "{:?}", g.faults(&p));
        let path = g.route(*g.openings.last().unwrap());
        near(path.end().x, 210.);
        near(path.legs().map(|s| s.length()).sum(), p.length);
        assert_eq!(
            g.stock_csv()
                .matches(if slot {
                    "Duct side blank"
                } else {
                    "Round tube leg"
                })
                .count(),
            3
        );
        assert!(field(&p, 0.).speed.is_finite());
    }
}
