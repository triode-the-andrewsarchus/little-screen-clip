use super::*;

#[test]
fn volume_grid_panels_fit_the_canvas() {
    let r = Rect::from_min_size(egui::Pos2::ZERO, vec2(400., 335.));
    let area = sections::cell(r, 3);
    assert_eq!(area.max, r.max);
    assert!(!sections::cell(r, 0).intersects(area));
}

#[test]
fn volume_clicks_link_sections_and_swapping_documents_retires_pending_frames() {
    let report = super::super::fixture("phantom.nii.gz");
    let super::super::Visual::Volume(Some(study)) = report.visual else {
        panic!()
    };
    let context = egui::Context::default();
    let mut state = State::default();
    let paint = |state: &mut State, study: &Arc<Study>, width, events| {
        context
            .run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 610.))),
                    events,
                    ..Default::default()
                },
                |ui| state.show(ui, study),
            )
            .drop_without_applying_deltas();
    };
    paint(&mut state, &study, 1000., vec![]);
    let before = state.view.as_ref().unwrap().point;
    let pos = pos2(395., 136.);
    for pressed in [true, false] {
        paint(
            &mut state,
            &study,
            1000.,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    let view = state.view.as_mut().unwrap();
    assert_ne!(before[0], view.point[0]);
    assert_ne!(before[1], view.point[1]);
    assert_eq!(before[2], view.point[2]);
    view.display.frame = 1;
    view.camera.maximum = true;
    crate::file_manager::tests::wait_for_preview(|| {
        paint(&mut state, &study, 440., vec![]);
        let view = state.view.as_ref().unwrap();
        view.slices.iter().enumerate().all(|(i, s)| {
            s.shown
                .as_ref()
                .is_some_and(|x| x.0 == (view.point[i], view.display))
        }) && view
            .projection
            .shown
            .as_ref()
            .is_some_and(|x| x.0.0 == view.camera && x.0.1.frame == 1)
    });
    state.view.as_mut().unwrap().camera.yaw += 0.2;
    paint(&mut state, &study, 900., vec![]);
    let report = super::super::fixture("phantom.dcm");
    let super::super::Visual::Volume(Some(single)) = report.visual else {
        panic!()
    };
    paint(&mut state, &single, 900., vec![]);
    let view = state.view.as_ref().unwrap();
    assert_eq!(view.display.frame, 0);
    assert!(view.projection.current.is_none());
    assert_eq!(
        view.slices.iter().filter(|f| f.current.is_some()).count(),
        1
    );
}
