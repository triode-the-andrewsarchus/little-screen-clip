use super::super::drag_between;
use super::*;
use clip_optics::archive::Origin;
use egui::{pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use std::time::{Duration, Instant};

fn wait(h: &mut Harness<'_, (Bench, ToolExport)>) {
    h.run_steps(3);
    let start = Instant::now();
    while !h.state().0.light_field.ready() {
        let lab = &h.state().0.light_field;
        assert!(lab.loader.error.is_none(), "{:?}", lab.loader.error);
        assert!(lab.pipeline.error.is_none(), "{:?}", lab.pipeline.error);
        assert!(start.elapsed() < Duration::from_secs(20), "timed out");
        std::thread::sleep(Duration::from_millis(10));
        h.step();
    }
}

#[test]
fn dragging_across_views_reorders_images_and_a_feature_slope_drives_focus() {
    let mut bench = Bench::default();
    bench.light_field.open();
    let mut h = Harness::builder()
        .with_size(vec2(1030., 780.))
        .build_ui_state(
            |ui, (b, s): &mut (Bench, ToolExport)| {
                b.light_field_editor(ui, ui.available_height(), s)
            },
            (bench, ToolExport::default()),
        );
    wait(&mut h);
    let plot = h.state().0.light_field.canvas.area.unwrap();
    // The blue chart shifts +13 pixels between successive cameras.
    let to = |x: f32, y: f32| {
        pos2(
            plot.left() + plot.width() * x / 384.,
            plot.top() + plot.height() * y,
        )
    };
    drag_between(&mut h, to(247., 0.1), to(299., 0.9));
    wait(&mut h);
    assert!((h.state().0.light_field.focus.z_mm + 10.).abs() < 0.01);
    h.get_by_label("Views").click();
    wait(&mut h);
    let lab = &h.state().0.light_field;
    let sheet = lab.sheet_view.area.unwrap();
    let first = lab.views.slots[0].clone().unwrap();
    let at = |col: f32| sheet.min + sheet.size() * vec2((col + 0.5) / 5., 0.1);
    drag_between(&mut h, at(0.), at(1.));
    wait(&mut h);
    let lab = &h.state().0.light_field;
    assert_eq!(lab.selected, 1);
    assert!(Arc::ptr_eq(&first, lab.views.slots[1].as_ref().unwrap()));
    h.get_by_label("Undo views").click();
    wait(&mut h);
    let lab = &h.state().0.light_field;
    assert!(Arc::ptr_eq(&first, lab.views.slots[0].as_ref().unwrap()));
    assert_eq!(lab.focus.z_mm.round(), -10.);
    h.get_by_label("Redo views").click();
    wait(&mut h);
    let lab = &h.state().0.light_field;
    assert!(Arc::ptr_eq(&first, lab.views.slots[1].as_ref().unwrap()));
    h.get_by_label("Use angular rays").click();
    h.run_steps(2);
    let bench = &h.state().0;
    assert!(bench.project.imaging.active);
    assert!(!bench.light_field.editing);
    let camera = bench.capture.source().unwrap();
    assert_eq!(camera.angular.unwrap().array().count, [5, 5]);
    assert!((bench.project.scene[0].half - 9.6).abs() < 1e-6);
}

#[test]
fn sheet_import_linearizes_each_rgb_view_and_rejects_a_misaligned_grid() {
    let mut lab = Lab::default();
    lab.views.array.count = [2, 2];
    lab.sheet = true;
    let input = image::RgbImage::from_fn(8, 6, |x, y| {
        image::Rgb([(60 + 40 * (x / 4) + 80 * (y / 3)) as u8; 3])
    });
    let mut file = std::io::Cursor::new(Vec::new());
    input.write_to(&mut file, image::ImageFormat::Png).unwrap();
    let load = |lab: &Lab| {
        lab.request().load(
            std::path::Path::new("array.png"),
            file.get_ref(),
            &false.into(),
        )
    };
    let data = load(&lab).unwrap();
    lab.views.install(data).unwrap();
    let s = lab.views.complete.as_ref().unwrap();
    assert_eq!(s.size(), [4, 3]);
    for (k, b) in [60, 100, 140, 180].into_iter().enumerate() {
        let level = egui::ecolor::linear_f32_from_gamma_u8(b);
        assert_eq!(s.frames()[k].at(5), [[level; 3], [0.; 3], [0.; 3], [0.; 3]]);
    }
    lab.views.array.count = [3, 2];
    assert!(load(&lab).is_err());
}

#[test]
fn mixed_measurements_cannot_replace_an_accepted_stokes_view() {
    let mut lab = Lab::default();
    let mut map = Map::new(
        [4, 4],
        vec![
            Pixel {
                i: [1.; 3],
                ..Default::default()
            };
            16
        ],
        Origin::MeasuredLinear,
    );
    let view = |lab: &Lab, map: &Map| lab.request().map_view(map, &false.into()).unwrap();
    lab.views.install(view(&lab, &map)).unwrap();
    lab.selected = 1;
    map.origin = Origin::MeasuredFull;
    assert!(lab.views.install(view(&lab, &map)).is_err());
    assert!(lab.views.slots[1].is_none());
    assert_eq!(
        lab.views.slots[0].as_ref().unwrap().origin(),
        Origin::MeasuredLinear
    );
}
