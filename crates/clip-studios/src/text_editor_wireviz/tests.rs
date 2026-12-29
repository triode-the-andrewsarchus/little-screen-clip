use super::*;

const SOURCE: &str = include_str!("../../../../docs/examples/diagrams/harness.wireviz");

#[test]
fn selected_pin_traces_real_cable_and_single_ended_shield_connections() {
    let mut editor = WireEditor {
        source: Some(Arc::from(SOURCE)),
        model: Some(Arc::new(Model::parse(SOURCE).unwrap())),
        ..Default::default()
    };
    editor.select(Some(Endpoint::Pin {
        connector: 0,
        pin: 0,
    }));
    assert_eq!(editor.label, "RETURN");
    assert_eq!(editor.connected.len(), 4);
    for endpoint in [
        Endpoint::Pin {
            connector: 1,
            pin: 2,
        },
        Endpoint::Cable {
            cable: 0,
            conductor: Conductor::Wire(0),
        },
        Endpoint::Cable {
            cable: 0,
            conductor: Conductor::Shield,
        },
    ] {
        assert!(editor.connected.contains(&endpoint));
    }
    assert!(!editor.connected.contains(&Endpoint::Pin {
        connector: 0,
        pin: 1
    }));
    editor.select(Some(Endpoint::Cable {
        cable: 0,
        conductor: Conductor::Wire(2),
    }));
    assert_eq!(editor.color, "GNYE");
    assert_eq!(editor.connected.len(), 3);
}

#[test]
fn whole_connector_mating_is_not_invented_as_pin_connectivity() {
    let source =
        "connectors:\n  A: {pincount: 1}\n  B: {pincount: 1}\nconnections: [[A, '==>', B]]\n";
    let mut editor = WireEditor {
        model: Some(Arc::new(Model::parse(source).unwrap())),
        ..Default::default()
    };
    editor.select(Some(Endpoint::Pin {
        connector: 0,
        pin: 0,
    }));
    assert_eq!(editor.connected.len(), 1);
}

#[test]
fn changing_source_retires_accepted_edits_before_their_result_can_publish() {
    let edit = Edit::PinLabel {
        connector: 0,
        pin: 0,
        label: "GROUND".into(),
    };
    let (mut editor, release) = delayed_edit(SOURCE, edit);
    assert!(editor.busy());
    release.send(()).unwrap();
    let replacement = format!("{SOURCE}\n# A newer manual edit\n");
    assert!(matches!(
        editor.poll(&egui::Context::default(), &replacement),
        Some(GraphicalUpdate::Replaced)
    ));
    assert!(!editor.busy());
    assert!(editor.failed());
    assert!(editor.model.is_none() && editor.pending.is_none());
}

#[test]
fn duplicate_connection_finishes_without_a_host_undo_update() {
    let source: Arc<str> = Arc::from(SOURCE);
    let model = Arc::new(Model::parse(&source).unwrap());
    let link = model
        .editable
        .harness()
        .links
        .iter()
        .find(|link| link.kind == LinkKind::Cable)
        .unwrap();
    let [from, to] = link.endpoints;
    let update = edit_source(model, source.clone(), Edit::Connect { from, to }).unwrap();
    assert!(!update.publish);
    assert_eq!(update.source, source);
}

#[test]
fn disconnect_preserves_the_selected_terminal_identity_and_rebuilds_its_trace() {
    let source: Arc<str> = Arc::from(SOURCE);
    let model = Arc::new(Model::parse(&source).unwrap());
    let index = model
        .editable
        .harness()
        .links
        .iter()
        .position(|link| link.kind == LinkKind::Cable)
        .unwrap();
    let selected = model.editable.harness().links[index].endpoints[0];
    let update = edit_source(model, source, Edit::Disconnect { link: index }).unwrap();
    assert!(update.publish);
    let mut editor = WireEditor {
        source: Some(update.source),
        model: Some(update.model),
        ..Default::default()
    };
    editor.select(Some(selected));
    assert_eq!(editor.selected, Some(selected));
    assert!(editor.connected.contains(&selected));
}

#[test]
fn source_change_and_suspension_cancel_terminal_drags() {
    let source: Arc<str> = Arc::from(SOURCE);
    let model = Arc::new(Model::parse(&source).unwrap());
    let from = Endpoint::Pin {
        connector: 0,
        pin: 0,
    };
    let mut editor = WireEditor {
        source: Some(source.clone()),
        model: Some(model.clone()),
        drag: Some(TerminalDrag {
            from,
            source: source.clone(),
            model: model.clone(),
        }),
        ..Default::default()
    };
    editor.poll(&egui::Context::default(), &format!("{SOURCE}\n# changed"));
    assert!(editor.drag.is_none());
    editor.drag = Some(TerminalDrag {
        from,
        source,
        model,
    });
    editor.suspend();
    assert!(editor.drag.is_none());
}

fn gesture_frame(
    ctx: &egui::Context,
    editor: &mut WireEditor,
    events: Vec<egui::Event>,
    hover: Option<Endpoint>,
) {
    let _ = clip_ui::test_support::run_frame(
        ctx,
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 300.0),
            )),
            events,
            ..Default::default()
        },
        |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let (_, response) =
                        ui.allocate_exact_size(egui::vec2(200.0, 150.0), Sense::click_and_drag());
                    editor.terminal_input(ui, &response, hover);
                })
            });
        },
    );
}
fn pointer(pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: egui::pos2(50.0, 50.0),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}
fn unwired_editor() -> WireEditor {
    let source: Arc<str> = Arc::from(
        "connectors: {J: {pincount: 1}}\ncables: {W: {wirecount: 1}}\nconnections: [[J], [W]]\n",
    );
    WireEditor {
        source: Some(source.clone()),
        model: Some(Arc::new(Model::parse(&source).unwrap())),
        ..Default::default()
    }
}

