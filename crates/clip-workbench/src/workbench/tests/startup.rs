use super::*;

#[test]
fn image_load_queue_full_reports_status_and_accepts_later_completion() {
    let mut app = test_workbench_app(None, VecDeque::new());
    let (_ticket_jobs, ticket) = isolated_job_ticket();
    app.image_load_job = Some(ImageLoadJob {
        ticket,
        receiver: synthetic_job_receiver(Err(JobError::QueueFull)),
    });

    app.poll_image_load(&egui::Context::default());

    assert!(app.image_load_job.is_none());
    assert!(
        app.status_msg
            .message(ui_ext::feedback_time())
            .is_some_and(|message| message.contains("background job queue is full"))
    );

    app.start_image_load(ImageLoadSource::Bytes {
        bytes: synthetic_image_bytes(),
        mime: "image/png".to_owned(),
        path: None,
        title: "synthetic image".to_owned(),
    });
    wait_for_image_load(&mut app);

    let Some(ViewerSession::Shared(Studio::Image(state))) = &app.viewer else {
        panic!("image load should recover after queue saturation")
    };
    assert_eq!(state.current_rgba.dimensions(), (1, 1));
    assert!(app.status_msg.message(ui_ext::feedback_time()).is_none());
}

#[test]
fn text_load_queue_full_reports_status_and_accepts_later_completion() {
    let mut app = test_workbench_app(None, VecDeque::new());
    let (_ticket_jobs, ticket) = isolated_job_ticket();
    app.text_load_job = Some(TextPreviewLoadJob {
        ticket,
        receiver: synthetic_job_receiver(Err(JobError::QueueFull)),
    });

    app.poll_text_load(&egui::Context::default());

    assert!(app.text_load_job.is_none());
    assert!(
        app.status_msg
            .message(ui_ext::feedback_time())
            .is_some_and(|message| message.contains("background job queue is full"))
    );

    app.start_text_preview_load(
        "synthetic text".to_owned(),
        Some("queue retry".to_owned()),
        None,
    );
    wait_for_text_load(&mut app);

    let Some(ViewerSession::Text(state)) = &app.viewer else {
        panic!("text load should recover after queue saturation")
    };
    assert!(state.content.contains("synthetic text"));
    assert!(app.status_msg.message(ui_ext::feedback_time()).is_none());
}

#[test]
fn spreadsheet_load_queue_full_reports_status_and_accepts_later_completion() {
    let mut app = test_workbench_app(None, VecDeque::new());
    let (_ticket_jobs, ticket) = isolated_job_ticket();
    app.spreadsheet_load_job = Some((
        ticket,
        synthetic_job_receiver(Err(JobError::QueueFull)),
        None,
    ));

    app.poll_spreadsheet_load(&egui::Context::default());

    assert!(app.spreadsheet_load_job.is_none());
    assert!(
        app.status_msg
            .message(ui_ext::feedback_time())
            .is_some_and(|message| message.contains("background job queue is full"))
    );

    app.start_spreadsheet_load(SpreadsheetLoadSource::Text {
        content: Arc::new("name,value\nclip,1\nnext,2".to_owned()),
        title: "synthetic table".to_owned(),
    });
    wait_for_text_load(&mut app);

    assert!(matches!(
        app.viewer,
        Some(ViewerSession::Shared(Studio::Sheet(_)))
    ));
    assert!(app.status_msg.message(ui_ext::feedback_time()).is_none());
}

