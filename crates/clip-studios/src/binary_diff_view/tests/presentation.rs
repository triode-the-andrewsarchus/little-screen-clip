use super::*;

#[test]
fn test_byte_subtle_color_endpoints_and_interpolation() {
    // 0x00: slightly blue
    let c_00 = byte_subtle_color(0x00);
    assert_eq!(c_00, Color32::from_rgb(140, 175, 230));

    // 0x7F: slightly green
    let c_7f = byte_subtle_color(0x7F);
    assert_eq!(c_7f, Color32::from_rgb(140, 220, 165));

    // 0xFF: slightly red
    let c_ff = byte_subtle_color(0xFF);
    assert_eq!(c_ff, Color32::from_rgb(230, 150, 150));
}

#[test]
fn binary_cell_text_meets_contrast_for_all_byte_values_and_modes() {
    fn contrast(a: Color32, b: Color32) -> f32 {
        little_clip_core::palette::contrast_ratio((a.r(), a.g(), a.b()), (b.r(), b.g(), b.b()))
    }

    for appearance in [
        little_clip_core::config::WorkbenchAppearance::Dark,
        little_clip_core::config::WorkbenchAppearance::Light,
    ] {
        let palette = AppPalette::for_appearance(appearance);
        let surface = hex_to_c32(&palette.colors.canvas);
        for byte in 0..=u8::MAX {
            for kind in [
                DiffKind::Match,
                DiffKind::Mismatch,
                DiffKind::LeftOnly,
                DiffKind::RightOnly,
            ] {
                let cell = AlignedCell {
                    byte_val: Some(byte),
                    offset: Some(byte as usize),
                    kind,
                };
                for color_mode in [ByteColorMode::Digits, ByteColorMode::Background] {
                    for is_left in [true, false] {
                        let (hex, foreground, fill) =
                            format_cell_hex(&cell, is_left, color_mode, &palette);
                        let background = fill.unwrap_or(surface);
                        assert!(
                            contrast(background, foreground) >= 4.5,
                            "{appearance:?} byte {byte:02X} {kind:?} {color_mode:?} hex label lacks contrast"
                        );

                        let (character, ascii_foreground) =
                            format_cell_ascii(&cell, is_left, color_mode, &palette);
                        if character != '·' {
                            assert!(
                                contrast(surface, ascii_foreground) >= 4.5,
                                "{appearance:?} byte {byte:02X} {kind:?} {color_mode:?} ASCII label lacks contrast"
                            );
                        }
                        assert!(!hex.is_empty());
                    }
                }
            }
        }
    }
}

#[test]
fn binary_diff_status_accents_meet_contrast_on_canvas_and_inspector() {
    fn contrast(a: Color32, b: Color32) -> f32 {
        little_clip_core::palette::contrast_ratio((a.r(), a.g(), a.b()), (b.r(), b.g(), b.b()))
    }

    for appearance in [
        little_clip_core::config::WorkbenchAppearance::Dark,
        little_clip_core::config::WorkbenchAppearance::Light,
    ] {
        let palette = AppPalette::for_appearance(appearance);
        let canvas = hex_to_c32(&palette.colors.canvas);
        let recessed = hex_to_c32(&palette.colors.surface_recessed);
        let status_accents = [
            palette.harmonies.base.as_str(),
            palette.diff_add.as_str(),
            palette.diff_del.as_str(),
            palette.diff_mod.as_str(),
        ];

        for accent in status_accents {
            let preferred = hex_to_c32(accent);
            let on_canvas =
                crate::ui_ext::contrast_text_c32_on(canvas, canvas, Some(preferred), &palette);
            let on_inspector =
                crate::ui_ext::contrast_text_c32_on(recessed, recessed, Some(preferred), &palette);
            assert!(
                contrast(canvas, on_canvas) >= 4.5,
                "{appearance:?} {accent} on canvas"
            );
            assert!(
                contrast(recessed, on_inspector) >= 4.5,
                "{appearance:?} {accent} on inspector"
            );
        }
    }
}

