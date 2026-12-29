use super::*;
#[cfg(test)]
use egui::Pos2;
#[cfg(test)]
use little_clip_render::diagram::DrawingLayout;

#[derive(Clone)]
pub(super) enum Gesture {
    Path(Box<path::RouteDrag>),
    Resize {
        id: String,
        original: Bounds,
        current: Bounds,
        grip: resize::Grip,
        grab: [f64; 2],
    },
    Move {
        start: [f64; 2],
        current: [f64; 2],
        ids: Vec<String>,
    },
    Draw {
        start: [f64; 2],
        current: [f64; 2],
        kind: Kind,
        points: Vec<[f64; 2]>,
    },
    Marquee {
        start: [f64; 2],
        current: [f64; 2],
        add: bool,
    },
}
impl Gesture {
    fn update(&mut self, model: &Scene, point: [f64; 2], scale: f64, free: bool, shift: bool) {
        let spacing = 1.5 / scale;
        match self {
            Self::Path(d) => d.update(model, point, scale, free),
            Self::Resize {
                original,
                current,
                grip,
                grab,
                ..
            } => {
                let target = [point[0] + grab[0], point[1] + grab[1]];
                *current = grip.adjust(*original, target, shift);
            }
            Self::Move { current, .. } | Self::Marquee { current, .. } => *current = point,
            Self::Draw {
                current,
                kind,
                points,
                ..
            } => {
                *current = point;
                if *kind == Kind::Freedraw
                    && points
                        .last()
                        .is_none_or(|old| distance(*old, point) > spacing)
                {
                    if points.len() >= 8192 {
                        *points = points.iter().step_by(2).copied().collect();
                    }
                    points.push(point);
                }
            }
        }
    }
}
impl DrawingEditor {
    pub(super) fn interact(&mut self, ui: &mut egui::Ui, response: &egui::Response, rect: Rect) {
        let Some(model) = self.model.clone() else {
            return;
        };
        let pointer = ui.input(|input| {
            clip_ui::ui_ext::primary_release(input).or_else(|| input.pointer.interact_pos())
        });
        if self.gesture.is_none()
            && response.hovered()
            && ui.input(|input| input.pointer.primary_pressed())
            && let Some(pointer) = pointer
        {
            response.request_focus();
            self.begin(
                &model,
                self.camera.world(pointer, rect),
                ui.input(|input| input.modifiers.shift),
            );
            self.pencil.reset();
            self.snapping
                .begin(self.gesture.as_ref(), &model, &self.camera, rect);
        }
        if let Some(pointer) = pointer
            && let Some(gesture) = &mut self.gesture
        {
            let (alt, shift) = ui.input(|i| (i.modifiers.alt, i.modifiers.shift));
            let point =
                self.snapping
                    .align(self.camera.world(pointer, rect), self.camera.scale, alt);
            gesture.update(
                &model,
                point,
                self.camera.scale,
                self.free_arrow || alt,
                shift,
            );
            self.pencil
                .update(ui.ctx(), gesture, self.camera.scale, alt);
        }
        if ui.input(|input| input.pointer.primary_released())
            && let Some(gesture) = self.gesture.take()
        {
            let gesture = self.pencil.release(gesture);
            self.finish(&model, gesture);
            // A click elsewhere immediately before a double-click can make
            // egui report a triple. Keep any label draft already in progress.
            if response.double_clicked() || response.triple_clicked() && self.text_draft.is_none() {
                self.double_click(&model);
            }
        }
    }

