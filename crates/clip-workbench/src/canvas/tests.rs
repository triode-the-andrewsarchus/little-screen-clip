use super::*;

fn draw_canvas(ctx: &egui::Context, canvas: &mut NodeCanvasState, palette: &AppPalette) {
    ctx.root_ui(|ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            canvas.ui(ui, palette, &Default::default());
        })
    });
}

#[test]
fn pipeline_run_saves_drafts_for_unselected_script_nodes() {
    let mut canvas = NodeCanvasState::new();
    let mut node = instantiate_template(
        little_clip_ops::pipeline::catalog::find_template("script_python").unwrap(),
        [0.0, 0.0],
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("run.py");
    std::fs::write(&path, "print('before')").unwrap();
    node.props
        .insert("script_file".to_owned(), "run.py".to_owned());
    let mut editor = crate::script_editor::ScriptEditor::load_in(&node, dir.path());
    editor.text = "print('after')".to_owned();
    canvas.script_editors.insert(node.id, editor);
    canvas.graph.nodes = vec![node];
    canvas.selected_node = None;
    assert!(canvas.run_pipeline_action().is_some());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "print('after')");
    std::fs::write(&path, "external").unwrap();
    canvas.script_editors.values_mut().next().unwrap().text = "draft".to_owned();
    assert!(canvas.run_pipeline_action().is_none());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "external");
    assert!(canvas.status_message.as_ref().unwrap().1);
}

#[test]
fn deleting_and_redoing_a_node_removal_prunes_its_script_editor() {
    let mut canvas = NodeCanvasState::new();
    let template = little_clip_ops::pipeline::catalog::find_template("script_python").unwrap();
    let node = instantiate_template(template, [0.0, 0.0]);
    let other = instantiate_template(template, [0.0, 0.0]);
    let id = node.id;
    let other_id = other.id;
    for node in [&node, &other] {
        canvas
            .script_editors
            .insert(node.id, crate::script_editor::ScriptEditor::load(node));
    }
    canvas.graph.nodes = vec![node, other];
    canvas.selected_node = Some(id);
    canvas.delete_node(id);
    assert!(canvas.selected_node.is_none());
    assert!(!canvas.script_editors.contains_key(&id));
    assert!(canvas.script_editors.contains_key(&other_id));
    canvas.undo();
    let restored = canvas
        .graph
        .nodes
        .iter()
        .find(|node| node.id == id)
        .unwrap();
    canvas
        .script_editors
        .insert(id, crate::script_editor::ScriptEditor::load(restored));
    canvas.redo();
    assert!(!canvas.script_editors.contains_key(&id));
    assert!(canvas.script_editors.contains_key(&other_id));
}

#[test]
fn run_pipeline_emits_graph_for_single_daemon_execution() {
    let mut canvas = NodeCanvasState::new();
    let source = instantiate_template(
        little_clip_ops::pipeline::catalog::find_template("source_const_text").unwrap(),
        [0.0, 0.0],
    );
    let mut source = source;
    source.props.insert("text".to_owned(), "once".to_owned());
    let sink = instantiate_template(
        little_clip_ops::pipeline::catalog::find_template("sink_lh").unwrap(),
        [300.0, 0.0],
    );
    canvas.graph.nodes = vec![source.clone(), sink.clone()];
    canvas.graph.connections = vec![Connection {
        from_node: source.id,
        from_pin: "Text".to_owned(),
        to_node: sink.id,
        to_pin: "In".to_owned(),
    }];

    let action = canvas.run_pipeline_action();
    let Some(CanvasAction::RunPipeline { yaml }) = action else {
        panic!("run action must send the graph to its single execution owner");
    };
    let sent_graph = NodeGraph::from_yaml(&yaml).unwrap();
    assert_eq!(sent_graph.nodes.len(), 2);
    assert!(
        canvas.node_previews.is_empty(),
        "UI must not execute locally"
    );
    assert!(canvas.last_run_duration_ms.is_none());
    assert!(matches!(
        canvas.status_message.as_ref(),
        Some((message, false)) if message == "Running pipeline…"
    ));

    // Exercise the daemon's production graph executor and slot-result behavior in-process.
    // This graph contains only a constant text node and the Left Hand sink, so no external
    // command, daemon, clipboard, or display refresh is involved.
    let mut slots = little_clip_core::SlotManager::new();
    slots.push_left(little_clip_core::ClipItem::from_text("previous item"));
    let execution = little_clip_ops::PipelineExecutor::new(&sent_graph, &slots)
        .execute()
        .expect("constant-text Left Hand graph should execute");
    let output = execution
        .left_hand_item
        .expect("SetLeftHand should declare a Left Hand output");
    assert_eq!(output.title, "once");
    assert_eq!(output.to_clipboard_text().as_deref(), Some("once"));
    slots.apply_op_result(output);
    assert_eq!(
        slots.left_hand().and_then(|item| item.to_clipboard_text()),
        Some("once".to_owned())
    );
    assert_eq!(
        slots.undo_slot().and_then(|item| item.to_clipboard_text()),
        Some("previous item".to_owned())
    );
}

