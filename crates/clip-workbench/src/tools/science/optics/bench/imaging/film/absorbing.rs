use super::super::{
    super::{
        Emission,
        Kind::*,
        Project, V,
        branch::Mode,
        fresnel::Backing,
        lens::Prescription,
        light::Stokes,
        trace::{self, End},
    },
    train::Train,
};
use super::*;
use clip_optics::fresnel::dispersion::{Curve, NOBLE_METALS, Source as Model};

fn coating() -> Stack {
    let mut film = Stack {
        count: 3,
        ..Default::default()
    };
    film.layers[1] = [0.43, 19.];
    film.extinction[1] = 3.2;
    film
}

fn compare(a: Stokes, b: Stokes) {
    for (actual, expected) in [a.i, a.q, a.u, a.v].into_iter().zip([b.i, b.q, b.u, b.v]) {
        assert!((actual - expected).abs() < 1e-12, "{actual} vs {expected}");
    }
}

#[test]
fn legacy_coatings_remain_lossless_and_reversed_layers_are_numbered_from_air() {
    let legacy = Stack {
        count: 2,
        ..Default::default()
    };
    let value = serde_json::to_value(legacy).unwrap();
    assert!(value.get("extinction").is_none());
    assert_eq!(legacy, serde_json::from_value::<Stack>(value).unwrap());
    let mut p = Project::default();
    p.scene[1].film = coating();
    let mut encoded = serde_json::to_value(&p).unwrap();
    let decoded = Project::decode(&serde_json::to_vec(&encoded).unwrap()).unwrap();
    let film = decoded.scene[1].film;
    assert_eq!(film, coating());
    let reverse = film.response(1.53, C::from(1.), 0.49, 551.);
    assert_eq!(film.layer_index(0, 1.53), Some(2));
    assert_eq!(film.layer_index(2, 1.53), Some(0));
    assert_eq!(reverse.ports.cos_t, None);
    assert!(reverse.absorption[1][0] > 0.01);
    encoded["scene"][1]["film"]["extinction"][1] = (-0.1).into();
    assert!(Project::decode(&serde_json::to_vec(&encoded).unwrap()).is_err());
}

#[test]
fn both_ray_engines_and_history_use_the_same_opaque_coated_reflection() {
    let mut p = Project::default();
    p.scene[0].pos = V::zeros();
    p.scene[0].emission = Emission::SingleRay;
    p.scene[0].light.axis = 29.;
    p.scene[0].light.degree = 0.8;
    p.scene[0].light.ellipticity = -14.;
    let mut flat = Part::new(Flat, 40.);
    flat.angle = 45.;
    flat.finish.metal = true;
    flat.film = coating();
    p.scene[1] = flat;
    p.scene[2].pos = V::new(40., -45.);
    p.scene[2].angle = -90.;
    let [source, mirror, plate] = [&p.scene[0], &p.scene[1], &p.scene[2]];
    let nm = 546.1;
    let n = mirror.finish.index(nm);
    let response = mirror.film.response(1., n, 0.5f64.sqrt(), nm);
    let incident = Stokes::emit(source, 0., nm);
    let mut expected = incident;
    expected.apply(response.ports.r);
    assert!((0.01..0.99).contains(&expected.i));
    let path = trace::Path::launch(source, source.launch(0.), 0., nm);
    let mut plate_light = None;
    let mut first_contact = None;
    trace::walk(
        &p.scene,
        path,
        nm,
        |segment| {
            if segment.hit == Some(1) {
                first_contact = segment.surface(&p.scene, nm);
            }
        },
        |end, ray| {
            if matches!(end, End::Plate(_)) {
                plate_light = Some(ray.light);
            }
        },
    );
    let surface = first_contact.unwrap();
    assert_eq!(surface.boundary.backing, Backing::Metal(n));
    assert!(surface.transmitted.is_none());
    compare(surface.reflected.light, expected);
    compare(plate_light.unwrap(), expected);

    let train = Train::open(&p.scene, source, plate, &p.imaging);
    let ray = train.emit(V::zeros(), V::zeros(), 0.).unwrap();
    let mut routes = vec![];
    train.arrivals(ray, nm, incident, |a| routes.push(a.route));
    assert_eq!(routes.len(), 1);
    let replay = train.replay(ray, nm, incident, routes[0]).unwrap();
    compare(replay.hit.light, expected);
    let event = replay.legs[0].interface.as_ref().unwrap();
    assert_eq!(event.recorded_reflection(&replay.legs[1]), Some(true));
    assert_eq!(event.event.boundary.backing, Backing::Metal(n));
    compare(event.event.reflected.light, expected);
}

