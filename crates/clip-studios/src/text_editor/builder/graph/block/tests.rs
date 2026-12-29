use super::super::super::tests::render;
use super::*;
use Format::{Actdiag, Blockdiag};
const REVIEW: &str = include_str!("../../../../../../../docs/examples/diagrams/review.actdiag");
const PIPE: &str = include_str!("../../../../../../../docs/examples/diagrams/pipeline.blockdiag");

#[test]
fn moving_a_separate_membership_leaves_the_label_and_style_in_place() {
    let s = REVIEW.replace('\n', "\r\n");
    let mut g = parse(Actdiag, &s).unwrap();
    assert_eq!(g.nodes.len(), 3);
    assert_eq!(g.links.len(), 2);
    let m = g.regions.as_ref().unwrap();
    assert_eq!(m.areas[0].title, "Author");
    assert_eq!(m.areas[1].title, "Editor");
    let moved = g.assign(&s, 1, Some(0)).unwrap();
    assert_eq!(
        moved,
        s.replace("    review;\r\n", "")
            .replace("    publish;", "    publish;\r\n    review;")
    );
    let g = parse(Actdiag, &moved).unwrap();
    let m = g.regions.unwrap();
    assert!(m.owners.iter().all(|o| o.area == Some(0)));
    assert_eq!(g.nodes[1].name, "Review");
    assert_eq!(m.areas.len(), 2);
    render(Actdiag, &moved);
    let back = m.move_to(&moved, "review", 1, Some(1)).unwrap();
    assert_eq!(back, s);
}

#[test]
fn create_lane_pin_automatic_and_reorder() {
    let s = "actdiag { a -> b -> c; lane QA { a; } }";
    let g = parse(Actdiag, s).unwrap();
    let (i, text) = g.regions.as_ref().unwrap().create(s, "Operations");
    let mut g = parse(Actdiag, &text).unwrap();
    let draft = g.assign(&text, 1, Some(i)).unwrap();
    let g = parse(Actdiag, &draft).unwrap();
    let m = g.regions.unwrap();
    assert!(matches!(m.owners[2].origin, Origin::Inferred));
    assert_eq!(m.owners[2].area, Some(i));
    let moved = m.exchange(&draft, 0, i);
    let g = parse(Actdiag, &moved).unwrap();
    let m = g.regions.unwrap();
    assert_eq!(m.owners[1].area, Some(0));
    assert_eq!(m.areas[0].title, "Operations");
    render(Actdiag, &moved);
    let automatic = m.move_to(&moved, "b", 1, None).unwrap();
    assert_eq!(
        parse(Actdiag, &automatic).unwrap().regions.unwrap().owners[1].area,
        Some(1)
    );
}

#[test]
fn grouped_node_carries_attributes_and_global_edges_survive() {
    let mut g = parse(Blockdiag, PIPE).unwrap();
    let area = g.regions.as_ref().unwrap();
    assert_eq!(area.owners[0].area, None);
    assert_eq!(area.owners[1].area, Some(0));
    assert_eq!(area.owners[3].area, Some(0));
    assert_eq!(g.nodes.len(), 4);
    let draft = g.assign(PIPE, 3, None).unwrap();
    assert!(
        draft.ends_with(
            "  rejected [label = \"Error\", shape = diamond, color = \"#f7ddd8\"];\n}\n"
        )
    );
    let mut g = parse(Blockdiag, &draft).unwrap();
    let draft = g.assign(&draft, 1, None).unwrap();
    let g = parse(Blockdiag, &draft).unwrap();
    let area = g.regions.unwrap();
    assert_eq!(g.links.len(), 3);
    assert_eq!(g.nodes[3].name, "Error");
    assert_eq!(area.owners[3].area, None);
    assert!(area.empty(&draft, 0).is_some());
    let draft = area.set(&draft, 0, "label", "Gate");
    assert!(draft.contains("label = \"Gate\";"));
    render(Blockdiag, &draft);
}

#[test]
fn inline_braces_fanout_and_shared_statements_have_exact_limits() {
    let s = r#"blockdiag { group g { label="gate; {"; a,b -> c -> d [label="] OK"]; } group h { /* stay */ } }"#;
    let mut g = parse(Blockdiag, s).unwrap();
    assert_eq!(g.nodes.len(), 4);
    assert_eq!(g.links.len(), 3);
    assert!(g.assign(s, 0, Some(1)).is_none());
    let m = g.regions.unwrap();
    assert_eq!(m.areas[0].title, "gate; {");
    assert_eq!(g.links[1].label, "] OK");
    assert!(m.empty(s, 1).is_none());
    assert!(m.empty(s, 0).is_none());
    assert!(parse(Blockdiag, "blockdiag { a -> }").is_err());
}