#[test]
fn rendered_save_as_dialog_shows_the_error_and_allows_retry() {
    let source = instantiate_template(
        little_clip_ops::pipeline::catalog::find_template("source_const_text").unwrap(),
        [0.0, 0.0],
    );
    let sink = instantiate_template(
        little_clip_ops::pipeline::catalog::find_template("sink_lh").unwrap(),
        [300.0, 0.0],
    );
    let graph = NodeGraph {
        nodes: vec![source.clone(), sink.clone()],
        connections: vec![Connection {
            from_node: source.id,
            from_pin: "Text".to_owned(),
            to_node: sink.id,
            to_pin: "In".to_owned(),
        }],
        pan: [0.0, 0.0],
        zoom: 1.0,
    };
    let mut canvas = NodeCanvasState {
        graph: graph.clone(),
        script_editors: HashMap::new(),
        selected_node: None,
        dragging_from: None,
        node_previews: HashMap::new(),
        catalog_open: false,
        catalog_focus_pending: false,
        catalog_search: String::new(),
        catalog_category: "All".to_owned(),
        spawn_node_pos: None,
        save_dialog_open: true,
        save_focus_pending: true,
        save_name: "Private Save As Regression".to_owned(),
        save_is_save_as: true,
        save_error: None,
        current_recipe_file: None,
        undo_stack: Vec::new(),
        redo_stack: Vec::new(),
        property_edit_group: None,
        status_message: None,
        available_recipes: Vec::new(),
        selected_recipe_name: "Original Recipe".to_owned(),
        last_run_duration_ms: None,
    };
    let recipes_dir = tempfile::tempdir().unwrap();
    let blocked = recipes_dir.path().join("not-a-directory");
    std::fs::write(&blocked, b"fixture").unwrap();
    let ctx = egui::Context::default();
    crate::ui_ext::configure_workbench_style(&ctx);
    let palette = AppPalette::default();
    let mut time = 0.0;
    let mut render = |dir: &Path, events: Vec<egui::Event>| {
        time += 0.1;
        clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 620.0))),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        canvas.render_save_window_in_dir(ui, &palette, dir);
                    })
                });
            },
        )
    };

    let _warmup = render(&blocked, Vec::new());
    for (dir, fails) in [(blocked.as_path(), true), (recipes_dir.path(), false)] {
        let output = render(dir, Vec::new());
        let position = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text() == "Save" => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            })
            .expect("rendered Save action in recipe dialog");
        render(dir, vec![egui::Event::PointerMoved(position)]);
        for pressed in [true, false] {
            let output = render(
                dir,
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            if fails && !pressed {
                assert!(output.shapes.iter().any(|clipped| matches!(
                    &clipped.shape,
                    egui::Shape::Text(text) if text.galley.text().starts_with("Could not update recipe scripts:")
                )));
            }
        }
    }

    let saved_path = canvas
        .current_recipe_file
        .as_ref()
        .expect("Save should store current recipe path");
    assert_eq!(saved_path.parent(), Some(recipes_dir.path()));
    assert_eq!(canvas.selected_recipe_name, "Private Save As Regression");
    assert!(!canvas.save_dialog_open);
    assert!(
        canvas
            .available_recipes
            .iter()
            .any(|recipe| { recipe.name == canvas.selected_recipe_name && recipe.graph == graph })
    );
    let serialized = std::fs::read_to_string(saved_path).unwrap();
    let saved = Recipe::from_yaml(&serialized).unwrap();
    assert_eq!(saved.name, "Private Save As Regression");
    assert_eq!(saved.graph, graph);
}

