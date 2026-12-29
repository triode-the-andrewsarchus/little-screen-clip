use super::super::super::tests::render;
use super::*;
use Format::Tikz;
use options::{Setting, Shape};
const NATIVE: &str = include_str!("../../../../../../../docs/examples/diagrams/native-tikz.tikz");

fn read(s: &str) -> Box<Picture> {
    parse(s).unwrap().picture.unwrap()
}

#[test]
fn anchor_and_equation_ranges_match_the_worker_through_a_scope() {
    let graph = parse(NATIVE).unwrap();
    assert_eq!(graph.nodes.len(), 3);
    assert_eq!(graph.links.len(), 3);
    let pic = graph.picture.unwrap();
    assert_eq!(pic.items.len(), 7);
    let eq = &pic.items[5];
    assert_eq!(eq.kind, Command::Connect);
    assert_eq!(&NATIVE[eq.refs[0].span.clone()], "preview.south");
    assert_eq!(
        eq.label.as_ref().map(|r| &NATIVE[r.clone()]),
        Some("$x^2+y^2=r^2$")
    );
    assert_eq!(eq.options.bend(NATIVE), 28.);
    assert_eq!(pic.items[6].points.len(), 4);
    assert_eq!(pic.items[6].mapping.unwrap().offset, vec2(2., -3.4));
    assert_eq!(pic.items[1].options.shape(NATIVE), Shape::Round);
    let output = clip_diagrams::diagram::render_fixture(Tikz, NATIVE, None).unwrap();
    let svg = clip_diagrams::diagram::retained::prepare_preview(&output.svg).unwrap();
    let geometry = clip_ui::vectors::svg::Geometry::with_traces(
        &svg.tree,
        clip_diagrams::diagram::tikz::PREFIX,
        "graph-0-clip-tikz-part_",
    );
    let mut found = vec![];
    for id in geometry.groups.keys() {
        if let Some(clip_diagrams::diagram::tikz::Mark::Statement(r)) =
            clip_diagrams::diagram::tikz::Mark::read(id)
        {
            found.push(r);
        }
    }
    for item in &pic.items {
        assert!(
            found.contains(&item.range),
            "{:?} not in {found:?}",
            item.range
        );
    }
}

#[test]
fn changing_one_control_point_leaves_the_translated_scope_and_equation_intact() {
    let pic = read(NATIVE);
    let curve = &pic.items[6];
    let next = curve.shifted(NATIVE, vec2(0., 0.5), Some(1)).unwrap();
    assert_eq!(next, NATIVE.replace("controls (1,1)", "controls (1,1.5)"));
    let eq = &pic.items[5];
    assert_eq!(
        eq.bend(NATIVE, -40.).unwrap(),
        NATIVE.replace("bend left=28", "bend right=40")
    );
    let math = eq.caption(NATIVE, "$x^{3}+y^2=r^2$").unwrap();
    assert!(eq.caption(NATIVE, "$x^2").is_none());
    assert!(eq.caption(NATIVE, "} ;").is_none());
    assert!(eq.removable(NATIVE).is_some());
    assert!(pic.items[0].removable(NATIVE).is_none());
    render(Tikz, &next);
    render(Tikz, &math);
}

#[test]
fn comments_macro_bodies_units_and_the_second_command_on_one_line_are_preserved() {
    let s = "\\def\\example{\\node (skip){hidden};}\r\n\\begin{tikzpicture}[scale=2]\r\n% \\node (n) {hidden};\r\n  \\node[draw] (n) at (-12mm, 3.5cm) {Résumé}; \\node (b) at (2,0) {B};\r\n\\draw (n) to[bend left=20] (b);\r\n\\end{tikzpicture}";
    let graph = parse(s).unwrap();
    let moved = graph.move_node(s, 0, vec2(68., 68.)).unwrap();
    assert_eq!(moved, s.replace("-12mm, 3.5cm", "-7mm, 3cm"));
    let pic = graph.picture.unwrap();
    assert_eq!(pic.items.len(), 3);
    let node = &pic.items[0];
    assert_eq!(node.mapping.unwrap().scale, Vec2::splat(2.));
    let draft = node.shifted(s, vec2(0.7, -0.5), None).unwrap();
    assert_eq!(draft, s.replace("-12mm, 3.5cm", "-5mm, 3cm"));
    let link = &pic.items[2];
    let bend = link.bend(s, 36.).unwrap();
    assert_eq!(bend, s.replace("bend left=20", "bend left=36"));
    let label = link.caption(s, "Review").unwrap();
    assert!(label.contains("to[bend left=20] node[above] {Review} (b)"));
    render(Tikz, &draft);
    render(Tikz, &label);
}

#[test]
fn local_options_keep_other_keys_and_nested_color_components() {
    let pic = read(NATIVE);
    let first = &pic.items[0];
    let fill = first
        .options
        .paint(NATIVE, Setting::Fill, "#d0ebff")
        .unwrap();
    assert_eq!(
        fill,
        NATIVE.replacen(
            "fill=stageblue!10",
            "fill={rgb,255:red,208;green,235;blue,255}",
            1
        )
    );
    let parsed = read(&fill);
    let again = parsed.items[0]
        .options
        .paint(&fill, Setting::Fill, "#b2f2bb")
        .unwrap();
    assert_eq!(
        again,
        fill.replace("208;green,235;blue,255", "178;green,242;blue,187")
    );
    let edge = &pic.items[3];
    let curved = edge.bend(NATIVE, -24.).unwrap();
    assert_eq!(
        curved,
        NATIVE.replace(
            r"\draw[->,stageblue] (source) --",
            r"\draw[->,stageblue,bend right=24] (source) to"
        )
    );
    render(Tikz, &again);
    render(Tikz, &curved);
}

