use super::model::{Mark, Paint, Polarization};
use super::*;
use clip_optics::{archive::Origin, mask::paint::Stroke};
use image::{Rgba, RgbaImage};
use std::sync::Arc;

fn input() -> Inputs {
    Inputs {
        photo: Some(Arc::new(RgbaImage::from_pixel(
            151,
            101,
            Rgba([210, 180, 120, 255]),
        ))),
        ..Default::default()
    }
}

#[test]
fn spatial_strokes_mix_stokes_components_and_preserve_rgb() {
    let state = Polarization {
        degree: 1.,
        axis: 0.,
        ellipticity: 45.,
    };
    let mark = Mark {
        shape: Stroke {
            radius_mm: 2.,
            points: vec![[0., 0.]],
            ..Default::default()
        },
        paint: Paint::State(state),
        amount: 1.,
    };
    let mut d = Design {
        marks: vec![mark.clone()],
        ..Default::default()
    };
    let run = |d: &Design| {
        render::render(d, &input(), false, &Default::default(), &false.into())
            .unwrap()
            .map
    };
    let a = run(&d);
    let center = 50 * 151 + 75;
    assert_eq!(a.origin, Origin::Painted);
    assert_eq!(a.pixels[center].i, a.pixels[center].v);
    assert_eq!(a.pixels[0].i, a.pixels[center].i);
    assert_eq!(a.pixels[0].v, [0.; 3]);
    d.marks.push(Mark {
        paint: Paint::State(Polarization {
            ellipticity: -45.,
            ..state
        }),
        amount: 0.5,
        ..mark
    });
    assert!(run(&d).pixels[center].degree() < 1e-6);
}

#[test]
fn layouts_validate_source_design_and_generated_maps_are_physical() {
    let mut p = super::super::Project::default();
    for (mode, origin) in [
        (Mode::Rendered, Origin::Generated),
        (Mode::Estimated, Origin::Estimated),
    ] {
        let d = &mut p.source_design;
        d.mode = mode;
        d.width = 128;
        d.relief = Relief::Plane;
        let result = render::render(d, &input(), true, &Default::default(), &false.into()).unwrap();
        assert_eq!(result.map.origin, origin);
        assert!(result.map.pixels.iter().any(|p| p.degree() > 0.01));
        let map = result.map.encode().unwrap();
        super::super::capture::solve::Map::decode(&map).unwrap();
        let json = serde_json::to_vec(&p).unwrap();
        assert_eq!(
            super::super::Project::decode(&json).unwrap().source_design,
            p.source_design
        );
    }
    p.source_design.illumination.tilt = 182.;
    assert!(super::super::Project::decode(&serde_json::to_vec(&p).unwrap()).is_err());
}

#[test]
fn dragging_an_axis_on_the_photo_changes_the_analyzer_response() {
    use egui::{pos2, vec2};
    use egui_kittest::{Harness, kittest::Queryable};
    let mut h = Harness::builder()
        .with_size(vec2(1200., 850.))
        .build_ui_state(
            |ui, (e, d, photo, save): &mut (Editor, Design, ImageInput, ToolExport)| {
                if e.pipeline.shown.is_none() {
                    e.pipeline.shown = Some(
                        job::compute(
                            ui.ctx(),
                            d,
                            input(),
                            false,
                            &Default::default(),
                            &false.into(),
                        )
                        .unwrap(),
                    );
                }
                layout::panes(ui, 800., 330., |left, right| {
                    egui::ScrollArea::vertical().show(left, |ui| e.controls(ui, d, photo, None));
                    e.canvas(right, d, save);
                });
            },
            (
                Editor::default(),
                Design::default(),
                ImageInput::default(),
                ToolExport::default(),
            ),
        );
    h.run_steps(3);
    h.get_by_label("Brush");
    let a = pos2(660., 440.);
    let b = pos2(860., 440.);
    super::super::drag_between(&mut h, a, b);
    let d = &h.state().1;
    assert_eq!(d.marks.len(), 1);
    assert!(d.marks[0].shape.points.len() >= 2);
    let r = render::render(d, &input(), false, &Default::default(), &false.into()).unwrap();
    assert!(
        r.map
            .pixels
            .iter()
            .any(|s| s.analyze(0.)[0] < 1e-6 && s.analyze(90.)[0] > 0.5)
    );
    h.get_by_label("Estimated").click();
    h.run_steps(3);
    h.get_by_label("Estimated depth");
    h.get_by_label("RGB normals");
}

