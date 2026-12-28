use super::super::tests::COMPARISON;
use super::*;
use egui::{Context, Event, Modifiers, RawInput};

fn fixture() -> Radar {
    Radar::new(Document::read(COMPARISON).unwrap())
}

#[test]
fn the_first_spoke_is_vertical_and_the_grid_scales_at_every_breakpoint() {
    let chart = fixture();
    for size in [
        vec2(310., 200.),
        vec2(535., 323.),
        vec2(720., 480.),
        vec2(1000., 700.),
    ] {
        let bounds = Rect::from_min_size(pos2(16., 27.), size);
        let dial = Dial::fit(bounds, 6, 0);
        assert_eq!(dial.at(0, 0.), bounds.center());
        assert!(dial.at(0, 1.).y < dial.center.y);
        assert!(dial.at(1, 1.).x > dial.center.x);
        for (axis, &label) in dial.labels.iter().enumerate() {
            assert!(
                label.is_positive() && bounds.contains_rect(label),
                "{size:?}: {axis}: {label:?}"
            );
            assert!(dial.labels[..axis].iter().all(|l| !l.intersects(label)));
            assert_eq!(dial.hit(&chart, label.center()), Some(Hit::Axis(axis)));
            assert_eq!(dial.drop_axis(label.center()), Some(axis));
        }
        let point = Point { series: 1, axis: 4 };
        assert_eq!(dial.hit(&chart, dial.at(4, 0.9)), Some(Hit::Score(point)));
    }
}

#[test]
fn choosing_a_series_disambiguates_scores_at_the_same_position() {
    let mut chart =
        Radar::new(Document::read("radar-beta\naxis A,B,C\ncurve a{0,1,1}, b{0,1,2}").unwrap());
    chart.select(Point { series: 1, axis: 1 });
    let dial = Dial::fit(Rect::from_min_size(Pos2::ZERO, vec2(700., 500.)), 3, 0);
    assert_eq!(
        dial.hit(&chart, dial.at(1, 0.5)),
        Some(Hit::Score(chart.selected))
    );
    assert_eq!(
        dial.hit(&chart, dial.center),
        Some(Hit::Score(Point { series: 1, axis: 0 }))
    );
}

fn interact(ctx: &Context, chart: &mut Radar, mut input: RawInput) -> (Dial, Option<Edit>) {
    let mut view = View::default();
    view.docked = true;
    let mut frame = None;
    input.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(780., 600.)));
    ctx.run_ui(input, |ui| {
        let change = chart.dial(ui, &view, &AppPalette::default());
        let dial = Dial::fit(ui.min_rect(), 6, chart.selected.axis);
        frame = Some((dial, change));
    })
    .textures_delta
    .clear();
    frame.unwrap()
}

