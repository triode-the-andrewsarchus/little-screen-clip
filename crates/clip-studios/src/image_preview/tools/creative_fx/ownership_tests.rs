use super::*;

fn state() -> ImagePreviewState {
    state_from_image(
        image::DynamicImage::ImageRgba8(RgbaImage::new(8, 8)),
        image::ImageFormat::Png,
    )
}

fn state_from_image(image: image::DynamicImage, format: image::ImageFormat) -> ImagePreviewState {
    let mut bytes = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut bytes), format)
        .unwrap();
    let mut state = ImagePreviewState::from_bytes_with_meta(
        bytes,
        "image/png".into(),
        None,
        "Creative FX ownership".into(),
        &AppConfig::default(),
    )
    .unwrap();
    state.active_mode = ImageToolMode::CreativeFx;
    state.creative_fx_state.selected_fx = CreativeFxType::LensAberration;
    state
}

fn wait_render(state: &mut ImagePreviewState, jobs: &BackgroundJobs) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while state.creative_fx_state.is_rendering {
        state.poll_creative_fx_on(jobs);
        assert!(
            std::time::Instant::now() < deadline,
            "Creative FX render timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn byte_bend_keeps_the_encoded_format_when_clearing_the_map() {
    for (format, expected) in [
        (image::ImageFormat::Png, ByteBendProfile::Png),
        (image::ImageFormat::Jpeg, ByteBendProfile::Jpeg),
        (image::ImageFormat::WebP, ByteBendProfile::WebP),
        (image::ImageFormat::Bmp, ByteBendProfile::Rgb),
    ] {
        let mut state = state_from_image(
            image::DynamicImage::ImageRgb8(image::RgbImage::new(8, 8)),
            format,
        );
        state.creative_fx_state.select_fx(CreativeFxType::ByteBend);
        assert_eq!(state.creative_fx_state.byte_bend.params.profile, expected);

        state.creative_fx_state.byte_bend.clear_source();
        let CreativeFxParams::ByteBend(params) = state.creative_fx_state.current_params() else {
            panic!("Byte Bend preview params");
        };
        assert_eq!(params.profile, expected);
    }
}

#[test]
fn byte_map_scrolls_cycles_adjusts_and_brushes_in_place() {
    assert!(presets_for_fx(CreativeFxType::ByteBend).is_empty());
    let jobs = BackgroundJobs::new(1, 4);
    let mut state = state();
    let source = Arc::new(RgbaImage::from_fn(64, 64, |x, y| {
        image::Rgba([(x + y * y) as u8, (2 * x + 5 * y) as u8, (x * y) as u8, 255])
    }));
    state.current_rgba = source.clone();
    state.creative_fx_state.select_fx(CreativeFxType::ByteBend);
    let ctx = egui::Context::default();
    let palette = AppPalette::default();
    let time = std::cell::Cell::new(0.0);
    let frame = |state: &mut ImagePreviewState, events| {
        time.set(time.get() + 1.0 / 60.0);
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(270.0, 250.0))),
            time: Some(time.get()),
            events,
            ..Default::default()
        };
        clip_ui::test_support::run_frame(&ctx, input, |ctx| {
            ctx.root_ui(|ui| state.render_byte_bend_controls(ui, &palette));
        })
    };
    let output = frame(&mut state, Vec::new());
    let map = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Mesh(mesh) if mesh.calc_bounds().height() > 400.0 => {
                Some(mesh.calc_bounds().intersect(shape.clip_rect))
            }
            _ => None,
        })
        .expect("scrollable byte map");
    assert!((96.0..220.0).contains(&map.height()));

    let point = map.center();
    frame(&mut state, vec![egui::Event::PointerMoved(point)]);
    let initial_address = state.creative_fx_state.byte_bend.audition.unwrap().address;
    state.run_creative_fx_render_on(&jobs);
    wait_render(&mut state, &jobs);
    assert_ne!(
        state.creative_fx_state.preview_rgba.as_ref(),
        Some(source.as_ref())
    );
    state.apply_creative_fx();
    assert!(Arc::ptr_eq(&state.current_rgba, &source));

    frame(
        &mut state,
        vec![clip_ui::test_support::scroll(Vec2::new(0.0, -140.0))],
    );
    frame(&mut state, Vec::new());
    let address = state.creative_fx_state.byte_bend.audition.unwrap().address;
    assert!(
        address > initial_address,
        "wheel should browse a later part of the map"
    );
    // Let wheel smoothing finish before comparing an audition at a fixed cell.
    for _ in 0..60 {
        frame(&mut state, Vec::new());
    }

    let button = |pos, button, pressed| {
        vec![egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]
    };
    let click = |state: &mut ImagePreviewState, button_kind| {
        for pressed in [true, false] {
            frame(state, button(point, button_kind, pressed));
        }
    };
    let primary = egui::PointerButton::Primary;
    let audition = state.creative_fx_state.byte_bend.audition.unwrap();
    state.run_creative_fx_render_on(&jobs);
    wait_render(&mut state, &jobs);
    let preview = state.creative_fx_state.preview_rgba.clone().unwrap();
    click(&mut state, primary);
    let first = state.creative_fx_state.byte_bend.params.edits[0];
    assert_eq!(first, audition);
    state.run_creative_fx_render_on(&jobs);
    wait_render(&mut state, &jobs);
    assert_eq!(
        state.creative_fx_state.preview_rgba.as_ref(),
        Some(&preview)
    );

    frame(&mut state, vec![egui::Event::PointerMoved(map.left_top())]);
    frame(&mut state, vec![egui::Event::PointerMoved(point)]);
    let audition = state.creative_fx_state.byte_bend.audition.unwrap();
    assert_eq!(audition.mode, first.mode.next());
    let mut previous = first;
    for index in 0..ByteBendMode::ALL.len() {
        click(&mut state, primary);
        let [current] = state.creative_fx_state.byte_bend.params.edits.as_slice() else {
            panic!("clicking again should replace the edit");
        };
        assert_eq!(current.address, first.address);
        assert_eq!(current.mode, previous.mode.next());
        assert_ne!(current.variation, previous.variation);
        if index == 0 {
            assert_eq!(*current, audition);
        }
        previous = *current;
    }
    assert_eq!(previous.mode, first.mode);

    let secondary = egui::PointerButton::Secondary;
    click(&mut state, secondary);
    assert!(state.creative_fx_state.byte_bend.params.edits.is_empty());
    assert!(state.creative_fx_state.byte_bend.audition.is_none());

    let cell_width = map.width() / 28.0;
    let shifted = |cells| point + Vec2::new(cells * cell_width, 0.0);
    let mut edits = vec![first];
    for cells in [4.0, 7.0] {
        frame(&mut state, vec![egui::Event::PointerMoved(shifted(cells))]);
        let sampled = state.creative_fx_state.byte_bend.audition.unwrap();
        edits.push(sampled);
    }
    state.creative_fx_state.byte_bend.params.edits = edits.clone();
    frame(&mut state, button(point, secondary, true));
    assert_eq!(state.creative_fx_state.byte_bend.params.edits, edits[1..]);
    frame(&mut state, vec![egui::Event::PointerMoved(shifted(5.0))]);
    assert_eq!(state.creative_fx_state.byte_bend.params.edits, edits[2..]);
    frame(&mut state, button(shifted(7.0), secondary, false));
    assert!(state.creative_fx_state.byte_bend.params.edits.is_empty());
    assert!(state.creative_fx_state.byte_bend.audition.is_none());
    state.run_creative_fx_render_on(&jobs);
    wait_render(&mut state, &jobs);
    assert_eq!(
        state.creative_fx_state.preview_rgba.as_ref(),
        Some(source.as_ref())
    );

    frame(&mut state, button(point, primary, true));
    let held_address = state.creative_fx_state.byte_bend.audition.unwrap().address;
    time.set(time.get() + 0.2);
    frame(&mut state, Vec::new());
    let held = state.creative_fx_state.byte_bend.audition.unwrap();
    assert_eq!(held.address, held_address);
    assert!((1_700..2_400).contains(&held.span));
    let upper_left = map.left_top() + Vec2::new(4.0, 3.0);
    frame(&mut state, vec![egui::Event::PointerMoved(upper_left)]);
    let adjusted = state.creative_fx_state.byte_bend.audition.unwrap();
    assert_eq!(adjusted.address, held_address);
    assert!(adjusted.span > 3_500);
    assert_eq!(adjusted.variation, 0);
    let wheel = |y| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: Vec2::new(0.0, y),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    };
    let cycled = ByteBendEdit {
        mode: adjusted.mode.next(),
        ..adjusted
    };
    frame(&mut state, vec![wheel(-1.0)]);
    assert_eq!(state.creative_fx_state.byte_bend.audition, Some(cycled));
    frame(&mut state, Vec::new());
    assert_eq!(state.creative_fx_state.byte_bend.audition, Some(cycled));
    frame(&mut state, vec![wheel(1.0)]);
    assert_eq!(state.creative_fx_state.byte_bend.audition, Some(adjusted));
    frame(&mut state, vec![wheel(-1.0)]);
    assert!(state.creative_fx_state.byte_bend.params.edits.is_empty());
    frame(&mut state, button(upper_left, primary, false));
    assert_eq!(state.creative_fx_state.byte_bend.params.edits, [cycled]);
    frame(&mut state, Vec::new());
    assert!(state.creative_fx_state.byte_bend.audition.is_none());

    state.run_creative_fx_render_on(&jobs);
    wait_render(&mut state, &jobs);
    assert!(state.can_apply_creative_fx());
    state.apply_creative_fx();
    assert_eq!(state.undo_stack.last(), Some(&source));
    assert!(state.creative_fx_state.byte_bend.params.edits.is_empty());
}

