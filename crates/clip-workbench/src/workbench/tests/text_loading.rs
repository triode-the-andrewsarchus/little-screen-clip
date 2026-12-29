use super::*;

#[test]
fn text_file_preview_loads_on_worker_and_reports_read_errors() {
    let temp_dir = tempfile::tempdir().unwrap();
    let path = temp_dir.path().join("sample.rs");
    std::fs::write(&path, "fn sample() {\n    42\n}\n").unwrap();
    let mut app = test_workbench_app(Some(gallery_viewer()), VecDeque::new());

    app.open_slot_file_preview(&path, false);
    assert!(app.text_load_job.is_some());
    assert!(matches!(
        app.viewer,
        Some(ViewerSession::ComponentGallery(_))
    ));
    wait_for_text_load(&mut app);
    let Some(ViewerSession::Text(state)) = &app.viewer else {
        panic!("missing text viewer")
    };
    assert_eq!(state.path.as_deref(), Some(path.as_path()));
    assert!(state.content.contains("fn sample()"));
    assert_eq!(state.language, "rs");
    assert!(app.status_msg.message(ui_ext::feedback_time()).is_none());

    app.start_text_file_load(temp_dir.path().join("missing.rs"));
    wait_for_text_load(&mut app);
    assert!(matches!(app.viewer, Some(ViewerSession::Text(_))));
    assert!(
        app.status_msg
            .message(ui_ext::feedback_time())
            .is_some_and(|message| {
                message.starts_with("Text preview failed: Could not read or prepare text file")
            })
    );
}

#[test]
fn text_preview_escape_without_find_returns_to_source_route_and_slots() {
    let config = AppConfig::default();
    let state = TextPreviewState::from_text(
        "in-memory preview text".to_owned(),
        Some("Text Preview Fixture".to_owned()),
        &config,
    );
    assert!(!state.show_find);

    let mut app = test_workbench_app(None, VecDeque::new());
    app.view = WorkbenchView::NodeMachine;
    app.selected_slots = vec![SlotId::RightHand, SlotId::RightPrior2];
    let original_slots = app.selected_slots.clone();
    app.viewer = Some(ViewerSession::Text(state));

    let ctx = egui::Context::default();
    assert!(ctx.memory(|memory| memory.focused()).is_none());
    let _ = clip_ui::test_support::run_frame(
        &ctx,
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 700.0),
            )),
            events: vec![key_press_event(egui::Key::Escape)],
            ..Default::default()
        },
        |ctx| assert!(ctx.root_ui(|ui| app.render_modal_viewers(ui))),
    );

    assert!(app.viewer.is_none(), "Escape closes the idle text preview");
    assert_eq!(app.view, WorkbenchView::NodeMachine);
    assert_eq!(app.selected_slots, original_slots);
}

#[test]
fn clipboard_text_preview_prepares_on_worker_and_preserves_full_searchable_text() {
    let text = format!("{}\nTARGET_AT_END", "clipboard row\n".repeat(80_000));
    let expected = text.clone();
    let mut app = test_workbench_app(None, VecDeque::new());
    let mut item = ClipItem::from_text(text);
    item.title = "large clipboard".to_owned();

    app.open_slot_preview_modal(&item);
    assert!(app.spreadsheet_load_job.is_some());
    wait_for_text_load(&mut app);

    let Some(ViewerSession::Text(state)) = &mut app.viewer else {
        panic!("missing text viewer")
    };
    assert_eq!(state.title, "large clipboard");
    assert_eq!(state.content.as_str(), expected);
    state.find_query = "TARGET_AT_END".to_owned();
    text_preview::update_search_matches_and_wait(state);
    assert_eq!(state.match_count(), 1);
    let matched = state.search_match(0).unwrap();
    assert_eq!(
        &state.content[matched.start_byte..matched.end_byte],
        "TARGET_AT_END"
    );
}

