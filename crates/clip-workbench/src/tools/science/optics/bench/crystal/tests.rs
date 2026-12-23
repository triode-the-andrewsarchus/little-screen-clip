use super::super::{
    presets,
    trace::{self, End, Path},
};
use super::*;

#[test]
fn direct_mode_preserves_total_internal_reflection() {
    for material in [Material::Calcite, Material::Aragonite] {
        let mut slab = Part::new(super::super::Kind::Slab, 30.);
        slab.crystal = Some(Plate {
            material,
            ..Plate::default()
        });
        let light = Stokes {
            i: 1.,
            q: 0.,
            u: 0.,
            v: 0.,
        };
        let entry = Contact::new(&slab, 550., Vec3::x(), Vec3::x(), None).unwrap();
        for arm in entry.branch(light, Mode::Direct, 0., 0).unwrap() {
            let oblique = Vec3::new(0.5, 0.75_f64.sqrt(), 0.);
            let exit = Contact::new(&slab, 550., arm.out.direction, oblique, arm.transit).unwrap();
            let outgoing = exit
                .branch(arm.out.light, Mode::Direct, 0., 1)
                .unwrap()
                .collect::<Vec<_>>();
            assert!(outgoing.iter().all(|ray| ray.reflected));
            let power = outgoing.iter().map(|ray| ray.out.light.i).sum::<f64>();
            assert!(
                (power - arm.out.light.i).abs() < 1e-8,
                "{material:?}: {power}"
            );
        }
    }
}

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
    let c = Contact::new(block, 550., d, block.axis().push(0.), None).unwrap();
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

#[test]
fn calcite_prism_and_curved_thick_lens_split_o_and_e_beams_and_conserve_flux() {
    // 1) Calcite prism splits unpolarized beam into two orthogonally polarized exiting beams.
    let mut prism_scene = [
        Part::new(super::super::Kind::Source, 0.),
        Part::new(super::super::Kind::Prism, 60.),
    ];
    prism_scene[0].limits.image = Mode::Enumerate;
    prism_scene[0].limits.threshold = 1e-9;
    prism_scene[1].apex = 26.;
    prism_scene[1].crystal = Some(Plate {
        material: Material::Calcite,
        axis_deg: 90.,
        ..Default::default()
    });
    assert!(prism_scene[1].valid_dims());
    let mut prism_proj = super::super::Project::default();
    prism_proj.scene = prism_scene.to_vec();
    let encoded = serde_json::to_vec(&prism_proj).unwrap();
    assert!(super::super::Project::decode(&encoded).is_ok());

    let mut path = Path::launch(&prism_scene[0], prism_scene[0].launch(0.), 0., 589.3);
    let mut escaped = vec![];
    let mut total_flux = 0.;
    trace::walk(
        &prism_scene,
        path,
        589.3,
        |_| {},
        |_, p| {
            total_flux += p.light.i;
            if p.ray.d.x > 0. && p.light.i > 0.1 {
                escaped.push((p.ray.d.y / p.ray.d.x, p.light));
            }
        },
    );
    assert!((total_flux - 1.).abs() < 1e-4, "total_flux={total_flux}");
    assert_eq!(escaped.len(), 2, "expected o and e exit rays: {escaped:?}");
    assert!(
        (escaped[0].0 - escaped[1].0).abs() > 0.05,
        "expected distinct o/e prism deflections: {escaped:?}"
    );
    assert!((escaped[0].1.q.abs() - escaped[0].1.i).abs() < 1e-4);
    assert!(escaped[0].1.q * escaped[1].1.q < 0.);

    // 2) Calcite curved biconvex thick lens focuses o and e rays to distinct axial focal distances.
    let mut lens_scene = [
        Part::new(super::super::Kind::Source, 0.),
        Part::new(super::super::Kind::Thick, 60.),
    ];
    lens_scene[0].limits.image = Mode::Enumerate;
    lens_scene[0].limits.threshold = 1e-9;
    lens_scene[1].radius = 120.;
    lens_scene[1].thick = 10.;
    lens_scene[1].crystal = Some(Plate {
        material: Material::Calcite,
        axis_deg: 90.,
        ..Default::default()
    });
    assert!(lens_scene[1].valid_dims());
    let mut lens_proj = super::super::Project::default();
    lens_proj.scene = lens_scene.to_vec();
    let encoded = serde_json::to_vec(&lens_proj).unwrap();
    assert!(super::super::Project::decode(&encoded).is_ok());
    let src = &lens_scene[0];
    let mut r_off = src.launch(0.);
    r_off.p.y = 8.;
    path = Path::launch(src, r_off, 0., 589.3);
    let mut lens_total = 0.;
    let mut crosses = vec![];
    trace::walk(
        &lens_scene,
        path,
        589.3,
        |_| {},
        |_, p| {
            lens_total += p.light.i;
            if p.ray.d.x > 0.5 && p.ray.d.y < -1e-4 && p.light.i > 0.2 {
                let x_focus = p.ray.p.x - p.ray.p.y * p.ray.d.x / p.ray.d.y;
                crosses.push(x_focus);
            }
        },
    );
    assert!((lens_total - 1.).abs() < 1e-4, "lens_total={lens_total}");
    assert_eq!(crosses.len(), 2, "expected o and e focal crossings");
    assert!(
        (crosses[0] - crosses[1]).abs() > 15.,
        "expected distinct o/e focal planes: {crosses:?}"
    );
}

