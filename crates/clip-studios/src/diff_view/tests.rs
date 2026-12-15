use super::handoff::*;
use super::*;

fn staged_files_with_bytes(expected: &[u8]) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("clip_diff_"))
                && std::fs::read(path).is_ok_and(|bytes| bytes == expected)
        })
        .collect()
}

fn assert_staged_bytes_cleaned(bytes: &[u8]) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
    while !staged_files_with_bytes(bytes).is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        staged_files_with_bytes(bytes).is_empty(),
        "temporary staged file containing {:?} was not removed",
        String::from_utf8_lossy(bytes)
    );
}

#[test]
fn image_diff_labels_meet_contrast_on_the_view_surface() {
    for appearance in [
        little_clip_core::config::WorkbenchAppearance::Dark,
        little_clip_core::config::WorkbenchAppearance::Light,
    ] {
        let palette = crate::ui_appearance::palette(appearance);
        let surface = crate::hex_to_c32(&palette.colors.canvas);
        for preferred in [
            crate::hex_to_c32(&palette.diff_del),
            crate::hex_to_c32(&palette.harmonies.base),
        ] {
            let foreground =
                crate::ui_ext::contrast_text_c32_on(surface, surface, Some(preferred), &palette);
            assert!(
                little_clip_core::palette::contrast_ratio(
                    (surface.r(), surface.g(), surface.b()),
                    (foreground.r(), foreground.g(), foreground.b()),
                ) >= 4.5,
                "{appearance:?} image-diff custom label lacks contrast"
            );
        }
    }
}

#[test]
fn modified_s_does_not_swap_diff_operands() {
    fn send_modified_s(state: &mut DiffViewerState, modifiers: egui::Modifiers) {
        let ctx = egui::Context::default();
        let mut close = false;
        let _ = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                events: [egui::Event::ModifiersChanged(modifiers)]
                    .into_iter()
                    .chain(vec![egui::Event::Key {
                        key: egui::Key::S,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers,
                    }])
                    .collect(),
                ..Default::default()
            },
            |ctx| state.handle_shortcuts(ctx, &mut close),
        );
        assert!(!close);
    }

    let left = DiffTarget::ClipboardText {
        label: "Left".to_string(),
        content: "old text\n".to_string(),
        ext_hint: Some("txt".to_string()),
    };
    let right = DiffTarget::ClipboardText {
        label: "Right".to_string(),
        content: "new text\n".to_string(),
        ext_hint: Some("txt".to_string()),
    };
    let mut state = DiffViewerState::new(left, right, DiffDisplayMode::Inline);
    state.wait_for_completion();
    let original_result = state.result.raw_ansi.clone();

    for modifiers in [
        egui::Modifiers::CTRL,
        egui::Modifiers::COMMAND,
        egui::Modifiers::MAC_CMD,
        egui::Modifiers {
            shift: true,
            ..egui::Modifiers::NONE
        },
        egui::Modifiers::ALT,
    ] {
        send_modified_s(&mut state, modifiers);
        assert_eq!(state.lhs.label(), "Left");
        assert_eq!(state.rhs.label(), "Right");
        assert!(!state.is_computing());
        assert_eq!(state.result.raw_ansi, original_result);
    }
}

#[test]
fn unmodified_s_swaps_operands_and_recomputes_text_diff() {
    let left = DiffTarget::ClipboardText {
        label: "Left".to_string(),
        content: "old text\n".to_string(),
        ext_hint: Some("txt".to_string()),
    };
    let right = DiffTarget::ClipboardText {
        label: "Right".to_string(),
        content: "new text\n".to_string(),
        ext_hint: Some("txt".to_string()),
    };
    let mut state = DiffViewerState::new(left, right, DiffDisplayMode::Inline);
    state.wait_for_completion();

    let ctx = egui::Context::default();
    let mut close = false;
    let _ = clip_ui::test_support::run_frame(
        &ctx,
        egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::S,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        },
        |ctx| state.handle_shortcuts(ctx, &mut close),
    );

    assert!(!close);
    assert_eq!(state.lhs.label(), "Right");
    assert_eq!(state.rhs.label(), "Left");
    assert!(state.is_computing());
    let palette = little_clip_core::palette::AppPalette::default();
    let render = |state: &mut DiffViewerState, time| {
        let output = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                time: Some(time),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    state.render_ui(ui, ctx, &palette, &mut false);
                });
            },
        );
        output
            .shapes
            .into_iter()
            .filter_map(|shape| match shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let first = render(&mut state, 1.0);
    assert!(first.iter().any(|text| text.contains("- old text")));
    assert!(!first.iter().any(|text| text == "Updating comparison…"));
    let delayed = render(&mut state, 1.5);
    assert!(delayed.iter().any(|text| text.contains("- old text")));
    assert!(delayed.iter().any(|text| text == "Updating comparison…"));
    state.wait_for_completion();
    let plain_result = strip_ansi_codes(&state.result.raw_ansi);
    assert!(plain_result.contains("+ old text"));
    assert!(plain_result.contains("- new text"));
    render(&mut state, 2.0);
    state.toggle_mode();
    let next = render(&mut state, 2.5);
    assert!(!next.iter().any(|text| text == "Updating comparison…"));
    state.wait_for_completion();
}

#[test]
fn test_strip_ansi_codes() {
    let text = "\x1b[91m-old\x1b[0m\n\x1b[92m+new\x1b[0m";
    assert_eq!(strip_ansi_codes(text), "-old\n+new");
}