#[test]
fn oversized_csv_remains_available_in_inspector_and_generic_preview() {
    let content = format!("{}name,count\nalpha,1\nbeta,2", " ".repeat(100_000));
    let mut app = test_workbench_app(None, VecDeque::new());
    let slot = SlotId::LeftHand;
    let item = ClipItem::from_text(content);
    *Arc::make_mut(&mut app.state).get_mut(slot).unwrap() = Some(item.clone());

    assert_eq!(
        app.check_inspector_text_preview(),
        Some((slot, None, false))
    );
    assert_eq!(
        app.inspector_text_preview_cache
            .as_ref()
            .and_then(|cache| cache.spreadsheet_slot),
        Some(slot)
    );

    app.open_slot_preview_modal(&item);
    assert!(app.spreadsheet_load_job.is_some());
    let ctx = egui::Context::default();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while app.spreadsheet_load_job.is_some() {
        app.poll_spreadsheet_load(&ctx);
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(matches!(
        app.viewer,
        Some(ViewerSession::Shared(Studio::Sheet(_)))
    ));
}

#[test]
fn oversized_malformed_csv_falls_back_to_full_text_preview() {
    let content = format!("{}name,count\nalpha,1,extra", " ".repeat(100_000));
    let mut app = test_workbench_app(None, VecDeque::new());
    let slot = SlotId::LeftHand;
    *Arc::make_mut(&mut app.state).get_mut(slot).unwrap() =
        Some(ClipItem::from_text(content.clone()));

    assert_eq!(
        app.check_inspector_text_preview(),
        Some((slot, None, false))
    );
    assert_eq!(
        app.inspector_text_preview_cache
            .as_ref()
            .and_then(|cache| cache.spreadsheet_slot),
        Some(slot)
    );

    app.open_spreadsheet_item(slot);
    assert!(app.spreadsheet_load_job.is_some());
    wait_for_text_load(&mut app);
    let Some(ViewerSession::Text(state)) = &app.viewer else {
        panic!("malformed CSV should open the text viewer")
    };
    assert_eq!(state.content.as_str(), content);
}

#[test]
fn replacing_text_file_request_cancels_stale_completion() {
    let temp_dir = tempfile::tempdir().unwrap();
    let first = temp_dir.path().join("large.txt");
    let second = temp_dir.path().join("newer.txt");
    std::fs::write(&first, "older text\n".repeat(50_000)).unwrap();
    std::fs::write(&second, "newer text\n").unwrap();
    let mut app = test_workbench_app(Some(gallery_viewer()), VecDeque::new());

    app.start_text_file_load(first.clone());
    app.start_text_file_load(second.clone());
    wait_for_text_load(&mut app);
    let Some(ViewerSession::Text(state)) = &app.viewer else {
        panic!("missing text viewer")
    };
    assert_eq!(state.path.as_deref(), Some(second.as_path()));
    assert!(state.content.contains("newer text"));

    app.start_text_file_load(first);
    app.replace_viewer(Some(gallery_viewer()));
    assert!(app.text_load_job.is_none());
    app.poll_text_load(&egui::Context::default());
    assert!(matches!(
        app.viewer,
        Some(ViewerSession::ComponentGallery(_))
    ));
}

#[test]
fn replacing_spreadsheet_load_cancels_queued_previous_job() {
    let ran = Arc::new(AtomicBool::new(false));
    let worker_ran = Arc::clone(&ran);
    let (jobs, release, ticket, receiver) = queued_job_behind_blocker(move || {
        worker_ran.store(true, Ordering::Release);
        Err::<SpreadsheetLoadResult, String>("obsolete job ran".into())
    });
    let mut app = test_workbench_app(None, VecDeque::new());
    app.spreadsheet_load_job = Some((ticket, receiver, None));

    app.start_spreadsheet_load(SpreadsheetLoadSource::Text {
        content: Arc::new("name,value\nclip,1".to_owned()),
        title: "replacement table".to_owned(),
    });
    assert!(app.spreadsheet_load_job.is_some());

    release_blocker_and_wait_for_queue_to_drain(&jobs, release);
    assert!(!ran.load(Ordering::Acquire));
    drop(app);
}

#[test]
fn replacing_midi_load_cancels_queued_previous_job() {
    let ran = Arc::new(AtomicBool::new(false));
    let worker_ran = Arc::clone(&ran);
    let (jobs, release, ticket, receiver) = queued_job_behind_blocker(move || {
        worker_ran.store(true, Ordering::Release);
        Err::<(MidiData, PathBuf), String>("obsolete job ran".into())
    });
    let mut app = test_workbench_app(None, VecDeque::new());
    app.midi_load_job = Some((ticket, receiver));

    app.start_midi_load(PathBuf::from("replacement.mid"));
    assert!(app.midi_load_job.is_some());

    release_blocker_and_wait_for_queue_to_drain(&jobs, release);
    assert!(!ran.load(Ordering::Acquire));
    drop(app);
}

#[test]
fn dropping_workbench_cancels_queued_spreadsheet_load() {
    let ran = Arc::new(AtomicBool::new(false));
    let worker_ran = Arc::clone(&ran);
    let (jobs, release, ticket, receiver) = queued_job_behind_blocker(move || {
        worker_ran.store(true, Ordering::Release);
        Err::<SpreadsheetLoadResult, String>("obsolete job ran".into())
    });
    let mut app = test_workbench_app(None, VecDeque::new());
    app.spreadsheet_load_job = Some((ticket, receiver, None));

    drop(app);
    release_blocker_and_wait_for_queue_to_drain(&jobs, release);
    assert!(!ran.load(Ordering::Acquire));
}

#[test]
fn dropping_workbench_cancels_queued_midi_load() {
    let ran = Arc::new(AtomicBool::new(false));
    let worker_ran = Arc::clone(&ran);
    let (jobs, release, ticket, receiver) = queued_job_behind_blocker(move || {
        worker_ran.store(true, Ordering::Release);
        Err::<(MidiData, PathBuf), String>("obsolete job ran".into())
    });
    let mut app = test_workbench_app(None, VecDeque::new());
    app.midi_load_job = Some((ticket, receiver));

    drop(app);
    release_blocker_and_wait_for_queue_to_drain(&jobs, release);
    assert!(!ran.load(Ordering::Acquire));
}

#[test]
fn dropping_workbench_cancels_queued_image_load() {
    let ran = Arc::new(AtomicBool::new(false));
    let worker_ran = Arc::clone(&ran);
    let (jobs, release, ticket, receiver) = queued_job_behind_blocker(move || {
        worker_ran.store(true, Ordering::Release);
        Err::<ImageLoadResult, String>("obsolete image load".into())
    });
    let mut app = test_workbench_app(None, VecDeque::new());
    app.image_load_job = Some(ImageLoadJob { ticket, receiver });

    drop(app);
    release_blocker_and_wait_for_queue_to_drain(&jobs, release);
    assert!(!ran.load(Ordering::Acquire));
}

#[test]
fn dropping_workbench_cancels_queued_text_load() {
    let ran = Arc::new(AtomicBool::new(false));
    let worker_ran = Arc::clone(&ran);
    let (jobs, release, ticket, receiver) = queued_job_behind_blocker(move || {
        worker_ran.store(true, Ordering::Release);
        Err::<TextPreviewLoadResult, String>("obsolete text load".into())
    });
    let mut app = test_workbench_app(None, VecDeque::new());
    app.text_load_job = Some(TextPreviewLoadJob { ticket, receiver });

    drop(app);
    release_blocker_and_wait_for_queue_to_drain(&jobs, release);
    assert!(!ran.load(Ordering::Acquire));
}

#[test]
fn office_document_loads_via_pdf_or_markdown() {
    let temp_dir = tempfile::tempdir().unwrap();
    let rtf_path = temp_dir.path().join("sample.rtf");
    std::fs::write(
        &rtf_path,
        b"{\\rtf1\\ansi\\deff0 {\\fonttbl {\\f0 Courier;}}\\f0\\fs24 Hello \\b Office World!\\b0\\par Content paragraph.}",
    )
    .unwrap();

    let mut app = test_workbench_app(Some(gallery_viewer()), VecDeque::new());
    app.open_slot_file_preview(&rtf_path, false);
    assert!(app.office_load_job.is_some());

    wait_for_text_load(&mut app);
    assert!(app.office_load_job.is_none());
    assert!(
        matches!(
            app.viewer,
            Some(ViewerSession::Shared(Studio::Pdf(_))) | Some(ViewerSession::Text(_))
        ),
        "expected Pdf or Text viewer session for office document"
    );
}

#[test]
fn switching_preview_cancels_queued_office_conversion() {
    for switch in [
        |app: &mut WorkbenchApp| {
            app.start_spreadsheet_load(SpreadsheetLoadSource::Text {
                content: Arc::new("name,value\nclip,1".into()),
                title: "replacement table".into(),
            })
        },
        |app: &mut WorkbenchApp| app.start_midi_load(PathBuf::from("replacement.mid")),
        |app: &mut WorkbenchApp| app.replace_viewer(Some(gallery_viewer())),
    ] {
        let ran = Arc::new(AtomicBool::new(false));
        let worker_ran = Arc::clone(&ran);
        let (jobs, release, ticket, receiver) = queued_job_behind_blocker(move || {
            worker_ran.store(true, Ordering::Release);
            Err::<OfficeLoadResult, String>("obsolete office job ran".into())
        });
        let mut app = test_workbench_app(None, VecDeque::new());
        app.office_load_job = Some((ticket, receiver));

        switch(&mut app);
        release_blocker_and_wait_for_queue_to_drain(&jobs, release);
        assert!(app.office_load_job.is_none());
        assert!(!ran.load(Ordering::Acquire));
    }
}

#[test]
fn clipboard_diagrams_open_the_shared_source_editor_and_plain_text_keeps_its_viewer() {
    for source in [
        "digraph { a -> b }",
        "flowchart LR\nA[",
        "direction: right\na -> b",
        "box \"Read\"; arrow; circle",
    ] {
        let mut app = test_workbench_app(None, VecDeque::new());
        app.open_slot_text_preview(source.into(), "clipboard diagram");
        assert!(app.text_load_job.is_some());
        assert!(app.spreadsheet_load_job.is_none());
        wait_for_text_load(&mut app);
        let Some(ViewerSession::Shared(Studio::Text(session))) = &app.viewer else {
            panic!("missing native source editor");
        };
        assert_eq!(session.preview.content.as_str(), source);
        assert!(session.file_source().is_none());
        assert!(!session.dirty());
        let mut replacement = SlotManager::default();
        replacement.push_left(ClipItem::from_text("a later clipboard item"));
        app.state = Arc::new(replacement);
        let context = egui::Context::default();
        let _ = clip_ui::test_support::run_frame(&context, egui::RawInput::default(), |context| {
            assert!(context.root_ui(|ui| app.render_modal_viewers(ui)));
        });
        let Some(ViewerSession::Shared(Studio::Text(session))) = &app.viewer else {
            panic!("clipboard update replaced editor");
        };
        assert_eq!(session.preview.content.as_str(), source);
    }
    let mut app = test_workbench_app(None, VecDeque::new());
    app.start_text_preview_load(
        Arc::new(String::from("ordinary text")),
        Some("clipboard".into()),
        None,
    );
    wait_for_text_load(&mut app);
    assert!(matches!(app.viewer, Some(ViewerSession::Text(_))));
}

#[test]
fn palette_and_file_loader_agree_on_diagrams_and_recheck_ambiguous_files() {
    use little_clip_core::diagram::Format;

    let scratch = tempfile::tempdir().unwrap();
    let mut app = test_workbench_app(None, VecDeque::new());
    let slot = SlotId::LeftHand;
    for (name, source, format) in [
        ("plan.mermaid", "", Format::Mermaid),
        ("build.mmd", "flowchart LR\nA --> B", Format::Mermaid),
        ("route.dot", "digraph { a -> b }", Format::Graphviz),
    ] {
        let path = scratch.path().join(name);
        std::fs::write(&path, source).unwrap();
        *Arc::make_mut(&mut app.state).get_mut(slot).unwrap() =
            Some(ClipItem::from_text(path.to_str().unwrap()));
        ready_palette_actions(&mut app);
        let hint = app.palette_item(app.state.get(slot).unwrap()).unwrap();
        assert_eq!(hint.diagram, Some(format), "{name}");
        assert_eq!(hint.text_file.as_deref(), Some(path.as_path()));
        app.open_slot_file_preview(&path, false);
        wait_for_text_load(&mut app);
        let Some(ViewerSession::Shared(Studio::Text(session))) = &app.viewer else {
            panic!("missing editor for {name}");
        };
        assert_eq!(session.path(), path);
        assert!(session.file_source().is_some());
        assert!(!session.dirty());
        app.replace_viewer(None);
    }

    // The user changed the file after the button appeared.
    let path = scratch.path().join("route.dot");
    std::fs::write(&path, "unrelated plain text").unwrap();
    app.start_text_file_load(path);
    wait_for_text_load(&mut app);
    assert!(matches!(app.viewer, Some(ViewerSession::Text(_))));
}

#[test]
fn replacing_clipboard_source_waits_for_accepted_copy_completion() {
    let mut source = clip_studios::text_editor::TextSession::from_clipboard(
        Arc::new("digraph { a -> b }".into()),
        None,
        &Default::default(),
    )
    .unwrap();
    let release = clip_studios::text_editor::hold_clipboard_copy_for_test(&mut source);
    let mut app = test_workbench_app(
        Some(ViewerSession::Shared(Studio::Text(Box::new(source)))),
        VecDeque::new(),
    );
    app.replace_viewer(None);
    assert!(matches!(
        app.viewer,
        Some(ViewerSession::Shared(Studio::Text(_)))
    ));
    release.send(()).unwrap();
    let context = egui::Context::default();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let _ = context.run_logic(&egui::RawInput::default(), |ctx| app.tick_viewer(ctx));
        let pending = matches!(&app.viewer, Some(ViewerSession::Shared(Studio::Text(source))) if source.busy());
        if !pending {
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    app.replace_viewer(None);
    assert!(app.viewer.is_none());
}

#[test]
fn palette_discovers_text_and_midi_files_for_the_current_selection() {
    let scratch = tempfile::tempdir().unwrap();
    let markdown = scratch.path().join("notes.md");
    let midi = scratch.path().join("score.MID");
    std::fs::write(&markdown, "# Notes").unwrap();
    std::fs::write(&midi, b"MThd\0").unwrap();

    let mut app = test_workbench_app(None, VecDeque::new());
    let slot = SlotId::LeftHand;
    let set_path = |app: &mut WorkbenchApp, path: &std::path::Path| {
        *Arc::make_mut(&mut app.state).get_mut(slot).unwrap() =
            Some(ClipItem::from_text(path.to_str().unwrap().to_owned()));
    };
    set_path(&mut app, &markdown);
    assert_eq!(
        app.check_inspector_text_preview(),
        Some((slot, None, false))
    );
    ready_palette_actions(&mut app);
    assert_eq!(
        app.check_inspector_text_preview(),
        Some((slot, Some(markdown), true))
    );

    assert!(
        !app.palette_item(app.state.get(slot).unwrap())
            .unwrap()
            .choose_diagram
    );

    set_path(&mut app, &midi);
    assert!(app.palette_item(app.state.get(slot).unwrap()).is_none());
    ready_palette_actions(&mut app);
    let discovered = app.palette_item(app.state.get(slot).unwrap()).unwrap();
    assert_eq!(discovered.midi.as_deref(), Some(midi.as_path()));
    assert!(discovered.text_file.is_none());

    let missing = scratch.path().join("missing.mid");
    set_path(&mut app, &missing);
    ready_palette_actions(&mut app);
    let discovered = app.palette_item(app.state.get(slot).unwrap()).unwrap();
    assert!(discovered.midi.is_none());
}

#[test]
fn clipboard_path_preview_preserves_extensionless_files_and_literal_text() {
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("README");
    std::fs::write(&file, "On disk").unwrap();
    let mut app = test_workbench_app(Some(gallery_viewer()), VecDeque::new());
    app.open_slot_text_preview(file.to_str().unwrap().to_owned(), "clipboard");
    assert!(app.text_load_job.is_some());
    assert!(matches!(
        app.viewer,
        Some(ViewerSession::ComponentGallery(_))
    ));
    wait_for_text_load(&mut app);
    let Some(ViewerSession::Text(preview)) = &app.viewer else {
        panic!("missing file preview");
    };
    assert_eq!(preview.path.as_deref(), Some(file.as_path()));
    assert_eq!(preview.content.as_str(), "On disk");

    let missing = scratch
        .path()
        .join("missing.txt")
        .to_str()
        .unwrap()
        .to_owned();
    app.open_slot_preview_modal(&ClipItem::from_text(missing.clone()));
    wait_for_text_load(&mut app);
    let Some(ViewerSession::Text(preview)) = &app.viewer else {
        panic!("missing literal text preview");
    };
    assert!(preview.path.is_none());
    assert_eq!(preview.content.as_str(), missing);
}

#[test]
fn clicking_internal_hugo_link_in_workbench_viewer_navigates_to_target_document() {
    let temp_dir = tempfile::tempdir().unwrap();
    let content = temp_dir.path().join("content");
    let first = content.join("webdev.md");
    let target = content.join("Engineering/Engineering.md");
    std::fs::create_dir_all(first.parent().unwrap()).unwrap();
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&first, "See [Engineering](/engineering/engineering).\n").unwrap();
    std::fs::write(&target, "# Engineering\nOpened target doc.\n").unwrap();

    let mut app = test_workbench_app(None, VecDeque::new());
    app.open_slot_file_preview(&first, false);
    wait_for_text_load(&mut app);

    let ctx = egui::Context::default();
    let run_modal = |app: &mut WorkbenchApp, events: Vec<egui::Event>| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1024.0, 900.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                let _ = app.render_modal_viewers(ui);
            },
        );
        out.textures_delta.clear();
        out
    };

    let output = run_modal(&mut app, Vec::new());
    let link_shape = output
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(shape) if shape.galley.text().contains("Engineering") => Some(shape),
            _ => None,
        })
        .expect("internal link text shape");
    let byte_start = link_shape.galley.text().find("Engineering").unwrap();
    let char_idx = link_shape.galley.text()[..byte_start].chars().count() + 2;
    let click_pos = link_shape.pos
        + link_shape
            .galley
            .pos_from_cursor(egui::text::CCursor::new(char_idx))
            .center()
            .to_vec2();

    let _ = run_modal(
        &mut app,
        vec![
            egui::Event::PointerMoved(click_pos),
            egui::Event::PointerButton {
                pos: click_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: click_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while app.text_load_job.is_none() {
        let _ = run_modal(&mut app, Vec::new());
        assert!(
            std::time::Instant::now() < deadline,
            "link resolution did not complete"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    wait_for_text_load(&mut app);
    let Some(ViewerSession::Text(state)) = &app.viewer else {
        panic!("expected navigated Text viewer in workbench");
    };
    assert_eq!(state.path.as_deref(), Some(target.as_path()));
    assert!(state.content.contains("Opened target doc."));
}

#[test]
fn markdown_link_to_a_broken_sheet_finishes_without_dropping_the_reader() {
    let dir = tempfile::tempdir().unwrap();
    let page = dir.path().join("notes.md");
    let sheet = dir.path().join("schedule.xlsx");
    std::fs::write(&page, "# Notes\n\n[Schedule](schedule.xlsx)").unwrap();
    std::fs::write(&sheet, b"missing workbook").unwrap();
    let mut app = test_workbench_app(None, VecDeque::new());
    app.open_slot_file_preview(&page, false);
    wait_for_text_load(&mut app);
    app.follow_document_link(sheet.into());
    assert!(app.spreadsheet_load_job.is_some());
    let ctx = egui::Context::default();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while app.spreadsheet_load_job.is_some() {
        app.poll_preview_loads(&ctx);
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(app.linked_document.is_none());
    assert!(
        matches!(&app.viewer, Some(ViewerSession::Text(viewer)) if viewer.path.as_ref() == Some(&page))
    );
    assert!(app.status_msg.message(ui_ext::feedback_time()).is_some());
}
