use super::*;
use crate::text_editor::builder::packet::tests::DATAGRAM;
use clip_ui::test_support::{key, run_frame};
use egui::{Context, Event, Modifiers, PointerButton, RawInput};

fn sample() -> Packet {
    Packet::new(Document::read(DATAGRAM).unwrap())
}

fn map(low_left: bool, size: Vec2) -> Grid {
    let mut grid = None;
    let _ = run_frame(&Context::default(), RawInput::default(), |ctx| {
        ctx.root_ui(|ui| {
            let shape = Shape {
                columns: 32,
                lanes: 4,
                low_left,
                low_first: true,
                minimum: vec2(14., 72.),
            };
            grid = Some(Grid::allocate(ui, shape, size, &View::default()).0);
        })
    });
    grid.unwrap()
}

#[test]
fn every_bit_and_both_pieces_of_a_wrap_are_hittable_in_both_orders() {
    let editor = sample();
    for ascending in [true, false] {
        for size in [vec2(310., 250.), vec2(725., 454.)] {
            let grid = map(ascending, size);
            for bit in 0..128 {
                let cell = grid.fragment(bit / 32, bit..bit + 1).unwrap();
                assert_eq!(grid.at(cell.center()), Some(bit));
                let hit = grid
                    .hit(&editor.doc.fields, |f| &f.bits, cell.center(), false)
                    .unwrap();
                assert_eq!(hit, Hit::Move(editor.doc.field_at(bit).unwrap()));
            }
            let first = grid.fragment(1, 40..72).unwrap();
            let second = grid.fragment(2, 40..72).unwrap();
            assert!((first.width() - second.width() * 3.).abs() < 0.001);
            assert_eq!(first.left() < second.left(), !ascending);
            assert!(grid.fragment(0, 40..72).is_none());
            let at = pos2(grid.x(4), grid.band(0).center().y);
            assert_eq!(
                grid.hit(&editor.doc.fields, |f| &f.bits, at, false),
                Some(Hit::Resize(0))
            );
        }
    }
}

#[test]
fn visible_insertions_match_the_submitted_ranges_and_escape_restores_the_map() {
    let mut editor = sample();
    editor.select(6);
    for mode in [Mode::Split, Mode::After, Mode::Append] {
        editor.begin(mode);
        editor.form.width = 5;
        assert!(editor.owns_escape());
        let preview = editor.preview();
        let (text, index) = editor.doc.change(editor.index, editor.submit()).unwrap();
        let mut actual = Document::read(&text).unwrap();
        assert_eq!(actual.width, preview.width);
        assert_eq!(Some(actual.fields.remove(index).bits), preview.draft);
        assert!(actual.fields.iter().map(|f| &f.bits).eq(&preview.ranges));
        editor.cancel();
        assert_eq!(editor.preview().width, 128);
        assert!(!editor.owns_escape());
    }
    editor.form.width = 39;
    let edited = editor.preview();
    assert_eq!(edited.width, 135);
    assert_eq!(edited.ranges[6], 40..79);
    assert_eq!(edited.ranges[7], 79..87);
}

#[test]
fn the_field_table_looks_up_physical_bits_and_arrow_navigation_follows_direction() {
    let mut editor = sample();
    for query in ["ID", "device", "40", "67", "71"] {
        editor.query = query.into();
        assert_eq!(editor.matches(), [6]);
    }
    editor.select(5);
    editor.navigate(Key::ArrowRight, None);
    assert_eq!(editor.index, 6);
    editor.navigate(Key::ArrowDown, None);
    // Device ID begins at bit 40. Its next row at the same column starts
    // at bit 72, which belongs to Unit after the wrapped remainder.
    assert_eq!(editor.doc.fields[editor.index].label, "Unit");
    editor.doc.layout.reverse = true;
    editor.navigate(Key::ArrowRight, None);
    assert_eq!(editor.doc.fields[editor.index].label, "Device ID");
    editor.navigate(Key::ArrowDown, Some(&[2, 6, 10]));
    assert_eq!(editor.index, 10);
}

#[test]
fn the_pointer_releases_exactly_one_resize_and_focus_survives_navigation() {
    let mut editor = sample();
    let ctx = Context::default();
    let frame = |editor: &mut Packet, raw| {
        let mut result = None;
        let _ = run_frame(&ctx, raw, |ctx| {
            ctx.root_ui(|ui| {
                let shape = Shape {
                    columns: 32,
                    lanes: 4,
                    low_left: true,
                    low_first: true,
                    minimum: vec2(14., 72.),
                };
                let (grid, response) =
                    Grid::allocate(ui, shape, vec2(672., 456.), &View::default());
                let edit = editor.interact(ui, &grid, &response, &editor.preview());
                result = Some((edit, grid));
            })
        });
        result.unwrap()
    };
    let (_, grid) = frame(&mut editor, RawInput::default());
    let point = |n| pos2(grid.x(n), grid.band(0).center().y);
    let raw = |events| RawInput {
        events,
        ..Default::default()
    };
    let button = |n, pressed| Event::PointerButton {
        pos: point(n),
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let down = raw(vec![Event::PointerMoved(point(16)), button(16, true)]);
    assert!(frame(&mut editor, down).0.is_none());
    let moved = raw(vec![Event::PointerMoved(point(20))]);
    assert!(frame(&mut editor, moved).0.is_none());
    assert_eq!(editor.drag, Some(Drag::Resize(20)));
    assert_eq!(editor.doc.source, DATAGRAM);
    // An entire second click can arrive on this same canvas before the
    // next frame. It cannot replace the divider drag or change its endpoint.
    let up = raw(vec![
        button(20, false),
        Event::PointerMoved(point(30)),
        button(30, true),
        button(30, false),
    ]);
    assert!(matches!(frame(&mut editor, up).0, Some(Edit::Boundary(20))));
    assert!(
        frame(&mut editor, key(Key::ArrowRight, Modifiers::NONE))
            .0
            .is_none()
    );
    assert_eq!(editor.index, 4);
    assert!(
        frame(&mut editor, key(Key::ArrowRight, Modifiers::NONE))
            .0
            .is_none()
    );
    assert_eq!(editor.index, 5);

    editor.select(3);
    editor.begin(Mode::Split);
    let down = raw(vec![Event::PointerMoved(point(12)), button(12, true)]);
    frame(&mut editor, down);
    frame(&mut editor, raw(vec![Event::PointerMoved(point(10))]));
    // The next click in the inspector starts in the same batch as the
    // drop. Holding the new click cannot extend the original drag.
    let up = raw(vec![
        button(10, false),
        Event::PointerMoved(point(44)),
        button(44, true),
    ]);
    assert!(frame(&mut editor, up).0.is_none());
    assert_eq!(editor.drag, None);
    assert_eq!(editor.form.width, 6);
    assert!(editor.focus_name);
}