    pub(super) fn keyboard(&mut self, ui: &mut egui::Ui, response: &egui::Response) {
        // Selection commands use the current model, not rendered geometry.
        // Pointer hits stay gated on fresh pixels, but a preview refresh must
        // not swallow Delete or prevent cancelling a captured gesture.
        // egui clears focus before UI dispatch on Escape. Admit that loss only
        // when no other widget took focus, then keep the canvas keyboard owner.
        let escaped_focus = response.lost_focus()
            && ui.memory(|memory| memory.focused().is_none())
            && ui.input(|input| input.key_pressed(egui::Key::Escape));
        if response.has_focus() || escaped_focus {
            // Ghost/retained pixels belong to accepted edits, not a cancellable
            // interaction. Text-selection IDs can also outlive a closed draft.
            let cancellable = self.gesture.is_some()
                || !self.selected.is_empty()
                || self.tool.is_some()
                || self.panning
                || self.text_draft.is_some();
            if cancellable
                && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                response.request_focus();
                self.gesture = None;
                self.ghost = None;
                self.retained_move = None;
                self.selected.clear();
                self.tool = None;
                self.panning = false;
                self.text_draft = None;
                self.text_selection = None;
            }
            self.layer_keys(ui, response);
            self.tool_keys(ui);
            let delete = ui.input_mut(|input| {
                input.consume_key(egui::Modifiers::NONE, egui::Key::Delete)
                    || input.consume_key(egui::Modifiers::NONE, egui::Key::Backspace)
            });
            if delete && !self.selected.is_empty() && !self.remove_bend() {
                self.gesture = None;
                self.ghost = None;
                self.queue(Change::Delete {
                    ids: self.selected.clone(),
                });
            }
        }
    }
    fn tool_keys(&mut self, ui: &mut egui::Ui) {
        if self.gesture.is_none()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::S))
        {
            self.snapping.disabled = !self.snapping.disabled;
        }
        for (key, tool, pan) in [
            (egui::Key::H, None, true),
            (egui::Key::V, None, false),
            (egui::Key::R, Some(Kind::Rectangle), false),
            (egui::Key::D, Some(Kind::Diamond), false),
            (egui::Key::O, Some(Kind::Ellipse), false),
            (egui::Key::A, Some(Kind::Arrow), false),
            (egui::Key::L, Some(Kind::Line), false),
            (egui::Key::P, Some(Kind::Freedraw), false),
            (egui::Key::T, Some(Kind::Text), false),
        ] {
            if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, key)) {
                self.choose_tool(tool, pan, ui.ctx());
            }
        }
    }
    fn begin(&mut self, model: &Scene, point: [f64; 2], shift: bool) {
        if let Some(d) = self.handle_drag(point) {
            self.gesture = Some(Gesture::Path(Box::new(d)));
            return;
        }
        if self.tool == Some(Kind::Arrow) {
            self.gesture = Some(Gesture::Path(Box::new(path::RouteDrag::new(point))));
            return;
        }
        if let Some(handle) = self.resize_handle(model, point) {
            self.gesture = Some(handle);
            return;
        }
        if self.tool == Some(Kind::Text) {
            self.new_text(point, None);
            self.gesture = None;
            return;
        }
        if let Some(kind) = &self.tool {
            self.gesture = Some(Gesture::Draw {
                start: point,
                current: point,
                kind: kind.clone(),
                points: vec![point],
            });
            return;
        }
        if let Some(item) = model
            .items
            .iter()
            .rev()
            .find(|item| hit(item, point, 6.0 / self.camera.scale))
        {
            self.pick(model, item, point, shift);
            if item.container.is_some()
                && !shift
                && let Some(d) = self.handle_drag(point)
            {
                self.gesture = Some(Gesture::Path(Box::new(d)));
            }
        } else {
            self.reset_selection();
            if !shift {
                self.selected.clear();
            }
            self.gesture = Some(Gesture::Marquee {
                start: point,
                current: point,
                add: shift,
            });
        }
    }
    fn finish(&mut self, model: &Scene, gesture: Gesture) {
        self.ghost = Some(gesture.clone());
        self.retained_move = None;
        match gesture {
            Gesture::Path(d) => {
                if d.changed && d.id.is_some() {
                    self.retained_move = self.model.as_ref().map(|model| super::RetainedMove {
                        gesture: Gesture::Path(d.clone()),
                        model: model.clone(),
                        lines: self.lines.clone(),
                    });
                }
                self.commit_path(*d);
            }
            Gesture::Resize {
                ref id,
                original,
                current,
                ..
            } => {
                if original != current {
                    self.retained_move = self.model.as_ref().map(|model| super::RetainedMove {
                        gesture: gesture.clone(),
                        model: model.clone(),
                        lines: self.lines.clone(),
                    });
                    self.queue(Change::Resize {
                        id: id.clone(),
                        bounds: current,
                    });
                }
            }
            Gesture::Move {
                start,
                current,
                ids,
            } => {
                if distance(start, current) * self.camera.scale >= 2.0 {
                    // Keep the old vector scene in place through source/model
                    // publication until the replacement scene arrives.
                    self.retained_move = self.model.as_ref().map(|model| super::RetainedMove {
                        gesture: Gesture::Move {
                            start,
                            current,
                            ids: ids.clone(),
                        },
                        model: model.clone(),
                        lines: self.lines.clone(),
                    });
                    self.queue(Change::Move {
                        ids,
                        by: [current[0] - start[0], current[1] - start[1]],
                    });
                }
            }
            Gesture::Marquee {
                start,
                current,
                add,
            } => {
                self.marquee(model, start, current, add);
                self.ghost = None;
            }
            Gesture::Draw {
                start,
                current,
                kind,
                mut points,
            } => {
                if distance(start, current) * self.camera.scale < 2.0 && kind != Kind::Freedraw {
                    self.ghost = None;
                    return;
                }
                let path = [Kind::Line, Kind::Arrow, Kind::Freedraw].contains(&kind);
                let bounds = Bounds {
                    x: if path {
                        start[0]
                    } else {
                        start[0].min(current[0])
                    },
                    y: if path {
                        start[1]
                    } else {
                        start[1].min(current[1])
                    },
                    width: (current[0] - start[0]).abs(),
                    height: (current[1] - start[1]).abs(),
                    angle: 0.0,
                };
                if kind != Kind::Freedraw {
                    points = vec![start, current];
                } else if points.last() != Some(&current) {
                    points.push(current);
                }
                if points.len() < 2 {
                    self.ghost = None;
                    return;
                }
                let id = uuid::Uuid::new_v4().to_string();
                self.selected = vec![id.clone()];
                if self.tool != Some(Kind::Freedraw) {
                    self.tool = None;
                }
                self.queue(Change::Create {
                    id,
                    kind,
                    bounds,
                    points: if path {
                        points
                            .into_iter()
                            .map(|p| [p[0] - start[0], p[1] - start[1]])
                            .collect()
                    } else {
                        Vec::new()
                    },
                    style: self.style.clone(),
                });
            }
        }
    }

    pub(super) fn paint_feedback(&self, painter: &egui::Painter, rect: Rect, palette: &AppPalette) {
        let accent = crate::hex_to_c32(&palette.harmonies.base);
        self.selection_feedback(painter, rect, accent);
        self.paint_resize_handles(painter, rect, accent);
        self.path_feedback(painter, rect, accent);
        match self
            .pencil
            .feedback(self.gesture.as_ref())
            .or(self.ghost.as_ref())
        {
            Some(Gesture::Marquee { start, current, .. }) => {
                let area = Rect::from_two_pos(
                    self.camera.screen(*start, rect),
                    self.camera.screen(*current, rect),
                );
                painter.rect_filled(area, 0.0, accent.gamma_multiply(0.12));
                painter.rect_stroke(
                    area,
                    0.0,
                    egui::Stroke::new(1.0_f32, accent),
                    egui::StrokeKind::Middle,
                );
            }
            Some(Gesture::Draw {
                start,
                current,
                kind,
                points,
            }) => {
                let a = self.camera.screen(*start, rect);
                let b = self.camera.screen(*current, rect);
                let stroke = egui::Stroke::new(
                    (self.style.width * self.camera.scale) as f32,
                    crate::hex_to_c32(&self.style.stroke),
                );
                match kind {
                    Kind::Freedraw => {
                        painter.add(egui::Shape::line(
                            points
                                .iter()
                                .map(|p| self.camera.screen(*p, rect))
                                .collect(),
                            stroke,
                        ));
                    }
                    Kind::Arrow => painter.arrow(a, b - a, stroke),
                    Kind::Line => {
                        painter.line_segment([a, b], stroke);
                    }
                    Kind::Ellipse => {
                        painter.add(egui::Shape::ellipse_stroke(
                            Rect::from_two_pos(a, b).center(),
                            (b - a).abs() / 2.0,
                            stroke,
                        ));
                    }
                    Kind::Diamond => {
                        let r = Rect::from_two_pos(a, b);
                        painter.add(egui::Shape::closed_line(
                            vec![
                                r.center_top(),
                                r.right_center(),
                                r.center_bottom(),
                                r.left_center(),
                            ],
                            stroke,
                        ));
                    }
                    _ => {
                        painter.rect_stroke(
                            Rect::from_two_pos(a, b),
                            2.0,
                            stroke,
                            egui::StrokeKind::Middle,
                        );
                    }
                }
            }
            _ => {}
        }
        if self.gesture.is_some() {
            self.snapping.paint(painter, &self.camera, rect, palette);
        }
    }
}
pub(super) fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
pub(super) fn segment_distance(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let d = [0, 1].map(|k| b[k] - a[k]);
    let length = d[0] * d[0] + d[1] * d[1];
    if length == 0. {
        return distance(a, p);
    }
    let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / length).clamp(0., 1.);
    distance(p, [0, 1].map(|k| a[k] + d[k] * t))
}