#[test]
fn terminal_drag_submits_one_typed_connection_only_on_valid_release() {
    let ctx = egui::Context::default();
    let mut editor = unwired_editor();
    let from = Endpoint::Pin {
        connector: 0,
        pin: 0,
    };
    let to = Endpoint::Cable {
        cable: 0,
        conductor: Conductor::Wire(0),
    };
    gesture_frame(&ctx, &mut editor, vec![pointer(true)], Some(from));
    assert!(editor.drag.is_some());
    assert!(!editor.busy());
    gesture_frame(&ctx, &mut editor, vec![pointer(false)], Some(to));
    assert!(editor.drag.is_none());
    assert!(
        matches!(editor.request.as_ref().map(|request| &request.edit), Some(Change::Native(Edit::Connect { from: a, to: b })) if *a == from && *b == to)
    );
}

#[test]
fn releasing_outside_or_over_a_pin_cancels_without_a_transaction() {
    for target in [
        None,
        Some(Endpoint::Pin {
            connector: 0,
            pin: 0,
        }),
    ] {
        let ctx = egui::Context::default();
        let mut editor = unwired_editor();
        gesture_frame(
            &ctx,
            &mut editor,
            vec![pointer(true)],
            Some(Endpoint::Pin {
                connector: 0,
                pin: 0,
            }),
        );
        gesture_frame(&ctx, &mut editor, vec![pointer(false)], target);
        assert!(editor.drag.is_none());
        assert!(!editor.busy());
    }
}

#[test]
fn changing_model_snapshot_cancels_an_in_progress_drag() {
    let ctx = egui::Context::default();
    let mut editor = unwired_editor();
    gesture_frame(
        &ctx,
        &mut editor,
        vec![pointer(true)],
        Some(Endpoint::Pin {
            connector: 0,
            pin: 0,
        }),
    );
    editor.model = Some(Arc::new(
        Model::parse(editor.source.as_deref().unwrap()).unwrap(),
    ));
    gesture_frame(
        &ctx,
        &mut editor,
        vec![pointer(false)],
        Some(Endpoint::Cable {
            cable: 0,
            conductor: Conductor::Wire(0),
        }),
    );
    assert!(editor.drag.is_none());
    assert!(!editor.busy());
}

#[test]
fn designer_pin_drag_is_one_project_transaction() {
    let ctx = egui::Context::default();
    let source: Arc<str> = clip_harness::examples::example(0).into();
    let mut editor = WireEditor {
        source: Some(source.clone()),
        model: Some(Arc::new(Model::parse(&source).unwrap())),
        ..Default::default()
    };
    editor.designer.active = true;
    let from = Endpoint::Pin {
        connector: 0,
        pin: 1,
    };
    let to = Endpoint::Pin {
        connector: 1,
        pin: 2,
    };
    gesture_frame(&ctx, &mut editor, vec![pointer(true)], Some(from));
    gesture_frame(&ctx, &mut editor, vec![pointer(false)], Some(to));
    let change = editor.request.as_ref().unwrap().edit.clone();
    let update = edit_source(editor.model.clone().unwrap(), source, change).unwrap();
    assert!(update.publish);
    assert!(update.model.report.trace(from).contains(&to));
    assert_eq!(update.model.report.cuts.rows.len(), 2);
    assert_eq!(update.model.report.wiring.rows.len(), 4);
}

#[test]
fn rejected_source_drops_the_previous_terminal_map_even_when_it_can_be_previewed() {
    let mut editor = unwired_editor();
    let source = "connectors: {F: {style: simple}}\ncables: {W: {wirecount: 2}}\nconnections: [[F., {W: [1,2]}]]";
    assert!(editor.poll(&egui::Context::default(), source).is_none());
    assert!(editor.model_stale);
    let Err(error) = Model::parse(source) else {
        panic!("generated instances must be read-only")
    };
    editor.fail(error);
    assert!(editor.model.is_none());
    assert!(editor.parse_error.is_some());
    assert!(little_clip_core::diagram::wireviz::preview(source).is_ok());
}

#[test]
fn replacing_the_source_starts_a_repaint_even_if_a_stale_board_hides_the_spinner() {
    let mut editor = WireEditor {
        source: Some(Arc::from(SOURCE)),
        model: Some(Arc::new(Model::parse(SOURCE).unwrap())),
        ..Default::default()
    };
    let ctx = egui::Context::default();
    let frame = |e: &mut WireEditor, src: &str| {
        let mut output = ctx.run_ui(Default::default(), |ui| e.prepare(ui, src));
        output.textures_delta.clear();
        output.viewport_output[&egui::ViewportId::ROOT].repaint_delay
    };
    for _ in 0..4 {
        frame(&mut editor, SOURCE);
    }
    assert!(frame(&mut editor, SOURCE) > Duration::from_millis(100));
    let replacement = clip_harness::examples::example(0);
    assert!(editor.poll(&ctx, &replacement).is_none());
    assert!(editor.model_stale);
    editor.retry = None; // The quiet period for a replacement has elapsed.
    let delay = frame(&mut editor, &replacement);
    assert!(editor.pending.is_some());
    assert!(
        delay <= Duration::from_millis(50),
        "needs a poll after admitting the read, got {delay:?}"
    );
}
