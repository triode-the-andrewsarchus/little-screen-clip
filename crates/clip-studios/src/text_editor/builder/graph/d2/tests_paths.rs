use super::super::super::tests::render;
use super::*;
use Format::D2;
const TABLES: &str = include_str!("../../../../../../../docs/examples/diagrams/tables.d2");

#[test]
fn auto_fit_leaves_explicit_table_margins_untouched() {
    assert!(parse(TABLES).unwrap().d2.fit_inset > 0.);
    let configured = format!("vars: {{ d2-config: {{ pad: 4 }} }}\n{TABLES}");
    assert_eq!(parse(&configured).unwrap().d2.fit_inset, 0.);
}

#[test]
fn move_preserves_layout_comments_and_every_resolved_reference() {
    let s = "main: {\r\n  \"a.b\": First # keep\r\n  \"a.b\" -> x: Send\r\n}\r\nside: Other\r\nmain.\"a.b\".style.fill: pink\r\nside -> main.\"a.b\"";
    let g = parse(s).unwrap();
    let (key, edited) = g.reparent(s, 1, Some(3)).unwrap();
    assert_eq!(key, "side.\"a.b\"");
    assert_eq!(
        edited,
        "main: {\r\n  _.side.\"a.b\": First # keep\r\n  _.side.\"a.b\" -> x: Send\r\n}\r\nside: Other\r\nside.\"a.b\".style.fill: pink\r\nside -> side.\"a.b\""
    );
    let moved = parse(&edited).unwrap();
    let item = moved.nodes.iter().position(|n| n.id == key).unwrap();
    assert_eq!(moved.nodes.len(), 4);
    assert_eq!(moved.links[0].from, item);
    assert_eq!(moved.links[1].to, item);
    assert_eq!(moved.reparent(&edited, item, Some(0)).unwrap().1, s);
    render(D2, &edited);
}

#[test]
fn proposals_bound_growth_before_multiplying_references() {
    let s = format!("a -> b -> c: {}", "x".repeat(132_000));
    assert!(parse(&s).unwrap().split(&s, 0).is_none());
    let s = format!("{}: Root\n{}", "t".repeat(440), "x: Test\n".repeat(640));
    assert!(parse(&s).unwrap().reparent(&s, 1, Some(0)).is_err());
}

#[test]
fn dynamic_properties_keep_their_source_expressions() {
    let s = r#"vars: {accent: red; dir: right}
direction: ${dir}
a: {style.fill: ${accent}}
a -> b: {style: {stroke: ${accent}}}"#;
    let g = parse(s).unwrap();
    assert!(g.d2.locked(&g.direction));
    assert!(g.d2.locked(&g.nodes[0].props.fill));
    assert!(g.d2.locked(&g.links[0].props.stroke));
    assert!(!g.d2.locked(&g.nodes[0].props.stroke));
}

#[test]
fn unsafe_assignments_and_indirect_keys_are_refused() {
    let s = "a: {x: one}\nb: {x: two}";
    let g = parse(s).unwrap();
    assert!(g.reparent(s, 0, Some(1)).is_err());
    assert!(g.reparent(s, 1, Some(2)).is_err());
    let s = "a: {x: one}\nb: {near: a}";
    assert!(parse(s).unwrap().reparent(s, 1, None).is_err());
    let s = "a: A\nb: B\na -> b\na -> b -> c\n(a -> b)[0].style.stroke: red";
    let g = parse(s).unwrap();
    assert!(g.d2_removal(s, 1).is_none());
    assert!(g.links[0].line.is_none());
    assert_eq!(g.editable_ends(0), [false; 2]);
    assert!(g.split(s, 1).is_none());
}

#[test]
fn split_chains_before_independently_rewiring_the_shared_endpoint() {
    let s = "g: {\r\n  a -> b <- c: Note {style.stroke: red}\r\n}\r\nd: D";
    let g = parse(s).unwrap();
    assert!(g.rewire(s, 1, 0, 4.into()).is_none());
    let edited = g.rewire(s, 1, 1, 4.into()).unwrap();
    assert_eq!(edited, s.replace("b <- c", "b <- _.d"));
    let split = g.split(s, 1).unwrap();
    assert_eq!(
        split,
        s.replace(
            "a -> b <- c",
            "a -> b: Note {style.stroke: red}\r\n  b <- c"
        )
    );
    let rerouted = parse(&split)
        .unwrap()
        .rewire(&split, 1, 0, 4.into())
        .unwrap();
    assert_eq!(rerouted, split.replace("b <- c", "_.d <- c"));
    render(D2, &rerouted);
}

