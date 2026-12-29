use super::super::super::tests::render;
use super::*;
use Format::D2;

const PORTAL: &str = include_str!("../../../../../../../docs/examples/diagrams/portal.d2");

#[test]
fn nested_paths_and_cross_group_relationships_are_indexed_once() {
    let mut g = parse(PORTAL).unwrap();
    let ids: Vec<_> = g.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "reader",
            "desktop",
            "desktop.browser",
            "desktop.preview",
            "store"
        ]
    );
    assert_eq!(g.nodes[2].parent, Some(1));
    assert_eq!(g.links.len(), 3);
    assert_eq!((g.links[1].from, g.links[1].to), (0, 2));
    assert_eq!(g.links[2].arrow, Arrow::Both);
    assert!(g.d2.edges[2].dashed(PORTAL));
    assert_eq!(g.d2.omitted, 0);
    let color = g.fill(PORTAL, 3, "#73b0fd").unwrap();
    assert_eq!(color, PORTAL.replace("#a9d5eb", "#73b0fd"));
    let outline = g.border(PORTAL, 2, "#158672");
    assert_eq!(
        outline,
        format!("{PORTAL}desktop.browser.style.stroke: \"#158672\"\n")
    );
    let styled = parse(&outline).unwrap();
    assert_eq!(
        styled.border(&outline, 2, "#abc123"),
        outline.replace("#158672", "#abc123")
    );
    render(D2, &outline);
    assert!(g.d2_removal(PORTAL, 1).is_none());
    g.name = "Reports".into();
    let (key, draft) = g.add_inside(PORTAL, 1);
    assert_eq!(key, "desktop.step1");
    let edited = parse(&draft).unwrap();
    assert_eq!(edited.nodes.last().unwrap().parent, Some(1));
    render(D2, &draft);
}

#[test]
fn only_the_chosen_segment_changes_direction_but_the_chain_shares_a_caption() {
    let s = "# notes\r\nx -> y -> z: \"Forward\" # keep\r\n";
    let g = parse(s).unwrap();
    let second = &g.links[1];
    let r = second.operator.clone().unwrap();
    assert_eq!(&s[r.clone()], "->");
    let reverse = replace(s, r, "<-");
    assert_eq!(reverse, s.replace("y ->", "y <-"));
    let back = parse(&reverse).unwrap();
    assert_eq!((back.links[1].from, back.links[1].to), (2, 1));
    let entry = &g.d2.edges[1];
    assert!(entry.shared);
    assert!(second.line.is_none());
    let caption = entry.label(s, second, "Request");
    assert_eq!(caption, s.replace("Forward", "Request"));
    let both = parse(&caption).unwrap();
    assert!(both.links.iter().all(|e| e.label == "Request"));
    render(D2, &reverse);
}

#[test]
fn styling_links_never_replaces_the_other_attributes() {
    for s in [
        "a -> b",
        "a -> b: Hello",
        "a -> b: {style.stroke: red}",
        "a -> b: Hello { style: { stroke: red; stroke-dash: 4 } }",
    ] {
        let g = parse(s).unwrap();
        let edge = &g.d2.edges[0];
        let e = &g.links[0];
        let toggled = edge.toggle(s, e);
        let after = parse(&toggled).unwrap();
        assert_ne!(after.d2.edges[0].dashed(&toggled), edge.dashed(s));
        assert_eq!(after.links[0].label, e.label);
        let label = edge.label(s, e, "Visit");
        assert_eq!(parse(&label).unwrap().links[0].label, "Visit");
        if s.contains("red") {
            assert!(toggled.contains("stroke: red"));
            assert!(label.contains("stroke: red"));
        }
        let colored = edge.stroke(s, e, "#c94651");
        let next = parse(&colored).unwrap();
        assert_eq!(
            Properties::text(&colored, &next.links[0].props.stroke),
            "#c94651"
        );
        assert_eq!(next.d2.edges[0].dashed(&colored), edge.dashed(s));
        assert_eq!(next.links[0].label, e.label);
        if s.contains("red") {
            assert_eq!(colored, s.replace("red", "\"#c94651\""));
        }
        render(D2, &colored);
        render(D2, &toggled);
        render(D2, &label);
    }
}