#[test]
fn daemon_pipeline_response_restores_previews_and_output_status() {
    let mut canvas = NodeCanvasState::new();
    let node_id = canvas.graph.nodes[0].id;
    canvas.apply_pipeline_response(little_clip_core::ipc::IpcResponse::PipelineExecuted {
        node_previews: [(node_id, "preview".to_owned())].into_iter().collect(),
        output_title: Some("once".to_owned()),
        duration_ms: 17,
    });

    assert_eq!(
        canvas.node_previews.get(&node_id).map(String::as_str),
        Some("preview")
    );
    assert_eq!(canvas.last_run_duration_ms, Some(17));
    assert!(matches!(
        canvas.status_message.as_ref(),
        Some((message, false)) if message == "Executed in 17ms. Output: once"
    ));
}

#[test]
fn node_machine_history_and_delete_shortcuts_yield_to_focused_text_input() {
    fn test_canvas() -> NodeCanvasState {
        let mut canvas = NodeCanvasState::new();
        let node = instantiate_template(
            little_clip_ops::pipeline::catalog::find_template("source_const_text").unwrap(),
            [0.0, 0.0],
        );
        let mut previous = node.clone();
        previous.title = "Previous title".to_owned();
        let mut next = node.clone();
        next.title = "Next title".to_owned();
        canvas.graph.nodes = vec![node.clone()];
        canvas.selected_node = Some(node.id);
        let mut previous_graph = canvas.graph.clone();
        previous_graph.nodes[0] = previous;
        let mut next_graph = canvas.graph.clone();
        next_graph.nodes[0] = next;
        canvas.undo_stack.push(previous_graph);
        canvas.redo_stack.push(next_graph);
        canvas
    }

    fn input(events: Vec<egui::Event>) -> egui::RawInput {
        let modifiers = events
            .iter()
            .find_map(|event| match event {
                egui::Event::Key { modifiers, .. } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or_default();
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 760.0))),
            events: [egui::Event::ModifiersChanged(modifiers)]
                .into_iter()
                .chain(events)
                .collect(),

            ..Default::default()
        }
    }

    fn key(key: egui::Key, command: bool) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                command,
                ctrl: command,
                ..Default::default()
            },
        }
    }

    let palette =
        crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
    let cases = [
        (egui::Key::Z, true, "Previous title"),
        (egui::Key::Y, true, "Next title"),
        (egui::Key::Delete, false, "Deleted node"),
    ];

    let render = |ctx: &egui::Context,
                  canvas: &mut NodeCanvasState,
                  events: Vec<egui::Event>,
                  expected_focus: Option<bool>| {
        clip_ui::test_support::run_frame(ctx, input(events), |ctx| {
            if let Some(expected) = expected_focus {
                assert_eq!(ctx.egui_wants_keyboard_input(), expected);
            }
            draw_canvas(ctx, canvas, &palette);
        });
    };

    for (shortcut, command, unfocused_title) in cases {
        let ctx = egui::Context::default();
        let mut focused_canvas = test_canvas();
        focused_canvas.catalog_open = true;
        focused_canvas.catalog_focus_pending = true;
        render(&ctx, &mut focused_canvas, Vec::new(), None);
        render(&ctx, &mut focused_canvas, Vec::new(), None);
        let node_id = focused_canvas.selected_node.unwrap();
        render(
            &ctx,
            &mut focused_canvas,
            vec![key(shortcut, command)],
            Some(true),
        );
        assert!(
            focused_canvas
                .graph
                .nodes
                .iter()
                .any(|node| node.id == node_id),
            "focused text input must prevent {shortcut:?} from changing the canvas"
        );
        assert_eq!(
            focused_canvas.graph.nodes[0].title,
            test_canvas().graph.nodes[0].title,
            "focused text input must prevent {shortcut:?} from changing history state"
        );

        let ctx = egui::Context::default();
        let mut unfocused_canvas = test_canvas();
        render(&ctx, &mut unfocused_canvas, Vec::new(), None);
        render(
            &ctx,
            &mut unfocused_canvas,
            vec![key(shortcut, command)],
            Some(false),
        );
        if shortcut == egui::Key::Delete {
            assert!(unfocused_canvas.graph.nodes.is_empty());
        } else {
            assert_eq!(unfocused_canvas.graph.nodes[0].title, unfocused_title);
        }
    }
}