#[test]
fn text_diff_ctrl_c_publishes_exact_ansi_stripped_result() {
    let left = DiffTarget::ClipboardText {
        label: "Left".to_string(),
        content: "left".to_string(),
        ext_hint: Some("txt".to_string()),
    };
    let right = DiffTarget::ClipboardText {
        label: "Right".to_string(),
        content: "right".to_string(),
        ext_hint: Some("txt".to_string()),
    };
    let mut state = DiffViewerState::new(left, right, DiffDisplayMode::Inline);
    state.wait_for_completion();
    let ansi_result = "\x1b[1;91m--- Left\x1b[0m\n\x1b[91m- old\x1b[0m\n\x1b[92m+ new\x1b[0m\n";
    let expected = "--- Left\n- old\n+ new\n";
    state.result = DiffResult {
        engine_name: "synthetic fixture".to_string(),
        raw_ansi: ansi_result.to_string(),
        is_identical: false,
        mode: DiffDisplayMode::Inline,
    };

    let ctx = egui::Context::default();
    crate::ui_ext::configure_workbench_style(&ctx);
    let palette =
        crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
    let output = clip_ui::test_support::run_frame(
        &ctx,
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 620.0),
            )),
            events: [egui::Event::ModifiersChanged(egui::Modifiers::CTRL)]
                .into_iter()
                .chain(vec![egui::Event::Key {
                    key: egui::Key::C,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::CTRL,
                }])
                .collect(),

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

    assert_eq!(
        clip_ui::test_support::copied_text(&output.platform_output),
        expected
    );
    assert!(
        state
            .status_toast
            .as_ref()
            .is_some_and(|(message, _)| message == "Diff text copied to clipboard!")
    );
}

#[test]
fn image_diff_state_uses_generated_fixture_images() {
    let temp_dir = tempfile::tempdir().unwrap();
    let left_path = temp_dir.path().join("left.png");
    let right_path = temp_dir.path().join("right.png");
    let left = image::RgbaImage::from_pixel(3, 2, image::Rgba([0, 0, 0, 255]));
    let mut right = left.clone();
    right.put_pixel(1, 1, image::Rgba([255, 255, 255, 255]));
    left.save(&left_path).unwrap();
    right.save(&right_path).unwrap();

    let left = little_clip_core::ClipItem::from_single_file(&left_path);
    let right = little_clip_core::ClipItem::from_single_file(&right_path);
    let left = little_clip_ops::diff::resolve_diff_target(&left).unwrap();
    let right = little_clip_ops::diff::resolve_diff_target(&right).unwrap();
    let mut state = DiffViewerState::new(left, right, DiffDisplayMode::SideBySide);
    state.wait_for_completion();

    assert!(state.raster_preview.is_some());
    assert!(state.image_result.is_none());

    state.image_mode = ImageDiffViewMode::Overlay;
    state.ensure_raster_overlay();
    state.wait_for_completion();

    let result = state.image_result.as_ref().unwrap();
    assert_eq!((result.width, result.height), (3, 2));
    assert_eq!(result.diff_count, 1);
}

#[test]
fn image_diff_copy_request_contains_left_hand_mask_png() {
    let mask_rgba = vec![
        0, 0, 0, 255, // unchanged pixel
        255, 0, 0, 255, // highlighted difference
    ];
    let result = ImageDiffResult {
        width: 2,
        height: 1,
        diff_count: 1,
        total_pixels: 2,
        diff_percentage: 50.0,
        is_identical: false,
        base_rgba: vec![0; 8],
        comp_rgba: vec![0; 8],
        mask_rgba,
        overlay_rgba: vec![0; 8],
    };

    let request = image_mask_push_request(&result).expect("encode mask request");
    let IpcRequest::PushImage { bytes, mime, hand } = request else {
        panic!("image mask must use PushImage");
    };
    assert_eq!(hand, HandSide::Left);
    assert_eq!(mime, "image/png");
    let decoded = image::load_from_memory(&bytes)
        .expect("decode encoded mask")
        .to_rgba8();
    assert_eq!((decoded.width(), decoded.height()), (2, 1));
    assert_eq!(decoded.as_raw(), &[0, 0, 0, 255, 255, 0, 0, 255]);
}

#[test]
fn text_diff_state_computes_in_background() {
    let left = DiffTarget::ClipboardText {
        label: "Left".to_string(),
        content: "hello world\nalpha\nbravo".to_string(),
        ext_hint: Some("txt".to_string()),
    };
    let right = DiffTarget::ClipboardText {
        label: "Right".to_string(),
        content: "hello world\ncharlie\nbravo".to_string(),
        ext_hint: Some("txt".to_string()),
    };

    let mut state = DiffViewerState::new(left, right, DiffDisplayMode::Inline);
    assert!(state.is_computing());
    let previous_cancel = std::sync::Arc::clone(&state.compute_job.as_ref().unwrap().token);
    state.mode = DiffDisplayMode::SideBySide;
    state.recompute();
    assert!(previous_cancel.load(std::sync::atomic::Ordering::Relaxed));
    state.wait_for_completion();
    assert!(!state.is_computing());
    assert_eq!(state.result.mode, DiffDisplayMode::SideBySide);
    assert!(!state.result.raw_ansi.is_empty());

    for appearance in [
        little_clip_core::config::WorkbenchAppearance::Dark,
        little_clip_core::config::WorkbenchAppearance::Light,
    ] {
        let ctx = egui::Context::default();
        crate::ui_ext::configure_workbench_style(&ctx);
        let palette = crate::ui_appearance::palette(appearance);
        let console = crate::hex_to_c32(&palette.colors.console_surface);
        let mut close = false;
        let output = clip_ui::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    state.render_ui(ui, ctx, &palette, &mut close);
                })
            });
        });
        assert!(output.shapes.iter().any(|clipped| {
            matches!(&clipped.shape, egui::Shape::Rect(rect) if rect.fill == console)
        }));
    }
}

