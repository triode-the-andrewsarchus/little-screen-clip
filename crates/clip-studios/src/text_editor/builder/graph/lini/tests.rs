use super::super::super::tests::render;
use super::*;
use Format::Lini;
use clip_diagrams::diagram::figure::Mark;
use edit::Props;
const WORK: &str = include_str!("../../../../../../../docs/examples/diagrams/workbench.lini");

fn read(s: &str) -> Box<Editor> {
    parse(s).unwrap().scene.unwrap()
}

#[test]
fn native_groups_and_traces_identify_the_same_nodes_as_the_matrix() {
    let graph = parse(WORK).unwrap();
    assert_eq!(graph.nodes.len(), 4);
    assert_eq!(graph.links.len(), 2);
    assert_eq!(graph.links[0].from, 1);
    assert_eq!(graph.links[1].to, 3);
    let output = clip_diagrams::diagram::render_fixture(Lini, WORK, None).unwrap();
    let svg = clip_diagrams::diagram::retained::prepare_preview(&output.svg).unwrap();
    let geo = clip_ui::vectors::svg::Geometry::with_traces(
        &svg.tree,
        clip_diagrams::diagram::lini::PREFIX,
        "clip-lini-part_",
    );
    assert_eq!(geo.traces.len(), 2);
    clip_ui::vectors::svg::Scene::new(svg.tree, svg.images)
        .expect("label masks support native zoom");
    assert!(
        geo.groups
            .keys()
            .any(|id| matches!(Mark::read(id), Some(Mark::Plane { .. })))
    );
    let editor = graph.scene.unwrap();
    for item in &editor.scene.items {
        assert!(
            geo.groups
                .keys()
                .any(|id| Mark::read(id) == Some(Mark::Statement(item.mark.clone()))),
            "{:?}",
            item.mark
        );
    }
}

#[test]
fn creating_nodes_within_groups_and_joining_outside_does_not_add_strays() {
    let s = WORK.replace('\n', "\r\n");
    let mut view = View::default();
    let mut editor = read(&s);
    editor.name = "Retry \"later\"".into();
    let added = editor
        .add(&s, &mut view, Some(&editor.scene.items[0]))
        .unwrap();
    assert!(added.contains("    |box#step1| \"Retry \\\"later\\\"\"\r\n]"));
    let mut next = read(&added);
    next.restore(&added, &mut view);
    assert_eq!(next.selected, Some(3));
    let joined = next.connect(&added, &mut view, 3, 4).unwrap();
    assert_eq!(joined, format!("{added}client.step1 -> cache\r\n"));
    let graph = parse(&joined).unwrap();
    assert_eq!(graph.nodes.len(), 5);
    assert_eq!(graph.links.len(), 3);
    render(Lini, &joined);
}

#[test]
fn local_patches_leave_classes_nested_rules_and_computed_values_alone() {
    let old = "{ .hot { fill: #fd0 } }\n|box#a| .hot { translate: -6 20; gap: 3 } // kept\n|box#b| .hot\n";
    let editor = read(old);
    let a = &editor.scene.items[0];
    let props = Props::item(old, a);
    assert_eq!(props.offset(), Some(vec2(-6., 20.)));
    let next = props.translate(vec2(-12., 8.)).unwrap();
    assert_eq!(next, old.replace("-6 20", "-12 8"));
    let styled = props.set(&[("height", "60"), ("width", "90")]).unwrap();
    assert_eq!(
        styled,
        old.replace("{ translate", "{ height: 60; width: 90; translate")
    );
    let caption = edit::rename(old, a, "Read & check");
    assert!(caption.contains("|box#a| \"Read & check\" .hot"));
    let b = &editor.scene.items[1];
    let beside = Props::item(old, b).translate(vec2(11., 21.)).unwrap();
    assert!(beside.ends_with("|box#b| .hot { translate: 11 21 }\n"));
    for draft in [next, styled, caption, beside] {
        render(Lini, &draft);
    }
    let expression = old.replace("-6 20", "--x 12");
    assert!(
        Props::item(&expression, &read(&expression).scene.items[0])
            .translate(Vec2::ZERO)
            .is_none()
    );
}

#[test]
fn groups_travel_as_one_and_an_implicit_node_can_gain_a_declaration() {
    let mut view = View::default();
    let editor = read(WORK);
    assert!(editor.swap_nodes(WORK, &mut view, 1, 3).is_none());
    let swapped = editor.swap_nodes(WORK, &mut view, 0, 3).unwrap();
    assert!(swapped.find("Index").unwrap() < swapped.find("Workbench").unwrap());
    assert!(swapped.contains("client.a -> client.b \"Open\""));
    render(Lini, &swapped);
    let s = "|group#g| [ a -> b ]\n";
    let editor = read(s);
    let draft = editor
        .declare(s, &editor.scene.items[1], &mut view)
        .unwrap();
    render(Lini, &draft);
    let mut next = read(&draft);
    next.restore(&draft, &mut view);
    let n = &next.scene.items[next.selected.unwrap()];
    assert_eq!(n.address(), Some("g.a"));
    assert!(!n.implicit());
    assert_eq!(next.nodes.len(), 3);
}

#[test]
fn switching_layout_replaces_mutually_exclusive_keys_in_place() {
    let s = "{ direction: row; gap: 22; .row { direction: column } }\n|box#x| \"First\"\n|box#y| \"Second\"\n";
    let scene = Scene::read(s).unwrap();
    let props = Props {
        s,
        style: &scene.sheet,
        root: true,
    };
    let grid = props
        .set(&[("layout", "grid"), ("columns", "repeat(2)")])
        .unwrap();
    assert_eq!(
        grid,
        s.replacen("direction: row", "layout: grid; columns: repeat(2)", 1)
    );
    render(Lini, &grid);
    let scene = Scene::read(&grid).unwrap();
    let props = Props {
        s: &grid,
        style: &scene.sheet,
        root: true,
    };
    let flow = props
        .set(&[("layout", "flow"), ("direction", "column")])
        .unwrap();
    assert_eq!(
        flow,
        s.replacen("direction: row", "layout: flow; direction: column", 1)
    );
    render(Lini, &flow);
}

#[test]
fn fan_out_uses_a_separate_matrix_entry_per_rendered_route() {
    let s = "a -> b & c \"Relates to\"\nb -> c\n";
    let editor = read(s);
    assert_eq!(editor.links, vec![(1, 0), (1, 1), (4, 0)]);
    assert!(!editor.can_remove(s, &editor.scene.items[1]));
    assert!(editor.can_remove(s, &editor.scene.items[4]));
}