#[test]
fn node_machine_toolbar_wraps_controls_and_status_at_compact_widths() {
    for width in [760.0, 1280.0, 1760.0] {
        let ctx = egui::Context::default();
        crate::ui_ext::configure_workbench_style(&ctx);
        let palette =
            crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
        let mut canvas = NodeCanvasState::new();
        canvas.status_message = Some(("Pipeline complete".to_string(), false));
        let mut action = None;
        let output = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 120.0))),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let host = ui.available_rect_before_wrap();
                        canvas.render_toolbar(ui, &mut action, &palette);
                        assert!(ui.min_rect().left() >= host.left() - 0.5);
                    })
                });
            },
        );

        let required_labels = [
            "Add Node",
            "New Recipe",
            "Save",
            "Save As...",
            "Undo",
            "Redo",
            "Clear",
            "RUN PIPELINE",
            "Pipeline complete",
        ];
        let mut label_bounds = HashMap::new();
        for required in required_labels {
            let shape = output.shapes.iter().find_map(|clipped| {
                let egui::epaint::Shape::Text(text) = &clipped.shape else {
                    return None;
                };
                text.galley
                    .job
                    .text
                    .contains(required)
                    .then_some((clipped.clip_rect, text))
            });
            let Some((clip_rect, text)) = shape else {
                panic!("Node Machine toolbar omitted {required:?} at {width} points");
            };
            let bounds = text.galley.rect.translate(text.pos.to_vec2());
            assert!(!text.galley.elided, "{required:?} elided at {width} points");
            assert!(
                bounds.left() >= clip_rect.left() - 0.5
                    && bounds.right() <= clip_rect.right() + 0.5,
                "{required:?} exceeds {width}-point toolbar: {bounds:?} clipped to {clip_rect:?}"
            );
            assert!(
                bounds.top() >= clip_rect.top() - 0.5
                    && bounds.bottom() <= clip_rect.bottom() + 0.5,
                "{required:?} is vertically clipped at {width} points: {bounds:?} clipped to {clip_rect:?}"
            );
            label_bounds.insert(required, bounds);
        }
        let status = label_bounds["Pipeline complete"];
        for action in [
            "Add Node",
            "New Recipe",
            "Save",
            "Save As...",
            "Undo",
            "Redo",
            "Clear",
            "RUN PIPELINE",
        ] {
            let action_bounds = label_bounds[action];
            assert!(
                status.top() >= action_bounds.bottom() - 0.5
                    || status.bottom() <= action_bounds.top() + 0.5,
                "status overlaps {action} at {width} points: {status:?} vs {action_bounds:?}"
            );
        }
    }
}