#[test]
fn text_diff_tab_and_c_recompute_the_selected_mode() {
    fn send_shortcut(state: &mut DiffViewerState, key: egui::Key) {
        let ctx = egui::Context::default();
        let mut close = false;
        let _ = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| state.handle_shortcuts(ctx, &mut close),
        );
        assert!(!close);
    }

    let left = DiffTarget::ClipboardText {
        label: "Left".to_string(),
        content: "alpha\nold line\nomega\n".to_string(),
        ext_hint: Some("txt".to_string()),
    };
    let right = DiffTarget::ClipboardText {
        label: "Right".to_string(),
        content: "alpha\nnew line\nomega\n".to_string(),
        ext_hint: Some("txt".to_string()),
    };
    let mut state = DiffViewerState::new(left, right, DiffDisplayMode::Inline);
    state.wait_for_completion();
    let inline_result = state.result.raw_ansi.clone();

    send_shortcut(&mut state, egui::Key::Tab);
    assert_eq!(state.mode, DiffDisplayMode::SideBySide);
    assert!(state.is_computing(), "Tab should schedule a new text diff");
    assert_eq!(state.result.mode, DiffDisplayMode::Inline);
    state.wait_for_completion();
    assert_eq!(state.result.mode, DiffDisplayMode::SideBySide);
    let split_result = state.result.raw_ansi.clone();
    assert_ne!(split_result, inline_result);

    send_shortcut(&mut state, egui::Key::C);
    assert_eq!(state.mode, DiffDisplayMode::Inline);
    assert!(state.is_computing(), "C should schedule a new text diff");
    assert_eq!(state.result.mode, DiffDisplayMode::SideBySide);
    state.wait_for_completion();
    assert_eq!(state.result.mode, DiffDisplayMode::Inline);
    assert_eq!(state.result.raw_ansi, inline_result);
}

#[test]
fn raster_swap_reuses_previews_and_the_on_demand_overlay() {
    fn send_shortcut(state: &mut DiffViewerState, key: egui::Key) {
        let ctx = egui::Context::default();
        let mut close = false;
        let _ = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| {
                state.handle_shortcuts(ctx, &mut close);
                state.tick(ctx);
            },
        );
        assert!(!close);
    }

    let image_target = |label: &str, color: [u8; 4]| {
        let rgba = image::RgbaImage::from_pixel(2, 2, image::Rgba(color));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(rgba)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .expect("encode tiny PNG fixture");
        DiffTarget::Image {
            label: label.to_owned(),
            path: None,
            bytes: bytes.into_inner(),
            width: 2,
            height: 2,
            mime: "image/png".to_owned(),
        }
    };
    let mut state = DiffViewerState::new(
        image_target("Left", [255, 0, 0, 255]),
        image_target("Right", [0, 0, 255, 255]),
        DiffDisplayMode::SideBySide,
    );
    let preview_started = state.compute_start_time;
    state.swap_operands(); // A swap while the original previews are still in flight.
    assert_eq!(state.compute_start_time, preview_started);
    state.wait_for_completion();
    assert!(state.image_result.is_none());
    assert_eq!(state.lhs.label(), "Right");
    assert_eq!(state.raster_order, [1, 0]);

    send_shortcut(&mut state, egui::Key::Tab);
    assert_eq!(state.image_mode, ImageDiffViewMode::Blink);
    send_shortcut(&mut state, egui::Key::S);
    assert_eq!(state.lhs.label(), "Left");
    assert_eq!(state.raster_order, [0, 1]);
    assert_eq!(state.compute_start_time, preview_started);
    assert!(!state.is_computing());
    assert!(state.image_result.is_none());

    send_shortcut(&mut state, egui::Key::C);
    assert_eq!(state.image_mode, ImageDiffViewMode::Overlay);
    assert!(
        state.is_computing(),
        "Overlay should schedule the perceptual diff"
    );
    let compute_started = state.compute_start_time;
    state.swap_operands();
    assert_eq!(state.raster_order, [1, 0]);
    assert_eq!(state.compute_start_time, compute_started);
    state.wait_for_completion();
    let result = state.image_result.clone().expect("image diff result");
    let forward = state.raster_overlay[0].as_ref().unwrap().pixels[0];
    let reversed = state.raster_overlay[1].as_ref().unwrap().pixels[0];
    assert_ne!(forward.r(), forward.g());
    assert_eq!(
        reversed,
        Color32::from_rgb(forward.g(), forward.r(), forward.b())
    );

    for (key, mode) in [
        (egui::Key::Tab, ImageDiffViewMode::Slider),
        (egui::Key::C, ImageDiffViewMode::SideBySide),
        (egui::Key::Tab, ImageDiffViewMode::Blink),
        (egui::Key::C, ImageDiffViewMode::Overlay),
    ] {
        send_shortcut(&mut state, key);
        assert_eq!(state.image_mode, mode);
        if mode == ImageDiffViewMode::Blink {
            send_shortcut(&mut state, egui::Key::S);
            assert_eq!(state.lhs.label(), "Left");
            assert_eq!(state.raster_order, [0, 1]);
        }
        assert!(!state.is_computing());
        assert_eq!(state.compute_start_time, compute_started);
        assert!(std::sync::Arc::ptr_eq(
            state.image_result.as_ref().unwrap(),
            &result
        ));
    }
}