#[test]
fn coated_calcite_slab_reduces_reflection_and_conserves_flux() {
    let mut bare_scene = presets::make(2, 15);
    let slab_idx = bare_scene
        .scene
        .iter()
        .position(|p| p.crystal.is_some())
        .unwrap();
    let trace_refl = |scene: &[Part]| -> (f64, f64) {
        let mut p = Path::launch(&scene[0], scene[0].launch(0.), 0., 550.);
        p.mode = Mode::Enumerate;
        let mut refl = 0.;
        let mut total = 0.;
        trace::walk(
            scene,
            p,
            550.,
            |_| {},
            |_, end_p| {
                total += end_p.light.i;
                if end_p.ray.d.x < 0. {
                    refl += end_p.light.i;
                }
            },
        );
        (refl, total)
    };
    let (r_bare, t_bare) = trace_refl(&bare_scene.scene);
    assert!((t_bare - 1.).abs() < 1e-5);
    bare_scene.scene[slab_idx].film = Default::default();
    bare_scene.scene[slab_idx].film = serde_json::from_str(
        r#"{"count":1,"layers":[[1.38,99.64],[1.7,80.88],[1.44,95.5],[2.05,67.07],[1.44,95.5],[2.05,67.07]]}"#,
    )
    .unwrap();
    let (r_coat, t_coat) = trace_refl(&bare_scene.scene);
    assert!((t_coat - 1.).abs() < 1e-5, "t_coat={t_coat}");
    assert!(
        r_coat < r_bare * 0.45,
        "expected coated calcite reflection reduction: bare={r_bare} coat={r_coat}"
    );
}

#[test]
fn biaxial_aragonite_splits_rays_out_of_plane_and_presets_load() {
    // 1) Calcite prism (2, 19) & Biaxial aragonite (2, 20) presets build, encode/decode, and split.
    let prism_proj = presets::make(2, 19);
    assert_eq!(prism_proj.scene[1].name(), "Crystal prism");
    let bia_proj = presets::make(2, 20);
    assert_eq!(bia_proj.scene[1].name(), "Biaxial crystal");
    for proj in [&prism_proj, &bia_proj] {
        assert!(proj.scene.iter().all(|p| p.valid_dims()));
        let bytes = serde_json::to_vec(proj).unwrap();
        assert!(super::super::Project::decode(&bytes).is_ok());

        let mut p = Path::launch(&proj.scene[0], proj.scene[0].launch(0.), 0., proj.nm);
        p.mode = Mode::Enumerate;
        let mut total = 0.;
        let mut plate_hits = vec![];
        trace::walk(
            &proj.scene,
            p,
            proj.nm,
            |_| {},
            |end, end_p| {
                if let End::Plate(_) = end {
                    plate_hits.push((end_p.ray.p.y, end_p.light));
                }
                total += end_p.light.i;
            },
        );
        assert!((total - 1.).abs() < 1e-4, "total={total}");
        assert!(
            plate_hits.len() >= 2,
            "expected two polarized hits: {plate_hits:?}"
        );
        plate_hits.sort_by(|a, b| b.1.i.total_cmp(&a.1.i));
        assert!(
            plate_hits[0].1.i > 0.3 && plate_hits[1].1.i > 0.3,
            "expected two main split beams: {plate_hits:?}"
        );
        assert!(
            (plate_hits[0].0 - plate_hits[1].0).abs() > 0.25,
            "expected spatial separation on detector: {plate_hits:?}"
        );
    }

    // 2) Verify 3D out-of-plane walk-off in the tilted + rolled biaxial aragonite crystal.
    let part = &bia_proj.scene[1];
    let n = part.axis().push(0.);
    let contact = Contact::new(part, bia_proj.nm, n, n, None).unwrap();
    let arms = contact
        .arms(Stokes {
            i: 1.,
            q: 0.,
            u: 0.,
            v: 0.,
        })
        .unwrap();
    assert!(
        arms[1].direction.z.abs() > 1e-3 || arms[2].direction.z.abs() > 1e-3,
        "expected out-of-plane 3D walk-off in rotated biaxial aragonite: {arms:?}"
    );
}