#[test]
fn imported_height_normals_and_painted_materials_change_the_fresnel_state() {
    let mut d = Design {
        mode: Mode::Estimated,
        relief: Relief::Depth,
        groups: model::Groups::Mask,
        ambient: 1.,
        lamp: 0.,
        slope: 1.,
        ..Default::default()
    };
    let mut inputs = input();
    let run =
        |d: &Design, i: &Inputs| render::render(d, i, false, &Default::default(), &false.into());
    assert!(run(&d, &inputs).is_err());
    inputs.relief = Some(Arc::new(RgbaImage::from_fn(151, 101, |x, _| {
        let v = (x * 255 / 150) as u8;
        Rgba([v, v, v, 255])
    })));
    inputs.groups = Some(Arc::new(RgbaImage::from_fn(151, 101, |x, _| {
        let v = if x < 75 { 0 } else { 255 };
        Rgba([v, v, v, 255])
    })));
    let result = run(&d, &inputs).unwrap();
    let at = 50 * 151 + 25;
    let p = result.map.pixels[at];
    assert!(p.degree() > 0.01 && p.u[0].abs() < 1e-5);
    assert_ne!(p.q, result.map.pixels[at + 95].q);
    d.marks = vec![Mark {
        shape: Stroke {
            points: vec![[-29.7, 0.]],
            radius_mm: 3.,
            ..Default::default()
        },
        paint: Paint::Material(true),
        amount: 1.,
    }];
    let b = run(&d, &inputs).unwrap().map.pixels[at];
    assert_eq!(b.i, p.i);
    assert_ne!(b.q, p.q);
    d.marks[0].paint = Paint::Normal(model::Direction {
        azimuth: 45.,
        tilt: 55.,
    });
    let c = run(&d, &inputs).unwrap().map.pixels[at];
    assert!(c.q[0].abs() < 1e-5 && c.u[0].abs() > 1e-4);
    d.marks.clear();
    d.relief = Relief::Normals;
    inputs.relief = Some(Arc::new(RgbaImage::from_pixel(
        30,
        30,
        Rgba([160, 200, 214, 255]),
    )));
    assert!(run(&d, &inputs).unwrap().map.pixels[at].u[0].abs() > 1e-4);
}

#[test]
fn photo_radiance_profile_weights_launch_angles_and_keeps_normal_power() {
    let mut source = super::super::Project::default().scene[0].clone();
    let at = |s: &super::super::Part, t| {
        super::super::trace::Path::launch(s, s.photo_ray(0., t), 0., 550.)
            .light
            .i
    };
    let reference = at(&source, 0.);
    assert_eq!(at(&source, 1.), reference);
    source.light.cosine_power = 4.;
    assert_eq!(at(&source, 0.), reference);
    assert!((at(&source, 1.) - 0.25 * reference).abs() < 1e-9);
}

#[test]
fn painted_mode_resets_incompatible_brush_even_when_collapsed() {
    use egui_kittest::{Harness, kittest::Queryable};
    let d = Design {
        mode: Mode::Rendered,
        ..Default::default()
    };
    let mut e = Editor::default();
    e.brush.paint = Paint::Material(true);
    let mut h = Harness::builder()
        .with_size(egui::vec2(380., 2700.))
        .build_ui_state(
            |ui, (e, d, photo): &mut (Editor, Design, ImageInput)| e.controls(ui, d, photo, None),
            (e, d, ImageInput::default()),
        );
    h.get_by_label("Paint on the image").click();
    h.run_steps(3);
    h.get_by_label("Painted").click();
    h.run_steps(3);
    assert_eq!(h.state().1.mode, Mode::Painted);
    assert!(matches!(h.state().0.brush.paint, Paint::State(_)));
}