#[test]
fn saturated_diff_executor_reports_recoverable_error() {
    use std::sync::mpsc;
    use std::time::Duration;

    let jobs = BackgroundJobs::new(1, 1);
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let _blocker = jobs.submit(Duration::MAX, move || {
        let _ = started_tx.send(());
        let _ = release_rx.recv();
    });
    started_rx.recv_timeout(Duration::from_secs(1)).unwrap();
    let _queued = jobs.submit(Duration::MAX, || ());

    let left = DiffTarget::ClipboardText {
        label: "Left".to_string(),
        content: "left".to_string(),
        ext_hint: Some("txt".to_string()),
    };
    let right = DiffTarget::ClipboardText {
        label: "Right".to_string(),
        content: "right".to_string(),
        ext_hint: Some("txt".to_string()),
    };
    let mut state = DiffViewerState::new_with_jobs(left, right, DiffDisplayMode::Inline, &jobs);
    assert!(state.is_computing());
    state.wait_for_completion();

    assert!(!state.is_computing());
    assert!(state.compute_job.is_none());
    assert_eq!(
        state.decode_error.as_deref(),
        Some("Diff computation failed: background job queue is full")
    );

    let ctx = egui::Context::default();
    crate::ui_ext::configure_workbench_style(&ctx);
    let palette =
        crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
    let error_text = "Diff unavailable: Diff computation failed: background job queue is full";
    let output = clip_ui::test_support::run_frame(
        &ctx,
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 500.0),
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
    assert!(output.shapes.iter().any(|shape| {
        matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == error_text)
    }));

    let _ = release_tx.send(());
}

#[test]
fn diff_external_tool_prefers_meld_then_falls_back_to_kdiff3() {
    let left_path = std::path::PathBuf::from("/tmp/diff-left.txt");
    let right_path = std::path::PathBuf::from("/tmp/diff-right.txt");
    let not_cancelled = std::sync::atomic::AtomicBool::new(false);

    let mut lookups = Vec::new();
    let mut launches = Vec::new();
    let result = launch_diff_tool_with(
        &left_path,
        &right_path,
        &not_cancelled,
        |command| {
            lookups.push(command.to_string());
            Some(std::path::PathBuf::from(format!("/fake/{command}")))
        },
        |app, left, right| {
            launches.push((
                app.file_name().unwrap().to_string_lossy().into_owned(),
                left.to_path_buf(),
                right.to_path_buf(),
            ));
            true
        },
    );
    assert_eq!(result, Ok(Some("Launched Meld comparison".to_string())));
    assert_eq!(lookups, vec!["meld"]);
    assert_eq!(
        launches,
        vec![("meld".to_string(), left_path.clone(), right_path.clone())]
    );

    let mut lookups = Vec::new();
    let mut launches = Vec::new();
    let result = launch_diff_tool_with(
        &left_path,
        &right_path,
        &not_cancelled,
        |command| {
            lookups.push(command.to_string());
            (command == "kdiff3").then(|| std::path::PathBuf::from("/fake/kdiff3"))
        },
        |app, left, right| {
            launches.push((
                app.file_name().unwrap().to_string_lossy().into_owned(),
                left.to_path_buf(),
                right.to_path_buf(),
            ));
            true
        },
    );
    assert_eq!(result, Ok(Some("Launched KDiff3 comparison".to_string())));
    assert_eq!(lookups, vec!["meld", "kdiff3"]);
    assert_eq!(
        launches,
        vec![("kdiff3".to_string(), left_path.clone(), right_path.clone())]
    );

    let mut launches = Vec::new();
    let result = launch_diff_tool_with(
        &left_path,
        &right_path,
        &not_cancelled,
        |command| Some(std::path::PathBuf::from(format!("/fake/{command}"))),
        |app, left, right| {
            launches.push(app.file_name().unwrap().to_string_lossy().into_owned());
            let _ = (left, right);
            app.file_name().is_some_and(|name| name == "kdiff3")
        },
    );
    assert_eq!(result, Ok(Some("Launched KDiff3 comparison".to_string())));
    assert_eq!(launches, vec!["meld", "kdiff3"]);
}

