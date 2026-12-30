use super::super::load;
use super::*;
use little_clip_core::geography::basemap::ProjectionMode;

#[test]
fn layered_maps_keep_feature_ids_when_filtering() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../little-clip-core/tests/fixtures/geography/harbor.osm");
    let mut viewer = Viewer::load(&path, &AtomicBool::new(false)).unwrap();
    viewer.select_layer(Some(0));
    assert_eq!(viewer.layer_indices(), Some(&[1][..]));
    assert_eq!(viewer.selected, 1);
    let features: Vec<Arc<str>> = viewer
        .document
        .features
        .iter()
        .map(|f| f.name.as_str().into())
        .collect();
    let hit = finder::search(
        "shore road",
        None,
        None,
        None,
        &features,
        &AtomicBool::new(false),
    )
    .into_iter()
    .find(|hit| matches!(hit.target, finder::Target::Feature(_)))
    .unwrap();
    viewer.apply_found(hit, &egui::Context::default());
    assert!(viewer.layer_indices().is_none());
    assert_eq!(viewer.document.features[viewer.selected].name, "Shore Road");
}

#[test]
fn empty_documents_can_render_the_feature_details_panel() {
    let mut viewer = Viewer::explorer(AppConfig::default());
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
    let summary = load(&path, &AtomicBool::new(false)).unwrap().1;
    assert_eq!(summary.document.features[0].dose_rate, Some([0.06, 0.17]));

    let mut viewer = Viewer::load(&path, &AtomicBool::new(false)).unwrap();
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
    let summary = data.unwrap().1;
    assert!(summary.document.samples <= 512);
    assert_eq!(summary.document.features[1].name, "Ferry route");
    let mut viewer = Viewer::load(&path, &AtomicBool::new(false)).unwrap();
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
    assert_eq!(cancelled.err().unwrap(), "Geography opening cancelled");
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
    let summary = data.unwrap().1;
    assert_eq!(summary.document.features[0].kind, Kind::Polygon);
    assert_eq!(summary.document.features[0].paths.len(), 2);
    assert!(summary.document.samples <= 512);
    let mut viewer = Viewer::load(&path, &AtomicBool::new(false)).unwrap();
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

#[test]
fn assets_modal_renders_all_tabs_and_filters_licenses() {
    let mut viewer = Viewer::explorer(AppConfig::default());
    viewer.assets_job = None;
    viewer.show_assets_panel = true;
    let palette =
        crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
    let colors = WorkbenchColors::from_palette(&palette);
    let ctx = egui::Context::default();
    crate::ui_ext::configure_workbench_style(&ctx);

    fn collect_texts(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
            egui::Shape::Vec(shapes) => {
                for s in shapes {
                    collect_texts(s, out);
                }
            }
            _ => {}
        }
    }

    let extract_texts = |output: &egui::FullOutput| -> Vec<String> {
        let mut out = Vec::new();
        for clipped in &output.shapes {
            collect_texts(&clipped.shape, &mut out);
        }
        out
    };

    let render_modal_texts = |viewer: &mut Viewer| -> Vec<String> {
        let mut last = None;
        for _ in 0..2 {
            last = Some(clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 720.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|_ui| {
                        viewer.assets_modal(ctx, &palette, colors, true);
                    });
                },
            ));
        }
        extract_texts(&last.unwrap())
    };

    for tab in [
        AssetsDialogTab::BaseMaps,
        AssetsDialogTab::Terrain,
        AssetsDialogTab::Astronomy,
        AssetsDialogTab::Licenses,
    ] {
        viewer.assets_tab = tab;
        let texts = render_modal_texts(&mut viewer);
        assert!(
            texts.iter().any(|t| t == "Offline Assets & Licenses"),
            "{tab:?}: {texts:?}"
        );
        match tab {
            AssetsDialogTab::BaseMaps => assert!(
                texts.iter().any(|t| t == "Natural Earth & Cities"),
                "{texts:?}"
            ),
            AssetsDialogTab::Terrain => assert!(
                texts.iter().any(|t| t == "GEBCO 15″ Global Terrain"),
                "{texts:?}"
            ),
            AssetsDialogTab::Astronomy => assert!(
                texts.iter().any(|t| t == "Sky & Earth Night Lighting"),
                "{texts:?}"
            ),
            AssetsDialogTab::Licenses => {
                assert!(
                    texts.iter().any(|t| t == "EARTH BASEMAPS & TERRAIN")
                        && texts.iter().any(|t| t == "Natural Earth"),
                    "{texts:?}"
                );
            }
        }
    }

    viewer.assets_tab = AssetsDialogTab::Licenses;
    viewer.license_filter = "Stellarium".into();
    let filtered_texts = render_modal_texts(&mut viewer);
    assert!(
        filtered_texts
            .iter()
            .any(|t| t == "Stellarium Modern Figures"),
        "{filtered_texts:?}"
    );
    assert!(!filtered_texts.iter().any(|t| t == "Natural Earth"));

    viewer.license_filter = "zzzz-no-such-source".into();
    let empty_texts = render_modal_texts(&mut viewer);
    assert!(
        empty_texts.iter().any(|t| t == "No matching sources"),
        "{empty_texts:?}"
    );

    let esc_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1000.0, 720.0),
        )),
        events: vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    let _ = clip_ui::test_support::run_frame(&ctx, esc_input, |ctx| {
        ctx.root_ui(|ui| {
            let mut close = false;
            viewer.ui(ui, &mut close, &palette);
            assert!(!close, "Escape should close assets modal before viewer");
        });
    });
    assert!(!viewer.show_assets_panel);
}

