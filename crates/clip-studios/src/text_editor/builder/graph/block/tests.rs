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
