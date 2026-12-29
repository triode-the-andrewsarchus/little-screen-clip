use super::*;

fn render_studio_keys(
    ctx: &egui::Context,
    state: &mut PdfEditorState,
    palette: &little_clip_core::palette::AppPalette,
    keys: impl IntoIterator<Item = (egui::Key, egui::Modifiers)>,
) -> egui::FullOutput {
    clip_ui::test_support::run_frame(
        ctx,
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 800.0),
            )),
            events: keys
                .into_iter()
                .map(|(key, modifiers)| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                })
                .collect(),
            ..Default::default()
        },
        |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default()
                    .show(ui, |ui| state.render_ui(ui, ctx, palette, &mut false));
            });
        },
    )
}

#[test]
fn paged_view_shortcuts_work_on_open_and_respect_text_focus() {
    use egui::Key;

    for source in [PageSource::Pdf, PageSource::Notebook] {
        let ctx = egui::Context::default();
        let palette =
            crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
        let mut state = raster_state(4, 16);
        state.source = source;
        let mut frame = |key, modifiers, expected| {
            render_studio_keys(&ctx, &mut state, &palette, [(key, modifiers)]);
            assert_eq!(state.selected_page, Some(expected), "{key:?}");
        };
        for (key, page) in [
            (Key::ArrowDown, 2),
            (Key::ArrowRight, 3),
            (Key::ArrowUp, 2),
            (Key::ArrowLeft, 1),
            (Key::ArrowLeft, 1),
            (Key::End, 4),
            (Key::ArrowDown, 4),
            (Key::Home, 1),
        ] {
            frame(key, egui::Modifiers::NONE, page);
        }
        frame(Key::End, egui::Modifiers::SHIFT, 1);

        if source == PageSource::Pdf {
            frame(Key::F, egui::Modifiers::CTRL, 1);
            assert!(ctx.egui_wants_keyboard_input());
            frame(Key::End, egui::Modifiers::NONE, 1);
            frame(Key::ArrowDown, egui::Modifiers::NONE, 1);
        }
    }
}

#[test]
fn notebook_view_omits_pdf_tools_and_ignores_their_shortcuts_in_both_themes() {
    for appearance in [
        little_clip_core::config::WorkbenchAppearance::Dark,
        little_clip_core::config::WorkbenchAppearance::Light,
    ] {
        let ctx = egui::Context::default();
        let palette = crate::ui_appearance::palette(appearance);
        let mut state = raster_state(2, 16);
        state.source = PageSource::Notebook;
        let keys = [
            (egui::Key::R, egui::Modifiers::NONE),
            (egui::Key::Delete, egui::Modifiers::NONE),
            (egui::Key::T, egui::Modifiers::NONE),
            (egui::Key::F, egui::Modifiers::CTRL),
        ];
        let output = render_studio_keys(&ctx, &mut state, &palette, keys);
        let labels = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) => Some(text.galley.text()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        for forbidden in [
            "Okular",
            "Rotate [R]",
            "Delete [Del]",
            "Find [Ctrl+F]",
            "OCR",
            "Contents",
        ] {
            assert!(
                !labels.contains(forbidden),
                "Notebook exposed {forbidden}: {labels}"
            );
        }
        assert!(!state.edit_in_progress);
        assert!(state.document_tools.layout.is_none());
        assert!(state.document_tools.layout_error.is_none());
        assert!(state.navigation.right.is_none());
        assert!(matches!(state.navigation.left, navigation::LeftTab::Pages));
        assert_eq!(state.selected_page, Some(1));
    }
}

#[test]
fn pdf_selection_and_error_labels_meet_contrast_in_both_appearances() {
    for appearance in [
        little_clip_core::config::WorkbenchAppearance::Dark,
        little_clip_core::config::WorkbenchAppearance::Light,
    ] {
        let palette = crate::ui_appearance::palette(appearance);
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(&palette);
        for (surface, preferred) in [
            (colors.panel, colors.accent),
            (colors.recessed, colors.danger),
        ] {
            let foreground =
                crate::ui_ext::contrast_text_c32_on(surface, surface, Some(preferred), &palette);
            assert!(
                little_clip_core::palette::contrast_ratio(
                    (surface.r(), surface.g(), surface.b()),
                    (foreground.r(), foreground.g(), foreground.b()),
                ) >= 4.5,
                "{appearance:?} PDF custom label lacks contrast"
            );
        }
    }
}

