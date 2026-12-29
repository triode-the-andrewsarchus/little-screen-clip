use super::*;
use clip_diagrams::diagram::{figure::Mark, render_fixture, retained};
const FLOW: &str = include_str!("../../../../../../docs/examples/diagrams/pipeline.pikchr");
const BATCH: &str = include_str!("../../../../../../docs/examples/diagrams/batch.pikchr");

fn rendered(s: &str) -> Box<Figure> {
    let mut picture = Figure::parse(s).unwrap();
    let output = render_fixture(Format::Pikchr, s, None).unwrap_or_else(|e| panic!("{e}\n{s}"));
    let drawing = retained::prepare_preview(&output.svg).unwrap();
    let geo = clip_ui::vectors::svg::Geometry::with_traces(
        &drawing.tree,
        engine::PREFIX,
        "clip-pikchr-object_",
    );
    for id in geo.groups.keys() {
        if let Some(Mark::Object {
            span, size, center, ..
        }) = Mark::read(id)
        {
            let item = picture
                .items
                .iter_mut()
                .find(|item| item.key == span)
                .unwrap();
            item.bounds = Some(Rect::from_center_size(center.into(), size.into()));
            if item.line() {
                assert!(geo.traces.contains_key(id));
            }
        }
    }
    assert!(picture.items.iter().all(|i| i.bounds.is_some()), "{s}");
    picture
}

#[test]
fn implicit_flow_pins_the_whole_chain_before_the_first_move() {
    let fig = rendered(FLOW);
    assert!(fig.flow);
    let next = fig.reorder(FLOW, 0, 2);
    assert_eq!(Figure::parse(&next).unwrap().reorder(&next, 2, 0), FLOW);
    let mut view = View::default();
    let moved = fig.relocate(FLOW, 2, vec2(1.25, 0.75), &mut view).unwrap();
    let checked = rendered(&moved);
    assert_eq!(checked.items[1].bounds.unwrap().center(), pos2(1.25, 0.75));
    assert_eq!(checked.items[3].path(), Some(("Step1", "Step2")));
    assert_eq!(checked.items[4].path(), Some(("Step2", "Step3")));
    assert_eq!(view.take_index(5), Some(1));
    assert!(checked.delete(&moved, 1).is_none());
    let deleted = fig.delete(FLOW, 2).unwrap();
    assert_eq!(rendered(&deleted).items.len(), 3);
}

#[test]
fn routing_an_extra_link_skips_the_middle_step_and_keeps_waypoints_editable() {
    let fig = rendered(FLOW);
    let linked = fig.connect(FLOW, 0, 4).unwrap();
    let links = rendered(&linked);
    let top = &links.items[5];
    let via = top.waypoints(&linked);
    assert_eq!(via.len(), 2);
    assert!(via[0].value().y > 0.5);
    let reversed = top.reverse(&linked).unwrap();
    assert!(reversed.contains("from Step3 to (2.5,0.65) then to (0,0.65) then to Step1 chop"));
    rendered(&reversed);
    let adjusted = top.waypoint(&linked, 1, vec2(2.2, 1.)).unwrap();
    assert_eq!(adjusted, linked.replace("(2.5,0.65)", "(2.2,1)"));
    let straight = top.straighten(&linked).unwrap();
    assert_eq!(
        rendered(&straight).items[5].path(),
        Some(("Step1", "Step3"))
    );
}

#[test]
fn shape_and_link_changes_touch_only_requested_operands() {
    let fig = rendered(BATCH);
    assert_eq!(fig.items.len(), 10);
    let queue = &fig.items[1];
    let next = queue.moved(BATCH, vec2(1.75, -0.125)).unwrap();
    assert_eq!(next, BATCH.replace("(1.6,0)", "(1.75,-0.125)"));
    rendered(&next);
    let fill = queue.recolor(BATCH, Kw::Fill, "#d0ebff").unwrap();
    assert_eq!(fill, BATCH.replace("0xb2f2bb", "0xd0ebff"));
    let link = &fig.items[5];
    let bent = link.via(BATCH, vec2(0.8, 1.)).unwrap();
    assert!(bent.contains("from Input to (0.8,1) then to Queue chop"));
    rendered(&bent);
    let last = &fig.items[9];
    assert_eq!(last.path(), Some(("Audit", "Queue")));
    let flipped = last.reverse(BATCH).unwrap();
    assert_eq!(
        rendered(&flipped).items[9].reverse(&flipped).unwrap(),
        BATCH
    );
    assert!(
        last.reverse(BATCH)
            .unwrap()
            .contains("from Queue.s to (1.6,-1.1) then to Audit.w")
    );
    assert_eq!(
        last.pattern(BATCH, "solid").unwrap(),
        BATCH.replace("dashed", "solid")
    );
}

#[test]
fn literal_edits_retain_units_bom_semicolons_comments_and_other_captions() {
    let s = "\u{feff}# étapes\r\nP: box \"A;B\" bold \"label\" at (2.54cm, -25.4mm) width 144pt height 48px fill Blue  // right\r\n";
    let fig = rendered(s);
    let item = &fig.items[0];
    assert_eq!(item.color(Kw::Fill).as_deref(), Some("#0000ff"));
    let moved = item.moved(s, vec2(2., -0.5)).unwrap();
    assert_eq!(moved, s.replace("2.54cm, -25.4mm", "5.08cm, -12.7mm"));
    let resized = item.resized(s, vec2(1., 0.75)).unwrap();
    assert_eq!(resized, s.replace("144pt height 48px", "72pt height 72px"));
    let renamed = item.rename(s, 1, "Révision \"B\"");
    assert_eq!(renamed, s.replace("label", r#"Révision \"B\""#));
    rendered(&renamed);
}

#[test]
fn references_expressions_and_indirect_colors_are_not_rewritten() {
    let s = "A: box; B: circle at A.e + (1,0) fill (color); C: box with .w at (2,0) width 2*3";
    let f = Figure::parse(s).unwrap();
    assert!(!f.flow);
    assert!(f.items[1].moved(s, Vec2::ZERO).is_none());
    assert!(f.items[1].recolor(s, Kw::Fill, "#d0ebff").is_none());
    assert!(f.items[2].moved(s, Vec2::ZERO).is_none());
    assert!(f.items[2].resized(s, Vec2::splat(3.)).is_none());
    assert!(f.delete(s, 0).is_none());
    assert!(Figure::parse("define test {box}\ntest").is_err());
}

#[test]
fn new_steps_and_unnamed_shapes_use_real_pikchr_syntax() {
    let mut fig = rendered(FLOW);
    for class in [
        Class::Circle,
        Class::Oval,
        Class::Ellipse,
        Class::Text,
        Class::Diamond,
        Class::File,
        Class::Cylinder,
    ] {
        fig.add.class = class;
        fig.add.label = "Run; step".to_owned();
        let next = fig.add_object(FLOW, None).unwrap();
        assert_eq!(rendered(&next).items[6].class, class);
    }
    let s = "Step1: box at (0,0); ellipse at (3,2) # pending";
    let f = rendered(s);
    let added = f.connect(s, 0, 1).unwrap();
    assert!(added.contains("Step2: ellipse at (3,2) # pending"));
    assert_eq!(rendered(&added).items[2].path(), Some(("Step1", "Step2")));
}
