use super::{example::Example, *};
use crate::tools::science::optics::bench::light::Stokes;
use clip_optics::field::jones::stokes;

fn project(which: Example) -> Project {
    let mut p = Project::default();
    which.install(&mut p);
    Project::decode(&serde_json::to_vec(&p).unwrap()).unwrap()
}

fn observe(p: &Project) -> Observation {
    let g = Grid::new(64, 0.02, p.nm).unwrap();
    let mut input = Jones::polarized(Field::generate(g, |_, _| C::from(1.)), 0., 0.);
    PrefixCache::default()
        .run(&p.wave, &p.scene, &mut input, &false.into())
        .unwrap()
}

fn flux(p: &Project) -> f64 {
    observe(p).measurements().map(|v| v[0]).sum::<f64>() / 4096.
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-8, "{actual} vs {expected}");
}

#[test]
fn physical_michelson_mirror_travel_exchanges_ports_and_preserves_total_flux() {
    for fraction in [0., 0.0625, 0.125, 0.25, 0.5] {
        let mut p = project(Example::Michelson);
        p.scene[2].pos.x += fraction * p.nm * 1e-6;
        let plate = flux(&p);
        p.wave.train.folded.receiver = Some(0);
        let source = flux(&p);
        close(plate + source, 1.);
        close(plate, (fraction * std::f64::consts::TAU).cos().powi(2));
    }
}

#[test]
fn mach_zehnder_routes_survive_rigid_rotation_and_agree_with_splitter_power() {
    for angle in [0f64, 51., -23.] {
        let mut p = project(Example::MachZehnder);
        let rotation = nalgebra::Rotation2::new(angle.to_radians());
        for part in &mut p.scene {
            part.pos = rotation * part.pos + V::new(35., -27.);
            part.angle += angle;
        }
        p.scene[0].light.axis = 32.;
        p.scene[0].light.ellipticity = 28.;
        for r in [0.2, 0.5, 0.9] {
            p.scene[1].light.split = r;
            p.scene[4].light.split = r;
            p.wave.train.folded.receiver = Some(5);
            let plate = flux(&p);
            p.wave.train.folded.receiver = Some(6);
            let probe = flux(&p);
            close(plate + probe, 1.);
            close(plate, 4. * r * (1. - r));
        }
    }
}

#[test]
fn disjoint_polarization_and_finite_coherence_survive_the_source_mode_average() {
    let mut p = project(Example::MachZehnder);
    let mut half = Part::new(Retarder, 120.);
    half.half = 4.;
    half.light.delay = p.nm * 0.5;
    p.scene.push(half);
    close(flux(&p), 0.5);
    p.scene.pop();
    let mut m = project(Example::Michelson);
    m.scene[0].light.degree = 0.;
    m.wave.train.folded.coherence = Coherence {
        overlap: 0.73,
        length_um: 1.1,
    };
    m.scene[2].pos.x += 0.00055;
    let expected = 0.5 * (1. + 0.73 * (-0.5f64).exp());
    let obs = observe(&m);
    for [i, q, u, v] in obs.ensemble.unwrap() {
        close(i, expected);
        close(q.abs() + u.abs() + v.abs(), 0.);
    }
}

#[test]
fn reverse_gradient_wave_plates_and_roll_agree_with_section_stokes() {
    let mut p = project(Example::Michelson);
    p.scene[0].light.axis = 22.;
    p.scene[0].light.ellipticity = 17.;
    let input = Jones::polarized(
        Field::generate(Grid::new(64, 0.02, p.nm).unwrap(), |_, _| C::from(1.)),
        22.,
        17.,
    );
    let dir = -V::x();
    for kind in [Retarder, Rotator, Polarizer] {
        let mut plate = Part::new(kind, 24.);
        plate.light.axis = 31.;
        plate.light.gradient = 47.;
        plate.half = 2.;
        let step = Step {
            id: 1,
            ray: Ray {
                p: plate.pos,
                d: dir,
            },
            distance: 0.,
            reflect: false,
        };
        let mut beam = input.clone();
        step.cross(&plate, &mut beam, &mut vec![], &false.into())
            .unwrap();
        let index = 17 * 64 + 32;
        let h = -beam.grid().xy(index)[1] / plate.half;
        let mut from = Stokes::emit(&p.scene[0], 0., p.nm);
        from.filter_at(&plate, [0., h], p.nm, dir.push(0.));
        let actual = stokes(beam.samples().nth(index).unwrap());
        for (a, b) in actual.into_iter().zip([from.i, from.q, from.u, from.v]) {
            close(a, b);
        }
    }
}

#[test]
fn feedback_and_ambiguous_or_unsupported_layouts_are_rejected_before_sampling() {
    let mut p = project(Example::Michelson);
    // The splitter injects the horizontal source into a vertical cavity.
    p.scene = vec![
        Part::new(Source, 0.),
        Part::new(Splitter, 30.),
        Part::new(Flat, 30.),
        Part::new(Flat, 30.),
    ];
    p.scene[2].pos.y = -50.;
    p.scene[3].pos.y = 50.;
    p.scene[2].angle = -90.;
    p.scene[3].angle = 90.;
    assert!(Layout::new(&p.scene, 0).err().unwrap().contains("Feedback"));
    let mut p = project(Example::Michelson);
    p.scene.push(p.scene[1].clone());
    assert!(
        Layout::new(&p.scene, 0)
            .err()
            .unwrap()
            .contains("same position")
    );
    p.scene[1].kind = CopyBeam;
    assert!(
        Layout::new(&p.scene, 0)
            .err()
            .unwrap()
            .contains("unsupported")
    );
}