#[test]
fn earth_toolbar_renders_cleanly_in_both_appearances() {
    for appearance in [
        little_clip_core::config::WorkbenchAppearance::Dark,
        little_clip_core::config::WorkbenchAppearance::Light,
    ] {
        let mut viewer = Viewer::explorer(AppConfig::default());
        let palette = crate::ui_appearance::palette(appearance);
        let ctx = egui::Context::default();
        crate::ui_ext::configure_workbench_style(&ctx);
        let output = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 120.0),
                )),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        viewer.earth_toolbar(ui, &palette, true);
                    });
                });
            },
        );
        let texts: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        for label in ["Auto 3D→2D", "2D Map", "3D Globe", "Day and night"] {
            assert!(texts.iter().any(|t| t == label), "{texts:?}");
        }
        assert!(texts.iter().any(|t| t.starts_with("Layers (")), "{texts:?}");
        assert!(texts.iter().any(|t| t == "Assets & Licenses…"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "Fit map"), "{texts:?}");
    }
}

#[test]
fn planet_guide_is_scoped_to_a_focused_world() {
    let ctx = egui::Context::default();
    let mut viewer = Viewer::explorer(AppConfig::default());
    assert!(viewer.planet_guide.is_none());
    viewer.select_solar_target(solar::EARTH, &ctx);
    assert!(viewer.planet_guide.is_some());
    viewer.return_to_map();
    assert!(viewer.planet_guide.is_none());
    viewer.select_solar_target(699, &ctx);
    assert!(viewer.planet_guide.is_some());
    viewer.open_solar_system(699, &ctx);
    assert!(viewer.planet_guide.is_none());
    viewer.select_solar_target(499, &ctx);
    viewer.fit_document();
    assert!(viewer.planet_guide.is_none());
}

#[test]
fn hubble_requires_a_find_selection_in_this_viewer() {
    let ctx = egui::Context::default();
    let mut viewer = Viewer::explorer(AppConfig::default());
    let mut results = finder::search(
        "Hubble",
        None,
        None,
        None,
        &[],
        &std::sync::atomic::AtomicBool::new(false),
    );
    assert!(!viewer.hubble_selected);
    viewer.apply_found(results.remove(0), &ctx);
    viewer.select_solar_target(solar::EARTH, &ctx);
    assert!(viewer.hubble_selected);
    assert!(!Viewer::explorer(AppConfig::default()).hubble_selected);
}

#[test]
fn eagle_inspector_and_lunar_map_link_to_each_other() {
    let ctx = egui::Context::default();
    let mut viewer = Viewer::explorer(AppConfig::default());
    viewer
        .heliocentric_system(&ctx)
        .select_mission(&solar::missions::EAGLE);
    let colors = WorkbenchColors::from_palette(&AppPalette::default());
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200., 850.));
    let frame = |viewer: &mut Viewer, events| {
        let input = egui::RawInput {
            screen_rect: Some(rect),
            events,
            ..Default::default()
        };
        clip_ui::test_support::run_frame(&ctx, input, |ctx| {
            ctx.root_ui(|ui| {
                if !viewer.paint_astronomy(ui, colors) {
                    let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
                    viewer.paint_tranquility_base(ui, &response);
                }
            });
        })
    };
    let click = |pos| {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        vec![egui::Event::PointerMoved(pos), button(true), button(false)]
    };
    for _ in 0..3 {
        frame(&mut viewer, vec![]);
    }
    let scene = frame(&mut viewer, vec![]);
    let site = scene
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) if text.galley.text() == "View site on Moon" => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            _ => None,
        })
        .expect("Eagle should offer the lunar site");
    frame(&mut viewer, click(site));
    let moon = viewer.moon_camera.expect("switched to the lunar map");
    assert_eq!(
        [moon.center_lat, moon.center_lon],
        solar::missions::TRANQUILITY_BASE
    );
    frame(&mut viewer, vec![]);
    frame(&mut viewer, click(rect.center()));
    assert!(viewer.solar_system.is_some() && viewer.moon_camera.is_none());
}

#[test]
fn fit_preview_and_full_view_draw_all_four_sensor_channels() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../little-clip-core/tests/fixtures/geography/harbor.fit");
    let token = AtomicBool::new(false);
    let (detail, preview) = load(&path, &token).unwrap();
    assert_eq!(detail, "FIT · 46 positions · 4 plots");
    let viewer = Viewer::load(&path, &token).unwrap();
    let ctx = egui::Context::default();
    let colors = WorkbenchColors::from_palette(&AppPalette::default());
    for (doc, units, height) in [
        (&preview.document, None, 56.0),
        (
            &viewer.document,
            Some(little_clip_core::geography::units::Units::Metric),
            160.0,
        ),
    ] {
        let output = clip_ui::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
            ctx.root_ui(|ui| {
                let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(840.0, height));
                activity::paint(ui, rect, &doc.activity_plots, colors, units);
            });
        });
        for (label, color) in [
            ("Elevation", colors.success),
            ("Heart rate", colors.danger),
            ("Cadence", colors.link),
            ("Speed", colors.accent),
        ] {
            assert!(output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().starts_with(label))), "{label}");
            assert!(output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::LineSegment{stroke, ..} if stroke.color == color)), "{label}");
        }
    }
}