#[test]
fn compact_canvas_keeps_complete_python_script_controls_inside_its_viewport() {
    let ctx = egui::Context::default();
    crate::ui_ext::configure_workbench_style(&ctx);
    let palette =
        crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
    let mut canvas = NodeCanvasState::new();
    let mut script = canvas.graph.nodes[0].clone();
    script.kind = NodeKind::PythonScript;
    script.title = "Python Transform".to_owned();
    script.pos = [0.0, 0.0];
    script.props.clear();
    script
        .props
        .insert("script_file".to_owned(), "transform.py".to_owned());
    let script_id = script.id;
    canvas.graph.nodes = vec![script];
    canvas.graph.connections.clear();
    canvas.graph.pan = [4.0, 4.0];
    canvas.graph.zoom = 1.24;
    canvas.selected_node = Some(script_id);
    canvas.status_message = Some(("Saved recipe 'Pad and Caption'".to_owned(), false));
    let mut canvas_bounds = None;
    let output = clip_ui::test_support::run_frame(
        &ctx,
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1177.0, 662.0))),
            ..Default::default()
        },
        |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    // Exercise a constrained internal canvas without resizing the host window.
                    let allocated = ui.allocate_ui(Vec2::new(ui.available_width(), 270.0), |ui| {
                        canvas.ui(ui, &palette, &Default::default());
                    });
                    canvas_bounds = Some(allocated.response.rect);
                })
            });
        },
    );
    let footer_top = canvas_bounds.expect("compact canvas allocation").bottom();

    let required = ["Python Transform", "transform.py", "Edit Script"];
    let texts: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|clipped| {
            let egui::epaint::Shape::Text(text) = &clipped.shape else {
                return None;
            };
            Some((clipped.clip_rect, text))
        })
        .collect();
    for label in required {
        let (clip, text) = texts
            .iter()
            .find(|(_, text)| text.galley.job.text.contains(label))
            .unwrap_or_else(|| panic!("missing script property {label:?}"));
        let bounds = text.galley.rect.translate(text.pos.to_vec2());
        assert!(!text.galley.elided, "{label:?} was elided");
        assert!(
            bounds.left() >= clip.left() - 0.5
                && bounds.right() <= clip.right() + 0.5
                && bounds.top() >= clip.top() - 0.5
                && bounds.bottom() <= clip.bottom() + 0.5,
            "{label:?} is clipped in compact canvas: {bounds:?} within {clip:?}"
        );
        assert!(
            bounds.bottom() <= footer_top + 0.5,
            "{label:?} overlaps the fixed footer beginning at {footer_top}: {bounds:?}"
        );
    }
}

#[test]
fn node_canvas_custom_labels_meet_contrast_for_every_category() {
    let categories = [
        NodeKind::LeftHandSource,
        NodeKind::TextTrim,
        NodeKind::ImagePadFrame,
        NodeKind::AudioNormalize,
        NodeKind::FileSha256,
        NodeKind::PythonScript,
        NodeKind::SetLeftHand,
    ];
    for appearance in [
        little_clip_core::config::WorkbenchAppearance::Dark,
        little_clip_core::config::WorkbenchAppearance::Light,
    ] {
        let palette = crate::ui_appearance::palette(appearance);
        for kind in &categories {
            let background = get_node_category_color(kind, &palette);
            for preferred in [
                hex_to_c32(&palette.colors.text_primary),
                hex_to_c32(&palette.diff_del),
            ] {
                let foreground = crate::ui_ext::contrast_text_c32_on(
                    background,
                    background,
                    Some(preferred),
                    &palette,
                );
                assert!(
                    little_clip_core::palette::contrast_ratio(
                        (background.r(), background.g(), background.b()),
                        (foreground.r(), foreground.g(), foreground.b()),
                    ) >= 4.5,
                    "{appearance:?} node category {kind:?} label lacks contrast"
                );
            }
        }

        let recessed = hex_to_c32(&palette.colors.surface_recessed);
        let preview_text = crate::ui_ext::contrast_text_c32_on(
            recessed,
            recessed,
            Some(hex_to_c32(&palette.diff_add)),
            &palette,
        );
        assert!(
            little_clip_core::palette::contrast_ratio(
                (recessed.r(), recessed.g(), recessed.b()),
                (preview_text.r(), preview_text.g(), preview_text.b()),
            ) >= 4.5,
            "{appearance:?} node preview label lacks contrast"
        );
    }
}