#[test]
fn midi_load_queue_full_reports_status_and_accepts_later_completion() {
    let mut app = test_workbench_app(None, VecDeque::new());
    let (_ticket_jobs, ticket) = isolated_job_ticket();
    app.midi_load_job = Some((ticket, synthetic_job_receiver(Err(JobError::QueueFull))));

    app.poll_midi_load(&egui::Context::default());

    assert!(app.midi_load_job.is_none());
    assert!(
        app.status_msg
            .message(ui_ext::feedback_time())
            .is_some_and(|message| message.contains("background job queue is full"))
    );

    let temp_dir = tempfile::tempdir().unwrap();
    let midi_path = temp_dir.path().join("synthetic.mid");
    let mut midi_bytes = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk\0\0\0\x0c".to_vec();
    midi_bytes.extend_from_slice(&[
        0x00, 0x90, 0x3c, 0x40, // note on
        0x60, 0x80, 0x3c, 0x00, // note off
        0x00, 0xff, 0x2f, 0x00, // end track
    ]);
    std::fs::write(&midi_path, midi_bytes).unwrap();
    app.start_midi_load(midi_path);
    let ctx = egui::Context::default();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while app.midi_load_job.is_some() {
        app.poll_midi_load(&ctx);
        assert!(
            std::time::Instant::now() < deadline,
            "MIDI load did not recover after queue saturation"
        );
        std::thread::sleep(Duration::from_millis(2));
    }

    let Some(ViewerSession::Shared(Studio::Midi(state))) = &app.viewer else {
        panic!("MIDI load should recover after queue saturation")
    };
    assert_eq!(state.data.title, "synthetic");
    assert!(app.status_msg.message(ui_ext::feedback_time()).is_none());
}

#[test]
fn replaced_image_request_and_replaced_viewer_discard_stale_completion() {
    let temp_dir = tempfile::tempdir().unwrap();
    let first = temp_dir.path().join("first.png");
    let second = temp_dir.path().join("second.png");
    write_test_image(&first, 3);
    write_test_image(&second, 5);
    let mut app = test_workbench_app(Some(gallery_viewer()), VecDeque::new());
    app.open_slot_file_preview(&first, true);
    app.open_slot_file_preview(&second, true);
    wait_for_image_load(&mut app);
    let Some(ViewerSession::Shared(Studio::Image(state))) = &app.viewer else {
        panic!("missing image viewer")
    };
    assert_eq!(state.current_rgba.width(), 5);

    app.open_slot_file_preview(&first, true);
    app.replace_viewer(Some(gallery_viewer()));
    assert!(app.image_load_job.is_none());
    app.poll_image_load(&egui::Context::default());
    assert!(matches!(
        app.viewer,
        Some(ViewerSession::ComponentGallery(_))
    ));
}

#[test]
fn replacing_startup_image_request_cancels_its_placeholder() {
    let temp_dir = tempfile::tempdir().unwrap();
    let path = temp_dir.path().join("image.png");
    write_test_image(&path, 3);
    let loading = ViewerSession::ImageLoading(ImageLoadJob::new(ImageLoadSource::File(path)));
    let mut app = test_workbench_app(Some(loading), VecDeque::new());
    app.start_image_load(ImageLoadSource::File(temp_dir.path().join("missing.png")));
    assert!(app.viewer.is_none());
    wait_for_image_load(&mut app);
    app.poll_image_load(&egui::Context::default());
    assert!(app.viewer.is_none());
    assert!(
        app.status_msg
            .message(ui_ext::feedback_time())
            .is_some_and(|message| {
                message.starts_with("Image preview failed: Failed to read file")
            })
    );
}

#[test]
fn closing_viewer_cancels_pending_image_replacement() {
    let temp_dir = tempfile::tempdir().unwrap();
    let path = temp_dir.path().join("image.png");
    write_test_image(&path, 3);
    let mut app = test_workbench_app(Some(gallery_viewer()), VecDeque::new());
    app.open_slot_file_preview(&path, true);
    let ctx = egui::Context::default();
    let _ = clip_ui::test_support::run_frame(
        &ctx,
        egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        },
        |ctx| {
            ctx.root_ui(|ui| app.render_modal_viewers(ui));
        },
    );
    assert!(app.viewer.is_none());
    assert!(app.image_load_job.is_none());
    app.poll_image_load(&ctx);
    assert!(app.viewer.is_none());
}

#[test]
fn startup_image_loading_keeps_fifo_position_and_waits_for_foreground() {
    let temp_dir = tempfile::tempdir().unwrap();
    let path = temp_dir.path().join("image.png");
    write_test_image(&path, 4);
    let loading = ViewerSession::ImageLoading(ImageLoadJob::new(ImageLoadSource::File(path)));
    let mut app = test_workbench_app(
        Some(gallery_viewer()),
        VecDeque::from([loading, gallery_viewer()]),
    );
    app.poll_image_load(&egui::Context::default());
    assert!(matches!(
        app.viewer,
        Some(ViewerSession::ComponentGallery(_))
    ));
    assert_eq!(app.startup_viewers.len(), 2);
    app.viewer = app.startup_viewers.pop_front();
    wait_for_image_load(&mut app);
    assert!(matches!(
        app.viewer,
        Some(ViewerSession::Shared(Studio::Image(_)))
    ));
    assert_eq!(app.startup_viewers.len(), 1);
}