#[test]
fn renaming_a_column_patches_only_its_references_and_type() {
    let s = TABLES.to_string() + "# keep posts.user_id\nposts.user_id -> users.name: user_id\n";
    let g = parse(&s).unwrap();
    let port = g.links[0].ports()[0];
    let next = g.edit_member(&s, port, "owner_id", "varchar(16)").unwrap();
    let expected = s
        .replace("user_id: int", "owner_id: \"varchar(16)\"")
        .replace("posts.user_id ->", "posts.owner_id ->");
    assert_eq!(next, expected);
    assert!(g.edit_member(&s, port, "post_id", "text").is_none());
    assert!(g.removable_d2(&s, port).is_none());
    let edited = parse(&next).unwrap();
    assert_eq!(edited.endpoint(port).constraint, "foreign_key");
    assert_eq!(edited.endpoint(port).name, "varchar(16)");
    assert!(edited.links.iter().all(|e| e.ports()[0] == port));
    render(D2, &next);
}

#[test]
fn simple_constraints_and_row_order_do_not_clobber_special_declarations() {
    let g = parse(TABLES).unwrap();
    let source = g.links[0].ports()[0];
    let next = g.constraint(TABLES, source, "unique").unwrap();
    assert_eq!(next, TABLES.replace("foreign_key", "unique"));
    let reordered = swap(TABLES, g.adjacent_rows(TABLES, source, -1).unwrap());
    let changed = parse(&reordered).unwrap();
    assert_eq!(changed.links[0].ports()[0].row, Some(0));
    let special = TABLES.replace("foreign_key", "[foreign_key; unique]");
    assert!(
        parse(&special)
            .unwrap()
            .constraint(&special, source, "null")
            .is_none()
    );
    let with_note = TABLES.replace("  user_id", "  # Keep near owner\n  user_id");
    assert!(
        parse(&with_note)
            .unwrap()
            .adjacent_rows(&with_note, source, -1)
            .is_none()
    );
    render(D2, &reordered);
    render(D2, &next);
}

#[test]
fn edits_quote_delimiters_without_creating_extra_definitions() {
    let s = "a: Shape\nb: Block\na -> b: path\n";
    let g = parse(s).unwrap();
    for text in [
        "Save #1: A & B",
        "x; injected: yep",
        "The \"A\" phase",
        "$10 / run",
        "literal ${name}",
        "C:\\temp",
    ] {
        let next = g.label(s, 0, text).unwrap();
        let changed = parse(&next).unwrap();
        assert_eq!(changed.nodes.len(), 2);
        assert_eq!(changed.nodes[0].name, text, "{next}");
        assert!(!changed.nodes[0].fixed_label);
        let edge = g.d2.edges[0].label(s, &g.links[0], text);
        assert_eq!(parse(&edge).unwrap().links[0].label, text);
        render(D2, &next);
    }
}

#[test]
fn ports_reverse_the_editable_ends_of_a_backward_chain_segment() {
    let s = "a <- b -> c\nother";
    let mut g = parse(s).unwrap();
    g.focus(Some(Pick::Link(0)));
    assert_eq!(g.schematic_ends(), [false, true]);
    let other = g.nodes.iter().position(|node| node.id == "other").unwrap();
    let change = Some(Gesture::Reconnect(0, 1, other.into()));
    let (i, side, port) = g.reconnect_target(&change).unwrap();
    let edited = g.rewire(s, i, side, port).unwrap();
    assert_eq!(edited, "other <- b -> c\nother");
    render(D2, &edited);
}

#[test]
fn current_layout_and_sql_table_keep_edited_columns_in_authored_coordinates() {
    let s = "layout: hierarchical\n".to_string()
        + &TABLES
            .replace("sql_table", "sql-table")
            .replace("foreign_key", "foreign-key");
    let graph = parse(&s).unwrap();
    assert!(!graph.nodes.iter().any(|n| n.key == "layout"));
    let port = graph.links[0].ports()[0];
    assert_eq!(graph.endpoint(port).constraint, "foreign_key");
    let edit = graph.constraint(&s, port, "primary_key").unwrap();
    assert_eq!(edit, s.replace("foreign-key", "primary-key"));
    render(D2, &edit);
}
