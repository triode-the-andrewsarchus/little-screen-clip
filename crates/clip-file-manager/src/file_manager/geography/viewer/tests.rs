use super::super::load;
use super::*;
use little_clip_core::geography::basemap::ProjectionMode;

#[test]
fn empty_documents_can_render_the_feature_details_panel() {
    let mut viewer = Viewer::for_photos(AppConfig::default());
    let palette = AppPalette::default();
    let ctx = egui::Context::default();
    let _ = clip_ui::test_support::run_frame(
        &ctx,
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(600.0, 480.0),
            )),
            ..Default::default()
        },
        |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| viewer.details(ui, &palette));
            })
        },
    );
}

#[test]
fn radiacode_preview_and_both_projections_draw_dose_colors() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../little-clip-core/tests/fixtures/geography/survey.rctrk");
    let summary = load(&path, &AtomicBool::new(false)).geography.unwrap();
    assert_eq!(summary.document.features[0].dose_rate, Some([0.06, 0.17]));

    let mut viewer = Viewer::load(&path).unwrap();
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0));
    let ctx = egui::Context::default();
    let colors = WorkbenchColors::from_palette(&crate::ui_appearance::palette(
        little_clip_core::config::WorkbenchAppearance::Dark,
    ));
    let scale = radiation::DoseScale([0.06, 0.17]);
    for mode in [ProjectionMode::Map2D, ProjectionMode::Globe3D] {
        viewer.camera.mode = mode;
        let output = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        viewer.overlay.paint_copy(
                            ui.painter(),
                            overlay::Projection {
                                camera: &viewer.camera,
                                rect,
                                offset: 0.0,
                                draped: None,
                            },
                            Some(0),
                            colors,
                            None,
                        );
                    })
                });
            },
        );
        let outline_index = output
            .shapes
            .iter()
            .position(|shape| {
                matches!(&shape.shape,
                    egui::Shape::Path(path) if path.stroke.color == egui::epaint::ColorMode::Solid(egui::Color32::BLACK)
                        && path.stroke.width > 4.5 && path.points.len() == 4
                )
            })
            .expect("Thin black outline should trace the whole route");
        for rate in [0.06_f64.midpoint(0.08), 0.17_f64.midpoint(0.15)] {
            assert!(
                output.shapes[outline_index + 1..]
                    .iter()
                    .any(|shape| matches!(&shape.shape,
                        egui::Shape::Path(path) if path.stroke.color == egui::epaint::ColorMode::Solid(scale.color(rate))
                    )),
                "Missing dose color for {rate} in {mode:?}"
            );
        }
    }
}

#[test]
fn sampled_folder_features_and_viewer_selection_keep_source_indices() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../little-clip-core/tests/fixtures/geography/harbor.gpx");
    let data = load(&path, &AtomicBool::new(false));
    let summary = data.geography.unwrap();
    assert!(summary.document.samples <= 512);
    assert_eq!(summary.document.features[1].name, "Ferry route");
    let mut viewer = Viewer::load(&path).unwrap();
    viewer.select(1);
    assert_eq!(
        viewer.document.features[viewer.selected].name,
        "Ferry route"
    );
    assert_eq!(
        viewer
            .sample(viewer.current.unwrap())
            .unwrap()
            .point
            .elevation,
        Some(0.0)
    );
    let cancelled = load(&path, &AtomicBool::new(true));
    assert!(cancelled.geography.is_none());
    assert_eq!(cancelled.detail, "Geography opening cancelled");
    assert!(
        (little_clip_core::file_format::Format::for_path(Path::new("TRACK.GPX"))
            == Some(little_clip_core::file_format::Format::Geography))
    );
}
#[test]
fn geojson_preview_and_null_geometry_selection_preserve_source_order() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../little-clip-core/tests/fixtures/geography/harbor.geojson");
    assert!(
        (little_clip_core::file_format::Format::for_path(Path::new("MAP.GEOJSON"))
            == Some(little_clip_core::file_format::Format::Geography))
    );
    let data = load(&path, &AtomicBool::new(false));
    let summary = data.geography.unwrap();
    assert_eq!(summary.document.features[0].kind, Kind::Polygon);
    assert_eq!(summary.document.features[0].paths.len(), 2);
    assert!(summary.document.samples <= 512);
    let mut viewer = Viewer::load(&path).unwrap();
    viewer.select(3);
    assert_eq!(
        viewer.document.features[viewer.selected].name,
        "Unplaced record"
    );
    assert!(viewer.current.is_none());
    viewer.select(1);
    assert_eq!(
        viewer
            .sample(viewer.current.unwrap())
            .unwrap()
            .point
            .elevation,
        Some(12.0)
    );
}