#[test]
fn node_fill_and_border_are_independent_and_accepted_by_the_engine() {
    let g = parse(Blockdiag, PIPE).unwrap();
    let text = g.border(PIPE, 0, "#ff4477");
    assert!(text.contains("color = \"#d9e8fb\", linecolor=\"#ff4477\""));
    let g = parse(Blockdiag, &text).unwrap();
    let text = g.redirect(&text, Direction::Down).unwrap();
    render(Blockdiag, &text);
    let g = parse(Blockdiag, &text).unwrap();
    assert_eq!(g.flow, Direction::Down);
}

#[test]
fn add_inside_an_empty_group_and_edit_attribute_backed_membership() {
    let s = r#"blockdiag { group g { } group h { } a [group="g"]; }"#;
    let mut g = parse(Blockdiag, s).unwrap();
    let moved = g.assign(s, 0, Some(1)).unwrap();
    assert!(moved.contains(r#"a [group="h"]"#));
    let mut g = parse(Blockdiag, &moved).unwrap();
    g.focus(Some(Pick::from(1)));
    g.name = "Receive".into();
    let draft = g.add_member(&moved, g.regions.as_ref().unwrap(), "rx", None);
    let g = parse(Blockdiag, &draft).unwrap();
    let rx = g.nodes.iter().position(|n| n.id == "rx").unwrap();
    assert_eq!(g.regions.unwrap().owners[rx].area, Some(0));
    render(Blockdiag, &draft);
}

#[test]
fn native_geometry_resolves_unicode_reverse_and_nested_membership() {
    use clip_diagrams::diagram::{render_fixture, retained};
    use clip_ui::vectors::svg::Geometry;
    let anon = r#"blockdiag { group { "é"; } "é" <- b; c -> b; }"#;
    for (format, source) in [(Blockdiag, PIPE), (Actdiag, REVIEW), (Blockdiag, anon)] {
        let g = parse(format, source).unwrap();
        let drawing = render_fixture(format, source, None).unwrap();
        let svg = retained::prepare_preview(&drawing.svg).unwrap();
        let geo = Geometry::with_traces(&svg.tree, "graph-0-bd-", "graph-0-bd-edge-");
        let mut resolved = std::collections::HashSet::new();
        for name in geo.groups.keys() {
            if let Some(target) = native::target(&g, name) {
                if matches!(target, Pick::Link(_)) {
                    assert!(!geo.traces[name].strokes.is_empty());
                }
                assert!(resolved.insert(target));
            }
        }
        assert_eq!(
            resolved.len(),
            g.nodes.len() + g.links.len() + g.regions.as_ref().unwrap().areas.len(),
            "{source} {:?}",
            geo.groups
        );
    }
}

#[test]
fn split_fanout_preserves_exact_suffix_and_inline_comments() {
    let s = "blockdiag {\r\n  a, b -> c -> d [ label='Out', color=\"#226688\" ]; // keep\r\n}";
    let g = parse(Blockdiag, s).unwrap();
    let split = g.regions.unwrap().split(s, &g.links[0]).unwrap();
    let attr = " [ label='Out', color=\"#226688\" ]";
    assert_eq!(
        split,
        s.replace(
            "a, b -> c -> d",
            &format!("a -> c{attr};\r\n  b -> c{attr};\r\n  c -> d")
        )
    );
    let g = parse(Blockdiag, &split).unwrap();
    assert!(g.links.iter().all(|l| l.line.is_some()));
    render(Blockdiag, &split);
    let commented = s.replace(" -> c", " /* retained */ -> c");
    let g = parse(Blockdiag, &commented).unwrap();
    assert!(g.regions.unwrap().split(&commented, &g.links[0]).is_err());
}

#[test]
fn reattach_or_remove_never_deletes_an_implicit_endpoint_or_moves_a_member() {
    let s = "actdiag { lane Team { a <- b [color=red]; c; } lane Other { d; } }";
    let g = parse(Actdiag, s).unwrap();
    assert!(g.reattach(s, 0, 0, 3).is_err());
    let moved = g.reattach(s, 0, 0, 2).unwrap();
    assert_eq!(moved, s.replace("a <-", "a; c <-"));
    let removed = g.regions.unwrap().remove_link(s, &g.links[0]).unwrap();
    assert_eq!(removed, s.replace("a <- b [color=red]", "a; b"));
    render(Actdiag, &moved);
    render(Actdiag, &removed);
}

#[test]
fn insert_mid_chain_keeps_flow_operators_comments_attrs_and_lanes() {
    let mut g = parse(Actdiag, REVIEW).unwrap();
    g.create.shape = "diamond";
    g.name = "Approved?".into();
    let (_, next) = g.insert_step(REVIEW, 1).unwrap();
    assert_eq!(
        next,
        REVIEW
            .replace("review -> publish", "review -> step1 -> publish")
            .replace(
                "    review;",
                "    review;\n    step1 [label=\"Approved?\", shape=diamond];"
            )
    );
    render(Actdiag, &next);
}

#[test]
fn every_picker_shape_and_link_option_is_supported_by_both_engines() {
    for format in [Blockdiag, Actdiag] {
        let start = if format == Actdiag {
            "actdiag {"
        } else {
            "blockdiag {"
        };
        let mut g = parse(format, &format!("{start}}}")).unwrap();
        let mut s = String::from(start);
        let shapes = g.shapes();
        for (i, &(name, kind)) in shapes.iter().enumerate() {
            g.create.shape = kind;
            s.push_str(&g.declare(&format!("n{i}"), name));
        }
        g.create.dashed = true;
        g.message = "Ask: OK?".into();
        for (i, arrow) in [Arrow::Forward, Arrow::Reverse, Arrow::Both, Arrow::Line]
            .into_iter()
            .enumerate()
        {
            g.create.arrow = arrow;
            s.push_str(&g.relation(&format!("n{i}"), &format!("n{}", i + 1)));
        }
        s.push('}');
        let parsed = parse(format, &s).unwrap();
        assert_eq!(parsed.nodes.len(), shapes.len());
        assert!(
            parsed
                .links
                .iter()
                .all(|l| l.props.dashed(&s) && l.label == "Ask: OK?")
        );
        render(format, &s);
    }
}

#[test]
fn reverse_arrows_still_follow_the_authored_actdiag_parent_and_default_shape() {
    let s = "actdiag { default_shape = diamond; lane One { other; } lane Two { a; } a <- b; }";
    let g = parse(Actdiag, s).unwrap();
    let node = g.nodes.iter().position(|n| n.id == "b").unwrap();
    let model = g.regions.as_ref().unwrap();
    assert_eq!(model.owners[node].area, Some(1));
    assert!(matches!(model.owners[node].origin, Origin::Inferred));
    assert_eq!(g.create.shape, "diamond");
    render(Actdiag, s);
}

#[test]
fn node_deletion_matches_identifiers_and_protects_shared_declarations() {
    let s = "actdiag { a; act [label='a']; b; b; c, d; e /* retain */ [label='abc']; }";
    let g = parse(Actdiag, s).unwrap();
    let range = g.removable(s, 0).unwrap();
    assert_eq!(&s[range], "a;");
    for id in ["b", "c", "d", "e"] {
        let i = g.nodes.iter().position(|n| n.id == id).unwrap();
        assert!(g.removable(s, i).is_none(), "{id}");
    }
    let alone = "blockdiag { a; }";
    assert!(
        parse(Blockdiag, alone)
            .unwrap()
            .removable(alone, 0)
            .is_none()
    );
}

#[test]
fn nested_groups_insert_in_document_order_and_preserve_escaped_keys() {
    let s = "blockdiag {\r\n  group root {\r\n    a;\r\n  }\r\n  group 'R\"D' { b; }\r\n  c [group=root];\r\n}\r\n";
    let mut g = parse(Blockdiag, s).unwrap();
    let next = g.assign(s, 2, Some(1)).unwrap();
    assert_eq!(next, s.replace("group=root", "group='R\"D'"));
    let m = g.regions.as_mut().unwrap();
    m.active = Some(0);
    let (new, draft) = m.create(s, "QA");
    assert_eq!(new, 1);
    assert!(draft.contains("    group group1 {\r\n      label = \"QA\";\r\n    }"));
    let mut g = parse(Blockdiag, &draft).unwrap();
    let moved = g.assign(&draft, 0, Some(new)).unwrap();
    let m = parse(Blockdiag, &moved).unwrap().regions.unwrap();
    assert_eq!(m.areas[new].parent, Some(0));
    let outlined = m.set(&moved, new, "shape", "line");
    render(Blockdiag, &outlined);
}

#[test]
fn splitting_stops_before_multiplying_large_attribute_lists() {
    let suffix = "a".repeat(60_000);
    let s = format!("blockdiag {{ a, b, c, d, e -> output [label='{suffix}']; }}");
    let g = parse(Blockdiag, &s).unwrap();
    assert!(g.regions.unwrap().split(&s, &g.links[0]).is_err());
}

#[test]
fn structure_uses_authored_ends_and_a_lane_never_becomes_a_task() {
    let source = "actdiag { a; b; c; a <- b; lane Team { a; b; c; } }";
    let mut g = parse(Actdiag, source).unwrap();
    g.focus(Some(Pick::Link(0)));
    assert_eq!(g.schematic_ends(), [true; 2]);
    let change = Some(Gesture::Reconnect(0, 0, Port::from(2)));
    let (i, side, port) = g.reconnect_target(&change).unwrap();
    let next = g.reattach(source, i, side, port.node).unwrap();
    assert_eq!(next, source.replace("a <- b", "a <- c"));
    let heading = Some(Gesture::Reconnect(0, 1, Port::from(3)));
    assert!(g.reconnect_target(&heading).is_none());
    render(Actdiag, &next);
    let mut g = parse(Blockdiag, PIPE).unwrap();
    g.focus(Some(Pick::Link(0)));
    assert_eq!(g.schematic_ends(), [false; 2]);
}