#[test]
fn binary_difference_panel_labels_meet_contrast_in_both_appearances() {
    fn contrast(a: Color32, b: Color32) -> f32 {
        little_clip_core::palette::contrast_ratio((a.r(), a.g(), a.b()), (b.r(), b.g(), b.b()))
    }

    fn composite(fill: Color32, surface: Color32) -> Color32 {
        let fg = egui::Rgba::from(fill);
        let bg = egui::Rgba::from(surface);
        let remaining = 1.0 - fg.a();
        Color32::from(egui::Rgba::from_rgb(
            fg.r() + bg.r() * remaining,
            fg.g() + bg.g() * remaining,
            fg.b() + bg.b() * remaining,
        ))
    }

    for appearance in [
        little_clip_core::config::WorkbenchAppearance::Dark,
        little_clip_core::config::WorkbenchAppearance::Light,
    ] {
        let palette = AppPalette::for_appearance(appearance);
        let canvas = hex_to_c32(&palette.colors.canvas);
        let recessed = hex_to_c32(&palette.colors.surface_recessed);
        let header_color = crate::ui_ext::contrast_text_c32_on(
            recessed,
            recessed,
            Some(hex_to_c32(&palette.diff_mod)),
            &palette,
        );
        let identical_color = crate::ui_ext::contrast_text_c32_on(
            canvas,
            canvas,
            Some(hex_to_c32(&palette.diff_add)),
            &palette,
        );
        assert!(
            contrast(recessed, header_color) >= 4.5,
            "{appearance:?} panel heading"
        );
        assert!(
            contrast(canvas, identical_color) >= 4.5,
            "{appearance:?} identical status"
        );

        for kind in [
            DiffKind::Mismatch,
            DiffKind::LeftOnly,
            DiffKind::RightOnly,
            DiffKind::Match,
        ] {
            let preferred = match kind {
                DiffKind::Mismatch => hex_to_c32(&palette.diff_mod),
                DiffKind::LeftOnly => hex_to_c32(&palette.diff_del),
                DiffKind::RightOnly => hex_to_c32(&palette.diff_add),
                DiffKind::Match => hex_to_c32(&palette.colors.text_secondary),
            };
            for selected in [false, true] {
                let fill = if selected {
                    hex_to_c32_alpha(&palette.harmonies.base, 35)
                } else {
                    recessed
                };
                let label =
                    crate::ui_ext::contrast_text_c32_on(fill, canvas, Some(preferred), &palette);
                assert!(
                    contrast(composite(fill, canvas), label) >= 4.5,
                    "{appearance:?} {kind:?} selected={selected} badge"
                );
            }
        }
    }
}

