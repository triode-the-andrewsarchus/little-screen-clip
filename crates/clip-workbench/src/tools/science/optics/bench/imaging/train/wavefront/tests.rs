use super::super::super::super::Project;
use super::*;

fn on_axis(p: &Project) -> Pupil {
    let train = Train::build(&p.scene, &p.imaging).unwrap();
    Sampler::new(&train)
        .unwrap()
        .sample(V::zeros(), 550., 128, &false.into())
        .unwrap()
}

#[test]
fn off_axis_one_to_one_camera_is_stigmatic_in_paraxial_phase_and_ray_space() {
    let p = Project::default();
    let t = Train::build(&p.scene, &p.imaging).unwrap();
    let s = Sampler::new(&t).unwrap();
    assert_eq!(s.model, Model::Paraxial);
    let field = V::new(3., -8.);
    let pupil = s.sample(field, 550., 128, &false.into()).unwrap();
    assert!(pupil.statistics(0.).rms_um < 1e-8);
    assert!((V::from(pupil.position(0.)) + field).norm() < 1e-9);
    assert!(pupil.intercepts(0.).all(|([x, y], _)| x.hypot(y) < 1e-9));
    assert!((pupil.response(0., false).unwrap().strehl - 1.).abs() < 1e-9);
    let physical = 2. * p.scene[1].half / 140. / 0.00055;
    assert!((pupil.cutoff() / physical - 1.).abs() < 0.04);
    assert!(s.sample(field, 550., 128, &true.into()).is_err());
}
#[test]
fn shifting_the_physical_plate_matches_virtual_scan_in_wavefront_and_contrast() {
    let p = Project::default();
    let dz = 0.009;
    let measure = |p: &Project, z: f64| {
        let pupil = on_axis(p);
        let mtf = pupil
            .response(z, false)
            .unwrap()
            .transfer(120., 0., 0.)
            .unwrap()
            .norm();
        (pupil.statistics(z).rms_um, mtf)
    };
    let a = measure(&p, dz);
    let mut p = p;
    p.scene[2].pos.x += dz;
    let b = measure(&p, 0.);
    assert!(
        (a.0 - b.0).abs() < 1e-8 && (a.1 - b.1).abs() < 1e-8,
        "{a:?} {b:?}"
    );
}

#[test]
fn axial_path_counts_thick_glass_and_interface_loss() {
    let mut p = Project::default();
    let mut glass = Part::new(Thick, 160.);
    glass.half = 10.;
    glass.thick = 9.;
    p.scene[1] = glass;
    let t = Train::build(&p.scene, &p.imaging).unwrap();
    let n = p.scene[1].ior(550.);
    let sampler = Sampler::new(&t).unwrap();
    assert_eq!(sampler.model, Model::Refracted);
    assert!(!sampler.coating && !sampler.mixed);
    let ray = sampler.trace(V::zeros(), V::zeros(), 550.).unwrap();
    assert!((ray.path_mm - 280. - 9. * (n - 1.)).abs() < 1e-10);
    let r = ((n - 1.) / (n + 1.)).powi(2);
    assert!((ray.power - (1. - r).powi(2)).abs() < 1e-10);
    let pupil = sampler
        .sample(V::zeros(), 550., 128, &false.into())
        .unwrap();
    assert!(pupil.statistics(0.).rms_um > 0.05);
}

#[test]
fn blocker_changes_the_angular_pupil_and_scattering_is_explicitly_rejected() {
    let mut p = Project::default();
    let mut block = Part::new(Blocker, 159.);
    block.half = p.scene[1].half / 2.;
    p.scene.push(block);
    let pupil = on_axis(&p);
    assert!((pupil.power() - 0.75).abs() < 0.02);
    p.scene[3] = Part::new(Diffuser, 159.);
    let t = Train::build(&p.scene, &p.imaging).unwrap();
    assert!(Sampler::new(&t).is_err());
}

#[test]
fn disk_quadrature_remains_normalized_off_axis_and_records_blocked_fields() {
    let mut p = Project::default();
    p.scene[0].half_angle = 60.;
    let t = Train::build(&p.scene, &p.imaging).unwrap();
    let s = Sampler::new(&t).unwrap();
    let field = V::new(31.5, -21.);
    for n in [32, 64, 128, 256] {
        let pupil = s.sample(field, 550., n, &false.into()).unwrap();
        assert!(
            (pupil.power() - 1.).abs() < 1e-11,
            "{} for {n}",
            pupil.power()
        );
    }
    p.scene[0].half_angle = 2.;
    let t = Train::build(&p.scene, &p.imaging).unwrap();
    let s = Sampler::new(&t).unwrap();
    assert!(
        s.field_point(field, 550., 64, &false.into())
            .unwrap()
            .is_none()
    );
    assert!(s.sample(field, 550., 64, &false.into()).is_err());
}