#[test]
fn pdf_sibling_panes_stay_inside_compact_and_wide_hosts() {
    for host_size in [Vec2::new(1177.0, 662.0), Vec2::new(1766.0, 993.0)] {
        let ctx = egui::Context::default();
        crate::ui_ext::configure_workbench_style(&ctx);
        let palette =
            crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(&palette);
        let mut state = raster_state(0, 16);
        for right in [
            None,
            Some(navigation::RightTab::Find),
            Some(navigation::RightTab::Ocr),
        ] {
            state.navigation.right = right;
            let host = egui::Rect::from_min_size(egui::Pos2::ZERO, host_size);
            let mut panes = Vec::new();
            let mut pane_width_budget = 0.0;
            let output = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(host),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            pane_width_budget = ui.available_width()
                                - 24.0
                                - crate::shell::StudioPanelLayout::default().gap
                                    * if right.is_some() { 2.0 } else { 1.0 };
                            state.render_ui(ui, ctx, &palette, &mut false);
                        })
                    });
                },
            );
            for clipped in &output.shapes {
                if let egui::epaint::Shape::Rect(rect) = &clipped.shape
                    && rect.fill == colors.recessed
                    && rect.rect.height() > 100.0
                {
                    panes.push(rect.rect);
                }
            }
            panes.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
            assert_eq!(
                panes.len(),
                if right.is_some() { 3 } else { 2 },
                "expected docked pane frames at {host_size:?}"
            );
            assert!(
                panes
                    .windows(2)
                    .all(|pair| pair[0].right() < pair[1].left()),
                "panes overlap: {panes:?}"
            );
            assert!(panes.iter().all(|pane| host.contains_rect(*pane)));
            let pane_widths = panes.iter().map(|pane| pane.width()).sum::<f32>();
            assert!(
                (pane_widths - pane_width_budget).abs() < 1.0,
                "panes do not fill their resize-gutter-adjusted budget: {pane_widths} vs {pane_width_budget}"
            );
        }
    }
}

#[test]
fn selected_pdf_page_preview_stays_inside_compact_and_wide_panes() {
    for host_size in [Vec2::new(1177.0, 662.0), Vec2::new(1766.0, 993.0)] {
        let ctx = egui::Context::default();
        crate::ui_ext::configure_workbench_style(&ctx);
        let palette =
            crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(&palette);
        let mut state = raster_state(2, 16);
        for page in &mut state.pages {
            let raster = page.raster.as_ref().unwrap();
            page.raster = Some(test_page_raster(
                page.page_num,
                raster.path().to_owned(),
                1200,
                800,
                Arc::clone(state.raster_cache.as_ref().unwrap()),
            ));
        }
        let texture = ctx.load_texture(
            "pdf-preview-fit-test",
            egui::ColorImage::filled([16, 16], egui::Color32::WHITE),
            egui::TextureOptions::LINEAR,
        );
        let texture_id = texture.id();
        state.pages[0].texture = Some(texture);

        let host = egui::Rect::from_min_size(egui::Pos2::ZERO, host_size);
        let output = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(host),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        state.render_ui(ui, ctx, &palette, &mut false);
                    })
                });
            },
        );

        let mut panes = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::epaint::Shape::Rect(rect)
                    if rect.fill == colors.recessed && rect.rect.height() > 100.0 =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        panes.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
        let preview_pane = *panes.get(1).expect("right preview pane should render");
        let preview_rect = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::epaint::Shape::Rect(rect) if rect.fill_texture_id() == texture_id => {
                    Some(rect.rect)
                }
                egui::epaint::Shape::Mesh(mesh) if mesh.texture_id == texture_id => Some(
                    mesh.vertices
                        .iter()
                        .fold(egui::Rect::NOTHING, |mut bounds, vertex| {
                            bounds.extend_with(vertex.pos);
                            bounds
                        }),
                ),
                _ => None,
            })
            .max_by(|a, b| a.area().total_cmp(&b.area()))
            .expect("selected page texture should be painted");
        assert!(
            host.contains_rect(preview_pane),
            "selected PDF preview pane escapes host at {host_size:?}: pane={preview_pane:?}"
        );
        assert!(
            preview_pane.contains_rect(preview_rect),
            "selected page preview escapes its pane at {host_size:?}: page={preview_rect:?}, pane={preview_pane:?}"
        );
    }
}