#[test]
fn palette_prompt_escape_cancels_only_the_overlay() {
    let viewer =
        ViewerSession::ComponentGallery(component_gallery::ComponentGalleryState::new().unwrap());
    let mut app = test_workbench_app(Some(viewer), VecDeque::new());
    app.search_query = "preserve this Palette query".to_owned();
    app.selected_action_index = 3;
    app.selected_slots = vec![SlotId::RightHand, SlotId::LeftPrior1];
    let original_slots = app.selected_slots.clone();
    app.in_app_prompt = Some(InAppPromptState {
        recipe_name: "Prompt Escape Fixture".to_owned(),
        message: "Enter test text".to_owned(),
        input_text: "unchanged input".to_owned(),
        first_frame: true,
    });
    let ctx = egui::Context::default();
    let input = |events| egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(900.0, 700.0),
        )),
        events,
        ..Default::default()
    };
    let escape = || egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };

    let _ = clip_ui::test_support::run_frame(&ctx, input(Vec::new()), |ctx| {
        assert!(ctx.root_ui(|ui| app.render_modal_viewers(ui)));
        assert!(
            ctx.egui_wants_keyboard_input(),
            "prompt editor should own keyboard focus"
        );
    });
    assert!(app.in_app_prompt.is_some());
    assert!(matches!(
        app.viewer,
        Some(ViewerSession::ComponentGallery(_))
    ));

    let first_escape_output =
        clip_ui::test_support::run_frame(&ctx, input(vec![escape()]), |ctx| {
            let modal_active = ctx.root_ui(|ui| app.render_modal_viewers(ui));
            assert!(modal_active, "the prompt owns the Escape frame");
            if !modal_active {
                app.handle_global_shortcuts(ctx);
            }
        });
    let close_commands = first_escape_output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|output| {
            output
                .commands
                .iter()
                .filter(|command| matches!(command, egui::ViewportCommand::Close))
                .count()
        })
        .unwrap_or_default();
    assert_eq!(close_commands, 0, "Escape cancels only the prompt overlay");
    assert!(app.in_app_prompt.is_none());
    assert!(matches!(
        app.viewer,
        Some(ViewerSession::ComponentGallery(_))
    ));
    assert_eq!(app.view, WorkbenchView::Palette);
    assert_eq!(app.search_query, "preserve this Palette query");
    assert_eq!(app.selected_action_index, 3);
    assert_eq!(app.selected_slots, original_slots);

    let second_escape_output =
        clip_ui::test_support::run_frame(&ctx, input(vec![escape()]), |ctx| {
            let modal_active = ctx.root_ui(|ui| app.render_modal_viewers(ui));
            assert!(
                modal_active,
                "the gallery viewer owns the second Escape frame"
            );
            if !modal_active {
                app.handle_global_shortcuts(ctx);
            }
        });
    let close_commands = second_escape_output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|output| {
            output
                .commands
                .iter()
                .filter(|command| matches!(command, egui::ViewportCommand::Close))
                .count()
        })
        .unwrap_or_default();
    assert_eq!(close_commands, 0, "Escape closes the viewer, not the popup");
    assert!(app.in_app_prompt.is_none());
    assert!(app.viewer.is_none());
    assert_eq!(app.view, WorkbenchView::Palette);
    assert_eq!(app.selected_slots, original_slots);
}