#[test]
fn external_handoff_reports_unavailable_launch_and_staging_outcomes() {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    let fixture_dir = std::env::temp_dir().join(format!(
        "clip-diff-handoff-test-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&fixture_dir).unwrap();
    let left_path = fixture_dir.join("left.txt");
    let right_path = fixture_dir.join("right.txt");
    std::fs::write(&left_path, b"left fixture").unwrap();
    std::fs::write(&right_path, b"right fixture").unwrap();
    let left = DiffHandoffTarget::Existing(left_path.clone());
    let right = DiffHandoffTarget::Existing(right_path.clone());
    let cancelled = std::sync::atomic::AtomicBool::new(false);

    let jobs = BackgroundJobs::new(1, 2);
    let unavailable_lookups = Arc::new(Mutex::new(Vec::new()));
    let lookup_log = unavailable_lookups.clone();
    let (ticket, unavailable_rx) = jobs.submit(Duration::MAX, move || {
        run_diff_handoff_with(
            left,
            right,
            &cancelled,
            move |command| {
                lookup_log.lock().unwrap().push(command.to_string());
                None
            },
            |_, _, _| panic!("spawn must not run when neither tool is installed"),
        )
    });
    let unavailable = unavailable_rx
        .recv_timeout(Duration::from_secs(1))
        .unwrap()
        .unwrap();
    assert_eq!(
        unavailable,
        Ok("Neither Meld nor KDiff3 is installed".to_string())
    );
    assert_eq!(*unavailable_lookups.lock().unwrap(), vec!["meld", "kdiff3"]);
    drop(ticket);

    let left = DiffHandoffTarget::Existing(left_path.clone());
    let right = DiffHandoffTarget::Existing(right_path.clone());
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    let attempts = Arc::new(Mutex::new(Vec::new()));
    let attempt_log = attempts.clone();
    let passed_paths = Arc::new(Mutex::new(Vec::new()));
    let path_log = passed_paths.clone();
    let (ticket, launch_rx) = jobs.submit(Duration::MAX, move || {
        run_diff_handoff_with(
            left,
            right,
            &cancelled,
            |command| Some(std::path::PathBuf::from(format!("/fake/{command}"))),
            move |app, left, right| {
                attempt_log
                    .lock()
                    .unwrap()
                    .push(app.file_name().unwrap().to_string_lossy().into_owned());
                path_log
                    .lock()
                    .unwrap()
                    .push((left.to_path_buf(), right.to_path_buf()));
                false
            },
        )
    });
    let launch_failure = launch_rx
        .recv_timeout(Duration::from_secs(1))
        .unwrap()
        .unwrap();
    assert_eq!(
        launch_failure,
        Err("Failed to launch available comparison tool(s): meld, kdiff3".to_string())
    );
    assert_eq!(*attempts.lock().unwrap(), vec!["meld", "kdiff3"]);
    assert!(
        passed_paths
            .lock()
            .unwrap()
            .iter()
            .all(|(lhs, rhs)| { lhs == &left_path && rhs == &right_path })
    );
    drop(ticket);

    let partial_stage_bytes =
        format!("diff-partial-stage-{}", uuid::Uuid::new_v4().simple()).into_bytes();
    let good_left = DiffHandoffTarget::Shared(
        Arc::new(DiffTarget::ClipboardText {
            label: "left stage fixture".into(),
            content: String::from_utf8(partial_stage_bytes.clone()).unwrap(),
            ext_hint: Some("txt".into()),
        }),
        "lhs".into(),
    );
    let bad_right = DiffHandoffTarget::Shared(
        Arc::new(DiffTarget::ClipboardText {
            label: "bad extension fixture".into(),
            content: "not written".into(),
            ext_hint: Some("missing-parent/file".into()),
        }),
        "rhs".into(),
    );
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    let lookup_count = Arc::new(Mutex::new(0));
    let lookup_count_worker = lookup_count.clone();
    let (ticket, staging_rx) = jobs.submit(Duration::MAX, move || {
        run_diff_handoff_with(
            good_left,
            bad_right,
            &cancelled,
            move |_| {
                *lookup_count_worker.lock().unwrap() += 1;
                Some(std::path::PathBuf::from("/fake/meld"))
            },
            |_, _, _| true,
        )
    });
    let staging_failure = staging_rx
        .recv_timeout(Duration::from_secs(1))
        .unwrap()
        .unwrap();
    assert!(
        staging_failure
            .unwrap_err()
            .contains("Failed to stage diff rhs file")
    );
    assert_eq!(*lookup_count.lock().unwrap(), 0);
    drop(ticket);
    assert_staged_bytes_cleaned(&partial_stage_bytes);

    std::fs::remove_dir_all(fixture_dir).unwrap();
}

#[test]
fn handoff_failure_and_running_cancellation_remove_owned_staging_files() {
    use std::sync::mpsc;
    use std::time::Duration;

    let left_bytes =
        format!("diff-launch-fail-left-{}", uuid::Uuid::new_v4().simple()).into_bytes();
    let right_bytes =
        format!("diff-launch-fail-right-{}", uuid::Uuid::new_v4().simple()).into_bytes();
    let target = |bytes: &[u8], side: &str| {
        DiffHandoffTarget::Shared(
            std::sync::Arc::new(DiffTarget::ClipboardText {
                label: side.into(),
                content: String::from_utf8(bytes.to_vec()).unwrap(),
                ext_hint: Some("txt".into()),
            }),
            side.into(),
        )
    };

    let jobs = BackgroundJobs::new(1, 1);
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    let left_target = target(&left_bytes, "lhs");
    let right_target = target(&right_bytes, "rhs");
    let (ticket, rx) = jobs.submit(Duration::MAX, move || {
        run_diff_handoff_with(
            left_target,
            right_target,
            &cancelled,
            |command| Some(std::path::PathBuf::from(format!("/fake/{command}"))),
            |_, _, _| false,
        )
    });
    assert!(
        rx.recv_timeout(Duration::from_secs(1))
            .unwrap()
            .unwrap()
            .is_err()
    );
    drop(ticket);
    assert_staged_bytes_cleaned(&left_bytes);
    assert_staged_bytes_cleaned(&right_bytes);

    let success_left_bytes =
        format!("diff-success-left-{}", uuid::Uuid::new_v4().simple()).into_bytes();
    let success_right_bytes =
        format!("diff-success-right-{}", uuid::Uuid::new_v4().simple()).into_bytes();
    let left_target = target(&success_left_bytes, "lhs");
    let right_target = target(&success_right_bytes, "rhs");
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    let (paths_tx, paths_rx) = mpsc::channel();
    let (ticket, rx) = jobs.submit(Duration::MAX, move || {
        run_diff_handoff_with(
            left_target,
            right_target,
            &cancelled,
            |_| Some(std::path::PathBuf::from("/fake/meld")),
            move |_, left, right| {
                let _ = paths_tx.send((left.to_path_buf(), right.to_path_buf()));
                true
            },
        )
    });
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(1)).unwrap().unwrap(),
        Ok("Launched Meld comparison".to_string())
    );
    let (left_path, right_path) = paths_rx.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(std::fs::read(&left_path).unwrap(), success_left_bytes);
    assert_eq!(std::fs::read(&right_path).unwrap(), success_right_bytes);
    std::fs::remove_file(left_path).unwrap();
    std::fs::remove_file(right_path).unwrap();
    drop(ticket);

    let left_bytes = format!("diff-cancel-left-{}", uuid::Uuid::new_v4().simple()).into_bytes();
    let right_bytes = format!("diff-cancel-right-{}", uuid::Uuid::new_v4().simple()).into_bytes();
    let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let worker_cancelled = cancelled.clone();
    let left_target = target(&left_bytes, "lhs");
    let right_target = target(&right_bytes, "rhs");
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let (spawn_tx, spawn_rx) = mpsc::channel();
    let (ticket, rx) = jobs.submit(Duration::MAX, move || {
        run_diff_handoff_with(
            left_target,
            right_target,
            &worker_cancelled,
            move |_| {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
                Some(std::path::PathBuf::from("/fake/meld"))
            },
            move |_, _, _| {
                let _ = spawn_tx.send(());
                true
            },
        )
    });
    entered_rx.recv_timeout(Duration::from_secs(1)).unwrap();
    cancelled.store(true, std::sync::atomic::Ordering::Release);
    release_tx.send(()).unwrap();
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(1)).unwrap().unwrap(),
        Err("External handoff cancelled".to_string())
    );
    assert!(spawn_rx.try_recv().is_err());
    drop(ticket);
    assert_staged_bytes_cleaned(&left_bytes);
    assert_staged_bytes_cleaned(&right_bytes);
}