#[test]
fn pdf_zoom_keeps_the_overview_texture_and_shared_raster() {
    let (source, raster) = gallery_pdf_page_source().unwrap();
    let mut state = PdfEditorState::from_shared_page_raster(source, raster);
    let ctx = egui::Context::default();
    let base = upload_page(&mut state, 1, &ctx);
    assert_eq!(
        state.pages[0].texture.as_ref().unwrap().resolution(),
        [1200, 1600]
    );
    let overview = Arc::clone(state.pages[0].raster.as_ref().unwrap());
    state.viewport.select_page(1);
    state.viewport.zoom = 24.0;
    assert_eq!(state.ensure_page_texture(1, &ctx), Some(base));
    state.schedule_page_decode(&ctx);
    assert!(state.decode_job.is_none());
    assert!(Arc::ptr_eq(
        state.pages[0].raster.as_ref().unwrap(),
        &overview
    ));
}

#[test]
fn page_pan_is_limited_to_overflowing_axes_and_cleared_when_zoomed_out() {
    let viewport = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), Vec2::splat(400.0));
    for (dimensions, zoom, axes) in [
        ((200, 400), 0.5, (false, false)),
        ((200, 400), 1.0, (false, false)),
        ((200, 400), 1.5, (false, true)),
        ((400, 200), 1.5, (true, false)),
        ((200, 400), 4.0, (true, true)),
        ((400, 200), 4.0, (true, true)),
    ] {
        for direction in [-1.0, 1.0] {
            let mut view = PdfPageViewport {
                zoom,
                pan: Vec2::splat(direction * 10_000.0),
                ..Default::default()
            };
            let page = view.page_rect(viewport, dimensions);
            assert_eq!(view.pan.x != 0.0, axes.0, "{dimensions:?} at {zoom}");
            assert_eq!(view.pan.y != 0.0, axes.1, "{dimensions:?} at {zoom}");
            // An overflowing axis always covers the viewport, even at the pan limit.
            if axes.0 {
                assert!(page.left() <= viewport.left() && page.right() >= viewport.right());
            }
            if axes.1 {
                assert!(page.top() <= viewport.top() && page.bottom() >= viewport.bottom());
            }
            view.zoom = 0.5;
            let page = view.page_rect(viewport, dimensions);
            assert_eq!(view.pan, Vec2::ZERO);
            assert!(viewport.contains_rect(page));
        }
    }
}