#[test]
fn quick_palette_enter_executes_prompt_recipe_while_search_is_focused() {
    let mut app = test_workbench_app(None, VecDeque::new());
    let recipe_name = "Enter Prompt Fixture";
    let node = little_clip_ops::pipeline::types::NodeInstance {
        id: uuid::Uuid::new_v4(),
        kind: NodeKind::PromptOrHandText,
        title: "Prompt".to_owned(),
        pos: [0.0, 0.0],
        props: [
            ("hand".to_owned(), "right".to_owned()),
            ("prompt_message".to_owned(), "Enter test text".to_owned()),
        ]
        .into_iter()
        .collect(),
        inputs: Vec::new(),
        outputs: Vec::new(),
    };
    app.recipes.push(Recipe {
        name: recipe_name.to_owned(),
        description: String::new(),
        input_type: little_clip_ops::pipeline::types::RecipeInputType::None,
        tags: Vec::new(),
        graph: little_clip_ops::pipeline::types::NodeGraph {
            nodes: vec![node],
            ..Default::default()
        },
    });
    app.search_query = recipe_name.to_owned();

    let ctx = egui::Context::default();
    let _ = clip_ui::test_support::run_frame(
        &ctx,
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 700.0),
            )),
            events: vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        },
        |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let response = ui.add(egui::TextEdit::singleline(&mut app.search_query));
                    response.request_focus();
                    assert!(ctx.egui_wants_keyboard_input());
                    app.handle_palette_nav_and_execution(ctx);
                })
            });
        },
    );

    let prompt = app
        .in_app_prompt
        .as_ref()
        .expect("Enter executes the selected recipe");
    assert_eq!(prompt.recipe_name, recipe_name);
    assert_eq!(prompt.message, "Enter test text");
}

#[test]
fn quick_palette_focused_search_receives_ordinary_text_without_changing_selection() {
    let mut app = test_workbench_app(None, VecDeque::new());
    app.selected_slots = vec![SlotId::LeftHand, SlotId::RightHand];
    let original_slots = app.selected_slots.clone();
    let ctx = egui::Context::default();

    let _ = clip_ui::test_support::run_frame(
        &ctx,
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 700.0),
            )),
            ..Default::default()
        },
        |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut app.search_query))
                        .request_focus();
                })
            });
        },
    );

    let _ = clip_ui::test_support::run_frame(
        &ctx,
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 700.0),
            )),
            events: vec![egui::Event::Text("q".to_owned())],
            ..Default::default()
        },
        |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut app.search_query));
                    assert!(ctx.egui_wants_keyboard_input());
                    app.handle_global_shortcuts(ctx);
                })
            });
        },
    );

    assert_eq!(app.search_query, "q");
    assert_eq!(app.view, WorkbenchView::Palette);
    assert_eq!(app.selected_slots, original_slots);
}

#[test]
fn in_app_prompt_enter_submits_from_focused_editor_once() {
    let mut app = test_workbench_app(None, VecDeque::new());
    let recipe_name = "Prompt Enter Fixture";
    app.in_app_prompt = Some(InAppPromptState {
        recipe_name: recipe_name.to_owned(),
        message: "Enter test text".to_owned(),
        input_text: "submitted value".to_owned(),
        first_frame: true,
    });
    let ctx = egui::Context::default();
    let sent = std::cell::RefCell::new(Vec::new());
    let frame = |app: &mut WorkbenchApp, events| {
        clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 700.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                assert!(app.render_prompt_modal_with(ctx, |request| {
                    sent.borrow_mut().push(request.clone());
                    Ok(IpcResponse::Success {
                        message: "fixture complete".to_owned(),
                    })
                }));
            },
        )
    };

    frame(&mut app, Vec::new());
    assert!(
        ctx.egui_wants_keyboard_input(),
        "prompt editor should receive focus"
    );
    assert!(
        app.in_app_prompt.is_some(),
        "opening the prompt must not close it"
    );

    let submitted = frame(
        &mut app,
        vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    let close_commands = submitted
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|output| {
            output
                .commands
                .iter()
                .filter(|command| matches!(command, egui::ViewportCommand::Close))
                .count()
        })
        .unwrap_or_default();
    assert_eq!(
        close_commands, 1,
        "Enter submits and requests one window close"
    );
    assert!(
        matches!(
            sent.borrow().as_slice(),
            [IpcRequest::ExecuteRecipeWithPrompt {
                recipe_name: sent_recipe,
                prompt_text: Some(text),
            }] if sent_recipe == recipe_name && text == "submitted value"
        ),
        "Enter must send the captured prompt exactly once"
    );
    assert!(
        app.in_app_prompt.is_some(),
        "submission should close the popup through its viewport command, not also dismiss prompt state"
    );
    assert_eq!(
        app.view,
        WorkbenchView::Palette,
        "successful prompt submission must retain its Palette route"
    );
}