fn pointer(at: Pos2, down: Option<bool>) -> RawInput {
    let mut input = RawInput::default();
    input.events.push(Event::PointerMoved(at));
    if let Some(pressed) = down {
        input.events.push(Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    input
}

#[test]
fn perpendicular_motion_does_not_affect_scores_and_escape_discards_preview() {
    let mut chart = fixture();
    let ctx = Context::default();
    let (dial, _) = interact(&ctx, &mut chart, RawInput::default());
    let start = dial.at(0, 0.7);
    let outward = dial.at(0, 0.8) + vec2(30., 0.);
    for cancel in [true, false] {
        interact(&ctx, &mut chart, pointer(start, Some(true)));
        let (_, change) = interact(&ctx, &mut chart, pointer(outward, None));
        assert!(change.is_none());
        assert_eq!(chart.visible_score(chart.selected), 8.);
        assert_eq!(chart.doc.score(chart.selected), 7.);
        if cancel {
            chart.cancel();
        }
        let (_, change) = interact(&ctx, &mut chart, pointer(outward, Some(false)));
        if cancel {
            assert!(change.is_none());
        } else {
            assert!(matches!(change, Some(Edit::Score(8.))));
        }
    }
}

#[test]
fn label_drags_propose_one_exchange_and_keys_visit_both_dimensions() {
    let ctx = Context::default();
    let mut chart = fixture();
    let (dial, _) = interact(&ctx, &mut chart, RawInput::default());
    let source = dial.labels[1].center();
    let target = dial.labels[2].center();
    interact(&ctx, &mut chart, pointer(source, Some(true)));
    interact(&ctx, &mut chart, pointer(target, None));
    assert!(matches!(chart.drag, Some(Drag::Axis { over: Some(2), .. })));
    let (_, edit) = interact(&ctx, &mut chart, pointer(target, Some(false)));
    assert!(matches!(edit, Some(Edit::Swap(2))));
    let mut tap = |key| {
        interact(
            &ctx,
            &mut chart,
            clip_ui::test_support::key(key, Modifiers::NONE),
        )
        .1
    };
    tap(Key::ArrowDown);
    tap(Key::ArrowLeft);
    let edit = tap(Key::Minus);
    assert_eq!(chart.selected, Point { series: 1, axis: 0 });
    assert!(matches!(edit, Some(Edit::Score(8.9))));
}

#[test]
fn colored_scores_are_targets_for_individual_series() {
    let chart = fixture();
    let dial = Dial::fit(Rect::from_min_size(Pos2::ZERO, vec2(720., 430.)), 6, 0);
    let scores = chart.readouts(2, dial.labels[2]).collect::<Vec<_>>();
    assert_eq!(scores.len(), 2);
    for (series, (point, region)) in scores.into_iter().enumerate() {
        assert_eq!(point, Point { series, axis: 2 });
        assert_eq!(dial.hit(&chart, region.center()), Some(Hit::Score(point)));
    }
}

#[test]
fn unchanged_projection_preserves_exact_scores_and_key_steps_can_cross_the_top() {
    let mut chart = fixture();
    assert_eq!(chart.doc.dragged_score(5.539, 0., false), 5.539);
    assert_eq!(chart.doc.dragged_score(18., 0., true), 18.);
    assert_eq!(chart.doc.dragged_score(5.5, 0.015, true), 5.65);
    assert_eq!(chart.doc.dragged_score(5.5, 2., false), 10.);
    assert_eq!(chart.doc.dragged_score(5.5, -2., false), 0.);
    chart.doc.data.curves[0].entries[0] = 18.;
    let ctx = Context::default();
    let (dial, _) = interact(&ctx, &mut chart, RawInput::default());
    let start = dial.at(0, 1.);
    interact(&ctx, &mut chart, pointer(start, Some(true)));
    interact(&ctx, &mut chart, pointer(start, Some(false)));
    let (_, edit) = interact(
        &ctx,
        &mut chart,
        clip_ui::test_support::key(Key::Plus, Modifiers::NONE),
    );
    assert!(matches!(edit, Some(Edit::Score(18.1))));
}

#[test]
fn table_navigation_follows_rows_and_columns_in_both_directions() {
    let mut chart = fixture();
    let ctx = Context::default();
    let mut view = View::default();
    view.docked = true;
    view.matrix = true;
    chart.fields.focus_cell = true;
    let mut frame = |key: Option<Key>| {
        let mut input = key
            .map(|k| clip_ui::test_support::key(k, Modifiers::NONE))
            .unwrap_or_default();
        input.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(350., 210.)));
        let mut edit = None;
        ctx.run_ui(input, |ui| {
            edit = chart.table(ui, &view, &AppPalette::default());
        })
        .textures_delta
        .clear();
        (chart.selected, edit)
    };
    frame(None);
    frame(None);
    assert_eq!(frame(Some(Key::ArrowRight)).0, Point { series: 1, axis: 0 });
    assert_eq!(frame(Some(Key::ArrowDown)).0, Point { series: 1, axis: 1 });
    assert_eq!(frame(Some(Key::ArrowLeft)).0, Point { series: 0, axis: 1 });
    frame(None);
    assert_eq!(frame(Some(Key::ArrowUp)).0, Point { series: 0, axis: 0 });
    frame(None);
    assert!(matches!(frame(Some(Key::Minus)).1, Some(Edit::Score(6.9))));
}