#[test]
fn test_canvas_undo_redo() {
    let mut state = NodeCanvasState::new();
    let initial_nodes_len = state.graph.nodes.len();
    let initial_conns_len = state.graph.connections.len();

    // 1. Mutate: add a node
    state.snapshot_undo();
    let t_const = little_clip_ops::pipeline::catalog::find_template("source_const_text").unwrap();
    let new_node = instantiate_template(t_const, [100.0, 100.0]);
    let new_node_id = new_node.id;
    state.graph.nodes.push(new_node);
    assert_eq!(state.graph.nodes.len(), initial_nodes_len + 1);

    // 2. Undo node addition
    state.undo();
    assert_eq!(state.graph.nodes.len(), initial_nodes_len);
    assert!(!state.graph.nodes.iter().any(|n| n.id == new_node_id));

    // 3. Redo node addition
    state.redo();
    assert_eq!(state.graph.nodes.len(), initial_nodes_len + 1);
    assert!(state.graph.nodes.iter().any(|n| n.id == new_node_id));

    // 4. Mutate: delete connection
    if !state.graph.connections.is_empty() {
        state.snapshot_undo();
        state.graph.connections.clear();
        assert_eq!(state.graph.connections.len(), 0);

        // Undo connection deletion
        state.undo();
        assert_eq!(state.graph.connections.len(), initial_conns_len);

        // Redo connection deletion
        state.redo();
        assert_eq!(state.graph.connections.len(), 0);
    }
}

#[test]
fn test_eval_cubic_bezier() {
    let p0 = Pos2::new(10.0, 20.0);
    let p1 = Pos2::new(40.0, 20.0);
    let p2 = Pos2::new(60.0, 80.0);
    let p3 = Pos2::new(90.0, 80.0);

    // At t = 0.0, exact start point
    let start = eval_cubic_bezier(p0, p1, p2, p3, 0.0);
    assert!((start.x - p0.x).abs() < 1e-4);
    assert!((start.y - p0.y).abs() < 1e-4);

    // At t = 1.0, exact end point
    let end = eval_cubic_bezier(p0, p1, p2, p3, 1.0);
    assert!((end.x - p3.x).abs() < 1e-4);
    assert!((end.y - p3.y).abs() < 1e-4);

    // At t = 0.5, intermediate point between p0 and p3
    let mid = eval_cubic_bezier(p0, p1, p2, p3, 0.5);
    assert!(mid.x > p0.x && mid.x < p3.x);
    assert!(mid.y > p0.y && mid.y < p3.y);
}

#[test]
fn test_magnetic_snap_distance_threshold() {
    let snap_threshold = (32.0 * 1.0_f32).clamp(22.0, 48.0);
    assert_eq!(snap_threshold, 32.0);

    let pin_pos = Pos2::new(200.0, 150.0);
    let close_mouse = Pos2::new(215.0, 160.0);
    let far_mouse = Pos2::new(250.0, 200.0);

    assert!(close_mouse.distance(pin_pos) < snap_threshold);
    assert!(far_mouse.distance(pin_pos) >= snap_threshold);
}

#[test]
fn node_preview_badge_truncates_unicode_without_splitting_characters() {
    let template = little_clip_ops::pipeline::catalog::find_template("source_const_text").unwrap();
    let palette = AppPalette::default();
    for (preview, expected) in [
        ("短い結果".to_owned(), "短い結果".to_owned()),
        (
            "abcdefghijklmnopqrstuvwx".to_owned(),
            "abcdefghijklmnopqrstuvwx".to_owned(),
        ),
        (
            format!("{}漢字尾", "a".repeat(22)),
            format!("{}漢…", "a".repeat(22)),
        ),
        ("界".repeat(25), format!("{}…", "界".repeat(23))),
    ] {
        let mut node = instantiate_template(template, [0.0, 0.0]);
        let previews = [(node.id, preview)].into_iter().collect();
        let (output, _) = node_card_frame(&mut node, 1.0, &previews, &palette);
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == expected)), "missing preview {expected:?}");
    }
}