#[test]
fn binary_diff_ordinary_chrome_renders_within_compact_and_wide_hosts() {
    let left = b"header shared-left tail".to_vec();
    let right = b"header altered-right tail".to_vec();
    let mut state = BinaryDiffViewState::new(
        "left-source.bin".into(),
        left.clone(),
        "right-source.bin".into(),
        right.clone(),
    );
    state.result = Some(compute_binary_diff(
        "left-source.bin",
        &left,
        "right-source.bin",
        &right,
        BinaryDiffMode::Aligned,
        8,
    ));
    state.is_computing = false;
    state.receiver = None;
    state.search_query = "header".into();
    state.update_search();
    state.hovered_cell = Some((0, 0));

    let palette = AppPalette::default();
    for width in [1200.0, 1760.0] {
        let ctx = egui::Context::default();
        let host = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(width, 760.0));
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

        let visible_text: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some((
                    text.galley.text().to_string(),
                    clipped.clip_rect,
                    egui::Rect::from_min_size(text.pos, text.galley.size()),
                )),
                _ => None,
            })
            .collect();
        for label in [
            "Binary Diff",
            "left-source.bin",
            "right-source.bin",
            "Swap [S]",
            "Summary",
            "Diffs (Hide)",
            "Aligned [Tab]",
            "Raw",
            "Width:",
            "8B",
            "16B",
            "32B",
            "Digits",
            "Bg",
            "Prev [K]",
            "Next [J]",
            "1/1",
            "header",
            "#1",
            "Replacement",
            "9 B",
            "0x000000",
            "shle ≠ lter",
            "INSPECT: ",
        ] {
            let (clip_rect, text_rect) = visible_text
                .iter()
                .find_map(|(text, clip_rect, text_rect)| {
                    (text == label
                        || (matches!(label, "left-source.bin" | "right-source.bin")
                            && text.contains(label)))
                    .then_some((*clip_rect, *text_rect))
                })
                .unwrap_or_else(|| {
                    panic!(
                        "{label:?} missing at host width {width}; rendered: {:?}",
                        visible_text
                            .iter()
                            .map(|(text, _, _)| text)
                            .collect::<Vec<_>>()
                    )
                });
            assert!(
                host.contains_rect(text_rect),
                "{label:?} outside {width}-point host: {text_rect:?}"
            );
            assert!(
                clip_rect.contains_rect(text_rect),
                "{label:?} elided/clipped at {width} points: text={text_rect:?}, clip={clip_rect:?}"
            );
        }

        let footer_hint = visible_text
            .iter()
            .find(|(text, _, _)| text.contains("Navigation: [Esc] Close"))
            .unwrap_or_else(|| panic!("navigation footer missing at host width {width}"));
        assert!(
            host.contains_rect(footer_hint.2),
            "navigation footer outside {width}-point host: {:?}",
            footer_hint.2
        );
        assert!(
            footer_hint.1.contains_rect(footer_hint.2),
            "navigation footer clipped at {width} points: text={:?}, clip={:?}",
            footer_hint.2,
            footer_hint.1
        );
    }
}

