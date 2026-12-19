use super::*;

#[test]
fn point_settings_use_a_unit_unpolarized_default() {
    let incident = Session::default().incident;
    assert_eq!(controls::launch(incident), [1., 0., 0., 0.]);
}

fn request() -> Request {
    let mut p = Project::default();
    p.scene[0].emission = crate::tools::science::optics::bench::Emission::Photo;
    let mut retard = Part::new(Kind::Retarder, 198.);
    retard.light.axis = 35.;
    retard.light.delay = 152.;
    retard.light.gradient = 47.;
    retard.half = 26.;
    p.scene.push(retard);
    let panel = Panel {
        side: 64,
        ..Default::default()
    };
    Request {
        optics: panel.key(&p, V::new(0., 5.), None).optics,
        z_mm: 0.,
        flat: false,
        light: [1., 1., 0., 0.],
        origin: Some(archive::Origin::MeasuredLinear),
        analyzer: Axis::default(),
        drawing: Drawing::default(),
    }
}

#[test]
fn both_exports_preserve_grid_flux_polarization_and_measured_input_provenance() {
    let r = request()
        .prepare(&Context::default(), None, &false.into())
        .unwrap();
    let map = Map::decode(&r.stokes_map().encode().unwrap()).unwrap();
    assert_eq!(map.origin, archive::Origin::Generated);
    assert_eq!(map.simulation.unwrap().source, r.request.origin);
    let pitch = map.pitch_mm.unwrap();
    let (h, field) = archive::decode_field(&export::column(&r.focus, false, 0).unwrap()).unwrap();
    assert_eq!(field.grid(), r.focus.amplitude.grid());
    assert_eq!(h.pitch_mm, Some(pitch));
    assert!((field.power() - r.input_flux).abs() < 1e-10);
    for ((sample, pixel), raw) in field.samples().zip(&map.pixels).zip(&r.measurement.states) {
        for ((a, b), v) in clip_optics::field::jones::stokes(sample)
            .into_iter()
            .zip(pixel.state(None))
            .zip(raw)
        {
            assert!((a - b).abs() < a.abs() * 1e-5 + 1e-8);
            assert!((a * pitch * pitch - v).abs() < 1e-10);
        }
    }
    let (_, pupil) = archive::decode_field(&export::column(&r.focus, true, 0).unwrap()).unwrap();
    assert_eq!(pupil.grid(), r.focus.pupil.grid());
    assert!((pupil.power() - field.power()).abs() < 1e-10);
}

#[test]
fn analyzer_edits_keep_the_same_complex_field_and_focus_edits_keep_the_same_pupil() {
    let ctx = Context::default();
    let mut key = request();
    let solve = |k: Request, cache: Option<&Report>| k.prepare(&ctx, cache, &false.into()).unwrap();
    let a = solve(key.clone(), None);
    key.analyzer.angle_deg = 90.;
    let b = solve(key.clone(), Some(&a));
    assert!(Arc::ptr_eq(&a.focus, &b.focus));
    assert!(
        (a.measurement.response.gain + b.measurement.response.gain - a.input_flux).abs() < 1e-10
    );
    key.drawing.plane = Plane::Pupil;
    key.drawing.phase = true;
    let c = solve(key.clone(), Some(&b));
    assert!(Arc::ptr_eq(&c.measurement, &b.measurement));
    key.z_mm = 0.04;
    let d = solve(key.clone(), Some(&c));
    assert!(Arc::ptr_eq(&c.focus.pupil, &d.focus.pupil));
    assert!(!Arc::ptr_eq(&c.focus, &d.focus));
    key.optics.nm = 580.;
    let e = solve(key, Some(&d));
    assert!(!Arc::ptr_eq(&e.focus.pupil, &d.focus.pupil));
}

#[test]
fn normalized_photo_probe_reads_the_selected_color_at_the_chosen_field_point() {
    use crate::tools::science::optics::bench::capture::solve::Pixel;
    let mut k = request().optics;
    k.end = V::new(k.scene[0].half, -k.scene[0].half);
    k.fraction = 1.;
    let mut map = Map::new(
        [8, 4],
        vec![Pixel::default(); 32],
        archive::Origin::MeasuredFull,
    );
    map.pixels[6] = Pixel {
        i: [2., 0., 0.],
        v: [-2., 0., 0.],
        ..Pixel::default()
    };
    let (sample, pixel) = controls::photo_pixel(&map, &k, Some(0)).unwrap();
    assert_eq!(pixel, [6, 0]);
    assert_eq!(sample, [1., 0., 0., -1.]);
    assert!(controls::photo_pixel(&map, &k, Some(2)).is_err());
}

#[test]
fn split_focus_layout_separates_two_axes_at_a_common_detector() {
    use crate::tools::science::optics::bench::presets;
    let (group, index) = presets::SPLIT_SPOT;
    let p = presets::make(group, index);
    let mut panel = Panel::polarized(p.scene[0].light);
    panel.side = 128;
    let mut key = request();
    key.optics = panel.key(&p, V::zeros(), None).optics;
    key.light = controls::launch(panel.jones.incident);
    let cancel = AtomicBool::new(false);
    let f = key.propagate(None, &cancel).unwrap();
    let read = |angle_deg| {
        let a = Axis {
            angle_deg,
            ellipticity_deg: 0.,
        };
        let r = f.measure(key.light, Some(a), &cancel).unwrap();
        let peak = r
            .response
            .psf
            .samples()
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.re.total_cmp(&b.re))
            .unwrap()
            .0;
        assert!((r.response.gain - 0.5).abs() < 0.002);
        (peak, r.response.psf)
    };
    let (a, first) = read(45.);
    let (b, second) = read(-45.);
    let n = panel.side;
    assert_eq!(a, (n + 1) * (n / 2));
    assert_eq!(b % n, n / 2);
    assert!((8..=12).contains(&(b / n).abs_diff(n / 2)));
    assert!(first.samples()[b].re < first.samples()[a].re * 0.005);
    assert!(second.samples()[a].re < second.samples()[b].re * 0.005);
}