#[test]
fn replacing_and_dropping_diff_viewer_cancel_queued_handoffs() {
    use std::sync::{Arc, atomic::AtomicUsize, mpsc};
    use std::time::Duration;

    let jobs = BackgroundJobs::new(1, 3);
    let (blocker_started_tx, blocker_started_rx) = mpsc::channel();
    let (blocker_release_tx, blocker_release_rx) = mpsc::channel();
    let (_blocker_ticket, blocker_rx) = jobs.submit(Duration::MAX, move || {
        let _ = blocker_started_tx.send(());
        let _ = blocker_release_rx.recv();
    });
    blocker_started_rx
        .recv_timeout(Duration::from_secs(1))
        .unwrap();

    let mut state = DiffViewerState::new(
        DiffTarget::ClipboardText {
            label: "left".into(),
            content: "left fixture".into(),
            ext_hint: Some("txt".into()),
        },
        DiffTarget::ClipboardText {
            label: "right".into(),
            content: "right fixture".into(),
            ext_hint: Some("txt".into()),
        },
        DiffDisplayMode::Inline,
    );
    state.wait_for_completion();

    let lookups = Arc::new(AtomicUsize::new(0));
    let first_lookups = lookups.clone();
    state.trigger_escape_hatch_on(
        0.0,
        &jobs,
        move |_| {
            first_lookups.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            None
        },
        |_, _, _| false,
    );
    let second_lookups = lookups.clone();
    state.trigger_escape_hatch_on(
        0.1,
        &jobs,
        move |_| {
            second_lookups.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            None
        },
        |_, _, _| false,
    );
    let closing_flag = state.handoff_cancel.as_ref().unwrap().0.clone();
    drop(state);
    assert!(closing_flag.load(std::sync::atomic::Ordering::Acquire));

    let (sentinel_ticket, sentinel_rx) = jobs.submit(Duration::MAX, || ());
    blocker_release_tx.send(()).unwrap();
    blocker_rx
        .recv_timeout(Duration::from_secs(1))
        .unwrap()
        .unwrap();
    sentinel_rx
        .recv_timeout(Duration::from_secs(1))
        .unwrap()
        .unwrap();
    assert_eq!(lookups.load(std::sync::atomic::Ordering::Relaxed), 0);
    drop(sentinel_ticket);
}

#[test]
fn dropping_diff_viewer_cancels_queued_compute() {
    use std::sync::mpsc;
    use std::time::Duration;

    let jobs = BackgroundJobs::new(1, 1);
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let _blocker = jobs.submit(Duration::MAX, move || {
        let _ = started_tx.send(());
        let _ = release_rx.recv();
    });
    started_rx.recv_timeout(Duration::from_secs(1)).unwrap();

    let left = DiffTarget::ClipboardText {
        label: "Left".to_string(),
        content: "left".to_string(),
        ext_hint: Some("txt".to_string()),
    };
    let right = DiffTarget::ClipboardText {
        label: "Right".to_string(),
        content: "right".to_string(),
        ext_hint: Some("txt".to_string()),
    };
    let state = DiffViewerState::new_with_jobs(left, right, DiffDisplayMode::Inline, &jobs);
    let cancel = std::sync::Arc::clone(&state.compute_job.as_ref().unwrap().token);
    drop(state);

    assert!(cancel.load(std::sync::atomic::Ordering::Relaxed));
    let _ = release_tx.send(());
}