#[test]
fn rendered_binary_diff_summary_button_copies_exact_summary() {
    let left = b"abc".to_vec();
    let right = b"axc!".to_vec();
    let mut state = BinaryDiffViewState::new(
        "left.bin".to_owned(),
        left.clone(),
        "right.bin".to_owned(),
        right.clone(),
    );
    if let Some(ticket) = state.compute_ticket.take() {
        ticket.cancel();
    }
    state.receiver = None;
    state.result = Some(compute_binary_diff(
        "left.bin",
        &left,
        "right.bin",
        &right,
        BinaryDiffMode::Aligned,
        8,
    ));
    state.is_computing = false;

    let ctx = egui::Context::default();
    crate::ui_ext::configure_workbench_style(&ctx);
    let palette = AppPalette::default();
    let mut close = false;
    let mut time = 0.0;
    let mut render = |state: &mut BinaryDiffViewState, time: &mut f64, events: Vec<egui::Event>| {
        *time += 0.1;
        clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1200.0, 800.0),
                )),
                time: Some(*time),
                events,
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        state.render_ui(ui, ctx, &palette, &mut close);
                    })
                });
            },
        )
    };

    let frame = render(&mut state, &mut time, Vec::new());
    let summary_position = frame
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) if text.galley.text() == "Summary" => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            _ => None,
        })
        .expect("rendered Summary button label");
    render(
        &mut state,
        &mut time,
        vec![egui::Event::PointerMoved(summary_position)],
    );
    render(
        &mut state,
        &mut time,
        vec![
            egui::Event::PointerMoved(summary_position),
            egui::Event::PointerButton {
                pos: summary_position,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let copied = render(
        &mut state,
        &mut time,
        vec![
            egui::Event::PointerMoved(summary_position),
            egui::Event::PointerButton {
                pos: summary_position,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );

    assert_eq!(
        clip_ui::test_support::copied_text(&copied.platform_output),
        "Binary Diff Summary:\nLeft: left.bin (3 bytes)\nRight: right.bin (4 bytes)\nSimilarity: 50.00%\nMatches: 2 B | Mismatches: 1 B | Insertions: 1 B | Deletions: 0 B\nMode: Aligned"
    );
    state.result.as_mut().unwrap().alignment_limited = true;
    let approximate = render(&mut state, &mut time, Vec::new());
    assert!(approximate.shapes.iter().any(|clipped| {
        matches!(&clipped.shape, egui::Shape::Text(text) if text.galley.text().contains("50.0% similar (approximate alignment)"))
    }));
    // A recomputation can leave the previous result available for copying.
    state.is_computing = true;
    for pressed in [true, false] {
        let frame = render(
            &mut state,
            &mut time,
            vec![egui::Event::PointerButton {
                pos: summary_position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        if !pressed {
            assert!(
                clip_ui::test_support::copied_text(&frame.platform_output)
                    .ends_with("Mode: Aligned (approximate alignment)")
            );
        }
    }
    assert!(!close);
}

#[test]
fn fragmented_diffs_bound_draw_work_and_reveal_the_last_card() {
    let block_count = 8192;
    let left = vec![0; block_count * 8];
    let right: Vec<_> = (0..left.len())
        .map(|i| u8::from((i / 4) % 2 == 0))
        .collect();
    let mut state = BinaryDiffViewState::new(
        "left.bin".into(),
        left.clone(),
        "right.bin".into(),
        right.clone(),
    );
    if let Some(ticket) = state.compute_ticket.take() {
        ticket.cancel();
    }
    state.receiver = None;
    state.result = Some(compute_binary_diff(
        "left.bin",
        &left,
        "right.bin",
        &right,
        BinaryDiffMode::Raw,
        4,
    ));
    state.bytes_per_row = 4;
    state.mode = BinaryDiffMode::Raw;
    state.is_computing = false;
    let ctx = egui::Context::default();
    crate::ui_ext::configure_workbench_style(&ctx);
    let palette = AppPalette::default();
    for jump_to_end in [false, true] {
        if jump_to_end {
            state.nav.current_diff_idx = block_count - 1;
            state.nav.selected_diff_block = Some(block_count);
            state.nav.scroll_target_row = Some(block_count * 2 - 2);
        }
        let output = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1200.0, 800.0),
                )),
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
        assert!(
            output.shapes.len() < 5000,
            "drawing must scale with the viewport, not the block count"
        );
        let card_labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text)
                    if text.galley.text().starts_with('#')
                        && clipped.clip_rect.contains_rect(egui::Rect::from_min_size(
                            text.pos,
                            text.galley.size(),
                        )) =>
                {
                    Some(text.galley.text().to_owned())
                }
                _ => None,
            })
            .collect();
        assert!(
            card_labels.len() <= 12,
            "only visible cards should be materialized"
        );
        let expected = if jump_to_end {
            format!("#{block_count}")
        } else {
            "#1".to_owned()
        };
        assert!(
            card_labels.contains(&expected),
            "expected {expected}; visible cards: {card_labels:?}"
        );
    }
}

#[test]
fn binary_diff_keeps_chrome_footer_and_search_positions_invariant() {
    let left = b"header shared-left tail".to_vec();
    let right = b"header altered-right tail".to_vec();
    let mut state = BinaryDiffViewState::new(
        "left-source.bin".into(),
        left.clone(),
        "right-source.bin".into(),
        right.clone(),
    );
    if let Some(ticket) = state.compute_ticket.take() {
        ticket.cancel();
    }
    state.receiver = None;

    let ctx = egui::Context::default();
    crate::ui_ext::configure_workbench_style(&ctx);
    let palette = AppPalette::default();
    let host = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1280.0, 800.0));
    let mut time = 0.0;

    let render = |state: &mut BinaryDiffViewState, time: &mut f64| {
        *time += 0.05;
        clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(host),
                time: Some(*time),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        state.render_ui(ui, ctx, &palette, &mut false);
                    })
                });
            },
        )
    };

    let text_pos = |output: &egui::FullOutput, needle: &str| -> Option<egui::Pos2> {
        output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text().contains(needle) => Some(text.pos),
                _ => None,
            })
    };

    // Frame 1: while is_computing == true and result.is_none(), toolbar & Diffs sidebar are already mounted
    // and fast (<180ms) loads do not flash the computing banner.
    let pending = render(&mut state, &mut time);
    assert!(
        text_pos(&pending, "Aligned [Tab]").is_some(),
        "mode bar should mount immediately while computing"
    );
    assert!(
        text_pos(&pending, "Diffs (0)").is_some(),
        "differences panel should mount immediately while computing"
    );
    assert!(
        text_pos(&pending, "Aligning binary sequences").is_none(),
        "fast loading should be debounced for the first 180 ms"
    );
    let pending_inspect_y = text_pos(&pending, "INSPECT:")
        .expect("footer inspect prompt")
        .y;
    let pending_search_x = text_pos(&pending, "Search Hex / ASCII...")
        .expect("search field hint")
        .x;

    // Result arrives without hover or search results: Y positions stay invariant.
    state.result = Some(compute_binary_diff(
        "left-source.bin",
        &left,
        "right-source.bin",
        &right,
        BinaryDiffMode::Aligned,
        8,
    ));
    state.is_computing = false;
    let ready = render(&mut state, &mut time);
    let ready_inspect_y = text_pos(&ready, "INSPECT:")
        .expect("ready footer inspect")
        .y;
    let header_offset_y = text_pos(&ready, "Offset L").expect("hex table header").y;
    assert!(
        (pending_inspect_y - ready_inspect_y).abs() < 1.0,
        "footer inspect Y jumped after result loaded: {pending_inspect_y} -> {ready_inspect_y}"
    );
    let ready_search_x = text_pos(&ready, "Search Hex / ASCII...")
        .expect("ready search hint")
        .x;
    assert!(
        (pending_search_x - ready_search_x).abs() < 1.0,
        "search box X shifted after result loaded: {pending_search_x} -> {ready_search_x}"
    );

    // Hovering a byte keeps footer Y and hex header Y invariant (no +58 px jump).
    state.hovered_cell = Some((0, 0));
    let hovered = render(&mut state, &mut time);
    let hovered_inspect_y = text_pos(&hovered, "INSPECT:")
        .expect("hovered footer inspect")
        .y;
    let hovered_header_y = text_pos(&hovered, "Offset L")
        .expect("hovered hex table header")
        .y;
    assert!(
        (ready_inspect_y - hovered_inspect_y).abs() < 1.0,
        "hovering a byte jumped footer Y: {ready_inspect_y} -> {hovered_inspect_y}"
    );
    assert!(
        (header_offset_y - hovered_header_y).abs() < 1.0,
        "hovering a byte shifted hex table Y: {header_offset_y} -> {hovered_header_y}"
    );

    // Entering a matching search query keeps the search input box at the exact same X coordinate
    // and places the match count to its right.
    state.search_query = "header".into();
    state.update_search();
    let searched = render(&mut state, &mut time);
    let searched_query_x = text_pos(&searched, "header").expect("search query text").x;
    let match_count_pos = searched
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) if text.galley.text() == "1/1" => {
                Some(text.visual_bounding_rect().min)
            }
            _ => None,
        })
        .expect("exact search match count");
    assert!(
        (ready_search_x - searched_query_x).abs() < 1.0,
        "search input shifted horizontally when matches appeared: {ready_search_x} -> {searched_query_x}"
    );
    assert!(
        match_count_pos.x > searched_query_x,
        "match count ({match_count_pos:?}) should appear to the right of search box ({searched_query_x})"
    );
}