fn hit(item: &Item, point: [f64; 2], tolerance: f64) -> bool {
    let p = item.bounds.to_local(point);
    if [Kind::Line, Kind::Arrow, Kind::Freedraw].contains(&item.kind) {
        return item
            .points
            .windows(2)
            .any(|pair| segment_distance(p, pair[0], pair[1]) <= tolerance);
    }
    item.contains(point, tolerance)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ui_frame(
        ctx: &egui::Context,
        events: Vec<egui::Event>,
        mut paint: impl FnMut(&mut egui::Ui),
    ) {
        let _ = clip_ui::test_support::run_frame(
            ctx,
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0))),
                events,
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| egui::CentralPanel::default().show(ui, &mut paint));
            },
        );
    }

    #[test]
    fn idle_drawing_canvas_leaves_escape_for_its_host_after_cancelling_selection() {
        let ctx = egui::Context::default();
        let mut editor = DrawingEditor {
            selected: vec!["box".into()],
            ..Default::default()
        };
        ui_frame(&ctx, Vec::new(), |ui| {
            let (_, response) =
                ui.allocate_exact_size(egui::vec2(200.0, 200.0), egui::Sense::click());
            response.request_focus();
        });
        for expected_remaining in [false, true] {
            ui_frame(
                &ctx,
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                |ui| {
                    let (_, response) =
                        ui.allocate_exact_size(egui::vec2(200.0, 200.0), egui::Sense::click());
                    editor.keyboard(ui, &response);
                    assert_eq!(
                        ui.input(|input| input.key_pressed(egui::Key::Escape)),
                        expected_remaining
                    );
                },
            );
            assert!(editor.selected.is_empty());
        }
    }

    #[test]
    fn double_click_after_a_click_elsewhere_still_opens_the_arrow_caption() {
        let ctx = egui::Context::default();
        let source = include_str!("../../../../docs/examples/diagrams/drawing.excalidraw");
        let mut editor = DrawingEditor {
            model: Some(Arc::new(Scene::parse(source).unwrap())),
            ..Default::default()
        };
        editor.camera.zoom_to(1.);
        let mut canvas = Rect::NOTHING;
        let frame = |editor: &mut DrawingEditor, rect: &mut Rect, events| {
            ui_frame(&ctx, events, |ui| {
                let (paper, response) =
                    ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
                *rect = paper;
                editor.interact(ui, &response, paper);
            });
        };
        frame(&mut editor, &mut canvas, vec![]);
        let arrow = editor.camera.screen([240., 95.], canvas);
        for pos in [canvas.center() - egui::vec2(80., 40.), arrow, arrow] {
            for pressed in [true, false] {
                let click = egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                frame(
                    &mut editor,
                    &mut canvas,
                    vec![egui::Event::PointerMoved(pos), click],
                );
            }
        }
        assert_eq!(editor.selected, ["connection"]);
        assert!(editor.text_draft.is_some() && editor.text_focus);
    }

    #[test]
    fn drawing_keyboard_edits_current_selection_while_canonical_pixels_are_stale() {
        let ctx = egui::Context::default();
        let source = r#"{"type":"excalidraw","version":2,"elements":[{"id":"box","type":"rectangle","x":0,"y":0,"width":80,"height":60}]}"#;
        let mut editor = DrawingEditor {
            source: Some(Arc::from(source)),
            model: Some(Arc::new(Scene::parse(source).unwrap())),
            selected: vec!["box".into()],
            ..Default::default()
        };
        let mut preview = Preview::drawing_fixture(&ctx, "older drawing");
        let frame = |editor: &mut DrawingEditor, preview: &mut Preview, events| {
            ui_frame(&ctx, events, |ui| {
                editor.show(ui, source, preview, &AppPalette::default());
                assert!(
                    !preview
                        .native_frame(ui, Format::Excalidraw, source)
                        .unwrap()
                        .fresh
                );
            });
        };
        frame(&mut editor, &mut preview, Vec::new());
        ctx.memory_mut(|memory| memory.request_focus(editor.focus.unwrap()));
        editor.gesture = Some(Gesture::Move {
            start: [0.0; 2],
            current: [5.0; 2],
            ids: editor.selected.clone(),
        });
        for key in [egui::Key::Escape, egui::Key::Delete] {
            editor.selected = vec!["box".into()];
            frame(
                &mut editor,
                &mut preview,
                vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }],
            );
            assert!(editor.gesture.is_none());
        }
        assert!(
            editor.busy(),
            "Delete must reach the current model during rendering"
        );
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(Poll::Changed(updated)) = editor.poll(&ctx, source) {
                assert!(Scene::parse(&updated).unwrap().items.is_empty());
                assert!(editor.selected.is_empty());
                break;
            }
            assert!(Instant::now() < deadline, "{:?}", editor.edit_error);
            std::thread::sleep(Duration::from_millis(5));
        }
        preview.suspend();
    }

    #[test]
    fn drawing_curved_shape_selection_follows_rotated_geometry_instead_of_box_corners() {
        for kind in ["ellipse", "diamond"] {
            let source = serde_json::json!({
                "type": "excalidraw", "version": 2,
                "elements": [{"id": "shape", "type": kind, "x": 80, "y": -40,
                    "width": 120, "height": 60, "angle": std::f64::consts::FRAC_PI_2}]
            });
            let scene = Scene::parse(&source.to_string()).unwrap();
            let shape = &scene.items[0];
            for local in [[60.0, 30.0], [60.0, 0.0], [0.0, 30.0]] {
                assert!(
                    hit(shape, shape.bounds.to_world(local), 0.01),
                    "{kind} {local:?}"
                );
            }
            for local in [[2.0, 2.0], [118.0, 58.0], [62.0, -10.0]] {
                assert!(
                    !hit(shape, shape.bounds.to_world(local), 1.0),
                    "{kind} {local:?}"
                );
            }
            assert!(hit(shape, shape.bounds.to_world([60.0, -3.0]), 4.0));
        }
    }

    #[test]
    fn empty_drawing_fits_at_actual_size_without_overriding_explicit_zoom() {
        let mut editor = DrawingEditor::default();
        let paper = Rect::from_min_size(Pos2::ZERO, egui::vec2(830., 480.));
        let image = DrawingLayout {
            origin: [-10.; 2],
            size: [20.; 2],
        };
        editor.fit_drawing(image, paper, true);
        assert!(!editor.camera.fitted);
        let source = r#"{"type":"excalidraw","version":2,"elements":[]}"#;
        editor.model = Some(Arc::new(Scene::parse(source).unwrap()));
        editor.fit_drawing(image, paper, true);
        assert_eq!(
            editor
                .camera
                .world(paper.center() + egui::vec2(120., 50.), paper),
            [120., 50.]
        );
        editor.camera.scale = 2.;
        editor.fit_drawing(image, paper, true);
        assert_eq!(editor.camera.zoom_percent(), 200.);
        editor.camera.fitted = false;
        editor.fit_drawing(image, paper, true);
        assert_eq!(editor.camera.zoom_percent(), 100.);
    }

    #[test]
    fn drawing_camera_keeps_source_precision_and_round_trips_large_origins() {
        let mut camera = Camera::default();
        let rect = Rect::from_min_size(egui::pos2(20.0, 30.0), egui::vec2(900.0, 500.0));
        let layout = DrawingLayout {
            origin: [900_000_000.0, -500_000_000.0],
            size: [400.0, 200.0],
        };
        camera.fit(layout, rect);
        let point = [layout.origin[0] + 127.25, layout.origin[1] + 82.5];
        let restored = camera.world(camera.screen(point, rect), rect);
        assert!((restored[0] - point[0]).abs() < 0.001);
        assert!((restored[1] - point[1]).abs() < 0.001);
    }

    #[test]
    fn drawing_pointer_release_outside_the_canvas_commits_one_complete_stroke() {
        let ctx = egui::Context::default();
        let source = r#"{"type":"excalidraw","version":2,"elements":[]}"#;
        let model = Arc::new(Scene::parse(source).unwrap());
        let mut editor = DrawingEditor {
            source: Some(Arc::from(source)),
            model: Some(model),
            tool: Some(Kind::Arrow),
            ..Default::default()
        };
        let rect = Rect::from_min_size(egui::pos2(100.0, 100.0), egui::vec2(300.0, 250.0));
        editor.camera.fit(
            DrawingLayout {
                origin: [0.0; 2],
                size: [100.0; 2],
            },
            rect,
        );
        let frame = |editor: &mut DrawingEditor, events| {
            ui_frame(&ctx, events, |ui| {
                let response = ui.interact(
                    rect,
                    egui::Id::unique("drawing pointer fixture"),
                    egui::Sense::click_and_drag(),
                );
                editor.interact(ui, &response, rect);
            });
        };
        let a = egui::pos2(150.0, 150.0);
        let b = egui::pos2(510.0, 410.0);
        frame(&mut editor, Vec::new());
        frame(
            &mut editor,
            vec![
                egui::Event::PointerMoved(a),
                egui::Event::PointerButton {
                    pos: a,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        assert!(
            editor.gesture.is_some(),
            "pointer press starts the captured gesture"
        );
        frame(&mut editor, vec![egui::Event::PointerMoved(b)]);
        frame(
            &mut editor,
            vec![
                egui::Event::PointerButton {
                    pos: b,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                },
                egui::Event::PointerMoved(a),
            ],
        );
        assert!(editor.busy());
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(Poll::Changed(source)) = editor.poll(&ctx, source) {
                let updated = Scene::parse(&source).unwrap();
                assert_eq!(updated.items.len(), 1);
                assert_eq!(updated.items[0].kind, Kind::Arrow);
                assert!(updated.items[0].bounds.width > 100.0);
                assert!(updated.items[0].bounds.height > 80.0);
                break;
            }
            assert!(Instant::now() < deadline, "{:?}", editor.edit_error);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(editor.gesture.is_none());
    }
}