#[test]
fn ansi_long_line_scrolls_to_full_tail_with_readable_colors_in_both_appearances() {
    use little_clip_core::config::WorkbenchAppearance;
    use little_clip_core::palette::contrast_ratio;

    let prefix = "x".repeat(5_000);
    let ansi = format!(
        "{prefix}\x1b[31mSTANDARD_END\x1b[0m \x1b[38;2;14;43;61mTRUECOLOR_END\x1b[0m \x1b[38;5;196m256COLOR_END\x1b[0m"
    );
    let layout_job = ansi_to_layout_job(&ansi, crate::ui_ext::MONO_FONT_SIZE);
    let plain = layout_job.text.clone();
    let marker = "256COLOR_END";
    let marker_start = plain.find(marker).expect("plain ANSI tail marker");

    for appearance in [WorkbenchAppearance::Light, WorkbenchAppearance::Dark] {
        let palette = crate::ui_appearance::palette(appearance);
        let console = crate::hex_to_c32(&palette.colors.console_surface);
        for token in ["STANDARD_END", "TRUECOLOR_END", "256COLOR_END"] {
            let section = layout_job
                .sections
                .iter()
                .find(|section| {
                    layout_job.text[section.byte_range.start.0..section.byte_range.end.0]
                        .contains(token)
                })
                .unwrap_or_else(|| panic!("missing ANSI section for {token}"));
            let foreground = section.format.color;
            assert!(
                contrast_ratio(
                    (console.r(), console.g(), console.b()),
                    (foreground.r(), foreground.g(), foreground.b()),
                ) >= 4.5,
                "{appearance:?}: {token} foreground lacks contrast against console surface"
            );
        }

        let lhs = DiffTarget::ClipboardText {
            label: "Left".to_string(),
            content: "left placeholder".to_string(),
            ext_hint: Some("txt".to_string()),
        };
        let rhs = DiffTarget::ClipboardText {
            label: "Right".to_string(),
            content: "right placeholder".to_string(),
            ext_hint: Some("txt".to_string()),
        };
        let mut state = DiffViewerState::new(lhs, rhs, DiffDisplayMode::Inline);
        state.result = DiffResult {
            engine_name: "ANSI fixture".to_string(),
            raw_ansi: ansi.clone(),
            is_identical: false,
            mode: DiffDisplayMode::Inline,
        };
        state.layout_job = layout_job.clone();
        state.compute_job = None;

        let ctx = egui::Context::default();
        crate::ui_ext::configure_workbench_style(&ctx);
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 620.0));
        let mut time = 0.0;
        let mut render = |events: Vec<egui::Event>| {
            time += 0.05;
            clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(screen_rect),
                    time: Some(time),
                    events,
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

        let initial = render(Vec::new());
        let find_line = |output: &egui::FullOutput| {
            output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) if text.galley.text() == plain => {
                        Some((text.pos, text.galley.clone(), clipped.clip_rect))
                    }
                    _ => None,
                })
        };
        let find_console_rect = |output: &egui::FullOutput| {
            output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Rect(rect) if rect.fill == console => Some(rect.rect),
                    _ => None,
                })
                .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
        };
        let (initial_pos, initial_galley, viewport) =
            find_line(&initial).expect("full ANSI line should render without elision");
        let initial_size = initial_galley.size();
        assert!(
            initial_size.x > viewport.width() * 10.0,
            "long-line size {} should greatly exceed viewport width {}",
            initial_size.x,
            viewport.width()
        );
        assert!(plain.ends_with(marker));

        let console_rect = find_console_rect(&initial).expect("console surface should render");
        let content_viewport = console_rect.shrink(crate::ui_ext::SPACE_SM);
        let scroll_point = content_viewport.center();
        let _ = render(vec![
            egui::Event::PointerMoved(scroll_point),
            clip_ui::test_support::scroll(egui::vec2(-100_000.0, 0.0)),
        ]);
        let mut scrolled = None;
        for _ in 0..24 {
            scrolled = Some(render(Vec::new()));
        }
        let scrolled = scrolled.unwrap();
        let (scrolled_pos, scrolled_galley, scrolled_viewport) =
            find_line(&scrolled).expect("scrolled ANSI line should retain its complete galley");
        let scrolled_console_rect =
            find_console_rect(&scrolled).expect("scrolled console surface should render");
        let scrolled_content_viewport = scrolled_console_rect.shrink(crate::ui_ext::SPACE_SM);
        assert_eq!(scrolled_galley.size(), initial_size);
        assert!(
            scrolled_pos.x < initial_pos.x - viewport.width(),
            "horizontal pan should advance across the long line: {initial_pos:?} -> {scrolled_pos:?}"
        );
        let first = scrolled_galley.pos_from_cursor(egui::text::CCursor::new(marker_start));
        let last = scrolled_galley.pos_from_cursor(egui::text::CCursor::new(
            marker_start + marker.chars().count(),
        ));
        let marker_rect = first.union(last).translate(scrolled_pos.to_vec2());
        let visible = scrolled_viewport.intersect(scrolled_content_viewport);
        let tolerance = 1.0 / ctx.pixels_per_point();
        assert!(
            visible.expand(tolerance).contains_rect(marker_rect),
            "{appearance:?}: far ANSI marker should be brought fully into the console viewport: {marker_rect:?} in {visible:?}"
        );
        assert_eq!(
            find_line(&scrolled).unwrap().1.size().x,
            initial_size.x,
            "long ANSI line must not be elided after scrolling"
        );
    }
}

#[test]
fn external_handoff_stages_both_exact_operands_with_expected_extensions() {
    let lhs = std::sync::Arc::new(DiffTarget::ClipboardText {
        label: "left fixture".into(),
        content: "left exact\nclipboard bytes\n".into(),
        ext_hint: Some("md".into()),
    });
    let rhs = std::sync::Arc::new(DiffTarget::Image {
        label: "right fixture".into(),
        path: None,
        bytes: b"right encoded image bytes".to_vec(),
        width: 1,
        height: 1,
        mime: "image/png".into(),
    });

    let lhs_path = DiffHandoffTarget::from_target(&lhs, "lhs").stage().unwrap();
    let rhs_path = DiffHandoffTarget::from_target(&rhs, "rhs").stage().unwrap();
    assert_eq!(
        lhs_path.path.extension().and_then(|ext| ext.to_str()),
        Some("md")
    );
    assert_eq!(
        rhs_path.path.extension().and_then(|ext| ext.to_str()),
        Some("png")
    );
    assert_eq!(
        std::fs::read(&lhs_path.path).unwrap(),
        b"left exact\nclipboard bytes\n"
    );
    assert_eq!(
        std::fs::read(&rhs_path.path).unwrap(),
        b"right encoded image bytes"
    );
}