#[test]
fn tilted_michelson_matches_unfolded_plane_waves_in_the_overlap_region() {
    let mut p = project(Example::Michelson);
    let angle = (12. * 0.02f64 / 180.).atan();
    p.scene[2].angle = 0.5 * angle.to_degrees();
    let layout = Layout::new(&p.scene, 0).unwrap();
    let arm = layout
        .routes
        .iter()
        .find(|r| r.receiver() == 4 && r.0[1].id == 2)
        .unwrap();
    let proj = arm.projection(&p.scene);
    close(proj.offset_mm, -0.24);
    close(proj.slope, -angle.sin());
    let obs = observe(&p);
    for (i, state) in obs.measurements().enumerate() {
        let y = obs.detector.grid().xy(i)[1];
        let opd = 180. * (angle.cos() - 1.) - y * angle.sin();
        let expected = if i / 64 < 52 {
            0.5 + 0.5 * (std::f64::consts::TAU * opd / (p.nm * 1e-6)).cos()
        } else {
            0.25
        };
        close(state[0], expected);
    }
}

#[test]
fn repeated_normal_incidence_matches_both_cavity_ports_with_partial_coherence() {
    use clip_optics::experiment::etalon::Cavity;
    let mut p = project(Example::FabryPerot);
    let origin = p.scene[2].pos.x;
    p.scene[0].light.axis = 31.;
    p.scene[0].light.ellipticity = -22.;
    p.scene[1].light.split = 0.46;
    p.scene[2].light.split = 0.72;
    for (visits, travel, length_um) in [
        (1, 0., 0.),
        (4, 0.25, 0.),
        (12, -0.112, 152000.),
        (10, 0., 0.01),
        (32, 0., 0.),
    ] {
        p.scene[2].pos.x = origin + travel * p.nm * 1e-6;
        let coherence = Coherence {
            overlap: if length_um > 0. { 0.82 } else { 1. },
            length_um,
        };
        p.wave.train.folded.visits = visits;
        p.wave.train.folded.coherence = coherence;
        let layout = Layout::new(&p.scene, visits).unwrap();
        assert_eq!(layout.routes.len(), 2 * visits + 1);
        assert_eq!(layout.stopped.len(), 1);
        close(
            layout.remaining_power(&p.scene, p.nm),
            0.54 * (0.46f64 * 0.72).powi(visits as i32),
        );
        let theory = Cavity {
            mirrors: [0.46, 0.72],
            gap_mm: p.scene[2].pos.x - p.scene[1].pos.x,
            coherence,
        }
        .response(p.nm, visits)
        .unwrap();
        for (id, goal) in [(0, theory.reflected), (3, theory.transmitted)] {
            p.wave.train.folded.receiver = Some(id);
            p.wave.train.folded.arm = visits - 1;
            close(flux(&p), goal);
        }
    }
}

#[test]
fn resonant_ring_probe_reads_build_up_without_absorbing_the_through_beam() {
    let mut p = project(Example::Ring);
    for n in [1, 4, 12, 32] {
        p.wave.train.folded.visits = n;
        let tail = 0.6f64.powi(n as i32);
        p.wave.train.folded.receiver = Some(6);
        close(flux(&p), 4. * (1. - tail).powi(2));
        p.wave.train.folded.receiver = Some(7);
        close(flux(&p), (-1. + 1.6 * tail).powi(2));
    }
}

#[test]
fn a_pass_budget_must_be_explicit_and_walk_off_does_not_bypass_it() {
    let mut p = project(Example::FabryPerot);
    assert!(Layout::new(&p.scene, 0).err().unwrap().contains("Feedback"));
    assert!(Layout::new(&p.scene, MAX_VISITS + 1).is_err());
    p.wave.train.folded.visits = MAX_VISITS + 1;
    assert!(Project::decode(&serde_json::to_vec(&p).unwrap()).is_err());
    p.scene[2].angle = 0.001;
    let layout = Layout::new(&p.scene, 3).unwrap();
    assert_eq!(layout.routes.len(), 7);
    assert_eq!(layout.stopped.len(), 1);
    let a = layout
        .routes
        .iter()
        .find(|r| r.receiver() == 3 && r.0.len() == 7)
        .unwrap();
    assert!(a.projection(&p.scene).offset_mm.abs() > 0.001);
}

#[test]
fn a_protected_metal_fold_retains_the_complex_phase_of_both_reflected_axes() {
    let mut flat = Part::new(Flat, 28.);
    flat.angle = 47.;
    flat.finish.metal = true;
    let mut film = serde_json::to_value(flat.film).unwrap();
    film["count"] = 1.into();
    flat.film = serde_json::from_value(film).unwrap();
    let step = Step {
        id: 1,
        ray: Ray {
            p: flat.pos,
            d: V::x(),
        },
        distance: 0.,
        reflect: true,
    };
    let grid = Grid::new(64, 0.005, 610.).unwrap();
    let mut wave = Jones::polarized(Field::generate(grid, |_, _| C::from(1.)), 33., -13.);
    let before = wave.samples().next().unwrap();
    let cosine = flat.angle.to_radians().cos();
    let r = flat
        .film
        .response(1., flat.finish.index(grid.nm()), cosine, grid.nm())
        .ports
        .r;
    step.cross(&flat, &mut wave, &mut vec![], &false.into())
        .unwrap();
    let after = wave.samples().nth(32 * 64 + 32).unwrap();
    for j in 0..2 {
        assert!((after[j] - r[j] * before[j]).norm() < 1e-12);
        assert!((r[j] - flat.finish.mirror(grid.nm(), cosine)[j]).norm() > 0.1);
    }
}