#[test]
fn shared_workbench_status_is_visible_in_every_host_view() {
    let palette = ui_appearance::palette(WorkbenchAppearance::Dark);
    for view in [
        WorkbenchView::Palette,
        WorkbenchView::NodeMachine,
        WorkbenchView::AutoActions,
        WorkbenchView::Tools(crate::tools::Category::Language),
    ] {
        let ctx = egui::Context::default();
        let mut toast = ui_ext::StatusToast::new();
        let render = |toast: &mut ui_ext::StatusToast| {
            let mut rect = egui::Rect::NOTHING;
            let output = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 700.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            rect = show_workbench_footer(ui, view, toast, &palette);
                        })
                    });
                },
            );
            (rect, output)
        };
        let (idle, _) = render(&mut toast);
        for message in [
            ui_ext::StatusMessage::error("Image preview failed: invalid PNG header"),
            ui_ext::StatusMessage::new(icons::Icon::Copy, "Copied network info"),
        ] {
            toast.set(message.clone(), ui_ext::feedback_time());
            render(&mut toast);
            let (rect, output) = render(&mut toast);
            assert_eq!(idle, rect, "status shifted the footer in {view:?}");
            assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text() == message.as_str()
                    && text.pos.y + text.galley.size().y <= rect.top())));
        }
    }
}

#[test]
fn palette_search_focus_yields_to_audio_and_returns_on_activation() {
    fn render_field(
        ctx: &egui::Context,
        value: &mut String,
        needs_focus: &mut bool,
        audio_active: bool,
        activate_from_audio: bool,
    ) -> egui::Id {
        let mut field_id = None;
        let _ = clip_ui::test_support::run_frame(
            ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(500.0, 180.0),
                )),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let mut field = egui::TextEdit::singleline(value);
                        if audio_active {
                            field = field.interactive(false);
                        }
                        let response = ui.add(field.desired_width(300.0));
                        field_id = Some(response.id);
                        update_palette_search_focus(
                            ctx,
                            &response,
                            needs_focus,
                            audio_active,
                            activate_from_audio,
                        );
                    })
                });
            },
        );
        field_id.unwrap()
    }

    let ctx = egui::Context::default();
    ui_ext::configure_workbench_style(&ctx);
    let mut value = String::new();
    let mut needs_focus = true;
    let id = render_field(&ctx, &mut value, &mut needs_focus, false, false);
    assert_eq!(ctx.memory(|memory| memory.focused()), Some(id));

    render_field(&ctx, &mut value, &mut needs_focus, true, false);
    assert_eq!(ctx.memory(|memory| memory.focused()), None);

    render_field(&ctx, &mut value, &mut needs_focus, true, true);
    assert_eq!(ctx.memory(|memory| memory.focused()), Some(id));

    render_field(&ctx, &mut value, &mut needs_focus, false, false);
    assert_eq!(ctx.memory(|memory| memory.focused()), Some(id));
}

#[test]
fn compact_palette_footer_keeps_scrollable_results_with_long_status() {
    let ctx = egui::Context::default();
    ui_ext::configure_workbench_style(&ctx);
    let palette = ui_appearance::palette(WorkbenchAppearance::Dark);
    let status = "Action failed: a long diagnostic message that wraps across the compact footer while preserving the palette hint and the full error status.";
    let mut toast = ui_ext::StatusToast::new();
    toast.set(
        ui_ext::StatusMessage::error(status),
        ui_ext::feedback_time(),
    );
    let mut remaining_height = 0.0;
    let mut footer_rect = egui::Rect::NOTHING;
    let mut body_rect = egui::Rect::NOTHING;
    let mut results_content_height = 0.0;
    let mut results_viewport_height = 0.0;

    let _ = clip_ui::test_support::run_frame(
        &ctx,
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1177.0, 662.0),
            )),
            ..Default::default()
        },
        |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.allocate_space(egui::vec2(ui.available_width(), 480.0));
                    body_rect = ui.available_rect_before_wrap();
                    footer_rect =
                        show_workbench_footer(ui, WorkbenchView::Palette, &mut toast, &palette);
                    remaining_height = ui.available_height();
                    let results = egui::ScrollArea::vertical()
                        .max_height(ui.available_height().max(0.0))
                        .show(ui, |ui| {
                            for result in 0..40 {
                                ui.label(format!("Result {result}: representative operation"));
                            }
                        });
                    results_content_height = results.content_size.y;
                    results_viewport_height = results.inner_rect.height();
                })
            });
        },
    );

    assert!(remaining_height > 0.0);
    assert!(footer_rect.height() > 0.0);
    assert!(
        footer_rect.max.y <= body_rect.max.y,
        "footer {footer_rect:?} exceeds body {body_rect:?}"
    );
    assert!(results_viewport_height > 0.0);
    assert!(results_content_height > results_viewport_height);
}