fn node_card_frame(
    node: &mut NodeInstance,
    zoom: f32,
    previews: &HashMap<Uuid, String>,
    palette: &AppPalette,
) -> (egui::FullOutput, Rect) {
    let rect = Rect::from_min_size(
        Pos2::new(20.0, 20.0),
        Vec2::new(
            250.0 * zoom,
            node_card_height(node, zoom, previews.contains_key(&node.id)),
        ),
    );
    let output = clip_ui::test_support::run_frame(
        &egui::Context::default(),
        egui::RawInput::default(),
        |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let painter = ui.painter_at(rect);
                    render_node_card(
                        zoom, previews, &mut None, &mut None, &mut None, ui, &painter, node, rect,
                        false, &mut None, palette,
                    );
                })
            });
        },
    );
    (output, rect)
}

#[test]
fn card_controls_fit_below_pins_at_minimum_and_maximum_zoom() {
    let catalog = little_clip_ops::pipeline::catalog::find_template;
    let palette = AppPalette::default();
    let mut ordinary = instantiate_template(catalog("source_const_text").unwrap(), [0.0, 0.0]);
    ordinary.props = (0..5)
        .map(|index| (format!("prop_{index}"), format!("v{index}")))
        .collect();
    let mut scripted = instantiate_template(catalog("script_python").unwrap(), [0.0, 0.0]);
    scripted
        .props
        .insert("script_file".into(), "long_script_file_name.py".into());

    for zoom in [0.4, 1.0, 2.2] {
        for (node, labels) in [
            (&mut ordinary, &["v0", "v1", "v2", "v3", "v4"][..]),
            (
                &mut scripted,
                &["long_script_file_name.py", "Edit Script"][..],
            ),
        ] {
            let previews = [(node.id, "Node result".to_owned())].into_iter().collect();
            let (output, card) = node_card_frame(node, zoom, &previews, &palette);
            for label in labels {
                let (clip, text) = output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) if text.galley.job.text == *label => {
                            Some((shape.clip_rect, text))
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing control {label:?} at zoom {zoom}"));
                let bounds = text.galley.rect.translate(text.pos.to_vec2());
                assert!(
                    bounds.top() >= clip.top() - 0.5 && bounds.bottom() <= clip.bottom() + 0.5,
                    "{label} at {zoom} is vertically clipped: {bounds:?} vs {clip:?}"
                );
                assert!(
                    clip.bottom() < card.bottom(),
                    "the result badge needs its own space"
                );
            }
        }
    }
}

#[test]
fn canvas_dialogs_only_focus_the_text_field_when_opened() {
    let scratch = tempfile::tempdir().unwrap();
    let palette = AppPalette::default();
    for catalog in [true, false] {
        let ctx = egui::Context::default();
        let mut canvas = NodeCanvasState::new();
        canvas.catalog_open = catalog;
        canvas.catalog_focus_pending = catalog;
        canvas.save_dialog_open = !catalog;
        canvas.save_focus_pending = !catalog;
        canvas.save_name = "Recipe".into();
        let render = |canvas: &mut NodeCanvasState, events| {
            let _ = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 620.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        if catalog {
                            canvas.render_catalog_window(ui, ui.max_rect(), &palette);
                        } else {
                            canvas.render_save_window_in_dir(ui, &palette, scratch.path());
                        }
                    });
                },
            );
        };
        render(&mut canvas, vec![]);
        render(&mut canvas, vec![]);
        let initial_focus = ctx
            .memory(|memory| memory.focused())
            .expect("autofocused text field");
        render(
            &mut canvas,
            vec![egui::Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        render(&mut canvas, vec![]);
        assert_ne!(
            ctx.memory(|memory| memory.focused()),
            Some(initial_focus),
            "Tab stayed on the text field in catalog={catalog}"
        );
    }
}

#[test]
fn painted_node_header_matches_socket_layout_at_each_zoom() {
    let template = little_clip_ops::pipeline::catalog::find_template("source_const_text").unwrap();
    for zoom in [0.5, 1.0, 2.0] {
        let mut node = instantiate_template(template, [0.0, 0.0]);
        let (output, rect) =
            node_card_frame(&mut node, zoom, &HashMap::new(), &AppPalette::default());
        let header = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Rect(shape)
                    if shape.rect.min == rect.min
                        && shape.rect.width() == rect.width()
                        && shape.rect.height() < rect.height() =>
                {
                    Some(shape.rect)
                }
                _ => None,
            })
            .expect("painted node header");
        let first_pin = get_pin_pos_by_idx(rect, node.outputs.len(), 0, true, zoom);
        assert_eq!(
            first_pin.y - header.max.y,
            20.0 * zoom,
            "painted header/socket layout drift at zoom={zoom}"
        );
    }
}