#[test]
fn sampling_uses_available_power_and_keeps_both_port_estimates_unbiased() {
    let c = coating().amplitudes([1., 1.51], 0.77, 551.);
    let mut mean = [0.; 2];
    let reference = [c.r, c.t].map(|a| 0.5 * (a[0].norm_sqr() + a[1].norm_sqr()));
    let survival = reference.iter().sum::<f64>();
    assert!((0.2..0.98).contains(&survival));
    for sample in 0..65536 {
        let weight = Mode::Sample.weights(c, sample as f64 / 65536., 3);
        assert!((weight[0] * reference[0] + weight[1] * reference[1] - survival).abs() < 1e-12);
        for i in 0..2 {
            mean[i] += weight[i] * reference[i] / 65536.;
        }
    }
    for i in 0..2 {
        assert!((mean[i] - reference[i]).abs() < 0.004);
    }
}

#[test]
fn sampled_layers_and_backing_are_independent_and_survive_json() {
    let mut project = Project::default();
    let mut flat = Part::new(Flat, 160.);
    flat.finish.metal = true;
    flat.film = coating();
    let metal = |i: usize| Curve::new(Model::Table(NOBLE_METALS[i].1.to_owned())).unwrap();
    flat.spectra.bulk[0] = Some(metal(0));
    flat.spectra.layers[1] = Some(metal(1));
    project.scene[1] = flat;
    let json = serde_json::to_vec(&project).unwrap();
    let copy = Project::decode(&json).unwrap();
    assert!(copy.scene == project.scene);
    let part = &copy.scene[1];
    let nm = 548.6;
    let face = super::super::super::fresnel::Boundary::mirror(part, 0.73, nm);
    assert_eq!(face.backing, Backing::Metal(C::new(0.43, 2.455)));
    let mut stack = part.film;
    stack.layers[1][0] = 0.06;
    stack.extinction[1] = 3.586;
    let expected = stack.response(1., C::new(0.43, 2.455), 0.73, nm).ports.r;
    assert_eq!(face.amplitudes().r, expected);
    assert_ne!(face.film, part.film_at(450.));
    project.scene[1].kind = Slab;
    assert!(Project::decode(&serde_json::to_vec(&project).unwrap()).is_err());
}

#[test]
fn cemented_glass_extinction_follows_the_incident_element_in_both_directions() {
    let mut project = Project::default();
    let mut p = Part::new(Thick, 160.);
    p.thick = 10.;
    p.light.tint = [230; 3];
    let mut glass = Prescription::from_part(&p);
    glass.set_layers(3);
    glass.joins = [0.1, 0.4];
    glass.faces = [Default::default(); 4];
    p.lens = Some(glass);
    let indices: [f64; 3] = [1.45, 1.76, 1.52];
    let rates = [0.01, 0.03, 0.14];
    p.spectra.bulk = std::array::from_fn(|i| {
        Some(
            Curve::new(Model::Formula {
                n: indices[i].to_string(),
                k: format!("{}*nm/(4*pi*1e6)", rates[i]),
            })
            .unwrap(),
        )
    });
    project.scene[1] = p;
    project.scene[0].limits.diagram = false;
    let scene = &project.scene;
    let src = &scene[0];
    let loss: f64 = 1. * rates[0] + 3. * rates[1] + 6. * rates[2];
    let mut expected = (-loss).exp() * 230. / 255.;
    let [a, b, c] = indices;
    for (i, j) in [(1., a), (a, b), (b, c), (c, 1.)] {
        expected *= 4. * i * j / (i + j).powi(2);
    }
    for nm in [432., 700.] {
        let mut expected_light = Stokes::emit(src, 0., nm);
        expected_light.scale(expected);
        for reverse in [false, true] {
            let mut ray = src.launch(0.);
            if reverse {
                ray.p = scene[2].pos;
                ray.d = -V::x();
            }
            let mut reached = None;
            trace::propagate(
                &scene[1..2],
                trace::Path::launch(src, ray, 0., nm),
                nm,
                |_, _, _| {},
                |end, path| {
                    if matches!(end, End::Escaped) {
                        reached = Some(path.light);
                    }
                },
            );
            compare(reached.unwrap(), expected_light);
        }
        let train = Train::build(scene, &project.imaging).unwrap();
        let ray = train.launch(V::zeros(), V::zeros(), 0.).unwrap();
        let incoming = Stokes::emit(src, 0., nm);
        compare(
            train.trace(ray, nm, incoming).unwrap().light,
            expected_light,
        );
        let mut reached = None;
        train.arrivals(ray, nm, incoming, |a| reached = Some(a.hit.light));
        compare(reached.unwrap(), expected_light);
    }
}