#[test]
fn startup_initial_text_file_opens_text_viewer() {
    let temp_dir = tempfile::tempdir().unwrap();
    let text_path = temp_dir.path().join("sample.txt");
    std::fs::write(&text_path, "Hello from startup text").unwrap();

    let mut app = WorkbenchApp::new(
        egui::Context::default(),
        false,
        false,
        StartupFiles {
            text: Some(text_path),
            ..Default::default()
        },
        false,
        false,
        false,
    );

    assert!(app.viewer.is_none());
    assert!(app.text_load_job.is_some());
    wait_for_text_load(&mut app);

    let Some(ViewerSession::Text(state)) = &app.viewer else {
        panic!("expected Text viewer session");
    };
    assert_eq!(state.content.as_str(), "Hello from startup text");
    assert!(app.status_msg.message(ui_ext::feedback_time()).is_none());
}

#[test]
fn startup_sheet_and_text_load_in_order_without_blocking_construction() {
    let temp_dir = tempfile::tempdir().unwrap();
    let sheet_path = temp_dir.path().join("sample.csv");
    std::fs::write(&sheet_path, "col1,col2\nval1,val2\n").unwrap();

    let text_path = temp_dir.path().join("sample.txt");
    std::fs::write(&text_path, "Text follows the spreadsheet").unwrap();

    let mut app = WorkbenchApp::new(
        egui::Context::default(),
        false,
        false,
        StartupFiles {
            sheet: Some(sheet_path),
            text: Some(text_path),
            ..Default::default()
        },
        false,
        false,
        false,
    );

    assert!(app.viewer.is_none());
    assert!(app.spreadsheet_load_job.is_some());
    assert!(app.text_load_job.is_none());
    wait_for_text_load(&mut app);

    let Some(ViewerSession::Shared(Studio::Sheet(state))) = &app.viewer else {
        panic!("expected Spreadsheet viewer session");
    };
    assert_eq!(state.data.sheets.len(), 1);
    assert_eq!(state.data.sheets[0].rows.len(), 2);
    assert!(app.status_msg.message(ui_ext::feedback_time()).is_none());
    assert!(app.text_load_job.is_none());

    app.advance_startup();
    assert!(app.text_load_job.is_some());
    wait_for_text_load(&mut app);
    let Some(ViewerSession::Text(state)) = &app.viewer else {
        panic!("expected Text viewer after Spreadsheet viewer");
    };
    assert_eq!(state.content.as_str(), "Text follows the spreadsheet");
}

#[test]
fn failed_startup_sheet_load_advances_to_text() {
    let temp_dir = tempfile::tempdir().unwrap();
    let text_path = temp_dir.path().join("next.txt");
    std::fs::write(&text_path, "Next startup viewer").unwrap();
    let mut app = test_workbench_app(None, VecDeque::new());
    app.startup_file_loads = VecDeque::from([
        StartupFileLoad::Sheet(temp_dir.path().join("missing.csv")),
        StartupFileLoad::Text(text_path),
    ]);

    app.advance_startup();
    wait_for_text_load(&mut app);
    assert!(matches!(app.viewer, Some(ViewerSession::Text(_))));
    assert!(app.startup_file_loads.is_empty());
}