#[test]
fn pdf_viewport_wheel_zoom_drag_and_double_click_use_constrained_canvas() {
    let ctx = egui::Context::default();
    let texture = ctx.load_texture(
        "pdf-navigation",
        egui::ColorImage::example(),
        Default::default(),
    );
    let mut view = PdfPageViewport::default();
    let mut time = 0.0;
    let mut frame = |view: &mut PdfPageViewport, events| {
        time += 0.05;
        let mut rect = egui::Rect::NOTHING;
        let output = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::splat(400.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        rect = view.show(ui, texture.id(), (200, 400)).rect;
                    })
                });
            },
        );
        (rect, output)
    };
    let (rect, _) = frame(&mut view, vec![]);
    let center = rect.center();
    // Zoom around the center to overflow only vertically.
    let mut first_scroll = clip_ui::test_support::scroll(egui::vec2(0.0, 200.0));
    if let egui::Event::MouseWheel { phase, .. } = &mut first_scroll {
        *phase = egui::TouchPhase::Start;
    }
    frame(
        &mut view,
        vec![egui::Event::PointerMoved(center), first_scroll],
    );
    assert!(view.zoom > 1.0 && view.zoom < 2.0);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    frame(&mut view, vec![button(center, true)]);
    let (rect, output) = frame(
        &mut view,
        vec![egui::Event::PointerMoved(center + egui::vec2(40.0, 40.0))],
    );
    assert_eq!(view.pan.x, 0.0);
    assert!(view.pan.y > 0.0);
    // The zoomed page is painted inside a fixed viewport clip.
    let image = output
        .shapes
        .iter()
        .find(|shape| {
            matches!(&shape.shape,
            egui::Shape::Mesh(mesh) if mesh.texture_id == texture.id())
        })
        .unwrap();
    assert!(rect.contains_rect(image.clip_rect));
    let end = center + egui::vec2(40.0, 40.0);
    frame(&mut view, vec![button(end, false)]);
    frame(&mut view, vec![button(end, true)]);
    frame(&mut view, vec![button(end, false)]);
    frame(&mut view, vec![button(end, true)]);
    frame(&mut view, vec![button(end, false)]);
    assert_eq!(view.zoom, 1.0);
    assert_eq!(view.pan, Vec2::ZERO);

    // With both axes available, wheel zoom preserves the page point under the pointer.
    view.zoom = 3.0;
    let pointer = center + egui::vec2(20.0, -30.0);
    let before = view.page_rect(rect, (200, 400));
    let source_point = (pointer - before.min) / before.size();
    frame(
        &mut view,
        vec![
            egui::Event::PointerMoved(pointer),
            clip_ui::test_support::scroll(egui::vec2(0.0, 100.0)),
        ],
    );
    let after = view.page_rect(rect, (200, 400));
    assert!(((pointer - after.min) / after.size() - source_point).length() < 0.0001);
    frame(
        &mut view,
        vec![clip_ui::test_support::scroll(egui::vec2(0.0, -2000.0))],
    );
    assert_eq!(view.zoom, 0.25);
    assert_eq!(view.pan, Vec2::ZERO);
}

#[test]
fn selecting_another_page_resets_pdf_zoom_and_pan() {
    let mut view = PdfPageViewport::default();
    view.select_page(1);
    view.zoom = 3.0;
    view.pan = egui::vec2(30.0, 50.0);
    view.select_page(1);
    assert_eq!(view.zoom, 3.0);
    view.select_page(2);
    assert_eq!(view.zoom, 1.0);
    assert_eq!(view.pan, Vec2::ZERO);
}

#[test]
fn accepted_pdf_edits_block_header_escape_and_viewport_close_until_completion() {
    for escape in [false, true] {
        let mut state = super::action_guard_state(PathBuf::from("fixture.pdf"), 0, None);
        let (sender, receiver) = std::sync::mpsc::channel();
        state.edit_rx = Some(receiver);
        state.edit_in_progress = true;
        let ctx = egui::Context::default();
        let palette = little_clip_core::palette::AppPalette::default();
        let mut close = true;
        let input = egui::RawInput {
            events: if escape {
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }]
            } else {
                Vec::new()
            },
            ..Default::default()
        };
        let output = clip_ui::test_support::run_frame(&ctx, input, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default()
                    .show(ui, |ui| state.render_ui(ui, ctx, &palette, &mut close))
            });
        });
        assert!(!close, "accepted edit lost on escape={escape}");
        assert!(
            output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .iter()
                .any(|command| matches!(command, egui::ViewportCommand::CancelClose))
        );
        sender
            .send(Ok(PdfEditMsg {
                operation: "rotate",
                page_num: 1,
                result: Err("controlled PDF failure".into()),
            }))
            .unwrap();
        let _ = ctx.run_logic(&egui::RawInput::default(), |ctx| state.tick(ctx));
        let _ = clip_ui::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default()
                    .show(ui, |ui| state.render_ui(ui, ctx, &palette, &mut close))
            });
        });
        assert!(!state.file_write_pending());
        assert!(
            state
                .status_toast
                .message(crate::ui_ext::feedback_time() + 3600.0)
                .unwrap()
                .contains("controlled PDF failure")
        );
    }
}