#[test]
fn each_drawing_tool_uses_the_current_insertion_point() {
    let mut pic = read(NATIVE);
    let mut view = View::default();
    pic.name = "Review".into();
    for tool in [
        Tool::Node,
        Tool::Line,
        Tool::Circle,
        Tool::Ellipse,
        Tool::Rectangle,
        Tool::Curve,
    ] {
        pic.input.tool = tool;
        let draft = pic
            .place(NATIVE, &mut view, vec2(-4., 1.), vec2(-2., 2.))
            .unwrap();
        let edited = read(&draft);
        assert_eq!(edited.items.len(), 8, "{draft}");
        assert_eq!(view.take_index(8), Some(7));
        assert_eq!(
            replace(
                &draft,
                drawing::entry_line(&draft, edited.items[7].range.clone()).unwrap(),
                ""
            ),
            NATIVE
        );
        render(Tikz, &draft);
    }
    let link = pic.connect(NATIVE, &mut view, 0, 2, 0.).unwrap();
    assert!(link.contains(r"(source) -- node[above] {Review} (preview)"));
    render(Tikz, &link);
}

#[test]
fn a_reconnected_path_keeps_the_other_anchor_arrow_options_and_math() {
    let pic = read(NATIVE);
    let moved = pic.attach(NATIVE, 5, 1, 1, None).unwrap();
    assert_eq!(moved, NATIVE.replace("(source.south)", "(layout.south)"));
    let explicit = pic.attach(NATIVE, 5, 1, 1, Some("south west")).unwrap();
    assert_eq!(
        explicit,
        NATIVE.replace("(source.south)", "(layout.south west)")
    );
    assert_eq!(read(&explicit).items[5].text(&explicit), "$x^2+y^2=r^2$");
    render(Tikz, &explicit);
    let auto = pic.attach(NATIVE, 5, 0, 2, Some("")).unwrap();
    assert_eq!(auto, NATIVE.replace("(preview.south)", "(preview)"));
    render(Tikz, &auto);
}

#[test]
fn the_reference_patch_does_not_capture_padding_or_a_different_declaration() {
    let source = NATIVE.replace("(source.south)", "(  source.south  )");
    let pic = read(&source);
    let edited = pic.attach(&source, 5, 1, 1, None).unwrap();
    assert_eq!(edited, source.replace("source.south", "layout.south"));
    assert!(pic.attach(&source, 5, 1, 2, None).is_none());
    assert!(pic.attach(&source, 5, 1, 6, None).is_none());
    assert!(pic.attach(&source, 5, 1, 0, Some("unknown")).is_none());
    assert!(pic.attach(&source, 6, 1, 1, None).is_none());
    assert!(pic.attach(&source, 5, 1, 0, Some("south")).is_none());
}

#[test]
fn computed_coordinates_and_unknown_nodes_have_no_direct_end_handles() {
    let source = NATIVE.replace("(source.south)", "(missing.south)");
    let pic = read(&source);
    assert!(pic.attach(&source, 5, 1, 1, None).is_none());
    let source = NATIVE.replace(
        "(source) -- (layout)",
        "(source) -- ($(0,1)+(2,0)$) -- (layout)",
    );
    let pic = read(&source);
    assert!(pic.attach(&source, 3, 0, 2, None).is_none());
}

#[test]
fn editing_one_circle_or_ellipse_radius_keeps_the_unit_and_the_other_axis() {
    let s = include_str!("../../../../../../../docs/examples/diagrams/gauges.tikz");
    let picture = read(s);
    for (i, axis, original, next) in [
        (0, 0, "8mm", "10mm"),
        (1, 0, "12mm", "10mm"),
        (1, 1, "6mm", "10mm"),
        (2, 0, "7mm", "10mm"),
    ] {
        let item = &picture.items[i];
        assert!(item.has_radial_handles());
        let source = patches(s, vec![item.radii[axis].change(1.).unwrap()]);
        assert_eq!(source, s.replacen(original, next, 1));
        assert_eq!(read(&source).items[i].radii[axis].value, 1.);
        render(Tikz, &source);
    }
    assert_eq!(picture.items[1].kind, Command::Ellipse);
}

#[test]
fn radius_handles_use_the_local_axes_and_ignore_macros_and_repeated_keys() {
    let s = r"\begin{tikzpicture}
        \begin{scope}[shift={(1,2)}, xscale=1.5]
            \draw (0,0) ellipse (1cm and 5mm);
            \draw (1,2) ellipse[y radius = 0.35cm, x radius=2cm];
        \end{scope}
        \draw (0,0) circle (\unknown);
        \draw (0,0) circle[radius=0.3,radius=0.6];
        \draw (0,0) ellipse[x radius=3mm,y radius=\h];
        \draw (0,0) circle (2mm) circle (3mm);
        \draw (0,0) circle (4mm) (1,0) circle (3mm);
        \draw[rotate=45] (0,0) ellipse (2mm and 1mm);
    \end{tikzpicture}";
    let pic = read(s);
    assert_eq!(pic.items.len(), 8);
    assert_eq!(pic.items[0].radii[1].value, 0.5);
    assert_eq!(pic.items[1].radii[1].value, 0.35);
    assert_eq!(pic.items[1].radii[0].value, 2.);
    assert!(pic.items[2..].iter().all(|item| !item.has_radial_handles()));
}