#[test]
fn startup_view_options_select_node_machine_and_auto_actions() {
    let node_app = WorkbenchApp::new(
        egui::Context::default(),
        false,
        false,
        Default::default(),
        false,
        true,
        false,
    );
    assert_eq!(node_app.view, WorkbenchView::NodeMachine);

    let actions_app = WorkbenchApp::new(
        egui::Context::default(),
        false,
        false,
        Default::default(),
        false,
        false,
        true,
    );
    assert_eq!(actions_app.view, WorkbenchView::AutoActions);
}

#[test]
fn palette_selection_keeps_action_label_x_invariant() {
    let ctx = egui::Context::default();
    ui_ext::configure_workbench_style(&ctx);
    let mut app = test_workbench_app(None, VecDeque::new());
    app.recipes = vec![
        Recipe {
            name: "Alpha Action".into(),
            description: "First".into(),
            input_type: little_clip_ops::pipeline::types::RecipeInputType::None,
            tags: Vec::new(),
            graph: little_clip_ops::pipeline::types::NodeGraph::default(),
        },
        Recipe {
            name: "Beta Action".into(),
            description: "Second".into(),
            input_type: little_clip_ops::pipeline::types::RecipeInputType::None,
            tags: Vec::new(),
            graph: little_clip_ops::pipeline::types::NodeGraph::default(),
        },
    ];
    let actions = app.filtered_actions();
    assert!(actions.len() >= 2);
    let first_label = actions[0].label().to_owned();
    let second_label = actions[1].label().to_owned();

    let label_x = |app: &WorkbenchApp, target: &str| -> f32 {
        let output = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640.0, 420.0),
                )),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let _ = app.render_palette_action_list(ui);
                    });
                });
            },
        );
        output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text() == target => Some(text.pos.x),
                _ => None,
            })
            .expect("rendered action label")
    };

    app.selected_action_index = 0;
    let first_selected_x = label_x(&app, &first_label);
    let second_unselected_x = label_x(&app, &second_label);
    app.selected_action_index = 1;
    let second_selected_x = label_x(&app, &second_label);
    assert_eq!(second_unselected_x, second_selected_x);
    assert_eq!(first_selected_x, second_selected_x);
}

#[test]
fn preview_takeover_waits_for_slow_jobs_and_resets_between_requests() {
    let ctx = egui::Context::default();
    let mut app = test_workbench_app(None, VecDeque::new());
    for (time, expected) in [(1.0, false), (1.3, true), (1.4, false), (1.5, false)] {
        if time == 1.4 {
            app.cancel_preview_loads();
        } else if app.text_load_job.is_none() {
            app.start_text_preview_load(
                std::sync::Arc::new(String::from("hello")),
                Some("Test".into()),
                None,
            );
        }
        let mut took_over = false;
        let _ = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                time: Some(time),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|root| took_over = app.render_modal_viewers(root));
            },
        );
        assert_eq!(took_over, expected, "frame at {time}");
    }
}

#[test]
fn wayland_respects_compositor_sizing_without_reapplying_the_x11_default() {
    use little_clip_core::SessionKind;
    let wayland = workbench_viewport(SessionKind::Wayland);
    assert_eq!(wayland.app_id.as_deref(), Some("little-clip-workbench"));
    assert_eq!(wayland.resizable, Some(true));
    assert_eq!(wayland.inner_size, None);
    assert_eq!(wayland.max_inner_size, None);
    let x11 = workbench_viewport(SessionKind::X11);
    assert_eq!(x11.inner_size, Some(egui::vec2(960.0, 540.0)));
    assert_eq!(x11.resizable, Some(true));
}

#[test]
fn timeline_startup_keeps_unix_paths_and_can_open_an_empty_session() {
    use std::os::unix::ffi::OsStringExt;
    let path = std::ffi::OsString::from_vec(b"take-\xff.aup4".to_vec());
    let inputs = StartupFiles::parse(&["--timeline".into(), path.clone()]);
    assert!(matches!(inputs.timeline, Some(StartupFileLoad::Timeline(Some(p))) if p == path));
    let args = StartupFiles::parse(&["--timeline".into(), "--midi".into(), "a.mid".into()]);
    assert!(matches!(
        args.timeline,
        Some(StartupFileLoad::Timeline(None))
    ));
    assert_eq!(args.midi.as_deref(), Some(std::path::Path::new("a.mid")));
    assert!(StartupFiles::parse(&[]).timeline.is_none());
}
