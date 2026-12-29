use super::super::tests::STORAGE;
use super::*;
use clip_ui::test_support::{key, run_frame};
use egui::{Context, Event, Modifiers, RawInput};
use weights::UNIT;

fn sample() -> Treemap {
    Treemap::new(Document::read(STORAGE).unwrap())
}

#[test]
fn weighted_regions_are_ordered_bounded_and_distinct_at_each_size() {
    let editor = sample();
    for size in [vec2(790., 465.), vec2(486., 252.), vec2(230., 410.)] {
        let rect = Rect::from_min_size(pos2(41., 31.), size);
        let layout = Layout::pack(&editor, rect);
        for (index, tile) in layout.tiles.iter().enumerate() {
            let node = &editor.doc.nodes[tile.id];
            assert!(rect.contains_rect(tile.rect));
            if !tile.expanded {
                assert_eq!(layout.at(tile.rect.center()), Some(tile.id));
            }
            for other in &layout.tiles[..index] {
                if editor.doc.nodes[other.id].parent == node.parent {
                    assert!(!tile.rect.intersects(other.rect));
                }
            }
        }
        let media = layout.tiles.iter().find(|t| t.id == 1).unwrap();
        let fraction = media.rect.expand(3.).area() / rect.shrink(1.).area();
        assert!((fraction - 0.6).abs() < 0.001);
        assert_eq!(layout.hit(layout.cuts[0].line.center()), Some(Hit::Cut(0)));
    }
}

#[test]
fn held_dividers_stay_on_the_same_branches_without_changing_the_source() {
    let mut editor = sample();
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(780., 510.));
    let layout = Layout::pack(&editor, rect);
    let cut = &layout.cuts[0];
    assert_eq!(cut.initial, 60 * UNIT);
    assert_eq!(cut.target(vec2(0., 500.), false), cut.initial);
    let amount = cut.target(vec2(-78., 30.), false);
    assert_eq!(amount, 50 * UNIT);
    let values = cut.preview(&editor.doc, amount);
    assert_eq!(values[1], 50 * UNIT);
    assert_eq!(values[5] + values[10], 50 * UNIT);
    assert_eq!(values[0], 100 * UNIT);
    editor.drag = Some(Drag::Resize {
        start: cut.line.center(),
        cut: cut.clone(),
        amount,
        values,
    });
    let preview = Layout::pack(&editor, rect);
    assert!(preview.cuts[0].same_boundary(cut));
    assert!((preview.cuts[0].line.center().x - rect.center().x).abs() < 0.01);
    editor.cancel();
    assert_eq!(editor.weights()[1], 60 * UNIT);
    assert_eq!(editor.doc.source, STORAGE);
}

#[test]
fn zero_area_items_stay_reachable_and_drilling_changes_the_denominator() {
    let mut tree =
        Treemap::new(Document::read(&STORAGE.replace("\"Code\": 6", "\"Code\": 0")).unwrap());
    tree.open(7);
    let r = Rect::from_min_size(Pos2::ZERO, vec2(590., 450.));
    assert_eq!(
        tree.cursor,
        Cursor {
            root: 7,
            selected: 8
        }
    );
    assert_eq!(share(tree.weights()[8], tree.weights()[7]), "100%");
    assert_eq!(Layout::pack(&tree, r).tiles.len(), 1);
    let rows = Layout::list(&tree, r);
    assert_eq!(rows.at(rows.tiles[1].rect.center()), Some(9));
    tree.navigate(Key::ArrowDown);
    assert_eq!(tree.cursor.selected, 9);
    tree.up();
    assert_eq!(
        tree.cursor,
        Cursor {
            root: 5,
            selected: 7
        }
    );
    tree.enter();
    assert_eq!(tree.cursor.root, 7);
}

#[test]
fn pointer_release_alone_commits_exactly_one_change_and_arrow_keys_keep_focus() {
    let ctx = Context::default();
    let mut editor = sample();
    let area = Rect::from_min_size(Pos2::ZERO, vec2(770., 460.));
    let layout = Layout::pack(&editor, area);
    let start = layout.cuts[0].line.center();
    let end = start - vec2(77., 0.);
    let mut frame = |mut raw: RawInput| {
        raw.screen_rect = Some(area);
        let mut change = None;
        let _ = run_frame(&ctx, raw, |ctx| {
            ctx.root_ui(|ui| {
                let response = ui.allocate_rect(area, Sense::click_and_drag());
                let layout = Layout::pack(&editor, area);
                change = editor.interact(ui, &AppPalette::default(), response, layout, false);
            })
        });
        (change, editor.cursor.selected)
    };
    let input = |pos, pressed| {
        let mut raw = RawInput::default();
        raw.events.push(Event::PointerMoved(pos));
        if let Some(pressed) = pressed {
            raw.events.push(Event::PointerButton {
                pos,
                button: Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        raw
    };
    frame(RawInput::default());
    assert!(frame(input(start, Some(true))).0.is_none());
    assert!(frame(input(end, None)).0.is_none());
    let Some(Edit::Resize(values)) = frame(input(end, Some(false))).0 else {
        panic!("no resize")
    };
    assert_eq!(values[1], 50 * UNIT);
    assert_eq!(frame(key(Key::ArrowDown, Modifiers::NONE)).1, 3);
    assert_eq!(frame(key(Key::ArrowLeft, Modifiers::NONE)).1, 1);
    assert_eq!(frame(key(Key::Enter, Modifiers::NONE)).1, 2);
    assert_eq!(frame(key(Key::Backspace, Modifiers::NONE)).1, 1);
}