#[test]
fn external_handoff_reports_temp_write_failure() {
    let target = std::sync::Arc::new(DiffTarget::ClipboardText {
        label: "fixture".into(),
        content: "data".into(),
        ext_hint: Some("missing-parent/file".into()),
    });
    assert!(
        DiffHandoffTarget::from_target(&target, "lhs")
            .stage()
            .unwrap_err()
            .contains("Failed to stage diff lhs file")
    );
}

#[test]
fn pending_diff_copy_defers_close_and_preserves_worker_error() {
    let target = || DiffTarget::ClipboardText {
        label: "fixture".into(),
        content: "text".into(),
        ext_hint: None,
    };
    let mut state = DiffViewerState::new(target(), target(), DiffDisplayMode::Inline);
    state.wait_for_completion();
    let jobs = BackgroundJobs::new(1, 1);
    let (release, wait) = std::sync::mpsc::channel();
    state.copy_job = Some(crate::desktop_ipc::PendingRequest::start(
        &jobs,
        move || {
            wait.recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            Err("controlled copy failure".into())
        },
    ));
    let ctx = egui::Context::default();
    let palette = crate::ui_appearance::palette(
        little_clip_core::config::AppConfig::default()
            .workbench
            .appearance,
    );
    let mut close = true;
    let output = clip_ui::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
        ctx.root_ui(|ui| {
            egui::CentralPanel::default()
                .show(ui, |ui| state.render_ui(ui, ctx, &palette, &mut close))
        });
    });
    assert!(!close);
    assert!(
        output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .iter()
            .any(|command| matches!(command, egui::ViewportCommand::CancelClose))
    );
    release.send(()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while state.copy_pending() {
        state.poll_copy_job(1.0);
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(
        state
            .status_toast
            .as_ref()
            .unwrap()
            .0
            .contains("controlled copy failure")
    );
}

#[test]
fn overlay_mode_retains_previous_texture_during_tolerance_recompute() {
    let temp_dir = tempfile::tempdir().unwrap();
    let left_path = temp_dir.path().join("left.png");
    let right_path = temp_dir.path().join("right.png");
    let left = image::RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 0, 255]));
    let mut right = left.clone();
    right.put_pixel(1, 1, image::Rgba([255, 255, 255, 255]));
    left.save(&left_path).unwrap();
    right.save(&right_path).unwrap();

    let left = little_clip_core::ClipItem::from_single_file(&left_path);
    let right = little_clip_core::ClipItem::from_single_file(&right_path);
    let left = little_clip_ops::diff::resolve_diff_target(&left).unwrap();
    let right = little_clip_ops::diff::resolve_diff_target(&right).unwrap();
    let mut state = DiffViewerState::new(left, right, DiffDisplayMode::SideBySide);
    state.wait_for_completion();
    state.image_mode = ImageDiffViewMode::Overlay;
    state.ensure_raster_overlay();
    state.wait_for_completion();

    let ctx = egui::Context::default();
    crate::ui_ext::configure_workbench_style(&ctx);
    let palette =
        crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
    let mut close = false;
    let mut time = 0.0;

    let mut render = |state: &mut DiffViewerState| {
        time += 0.25;
        clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1100.0, 760.0),
                )),
                time: Some(time),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default()
                        .show(ui, |ui| state.render_ui(ui, ctx, &palette, &mut close))
                });
            },
        )
    };

    let ready = render(&mut state);
    assert!(
        state.graphical.has_overlay_for(state.raster_order[0]),
        "overlay texture should be prepared on first render"
    );
    assert!(!ready.shapes.iter().any(|clipped| matches!(
        &clipped.shape,
        egui::Shape::Text(t) if t.galley.text() == "Comparing Images..."
    )));

    // Simulate tolerance adjustment starting a new background overlay job without clearing texture.
    state.image_result = None;
    state.raster_overlay = [None, None];
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let jobs = BackgroundJobs::new(1, 1);
    state.compute_job = Some(Task::start_unbounded(&jobs, move |_| {
        let _ = release_rx.recv_timeout(std::time::Duration::from_secs(2));
        Err("cancelled".into())
    }));

    // Render frames across the 180ms debounce plus the Area sizing and paint passes.
    let _ = render(&mut state);
    let _ = render(&mut state);
    let recomputing = render(&mut state);
    let _ = release_tx.send(());
    assert!(
        state.graphical.has_overlay_for(state.raster_order[0]),
        "previous overlay texture should stay retained while tolerance recomputes"
    );
    assert!(
        !recomputing.shapes.iter().any(|clipped| matches!(
            &clipped.shape,
            egui::Shape::Text(t) if t.galley.text() == "Comparing Images..."
        )),
        "tolerance recompute must not blank the viewport with a modal card"
    );
    assert!(
        recomputing.shapes.iter().any(|clipped| matches!(
            &clipped.shape,
            egui::Shape::Text(t) if t.galley.text() == "Updating overlay…"
        )),
        "debounced updating overlay badge should appear as a non-disruptive pill"
    );
}
