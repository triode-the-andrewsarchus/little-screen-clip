use super::{
    super::{Project, V, light::Stokes, plate::Quality, presets},
    Input, expose,
    train::{Train, pupil_sample},
};
use image::{GrayImage, Rgba, RgbaImage};
use std::sync::atomic::AtomicBool;

#[test]
fn skew_rays_meet_at_twice_the_focal_length() {
    let p = Project::default();
    let t = Train::build(&p.scene, &p.imaging).unwrap();
    let obj = V::new(10., -8.);
    for i in 0..32 {
        let ray = t.launch(obj, pupil_sample(i, 32), 0.).unwrap();
        let hit = t
            .trace(ray, 550., Stokes::emit(t.source, 0., 550.))
            .unwrap();
        assert!((hit.point + obj).norm() < 1e-9);
    }
}

#[test]
fn shaped_pupil_rotates_and_limits_area() {
    let mut p = Project::default();
    let count = |p: &Project| {
        let t = Train::build(&p.scene, &p.imaging).unwrap();
        let mut extent = V::zeros();
        let mut n = 0;
        for i in 0..2000 {
            let ray = t.launch(V::zeros(), pupil_sample(i, 2000), 0.).unwrap();
            if let Some(hit) = t.trace(ray, 550., Stokes::emit(t.source, 0., 550.)) {
                extent = extent.sup(&hit.slope.abs());
                n += 1;
            }
        }
        (extent, n)
    };
    p.imaging.blades = 4;
    p.imaging.squeeze = 0.5;
    let (a, n) = count(&p);
    assert!((610..665).contains(&n) && a.x > 1.9 * a.y);
    p.imaging.rotation = 90.;
    let (b, _) = count(&p);
    assert!(b.y > 1.9 * b.x);
}

#[test]
fn plate_inverts_only_vertical_axis_and_depth_defocuses_point() {
    let p = Project::default();
    let mut photo = RgbaImage::new(81, 81);
    photo.put_pixel(32, 29, Rgba([255; 4]));
    let cancel = AtomicBool::new(false);
    let render = |depth| {
        expose(
            &p.scene,
            &p.imaging,
            Input {
                photo: &photo,
                map: None,
                depth,
            },
            None,
            Quality::Full,
            &cancel,
        )
    };
    let sharp = render(None).unwrap().pixels;
    assert!(sharp[(32, 51)][0] > 220);
    let depth = GrayImage::from_pixel(81, 81, image::Luma([255]));
    let blurred = render(Some(&depth)).unwrap().pixels;
    assert!(blurred[(32, 51)][0] < 100);
    assert!(blurred.pixels().filter(|v| v[0] > 10).count() > 8);
    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(render(None).is_none());
}

#[test]
fn assemblies_pass_axial_rays_in_three_dimensions() {
    for i in 0..presets::GROUPS[5].1.len() {
        let p = presets::make(5, i);
        let t = Train::build(&p.scene, &p.imaging).unwrap();
        let hit = t
            .trace(
                t.launch(V::zeros(), V::zeros(), 0.).unwrap(),
                546.,
                Stokes::emit(t.source, 0., 546.),
            )
            .unwrap();
        assert!(hit.point.norm() < 1e-6 && hit.flux > 0.);
    }
}