#[test]
fn inline_property_typing_is_one_undoable_graph_edit() {
    let mut canvas = NodeCanvasState::new();
    let mut node = instantiate_template(
        little_clip_ops::pipeline::catalog::find_template("source_const_text").unwrap(),
        [0.0, 0.0],
    );
    node.props.insert("text".to_owned(), "before".to_owned());
    canvas.graph.nodes = vec![node];
    canvas.graph.connections.clear();
    canvas.graph.pan = [4.0, 4.0];
    canvas.graph.zoom = 1.0;
    canvas.selected_node = None;
    canvas.undo_stack.clear();
    canvas.redo_stack.clear();
    let ctx = egui::Context::default();
    let palette = AppPalette::default();
    let command = egui::Modifiers {
        command: true,
        ctrl: true,
        ..Default::default()
    };
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: command,
    };
    let click = |pos| {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    };
    let frame = |canvas: &mut NodeCanvasState, events, modifiers| {
        clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 620.0))),
                events: [egui::Event::ModifiersChanged(modifiers)]
                    .into_iter()
                    .chain(events)
                    .collect(),

                ..Default::default()
            },
            |ctx| draw_canvas(ctx, canvas, &palette),
        )
    };
    let output = frame(&mut canvas, vec![], egui::Modifiers::NONE);
    let position = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == "before" => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            _ => None,
        })
        .expect("rendered inline property");
    frame(&mut canvas, click(position), egui::Modifiers::NONE);
    assert!(ctx.egui_wants_keyboard_input());
    assert!(
        canvas.undo_stack.is_empty(),
        "focus alone must not consume an undo step"
    );
    frame(&mut canvas, vec![key(egui::Key::A)], command);
    frame(
        &mut canvas,
        vec![egui::Event::Text("after".to_owned())],
        egui::Modifiers::NONE,
    );
    frame(
        &mut canvas,
        vec![egui::Event::Text(" more".to_owned())],
        egui::Modifiers::NONE,
    );
    assert_eq!(canvas.graph.nodes[0].props["text"], "after more");
    assert_eq!(
        canvas.undo_stack.len(),
        1,
        "continuous field editing must capture one pre-edit graph"
    );
    frame(
        &mut canvas,
        click(Pos2::new(850.0, 550.0)),
        egui::Modifiers::NONE,
    );
    assert!(!ctx.egui_wants_keyboard_input());
    frame(&mut canvas, vec![key(egui::Key::Z)], command);
    assert_eq!(canvas.graph.nodes[0].props["text"], "before");
    let output = frame(&mut canvas, vec![key(egui::Key::Y)], command);
    assert_eq!(canvas.graph.nodes[0].props["text"], "after more");
    // Undo/Redo feedback can move the canvas; target the newly rendered field.
    let position = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == "after more" => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            _ => None,
        })
        .expect("rendered property after Redo");
    frame(&mut canvas, click(position), egui::Modifiers::NONE);
    frame(&mut canvas, vec![key(egui::Key::A)], command);
    frame(
        &mut canvas,
        vec![egui::Event::Text("another edit".to_owned())],
        egui::Modifiers::NONE,
    );
    assert_eq!(canvas.graph.nodes[0].props["text"], "another edit");
    assert_eq!(
        canvas.undo_stack.len(),
        2,
        "returning to the field starts a new edit group"
    );
    frame(
        &mut canvas,
        click(Pos2::new(850.0, 550.0)),
        egui::Modifiers::NONE,
    );
    frame(&mut canvas, vec![key(egui::Key::Z)], command);
    assert_eq!(canvas.graph.nodes[0].props["text"], "after more");
}