#[test]
fn dotted_quoted_keys_and_parent_paths_keep_their_scope() {
    let s = "outer: {\n  \"a.b\": \"one\"\n  a.b: two\n  \"a.b\" -> _.out\n}\nout: Goal\n";
    let mut g = parse(s).unwrap();
    assert_eq!(g.nodes.len(), 5);
    assert_eq!(g.nodes[1].name, "one");
    assert_eq!(g.nodes[3].name, "two");
    assert_eq!(g.nodes[1].id, r#"outer."a.b""#);
    assert_eq!(g.links[0].to, 4);
    g.message = "Returns".into();
    g.create.arrow = Arrow::Both;
    g.create.dashed = true;
    let edited = g.connect(s, 1, 3);
    assert!(
        edited.ends_with("outer.\"a.b\" <-> outer.a.b: \"Returns\" { style.stroke-dash: 4 }\n")
    );
    let parsed = parse(&edited).unwrap();
    assert_eq!(parsed.nodes.len(), 5);
    assert_eq!(parsed.links.len(), 2);
    render(D2, &edited);
}

#[test]
fn only_literal_labels_can_be_edited() {
    let s = "vars: { title: Hello }\nfirst: \u{24}{title}\nsecond -> third\n";
    let g = parse(s).unwrap();
    assert_eq!(g.nodes.len(), 3);
    assert!(g.label(s, 0, "New").is_none());
    let added = g.label(s, 1, "Go").unwrap();
    assert_eq!(parse(&added).unwrap().nodes[1].name, "Go");
    render(D2, &added);
}

#[test]
fn columns_keep_letters_constraints_and_their_individual_connections() {
    let s = include_str!("../../../../../../../docs/examples/diagrams/tables.d2");
    let mut g = parse(s).unwrap();
    assert_eq!(g.nodes.len(), 2);
    assert_eq!(g.nodes[0].members[0].row(), ("PK  id".into(), "int".into()));
    assert_eq!(
        g.nodes[1].members[1].row(),
        ("FK  user_id".into(), "int".into())
    );
    let [a, b] = g.links[0].ports();
    assert_eq!(
        a,
        Port {
            node: 1,
            row: Some(1)
        }
    );
    assert_eq!(
        b,
        Port {
            node: 0,
            row: Some(0)
        }
    );
    let next = g.endpoint(a).d2_label(s, "bigint").unwrap();
    assert_eq!(next, s.replace("user_id: int", "user_id: bigint"));
    render(D2, &next);
    g.d2.field_name = "USER_id".into();
    g.d2.field_type = "text".into();
    assert!(g.new_field(s, 1).is_none());
    g.d2.field_name = "editor_id".into();
    let added = g.new_field(s, 1).unwrap();
    let updated = parse(&added).unwrap();
    let new_port = Port {
        node: 1,
        row: Some(2),
    };
    assert_eq!(updated.endpoint(new_port).key, "editor_id");
    let joined = updated.connect(&added, new_port, b);
    let edited = parse(&joined).unwrap();
    assert_eq!(edited.links[1].ports(), [new_port, b]);
    assert_eq!(edited.links[0].ports(), [a, b]);
    render(D2, &joined);
}

#[test]
fn quoted_identifiers_and_forward_references_resolve_to_the_same_field() {
    let s = "group.a.\"id\" -> group.b.id\n\
        group: {\n a: {id: int; shape: sql_table}\n b: {shape: sql_table; \"id\": uuid}\n}\n";
    let g = parse(s).unwrap();
    assert_eq!(g.nodes.len(), 3);
    assert_eq!(g.nodes[0].members.len(), 0);
    assert_eq!(g.nodes[1].members.len(), 1);
    assert_eq!(g.nodes[2].members[0].name, "uuid");
    assert_eq!(g.links[0].rows, [Some(0), Some(0)]);
    render(D2, s);
}