fn occupy_executor(jobs: &BackgroundJobs) -> std::sync::mpsc::Sender<()> {
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let _ = jobs.submit(std::time::Duration::MAX, move || {
        started_tx.send(()).unwrap();
        release_rx.recv().unwrap();
    });
    started_rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    release_tx
}

fn fake_depth_output_script(
    directory: &std::path::Path,
    name: &str,
    output: &RgbaImage,
) -> std::path::PathBuf {
    let output_path = directory.join("depth-output.png");
    let mut png_bytes = Vec::new();
    output
        .write_to(
            &mut std::io::Cursor::new(&mut png_bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
    std::fs::write(&output_path, png_bytes).unwrap();
    let script = directory.join(name);
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\ncat >/dev/null\ncat '{}'\n",
            output_path.display()
        ),
    )
    .unwrap();
    script
}

fn wait_depth_mask(state: &mut ImagePreviewState, jobs: &BackgroundJobs) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while state.creative_fx_state.depth_estimation_in_progress {
        state.poll_creative_fx_on(jobs);
        assert!(
            std::time::Instant::now() < deadline,
            "fake depth helper timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn depth_mask_queue_full_retries_and_publishes_current_output() {
    let directory = tempfile::tempdir().unwrap();
    let output = RgbaImage::from_pixel(5, 3, image::Rgba([70, 110, 160, 255]));
    let script = fake_depth_output_script(directory.path(), "depth-output.sh", &output);
    let jobs = BackgroundJobs::new(1, 1);
    let release = occupy_executor(&jobs);
    let drained = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let drained_job = drained.clone();
    let _queued = jobs.submit(std::time::Duration::MAX, move || {
        drained_job.store(true, std::sync::atomic::Ordering::Release);
    });
    let mut state = state();
    state.creative_fx_state.lens_params.depth_mask.enabled = true;
    state.run_depth_estimation_for_fx_with_command_on(
        "sh".into(),
        vec![script.display().to_string()],
        &jobs,
    );
    let retained = std::sync::Arc::clone(
        &state
            .creative_fx_state
            .depth_request
            .as_ref()
            .unwrap()
            .snapshot
            .pixels,
    );
    state.poll_creative_fx_on(&jobs);
    let retry_at = state.creative_fx_state.depth_retry_at.unwrap();
    assert!(
        state
            .creative_fx_state
            .depth_queue_status
            .as_deref()
            .unwrap()
            .contains("waiting")
    );
    assert!(std::sync::Arc::ptr_eq(
        &retained,
        &state
            .creative_fx_state
            .depth_request
            .as_ref()
            .unwrap()
            .snapshot
            .pixels
    ));
    state.poll_creative_fx_on(&jobs);
    assert_eq!(state.creative_fx_state.depth_retry_at, Some(retry_at));
    release.send(()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !drained.load(std::sync::atomic::Ordering::Acquire) {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    state.creative_fx_state.depth_retry_at = Some(std::time::Instant::now());
    state.poll_creative_fx_on(&jobs);
    wait_depth_mask(&mut state, &jobs);
    assert_eq!(
        state.creative_fx_state.cached_depth_map.as_ref(),
        Some(&output)
    );
    assert!(state.creative_fx_state.depth_mask_for_active_fx().enabled);
    assert!(state.creative_fx_state.depth_estimation_error.is_none());
}

#[test]
fn queued_depth_mask_is_canceled_when_viewer_drops() {
    let directory = tempfile::tempdir().unwrap();
    let marker = directory.path().join("started");
    let script = directory.path().join("queued-depth.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho started > '{}'\ncat >/dev/null\n",
            marker.display()
        ),
    )
    .unwrap();
    let jobs = BackgroundJobs::new(1, 1);
    let release = occupy_executor(&jobs);
    let mut state = state();
    state.run_depth_estimation_for_fx_with_command_on(
        "sh".into(),
        vec![script.display().to_string()],
        &jobs,
    );
    assert!(state.creative_fx_state.depth_job_ticket.is_some());
    drop(state);
    release.send(()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let (_, rx) = jobs.submit(std::time::Duration::MAX, || ());
        match rx.recv_timeout(std::time::Duration::from_millis(20)) {
            Ok(Ok(())) => break,
            Ok(Err(JobError::QueueFull)) | Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                if std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            other => panic!("scheduler did not drain canceled depth mask: {other:?}"),
        }
    }
    assert!(!marker.exists());
}

#[cfg(unix)]
#[test]
fn running_depth_mask_is_killed_and_reaped_when_viewer_drops() {
    let directory = tempfile::tempdir().unwrap();
    let pid_file = directory.path().join("worker.pid");
    let script = directory.path().join("running-depth.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho $$ > '{}'\ncat >/dev/null\nsleep 30\n",
            pid_file.display()
        ),
    )
    .unwrap();
    let jobs = BackgroundJobs::new(1, 1);
    let mut state = state();
    state.run_depth_estimation_for_fx_with_command_on(
        "sh".into(),
        vec![script.display().to_string()],
        &jobs,
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !pid_file.exists() && std::time::Instant::now() < deadline {
        state.poll_creative_fx_on(&jobs);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(pid_file.exists(), "synthetic depth helper did not start");
    let pid = std::fs::read_to_string(pid_file)
        .unwrap()
        .trim()
        .parse::<u32>()
        .unwrap();
    let control = state
        .creative_fx_state
        .depth_process_control
        .as_ref()
        .unwrap()
        .clone();
    drop(state);
    assert!(control.cancel.load(std::sync::atomic::Ordering::SeqCst));
    assert_process_exited(pid);
}

#[test]
fn depth_result_after_intent_change_is_cached_without_changing_new_selection() {
    let directory = tempfile::tempdir().unwrap();
    let output = RgbaImage::from_pixel(4, 4, image::Rgba([30, 80, 120, 255]));
    let script = fake_depth_output_script(directory.path(), "late-depth.sh", &output);
    let jobs = BackgroundJobs::new(1, 1);
    let mut state = state();
    state.creative_fx_state.lens_params.depth_mask.enabled = true;
    state.run_depth_estimation_for_fx_with_command_on(
        "sh".into(),
        vec![script.display().to_string()],
        &jobs,
    );
    state.creative_fx_state.select_fx(CreativeFxType::Structure);
    wait_depth_mask(&mut state, &jobs);
    assert_eq!(
        state.creative_fx_state.cached_depth_map.as_ref(),
        Some(&output)
    );
    assert!(state.depth_mask_cache_is_current());
    assert!(!state.creative_fx_state.depth_mask_for_active_fx().enabled);
}

#[test]
fn current_depth_mask_failure_is_reported() {
    let directory = tempfile::tempdir().unwrap();
    let script = directory.path().join("fail-depth.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\ncat >/dev/null\necho synthetic depth failure >&2\nexit 7\n",
    )
    .unwrap();
    let jobs = BackgroundJobs::new(1, 1);
    let mut state = state();
    state.creative_fx_state.lens_params.depth_mask.enabled = true;
    state.run_depth_estimation_for_fx_with_command_on(
        "sh".into(),
        vec![script.display().to_string()],
        &jobs,
    );
    wait_depth_mask(&mut state, &jobs);
    assert!(
        state
            .creative_fx_state
            .depth_estimation_error
            .as_deref()
            .unwrap()
            .contains("synthetic depth failure")
    );
    assert!(!state.creative_fx_state.depth_estimation_in_progress);
}

#[test]
fn alpha_mask_queue_full_retries_and_publishes_current_output() {
    let directory = tempfile::tempdir().unwrap();
    let output = RgbaImage::from_pixel(5, 3, image::Rgba([70, 110, 160, 128]));
    let script = fake_depth_output_script(directory.path(), "alpha-output.sh", &output);
    let jobs = BackgroundJobs::new(1, 1);
    let release = occupy_executor(&jobs);
    let drained = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let drained_job = drained.clone();
    let _queued = jobs.submit(std::time::Duration::MAX, move || {
        drained_job.store(true, std::sync::atomic::Ordering::Release);
    });
    let mut state = state();
    state.creative_fx_state.lens_params.depth_mask.enabled = true;
    state.bg_removal_cmd = Some(format!("sh {}", script.display()));
    state.run_alpha_mask_for_fx_on(&jobs);
    let retained = std::sync::Arc::clone(
        &state
            .creative_fx_state
            .alpha_request
            .as_ref()
            .unwrap()
            .snapshot
            .pixels,
    );
    state.poll_creative_fx_on(&jobs);
    let retry_at = state.creative_fx_state.alpha_retry_at.unwrap();
    assert!(
        state
            .creative_fx_state
            .alpha_queue_status
            .as_deref()
            .unwrap()
            .contains("waiting")
    );
    assert!(std::sync::Arc::ptr_eq(
        &retained,
        &state
            .creative_fx_state
            .alpha_request
            .as_ref()
            .unwrap()
            .snapshot
            .pixels
    ));
    state.poll_creative_fx_on(&jobs);
    assert_eq!(state.creative_fx_state.alpha_retry_at, Some(retry_at));
    release.send(()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !drained.load(std::sync::atomic::Ordering::Acquire) {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    state.creative_fx_state.alpha_retry_at = Some(std::time::Instant::now());
    state.poll_creative_fx_on(&jobs);
    wait_alpha_mask(&mut state, &jobs);
    assert_eq!(
        state.creative_fx_state.cached_background_removal.as_ref(),
        Some(&output)
    );
    assert_eq!(
        state.creative_fx_state.depth_mask_for_active_fx().source,
        CreativeFxMaskSource::BackgroundRemovalAlpha
    );
    assert!(state.creative_fx_state.depth_mask_for_active_fx().enabled);
    assert!(state.creative_fx_state.alpha_mask_error.is_none());
}

fn wait_alpha_mask(state: &mut ImagePreviewState, jobs: &BackgroundJobs) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while state.creative_fx_state.alpha_mask_in_progress {
        state.poll_creative_fx_on(jobs);
        assert!(
            std::time::Instant::now() < deadline,
            "fake alpha helper timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn queued_alpha_mask_is_canceled_when_viewer_drops() {
    let directory = tempfile::tempdir().unwrap();
    let marker = directory.path().join("started");
    let script = directory.path().join("queued-alpha.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho started > '{}'\ncat >/dev/null\n",
            marker.display()
        ),
    )
    .unwrap();
    let jobs = BackgroundJobs::new(1, 1);
    let release = occupy_executor(&jobs);
    let mut state = state();
    state.bg_removal_cmd = Some(format!("sh {}", script.display()));
    state.run_alpha_mask_for_fx_on(&jobs);
    assert!(state.creative_fx_state.alpha_job_ticket.is_some());
    drop(state);
    release.send(()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let (_, rx) = jobs.submit(std::time::Duration::MAX, || ());
        match rx.recv_timeout(std::time::Duration::from_millis(20)) {
            Ok(Ok(())) => break,
            Ok(Err(JobError::QueueFull)) | Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                if std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            other => panic!("scheduler did not drain canceled alpha mask: {other:?}"),
        }
    }
    assert!(!marker.exists());
}

#[cfg(unix)]
#[test]
fn running_alpha_mask_is_killed_and_reaped_when_viewer_drops() {
    let directory = tempfile::tempdir().unwrap();
    let pid_file = directory.path().join("worker.pid");
    let script = directory.path().join("running-alpha.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho $$ > '{}'\ncat >/dev/null\nsleep 30\n",
            pid_file.display()
        ),
    )
    .unwrap();
    let jobs = BackgroundJobs::new(1, 1);
    let mut state = state();
    state.bg_removal_cmd = Some(format!("sh {}", script.display()));
    state.run_alpha_mask_for_fx_on(&jobs);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !pid_file.exists() && std::time::Instant::now() < deadline {
        state.poll_creative_fx_on(&jobs);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(pid_file.exists(), "synthetic alpha helper did not start");
    let pid = std::fs::read_to_string(pid_file)
        .unwrap()
        .trim()
        .parse::<u32>()
        .unwrap();
    let control = state
        .creative_fx_state
        .alpha_process_control
        .as_ref()
        .unwrap()
        .clone();
    drop(state);
    assert!(control.cancel.load(std::sync::atomic::Ordering::SeqCst));
    assert_process_exited(pid);
}

#[test]
fn alpha_result_after_intent_change_is_cached_without_changing_new_selection() {
    let directory = tempfile::tempdir().unwrap();
    let output = RgbaImage::from_pixel(4, 4, image::Rgba([30, 80, 120, 128]));
    let script = fake_depth_output_script(directory.path(), "late-alpha.sh", &output);
    let jobs = BackgroundJobs::new(1, 1);
    let mut state = state();
    state.creative_fx_state.lens_params.depth_mask.enabled = true;
    state.bg_removal_cmd = Some(format!("sh {}", script.display()));
    state.run_alpha_mask_for_fx_on(&jobs);
    state.creative_fx_state.select_fx(CreativeFxType::Structure);
    wait_alpha_mask(&mut state, &jobs);
    assert_eq!(
        state.creative_fx_state.cached_background_removal.as_ref(),
        Some(&output)
    );
    assert!(state.alpha_mask_cache_is_current());
    assert!(!state.creative_fx_state.depth_mask_for_active_fx().enabled);
}

#[test]
fn current_alpha_mask_failure_is_reported() {
    let directory = tempfile::tempdir().unwrap();
    let script = directory.path().join("fail-alpha.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\ncat >/dev/null\necho synthetic alpha failure >&2\nexit 7\n",
    )
    .unwrap();
    let jobs = BackgroundJobs::new(1, 1);
    let mut state = state();
    state.creative_fx_state.lens_params.depth_mask.enabled = true;
    state.bg_removal_cmd = Some(format!("sh {}", script.display()));
    state.run_alpha_mask_for_fx_on(&jobs);
    wait_alpha_mask(&mut state, &jobs);
    assert!(
        state
            .creative_fx_state
            .alpha_mask_error
            .as_deref()
            .unwrap()
            .contains("synthetic alpha failure")
    );
    assert!(!state.creative_fx_state.alpha_mask_in_progress);
}

#[test]
fn render_saturation_retries_after_deadline_and_matches_direct_output() {
    let jobs = BackgroundJobs::new(1, 1);
    let release = occupy_executor(&jobs);
    let drained = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let drained_job = drained.clone();
    let _queued = jobs.submit(std::time::Duration::MAX, move || {
        drained_job.store(true, std::sync::atomic::Ordering::Release);
    });
    let mut state = state();
    let input = state.current_rgba.clone();
    let depth = state.creative_fx_state.cached_depth_map.clone();
    let alpha = state.creative_fx_state.cached_background_removal.clone();
    let params = state.creative_fx_state.current_params();
    let expected = apply_creative_fx_with_masks_cancellable(
        &input,
        depth.as_ref(),
        alpha.as_ref(),
        &params,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();

    state.run_creative_fx_render_on(&jobs);
    state.poll_creative_fx_on(&jobs);
    let retry_at = state.creative_fx_state.render_retry_at.unwrap();
    assert!(retry_at > std::time::Instant::now());
    assert!(
        state
            .creative_fx_state
            .render_error
            .as_deref()
            .unwrap()
            .contains("Waiting")
    );
    state.poll_creative_fx_on(&jobs);
    assert_eq!(state.creative_fx_state.render_retry_at, Some(retry_at));
    release.send(()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !drained.load(std::sync::atomic::Ordering::Acquire) {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    state.creative_fx_state.render_retry_at = Some(std::time::Instant::now());
    state.poll_creative_fx_on(&jobs);
    wait_render(&mut state, &jobs);
    assert_eq!(
        state.creative_fx_state.preview_rgba.as_ref(),
        Some(&expected)
    );
    assert!(state.creative_fx_state.render_error.is_none());
}

#[test]
fn leaving_creative_fx_clears_cancelled_retry_status() {
    let jobs = BackgroundJobs::new(1, 1);
    let release = occupy_executor(&jobs);
    let _queued = jobs.submit(std::time::Duration::MAX, || ());
    let mut state = state();
    state.run_creative_fx_render_on(&jobs);
    state.poll_creative_fx_on(&jobs);
    assert!(state.creative_fx_state.render_retry_at.is_some());
    state.active_mode = ImageToolMode::View;
    state.poll_creative_fx_on(&jobs);
    assert!(state.creative_fx_state.render_retry_at.is_none());
    assert!(state.creative_fx_state.render_error.is_none());
    release.send(()).unwrap();
}

#[test]
fn queued_render_is_cancelled_when_viewer_drops() {
    let jobs = BackgroundJobs::new(1, 1);
    let release = occupy_executor(&jobs);
    let mut state = state();
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let worker_calls = calls.clone();
    state.run_creative_fx_render_with_on(&jobs, move |image, _, _, _, _| {
        worker_calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some(image.clone())
    });
    let ticket = state
        .creative_fx_state
        .render_job_ticket
        .as_ref()
        .unwrap()
        .clone();
    let cancelled = state
        .creative_fx_state
        .render_cancel
        .as_ref()
        .unwrap()
        .clone();
    drop(state);
    assert!(cancelled.load(std::sync::atomic::Ordering::Acquire));
    drop(ticket);
    release.send(()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 0);
}

#[test]
fn active_render_cancellation_suppresses_stale_output() {
    let jobs = BackgroundJobs::new(1, 1);
    let mut state = state();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    state.run_creative_fx_render_with_on(&jobs, move |image, _, _, _, _| {
        started_tx.send(()).unwrap();
        release_rx.recv().unwrap();
        Some(image.clone())
    });
    started_rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    let cancel = state
        .creative_fx_state
        .render_cancel
        .as_ref()
        .unwrap()
        .clone();
    state.creative_fx_state.mark_dirty();
    assert!(cancel.load(std::sync::atomic::Ordering::Acquire));
    release_tx.send(()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    state.poll_creative_fx_on(&jobs);
    assert!(state.creative_fx_state.preview_rgba.is_none());
}

#[test]
fn thumbnail_queue_saturation_retries_incrementally_with_direct_pixel_parity() {
    let jobs = BackgroundJobs::new(1, 1);
    let release = occupy_executor(&jobs);
    let drained = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let drained_job = drained.clone();
    let _queued = jobs.submit(std::time::Duration::MAX, move || {
        drained_job.store(true, std::sync::atomic::Ordering::Release);
    });
    let mut state = state();
    state.run_creative_fx_thumbnail_batch_on(&jobs);
    state.poll_creative_fx_on(&jobs);
    let retry_at = state.creative_fx_state.thumbnail_retry_at.unwrap();
    assert!(retry_at > std::time::Instant::now());
    assert!(
        state
            .creative_fx_state
            .thumbnail_queue_status
            .as_deref()
            .unwrap()
            .contains("Waiting")
    );
    assert!(!state.creative_fx_state.is_generating_thumbnails);
    state.poll_creative_fx_on(&jobs);
    assert_eq!(state.creative_fx_state.thumbnail_retry_at, Some(retry_at));
    release.send(()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !drained.load(std::sync::atomic::Ordering::Acquire) {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    state.creative_fx_state.thumbnail_retry_at = Some(std::time::Instant::now());
    state.poll_creative_fx_on(&jobs);
    assert!(state.creative_fx_state.is_generating_thumbnails);

    let thumb_base = image::imageops::resize(
        state.current_rgba.as_ref(),
        42,
        28,
        image::imageops::FilterType::Nearest,
    );
    let expected: Vec<_> = CreativeFxType::all()
        .iter()
        .map(|fx| {
            let preset = default_preset_for_fx(*fx);
            (*fx, apply_creative_fx(&thumb_base, &preset.params))
        })
        .collect();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
    while state.creative_fx_state.is_generating_thumbnails {
        state.poll_creative_fx_on(&jobs);
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(
        state.creative_fx_state.pending_thumbnails.len(),
        expected.len()
    );
    for ((actual_fx, actual), (expected_fx, expected)) in state
        .creative_fx_state
        .pending_thumbnails
        .iter()
        .zip(expected.iter())
    {
        assert_eq!(actual_fx, expected_fx);
        assert_eq!(actual, expected);
    }
    assert!(state.creative_fx_state.thumbnail_queue_status.is_none());
}

#[test]
fn queued_thumbnail_batch_cancels_on_replacement() {
    let jobs = BackgroundJobs::new(1, 1);
    let release = occupy_executor(&jobs);
    let mut state = state();
    state.run_creative_fx_thumbnail_batch_on(&jobs);
    let old_cancel = state
        .creative_fx_state
        .thumbnail_cancel
        .as_ref()
        .unwrap()
        .clone();
    let result_rx = state.creative_fx_state.thumbnail_job_rx.take().unwrap();
    state.cancel_creative_fx_thumbnail_batch();
    assert!(old_cancel.load(std::sync::atomic::Ordering::Acquire));
    release.send(()).unwrap();
    assert_eq!(
        result_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap(),
        Err(JobError::Cancelled)
    );
}

#[test]
fn queued_thumbnail_batch_cancels_on_viewer_drop() {
    let jobs = BackgroundJobs::new(1, 1);
    let release = occupy_executor(&jobs);
    let mut state = state();
    state.run_creative_fx_thumbnail_batch_on(&jobs);
    let dropped_cancel = state
        .creative_fx_state
        .thumbnail_cancel
        .as_ref()
        .unwrap()
        .clone();
    let result_rx = state.creative_fx_state.thumbnail_job_rx.take().unwrap();
    drop(state);
    assert!(dropped_cancel.load(std::sync::atomic::Ordering::Acquire));
    release.send(()).unwrap();
    assert_eq!(
        result_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap(),
        Err(JobError::Cancelled)
    );
}

#[test]
fn stale_thumbnail_batch_messages_are_rejected_after_pixel_revision_changes() {
    let mut state = state();
    let old_revision = state.pixel_revision;
    let old_epoch = 7;
    state.creative_fx_state.thumbnail_epoch = old_epoch;
    state.creative_fx_state.thumbnail_pixel_revision = Some(old_revision);
    state.creative_fx_state.thumbnail_rx = Some({
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(CreativeFxThumbnailMsg {
            epoch: old_epoch,
            pixel_revision: old_revision,
            fx_type: CreativeFxType::LensAberration,
            rgba: RgbaImage::from_pixel(42, 28, image::Rgba([8, 9, 10, 255])),
        })
        .unwrap();
        rx
    });
    state.creative_fx_state.is_generating_thumbnails = true;
    state.mark_pixels_changed();
    state.poll_creative_fx();
    assert!(state.creative_fx_state.pending_thumbnails.is_empty());
    assert!(state.creative_fx_state.fx_thumbnails.is_empty());
    assert_ne!(state.creative_fx_state.thumbnail_epoch, old_epoch);
}

#[test]
fn creative_render_tokens_cancel_on_edits_exit_and_drop_then_reentry_renders() {
    let mut state = state();
    state.run_creative_fx_render();
    let parameter_job = state
        .creative_fx_state
        .render_cancel
        .as_ref()
        .unwrap()
        .clone();
    state.creative_fx_state.mark_dirty();
    assert!(parameter_job.load(std::sync::atomic::Ordering::Acquire));
    assert!(!state.creative_fx_state.is_rendering);
    assert!(state.creative_fx_state.render_rx.is_none());

    state.run_creative_fx_render();
    let pixel_job = state
        .creative_fx_state
        .render_cancel
        .as_ref()
        .unwrap()
        .clone();
    state.mark_pixels_changed();
    assert!(pixel_job.load(std::sync::atomic::Ordering::Acquire));
    assert!(!state.creative_fx_state.is_rendering);

    state.run_creative_fx_render();
    let exit_job = state
        .creative_fx_state
        .render_cancel
        .as_ref()
        .unwrap()
        .clone();
    state.set_tool_mode(ImageToolMode::View);
    assert!(exit_job.load(std::sync::atomic::Ordering::Acquire));
    state.set_tool_mode(ImageToolMode::CreativeFx);
    assert!(state.creative_fx_state.is_rendering);
    let drop_job = state
        .creative_fx_state
        .render_cancel
        .as_ref()
        .unwrap()
        .clone();
    drop(state);
    assert!(drop_job.load(std::sync::atomic::Ordering::Acquire));
}

#[test]
fn replacing_active_mask_cancels_old_creative_render() {
    let mut state = state();
    state.creative_fx_state.lens_params.depth_mask.enabled = true;
    state.run_creative_fx_render();
    let old_job = state
        .creative_fx_state
        .render_cancel
        .as_ref()
        .unwrap()
        .clone();
    let stamp = state.current_creative_fx_mask_stamp();
    state.accept_creative_fx_depth_mask(
        stamp,
        RgbaImage::from_pixel(8, 8, image::Rgba([128, 128, 128, 255])),
        true,
    );
    assert!(old_job.load(std::sync::atomic::Ordering::Acquire));
    assert!(state.creative_fx_state.is_rendering);
    assert!(state.creative_fx_state.render_cancel.is_some());
}

#[cfg(unix)]
fn sleeping_command(label: &str) -> (String, Vec<String>, std::path::PathBuf) {
    let script = std::env::temp_dir().join(format!(
        "clip-creative-fx-{label}-{}.py",
        std::process::id()
    ));
    std::fs::write(
        &script,
        super::super::background_removal::SLEEPING_PYTHON_FIXTURE,
    )
    .unwrap();
    ("python3".into(), vec![script.display().to_string()], script)
}

#[cfg(unix)]
fn assert_process_exited(pid: u32) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while std::time::Instant::now() < deadline {
        let result = unsafe { libc::kill(pid as i32, 0) };
        if result == -1 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("Creative FX child {pid} remained alive after cancellation");
}

#[cfg(unix)]
#[test]
fn creative_fx_depth_and_alpha_processes_stop_on_stale_source_and_viewer_drop() {
    let mut depth_stale = state();
    let (bin, args, script) = sleeping_command("depth-stale");
    depth_stale.run_depth_estimation_for_fx_with_command(bin, args);
    let pid = super::super::background_removal::wait_for_fixture_pid(&script);
    let control = depth_stale
        .creative_fx_state
        .depth_process_control
        .as_ref()
        .unwrap()
        .clone();
    depth_stale.mark_pixels_changed();
    depth_stale.poll_creative_fx();
    assert!(control.cancel.load(std::sync::atomic::Ordering::SeqCst));
    assert_process_exited(pid);
    let _ = std::fs::remove_file(script);

    let mut alpha_stale = state();
    let (bin, args, script) = sleeping_command("alpha-stale");
    alpha_stale.bg_removal_cmd = Some(format!("{bin} {}", args[0]));
    alpha_stale.run_alpha_mask_for_fx();
    let pid = super::super::background_removal::wait_for_fixture_pid(&script);
    let control = alpha_stale
        .creative_fx_state
        .alpha_process_control
        .as_ref()
        .unwrap()
        .clone();
    alpha_stale.mark_pixels_changed();
    alpha_stale.poll_creative_fx();
    assert!(control.cancel.load(std::sync::atomic::Ordering::SeqCst));
    assert_process_exited(pid);
    let _ = std::fs::remove_file(script);

    let mut depth_drop = state();
    let (bin, args, script) = sleeping_command("depth-drop");
    depth_drop.run_depth_estimation_for_fx_with_command(bin, args);
    let pid = super::super::background_removal::wait_for_fixture_pid(&script);
    let control = depth_drop
        .creative_fx_state
        .depth_process_control
        .as_ref()
        .unwrap()
        .clone();
    drop(depth_drop);
    assert!(control.cancel.load(std::sync::atomic::Ordering::SeqCst));
    assert_process_exited(pid);
    let _ = std::fs::remove_file(script);

    let mut alpha_drop = state();
    let (bin, args, script) = sleeping_command("alpha-drop");
    alpha_drop.bg_removal_cmd = Some(format!("{bin} {}", args[0]));
    alpha_drop.run_alpha_mask_for_fx();
    let pid = super::super::background_removal::wait_for_fixture_pid(&script);
    let control = alpha_drop
        .creative_fx_state
        .alpha_process_control
        .as_ref()
        .unwrap()
        .clone();
    drop(alpha_drop);
    assert!(control.cancel.load(std::sync::atomic::Ordering::SeqCst));
    assert_process_exited(pid);
    let _ = std::fs::remove_file(script);
}

fn install_render_message(state: &mut ImagePreviewState, message: CreativeFxMsg) {
    let stamp = match &message {
        CreativeFxMsg::Done { stamp, .. } | CreativeFxMsg::Error { stamp, .. } => stamp.clone(),
    };
    let (tx, rx) = std::sync::mpsc::channel();
    state.creative_fx_state.render_stamp = Some(stamp);
    state.creative_fx_state.render_rx = Some(rx);
    state.creative_fx_state.is_rendering = true;
    tx.send(Ok(Some(message))).unwrap();
}

#[test]
fn render_completion_accepts_current_success_and_discards_stale_success() {
    let mut current = state();
    let stamp = current.creative_fx_render_stamp();
    install_render_message(
        &mut current,
        CreativeFxMsg::Done {
            stamp,
            rgba: RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 255])),
            duration_ms: 4,
        },
    );
    current.poll_creative_fx();
    assert_eq!(
        current
            .creative_fx_state
            .preview_rgba
            .as_ref()
            .unwrap()
            .get_pixel(0, 0),
        &image::Rgba([1, 2, 3, 255])
    );
    assert_eq!(
        current.creative_fx_state.preview_stamp,
        Some(current.creative_fx_render_stamp())
    );

    let mut stale = state();
    let old_stamp = stale.creative_fx_render_stamp();
    install_render_message(
        &mut stale,
        CreativeFxMsg::Done {
            stamp: old_stamp,
            rgba: RgbaImage::from_pixel(8, 8, image::Rgba([9, 9, 9, 255])),
            duration_ms: 4,
        },
    );
    stale.creative_fx_state.lens_params.strength += 1.0;
    stale.creative_fx_state.mark_dirty();
    stale.creative_fx_state.lens_params.strength -= 1.0;
    stale.creative_fx_state.mark_dirty();

    stale.poll_creative_fx();

    assert!(stale.creative_fx_state.preview_rgba.is_none());
    assert!(!stale.creative_fx_state.is_rendering);
}

#[test]
fn render_failure_is_shown_only_for_current_stamp() {
    let mut current = state();
    let stamp = current.creative_fx_render_stamp();
    install_render_message(
        &mut current,
        CreativeFxMsg::Error {
            stamp,
            message: "current failure".into(),
        },
    );
    current.poll_creative_fx();
    assert_eq!(
        current.creative_fx_state.render_error.as_deref(),
        Some("current failure")
    );

    let mut stale = state();
    let old_stamp = stale.creative_fx_render_stamp();
    install_render_message(
        &mut stale,
        CreativeFxMsg::Error {
            stamp: old_stamp,
            message: "stale failure".into(),
        },
    );
    stale.creative_fx_state.select_fx(CreativeFxType::Structure);
    stale
        .creative_fx_state
        .select_fx(CreativeFxType::LensAberration);

    stale.poll_creative_fx();

    assert!(stale.creative_fx_state.render_error.is_none());
    assert!(!stale.creative_fx_state.is_rendering);
}

#[test]
fn mask_result_after_switch_is_cached_but_does_not_change_new_fx_settings() {
    let mut state = state();
    let stamp = state.current_creative_fx_mask_stamp();
    let (tx, rx) = std::sync::mpsc::channel();
    state.creative_fx_state.depth_estimation_stamp = Some(stamp.clone());
    state.creative_fx_state.depth_estimation_rx = Some(rx);
    state.creative_fx_state.depth_estimation_in_progress = true;
    tx.send(CreativeFxMaskMsg {
        stamp,
        result: Ok(RgbaImage::from_pixel(8, 8, image::Rgba([50, 50, 50, 255]))),
    })
    .unwrap();
    state.creative_fx_state.select_fx(CreativeFxType::Structure);

    state.poll_creative_fx();

    assert!(state.creative_fx_state.cached_depth_map.is_some());
    assert!(state.depth_mask_cache_is_current());
    assert!(!state.creative_fx_state.depth_mask_for_active_fx().enabled);
    assert!(!state.creative_fx_state.depth_estimation_in_progress);
    assert!(state.creative_fx_state.depth_estimation_rx.is_none());
}

#[test]
fn accepted_mask_completion_consumes_debounce_before_rendering() {
    let mut state = state();
    let stamp = state.current_creative_fx_mask_stamp();
    let (tx, rx) = std::sync::mpsc::channel();
    state.creative_fx_state.depth_estimation_stamp = Some(stamp.clone());
    state.creative_fx_state.depth_estimation_rx = Some(rx);
    state.creative_fx_state.depth_estimation_in_progress = true;
    tx.send(CreativeFxMaskMsg {
        stamp,
        result: Ok(RgbaImage::from_pixel(8, 8, image::Rgba([64, 64, 64, 255]))),
    })
    .unwrap();

    state.poll_creative_fx();

    assert!(state.creative_fx_state.depth_mask_for_active_fx().enabled);
    assert!(state.creative_fx_state.is_rendering);
    assert!(state.creative_fx_state.params_dirty_at.is_none());
}

#[test]
fn depth_result_after_reset_is_cached_without_reenabling_mask() {
    let mut state = state();
    let stamp = state.current_creative_fx_mask_stamp();
    let (tx, rx) = std::sync::mpsc::channel();
    state.creative_fx_state.depth_estimation_stamp = Some(stamp.clone());
    state.creative_fx_state.depth_estimation_rx = Some(rx);
    state.creative_fx_state.depth_estimation_in_progress = true;

    // Match Reset Defaults while the worker is running.
    state.creative_fx_state.lens_params.strength = 80.0;
    state.creative_fx_state.lens_params = LensAberrationParams::default();
    state.creative_fx_state.selected_preset_name = "Default".to_string();
    state.creative_fx_state.mark_dirty();
    tx.send(CreativeFxMaskMsg {
        stamp,
        result: Ok(RgbaImage::from_pixel(8, 8, image::Rgba([80, 80, 80, 255]))),
    })
    .unwrap();

    state.poll_creative_fx();

    assert!(state.creative_fx_state.cached_depth_map.is_some());
    assert!(!state.creative_fx_state.depth_mask_for_active_fx().enabled);
    assert!(!state.creative_fx_state.is_rendering);
}

#[test]
fn depth_result_after_preset_change_preserves_new_mask_intent() {
    let mut state = state();
    let stamp = state.current_creative_fx_mask_stamp();
    let (tx, rx) = std::sync::mpsc::channel();
    state.creative_fx_state.depth_estimation_stamp = Some(stamp.clone());
    state.creative_fx_state.depth_estimation_rx = Some(rx);
    state.creative_fx_state.depth_estimation_in_progress = true;

    // A preset can choose the other source and leave masking off.
    state.creative_fx_state.selected_preset_name = "Alpha Portrait".to_string();
    state.creative_fx_state.lens_params.depth_mask = DepthMaskConfig {
        enabled: false,
        source: CreativeFxMaskSource::BackgroundRemovalAlpha,
        invert: true,
        threshold: 0.4,
        feather: 0.15,
    };
    state.creative_fx_state.mark_dirty();
    tx.send(CreativeFxMaskMsg {
        stamp,
        result: Ok(RgbaImage::from_pixel(8, 8, image::Rgba([80, 80, 80, 255]))),
    })
    .unwrap();

    state.poll_creative_fx();

    assert!(state.creative_fx_state.cached_depth_map.is_some());
    assert_eq!(
        state.creative_fx_state.depth_mask_for_active_fx(),
        &DepthMaskConfig {
            enabled: false,
            source: CreativeFxMaskSource::BackgroundRemovalAlpha,
            invert: true,
            threshold: 0.4,
            feather: 0.15,
        }
    );
    assert!(!state.creative_fx_state.is_rendering);
}

#[test]
fn alpha_result_after_reset_is_cached_without_reenabling_mask() {
    let mut state = state();
    let stamp = state.current_creative_fx_mask_stamp();
    let (tx, rx) = std::sync::mpsc::channel();
    state.creative_fx_state.alpha_mask_stamp = Some(stamp.clone());
    state.creative_fx_state.alpha_mask_rx = Some(rx);
    state.creative_fx_state.alpha_mask_in_progress = true;
    state.creative_fx_state.lens_params.depth_mask.enabled = true;
    state.creative_fx_state.lens_params = LensAberrationParams::default();
    state.creative_fx_state.selected_preset_name = "Default".to_string();
    state.creative_fx_state.mark_dirty();
    tx.send(CreativeFxMaskMsg {
        stamp,
        result: Ok(RgbaImage::from_pixel(
            8,
            8,
            image::Rgba([128, 128, 128, 128]),
        )),
    })
    .unwrap();

    state.poll_creative_fx();

    assert!(state.creative_fx_state.cached_background_removal.is_some());
    assert!(!state.creative_fx_state.depth_mask_for_active_fx().enabled);
    assert!(!state.creative_fx_state.is_rendering);
}

#[test]
fn stale_mask_completion_is_discarded_and_old_cache_is_invalidated() {
    let mut state = state();
    let old_stamp = state.input_stamp();
    state.mark_pixels_changed();
    state.creative_fx_state.cached_depth_map =
        Some(RgbaImage::from_pixel(8, 8, image::Rgba([20, 20, 20, 255])));
    state.creative_fx_state.depth_map_input_stamp = Some(old_stamp.clone());
    state.creative_fx_state.depth_estimation_stamp =
        Some(state.creative_fx_state.mask_stamp(old_stamp.clone()));
    let (tx, rx) = std::sync::mpsc::channel();
    state.creative_fx_state.depth_estimation_rx = Some(rx);
    state.creative_fx_state.depth_estimation_in_progress = true;
    tx.send(CreativeFxMaskMsg {
        stamp: state.creative_fx_state.mask_stamp(old_stamp),
        result: Err("old depth failure".into()),
    })
    .unwrap();
    state.mark_pixels_changed();

    state.poll_creative_fx();

    assert!(state.creative_fx_state.cached_depth_map.is_none());
    assert!(!state.depth_mask_cache_is_current());
    assert!(state.creative_fx_state.depth_estimation_error.is_none());
    assert!(!state.creative_fx_state.depth_estimation_in_progress);
    assert!(state.creative_fx_state.depth_estimation_rx.is_none());
}

#[test]
fn invalidating_stale_mask_disables_only_configs_using_that_source() {
    let mut state = state();
    let old_stamp = state.input_stamp();
    state.mark_pixels_changed();
    state.creative_fx_state.cached_depth_map =
        Some(RgbaImage::from_pixel(8, 8, image::Rgba([20, 20, 20, 255])));
    state.creative_fx_state.depth_map_input_stamp = Some(old_stamp);
    state.creative_fx_state.cached_background_removal = Some(RgbaImage::from_pixel(
        8,
        8,
        image::Rgba([255, 255, 255, 255]),
    ));
    state.creative_fx_state.background_removal_input_stamp = Some(state.input_stamp());
    state.creative_fx_state.lens_params.depth_mask.enabled = true;
    state.creative_fx_state.lens_params.depth_mask.source = CreativeFxMaskSource::DepthMap;
    state
        .creative_fx_state
        .trichromatic_params
        .depth_mask
        .enabled = true;
    state
        .creative_fx_state
        .trichromatic_params
        .depth_mask
        .source = CreativeFxMaskSource::BackgroundRemovalAlpha;
    state.invalidate_stale_creative_fx_masks();

    assert!(state.creative_fx_state.cached_depth_map.is_none());
    assert!(state.creative_fx_state.cached_background_removal.is_some());
    assert!(!state.creative_fx_state.lens_params.depth_mask.enabled);
    assert!(
        state
            .creative_fx_state
            .trichromatic_params
            .depth_mask
            .enabled
    );
    assert!(state.creative_fx_state.params_dirty_at.is_none());
}

#[test]
fn reentering_creative_fx_after_pixel_edit_schedules_a_fresh_render() {
    let mut state = state();
    state.creative_fx_state.preview_rgba = Some(RgbaImage::new(8, 8));
    state.creative_fx_state.preview_stamp = Some(state.creative_fx_render_stamp());
    state.active_mode = ImageToolMode::Crop;
    state.mark_pixels_changed();
    state.creative_fx_state.params_dirty_at = Some(std::time::Instant::now());

    state.set_tool_mode(ImageToolMode::CreativeFx);

    assert!(state.creative_fx_state.is_rendering);
    assert!(state.creative_fx_state.params_dirty_at.is_none());
    assert_eq!(
        state.creative_fx_state.render_stamp,
        Some(state.creative_fx_render_stamp())
    );
}

#[test]
fn thumbnail_batch_drops_pending_textures_and_messages_for_old_pixels() {
    let ctx = egui::Context::default();
    let mut state = state();
    let old_revision = state.pixel_revision;
    let old_epoch = 4;
    state.creative_fx_state.thumbnail_epoch = old_epoch;
    state.creative_fx_state.thumbnail_pixel_revision = Some(old_revision);
    state.creative_fx_state.is_generating_thumbnails = true;
    state
        .creative_fx_state
        .pending_thumbnails
        .push((CreativeFxType::LensAberration, RgbaImage::new(2, 2)));
    let texture = ctx.load_texture(
        "stale_fx_thumbnail_test",
        egui::ColorImage::filled([2, 2], Color32::WHITE),
        egui::TextureOptions::LINEAR,
    );
    state
        .creative_fx_state
        .fx_thumbnails
        .insert(CreativeFxType::LensAberration, texture);
    let (tx, rx) = std::sync::mpsc::channel();
    state.creative_fx_state.thumbnail_rx = Some(rx);
    tx.send(CreativeFxThumbnailMsg {
        epoch: old_epoch,
        pixel_revision: old_revision,
        fx_type: CreativeFxType::LensAberration,
        rgba: RgbaImage::new(2, 2),
    })
    .unwrap();
    state.mark_pixels_changed();

    state.poll_creative_fx();

    assert!(state.creative_fx_state.pending_thumbnails.is_empty());
    assert!(state.creative_fx_state.fx_thumbnails.is_empty());
    assert!(state.creative_fx_state.thumbnail_rx.is_none());
    assert!(!state.creative_fx_state.is_generating_thumbnails);
    assert_ne!(state.creative_fx_state.thumbnail_epoch, old_epoch);
}

#[test]
fn thumbnail_poller_keeps_queued_messages_before_disconnect() {
    let mut state = state();
    let epoch = 9;
    let pixel_revision = state.pixel_revision;
    state.creative_fx_state.thumbnail_epoch = epoch;
    state.creative_fx_state.thumbnail_pixel_revision = Some(pixel_revision);
    state.creative_fx_state.is_generating_thumbnails = true;
    let (tx, rx) = std::sync::mpsc::channel();
    state.creative_fx_state.thumbnail_rx = Some(rx);
    tx.send(CreativeFxThumbnailMsg {
        epoch,
        pixel_revision,
        fx_type: CreativeFxType::LensAberration,
        rgba: RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 255])),
    })
    .unwrap();
    drop(tx);

    state.poll_creative_fx();

    assert_eq!(state.creative_fx_state.pending_thumbnails.len(), 1);
    assert!(!state.creative_fx_state.is_generating_thumbnails);
    assert!(state.creative_fx_state.thumbnail_rx.is_none());
}

#[test]
fn replacing_a_thumbnail_batch_cancels_only_its_own_run() {
    let mut state = state();
    state.run_creative_fx_thumbnail_batch();
    let old_run = state
        .creative_fx_state
        .thumbnail_cancel
        .as_ref()
        .unwrap()
        .clone();

    state.run_creative_fx_thumbnail_batch();
    let current_run = state
        .creative_fx_state
        .thumbnail_cancel
        .as_ref()
        .unwrap()
        .clone();

    assert!(old_run.load(std::sync::atomic::Ordering::Acquire));
    assert!(!current_run.load(std::sync::atomic::Ordering::Acquire));
    state.cancel_creative_fx_thumbnail_batch();
    assert!(current_run.load(std::sync::atomic::Ordering::Acquire));
}

#[test]
fn apply_rejects_a_preview_from_an_old_source_stamp() {
    let mut state = state();
    state.creative_fx_state.preview_rgba =
        Some(RgbaImage::from_pixel(8, 8, image::Rgba([8, 8, 8, 255])));
    state.creative_fx_state.preview_stamp = Some(state.creative_fx_render_stamp());
    state.mark_pixels_changed();

    state.apply_creative_fx();

    assert!(state.undo_stack.is_empty());
    assert_eq!(state.pixel_revision, 1);
    assert_eq!(
        state.current_rgba.get_pixel(0, 0),
        &image::Rgba([0, 0, 0, 0])
    );
}

#[test]
fn basic_controls_are_first_on_entry_and_reentry_preserves_adjustments() {
    let mut state = state();
    assert_eq!(CreativeFxType::all()[0], CreativeFxType::BasicControls);
    state.creative_fx_state.basic_params.contrast = 30.0;
    state.set_tool_mode(ImageToolMode::View);
    state.set_tool_mode(ImageToolMode::CreativeFx);
    assert_eq!(
        state.creative_fx_state.selected_fx,
        CreativeFxType::BasicControls
    );
    assert_eq!(state.creative_fx_state.basic_params.contrast, 30.0);
    state.creative_fx_state.select_fx(CreativeFxType::Structure);
    state.set_tool_mode(ImageToolMode::View);
    state.set_tool_mode(ImageToolMode::CreativeFx);
    assert_eq!(
        state.creative_fx_state.selected_fx,
        CreativeFxType::BasicControls
    );
    assert_eq!(state.creative_fx_state.basic_params.contrast, 30.0);
    let revision = state.creative_fx_state.params_revision;
    state.set_tool_mode(ImageToolMode::CreativeFx);
    assert_eq!(state.creative_fx_state.params_revision, revision);
    state.creative_fx_state.cancel_render();
    state.cancel_creative_fx_thumbnail_batch();
}

#[test]
fn basic_masked_zoom_preview_commits_and_undo_restores_original_pixels() {
    let jobs = BackgroundJobs::new(1, 4);
    let mut state = state();
    state.current_rgba = Arc::new(RgbaImage::from_fn(8, 8, |x, y| {
        image::Rgba([(x * 30) as u8, (y * 30) as u8, 90, 255])
    }));
    let original = state.current_rgba.clone();
    state
        .creative_fx_state
        .select_fx(CreativeFxType::BasicControls);
    state.creative_fx_state.basic_params.masked_zoom = 2.0;
    state.creative_fx_state.basic_params.depth_mask.enabled = true;
    state.creative_fx_state.cached_depth_map =
        Some(RgbaImage::from_pixel(8, 8, image::Rgba([255; 4])));
    state.creative_fx_state.depth_map_input_stamp = Some(state.input_stamp());
    state.run_creative_fx_render_on(&jobs);
    wait_render(&mut state, &jobs);
    assert!(state.creative_fx_preview_is_current());
    assert_ne!(
        state.creative_fx_state.preview_rgba.as_ref().unwrap(),
        original.as_ref()
    );
    state.apply_creative_fx();
    assert_ne!(state.current_rgba, original);
    state.undo();
    assert_eq!(state.current_rgba, original);
    state.creative_fx_state.cancel_render();
    state.cancel_creative_fx_thumbnail_batch();
}

#[test]
fn creative_fx_parameter_debounce_requests_a_repaint_without_pointer_input() {
    let ctx = egui::Context::default();
    let mut state = state();
    let palette = AppPalette::default();
    for fx in CreativeFxType::all() {
        let thumbnail = ctx.load_texture(
            format!("debounce-{fx:?}"),
            egui::ColorImage::filled([2, 2], Color32::BLACK),
            egui::TextureOptions::LINEAR,
        );
        state.creative_fx_state.fx_thumbnails.insert(*fx, thumbnail);
    }
    let render_frame = |state: &mut ImagePreviewState| {
        clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0))),
                ..Default::default()
            },
            |ctx| {
                if ctx.current_pass_index() == 0 {
                    state.tick(ctx);
                }
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        state.render_ui(ui, ctx, &palette, &mut false);
                    })
                });
            },
        )
    };
    for _ in 0..20 {
        render_frame(&mut state);
    }
    let settled = render_frame(&mut state);
    assert!(
        settled.viewport_output[&egui::ViewportId::ROOT].repaint_delay
            > std::time::Duration::from_millis(150),
        "test must begin with an idle viewport"
    );
    state.creative_fx_state.basic_params.shadows = 20.0;
    state.creative_fx_state.mark_dirty();
    let output = render_frame(&mut state);
    assert!(
        output.viewport_output[&egui::ViewportId::ROOT].repaint_delay
            <= std::time::Duration::from_millis(150)
    );
    assert!(
        !state.creative_fx_state.is_rendering,
        "render remains debounced until the scheduled frame"
    );
}

#[test]
fn pending_fx_can_display_only_same_effect_and_source_without_allowing_apply() {
    let mut image = state();
    image
        .creative_fx_state
        .select_fx(CreativeFxType::BasicControls);
    image.creative_fx_state.preview_stamp = Some(image.creative_fx_render_stamp());
    image.creative_fx_state.basic_params.masked_zoom = 2.0;
    assert!(image.creative_fx_preview_can_display());
    assert!(!image.creative_fx_preview_is_current());
    image.creative_fx_state.selected_fx = CreativeFxType::ByteBend;
    assert!(!image.creative_fx_preview_can_display());
    image.creative_fx_state.selected_fx = CreativeFxType::BasicControls;
    image.pixel_revision += 1;
    assert!(!image.creative_fx_preview_can_display());
}
