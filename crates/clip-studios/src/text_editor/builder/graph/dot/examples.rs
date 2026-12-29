use super::super::super::tests::render;
use super::*;
use Format::Graphviz;

const DELIVERY: &str = include_str!("../../../../../../../docs/examples/diagrams/delivery.gv");

#[test]
fn clusters_anonymous_rank_and_edge_sets_resolve_in_renderer_order() {
    let s = r#"digraph G {
      graph [rankdir="BT"; pad=.4]
      edge [style=dashed color=navy]
      subgraph cluster_work { label = "Build"; a; b; subgraph cluster_sub { c } }
      { rank=same; b; a; } -> { z y }
      z -> y -> "a" [label="reuse"]
    } // trailing } graph { "#;
    let g = parse(s).unwrap();
    let model = g.dot.as_ref().unwrap();
    assert_eq!(
        (model.places.len(), g.nodes.len(), g.links.len()),
        (5, 7, 6)
    );
    assert_eq!(g.nodes[2].parent, Some(6));
    assert_eq!(g.nodes[6].parent, Some(5));
    assert_eq!(g.nodes[5].name, "Build");
    assert_eq!(g.flow, Direction::Up);
    let pairs: Vec<_> = g.links.iter().map(|l| (l.from, l.to)).collect();
    assert_eq!(pairs, [(0, 3), (0, 4), (1, 3), (1, 4), (3, 4), (4, 0)]);
    assert!(g.links.iter().all(|l| l.line.is_none()));
    assert_eq!(model.statements[0].count, 4);
    assert!(model.statements[0].split(s).is_err());
    assert!(model.statements[0].style.props.dashed(s));
    let new = g.connect(s, 1, 2);
    assert!(new.ends_with("  b -> c;\n} // trailing } graph { "));
    render(Graphviz, &new);
}

#[test]
fn multiline_html_and_nested_record_ports_survive_style_and_caption_edits() {
    let s = r#"digraph G {
      n [shape=record, label="{Orders |{<in> Paid   | <out> Review\|Hold}}"];
      m [shape=plain label=<<TABLE>
        <TR><TD>Tickets</TD></TR>
        <TR><TD PORT="serial">Queue &amp; dispatch</TD></TR>
      </TABLE>>]
      n:out:e -> m:serial:w [penwidth=1.4]
    }"#;
    let g = parse(s).unwrap();
    assert_eq!(g.links[0].rows, [Some(1), Some(0)]);
    assert_eq!(g.nodes[1].name, "Tickets");
    assert_eq!(g.nodes[1].members[0].name, "Queue & dispatch");
    let model = g.dot.as_ref().unwrap();
    assert!(!model.can_name(&g, 1.into()));
    let field = Pick::Port(Port {
        node: 0,
        row: Some(0),
    });
    let next = model.rename(s, &g, field, "Sea|air").unwrap();
    assert_eq!(next, s.replace("Paid", "Sea\\|air"));
    let entry = &model.statements[0];
    let moved = entry
        .attach(s, &model.segments[0].ends[0], 0, "in:n")
        .unwrap();
    assert_eq!(moved, s.replace("n:out:e", "n:in:n"));
    let changed = parse(&moved).unwrap();
    assert_eq!(changed.links[0].rows, [Some(0), Some(0)]);
    render(Graphviz, &next);
    render(Graphviz, &moved);
}

#[test]
fn split_keeps_ids_comments_ports_and_attributes_everywhere() {
    let s = r#"digraph { "α" -> b:e /* routing */ -> c -> d [label="send; }", style="bold,dashed"] [minlen=2]; }"#;
    let g = parse(s).unwrap();
    let model = g.dot.as_ref().unwrap();
    let next = model.statements[0].split(s).unwrap();
    assert!(next.contains("; b:e /* routing */ -> c"));
    assert_eq!(next.matches("minlen=2").count(), 3);
    let rebuilt = parse(&next).unwrap();
    assert!(
        rebuilt
            .links
            .iter()
            .all(|e| e.line.is_some() && e.label == "send; }")
    );
    let edited = rebuilt
        .dot
        .as_ref()
        .unwrap()
        .rename(&next, &rebuilt, Pick::Link(1), "Approve \"it\"")
        .unwrap();
    assert_eq!(edited.matches("send; }").count(), 2);
    assert!(edited.contains(r#"label="Approve \"it\"""#));
    render(Graphviz, &edited);
}

#[test]
fn child_inherits_defaults_at_first_reference_and_repeated_declarations_are_local() {
    let s = "digraph {\r\n node [shape=box];\r\n subgraph cluster_x {\r\n x->z;\r\n node [shape=diamond]; y;\r\n }\r\n x [label=\"Later\"];\r\n p,q [label=\"Same\"];\r\n}";
    let g = parse(s).unwrap();
    let model = g.dot.as_ref().unwrap();
    assert_eq!(Properties::text(s, &g.nodes[0].effective().shape), "box");
    assert_eq!(
        Properties::text(s, &g.nodes[2].effective().shape),
        "diamond"
    );
    let next = model.rename(s, &g, 3.into(), "New").unwrap();
    assert_eq!(next, s.replace("\r\n}", "\r\n    p [label=\"New\"];\r\n}"));
    let edited = parse(&next).unwrap();
    assert_eq!(edited.nodes[3].name, "New");
    assert_eq!(edited.nodes[4].name, "Same");
    assert!(model.move_to(s, &g, 0, None).is_err());
    let removed = model.move_to(s, &g, 2, None).unwrap();
    assert_eq!(parse(&removed).unwrap().nodes[5].parent, None);
}

#[test]
fn create_a_nested_graph_and_join_new_record_fields() {
    let s = "digraph Delivery {}";
    let mut g = parse(s).unwrap();
    g.name = "Warehouse".into();
    let (id, group) = g
        .dot
        .as_ref()
        .unwrap()
        .add(&g, s, "cluster", None, None)
        .unwrap();
    let mut g = parse(&group).unwrap();
    assert_eq!(g.nodes[0].id, id);
    g.name = "Orders".into();
    let (_, node) = g
        .dot
        .as_ref()
        .unwrap()
        .add(&g, &group, "record", Some(0), None)
        .unwrap();
    let mut g = parse(&node).unwrap();
    assert_eq!(g.nodes[0].parent, Some(1));
    g.name = "Review?".into();
    let (_, linked) = g
        .dot
        .as_ref()
        .unwrap()
        .add(
            &g,
            &node,
            "diamond",
            None,
            Some(Port {
                node: 0,
                row: Some(1),
            }),
        )
        .unwrap();
    let g = parse(&linked).unwrap();
    assert_eq!(g.links[0].rows, [Some(1), None]);
    assert!(linked.contains("orders:out -> review;"));
    let moved = g
        .dot
        .as_ref()
        .unwrap()
        .move_to(&linked, &g, 1, Some(2))
        .unwrap();
    let g = parse(&moved).unwrap();
    assert_eq!(g.nodes[1].parent, Some(2));
    render(Graphviz, &moved);
}

#[test]
fn refuse_unbalanced_and_unrepresentable_dot_instead_of_dropping_source() {
    let many = format!(
        "digraph {{ {} }}",
        (0..66)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join("->")
    );
    for source in [
        many.as_str(),
        "digraph { a -- b }",
        "digraph { x; } /*",
        "digraph { a } @ graph {}",
        "strict graph { a -- b; b -- a }",
        "digraph { subgraph x {} subgraph x {} }",
        "digraph { a [label=\"x\"+\"y\"] }",
        "digraph { \"unterminated }",
    ] {
        assert!(parse(source).is_err(), "{source}");
    }
}

#[test]
fn native_and_design_accept_the_delivery_example() {
    let g = parse(DELIVERY).unwrap();
    assert_eq!((g.nodes.len(), g.links.len()), (10, 7));
    assert_eq!(g.links[5].rows, [Some(0), None]);
    assert_eq!(g.links[6].rows, [Some(1), None]);
    render(Graphviz, DELIVERY);
}

#[test]
fn unicode_bom_line_directives_and_multiline_values_keep_physical_offsets() {
    let s = "\u{feff}digraph {\n# 480 \"external.dot\"\n /* 🙂 */ \"and\" -> β [label=\"两\\\n行\", color=navy];\n}";
    let g = parse(s).unwrap();
    assert_eq!(g.links[0].label, "两行");
    assert_eq!(
        g.links[0].props.set_label(s, "New").unwrap(),
        s.replace("两\\\n行", "New")
    );
    let g = parse("graph { n [color=navy,style=filled, fillcolor=yellow] }").unwrap();
    let card = g.board.card(0).unwrap();
    assert_eq!(card.color, Some(egui::Color32::YELLOW));
    assert_eq!(card.stroke, Some(egui::Color32::from_rgb(0, 0, 128)));
}

#[test]
fn implicit_nodes_survive_edge_removal_and_endpoint_changes() {
    let s = "digraph { a -> b; b -> c; }";
    let g = parse(s).unwrap();
    let m = g.dot.as_ref().unwrap();
    let removed = m.remove_edge(s, &g, 0).unwrap();
    assert_eq!(removed, "digraph { a; b; b -> c; }");
    let target = m.rewire(s, &g, 0, 0, 2, None).unwrap();
    assert_eq!(target, "digraph { a; c -> b; b -> c; }");
    let style = edit::style_with(
        "rounded,bold,dotted",
        &["dotted", "dashed", "solid"],
        Some("solid"),
    );
    assert_eq!(style, "rounded,bold,solid");
    let s = "digraph { x; subgraph cluster_t { x -> y; z; } }";
    let g = parse(s).unwrap();
    let m = g.dot.as_ref().unwrap();
    let changed = m.rewire(s, &g, 0, 0, 2, None).unwrap();
    assert_eq!(
        changed,
        "digraph { x; subgraph cluster_t { x; z -> y; z; } }"
    );
    render(Graphviz, &changed);
}

#[test]
fn inherited_and_explicit_ports_follow_graphviz_precedence() {
    let s = "digraph { node [shape=record,label=\"<p> P|<q> Q\"]; edge [headport=p]; a:q->b; a->b:q; a:p->b:q [headport=p]; }";
    let g = parse(s).unwrap();
    assert_eq!(
        g.links.iter().map(|l| l.rows).collect::<Vec<_>>(),
        [[Some(1), Some(0)], [None, Some(1)], [Some(0), Some(0)]]
    );
    let m = g.dot.as_ref().unwrap();
    let updated = m.statements[2]
        .attach(s, &m.segments[2].ends[1], 1, "q:w")
        .unwrap();
    assert_eq!(updated, s.replace("headport=p]; }", "headport=\"q:w\"]; }"));
    assert!(!m.can_name(
        &g,
        Port {
            node: 0,
            row: Some(0)
        }
    ));
    let isolated = m.fill(s, &g, 0, "#abc").unwrap();
    assert!(isolated.contains("a [fillcolor=\"#abc\", style=\"filled\"];"));
    render(Graphviz, &updated);
}

#[test]
fn native_ids_follow_document_order_not_paint_order_and_trace_centers_are_pickable() {
    let g = parse(DELIVERY).unwrap();
    let m = g.dot.as_ref().unwrap();
    let output = clip_diagrams::diagram::render_fixture(Graphviz, DELIVERY, None).unwrap();
    let svg = clip_diagrams::diagram::retained::prepare_preview(&output.svg).unwrap();
    let geometry =
        clip_ui::vectors::svg::Geometry::with_traces(&svg.tree, "graph-0-", "graph-0-edge");
    for i in 1..=8 {
        let key = format!("graph-0-node{i}");
        assert!(geometry.groups.contains_key(&key));
        assert_eq!(m.group(&key), Some(Pick::from(i - 1)));
    }
    for i in 1..=7 {
        let key = format!("graph-0-edge{i}");
        let path = &geometry.traces[&key];
        assert!(
            path.strokes
                .iter()
                .flatten()
                .any(|&p| path.distance(p) < 0.01)
        );
        assert_eq!(m.group(&key), Some(Pick::Link(i - 1)));
    }
    for i in 1..=2 {
        let key = format!("graph-0-clust{i}");
        assert!(geometry.groups.contains_key(&key));
        assert_eq!(m.group(&key), Some(Pick::from(7 + i)));
    }
    let basket = geometry.groups["graph-0-node1"].center();
    let charged = geometry.groups["graph-0-node2"].center();
    let first = &geometry.traces["graph-0-edge1"];
    assert!(first.distance(basket.lerp(charged, 0.5)) < 2.);
    assert!(geometry.groups["graph-0-clust1"].contains(basket));
    assert!(m.group("graph-1-node1").is_none());
    assert!(
        parse("digraph { x [id=custom] }")
            .unwrap()
            .dot
            .unwrap()
            .custom_ids
    );
}

#[test]
fn adding_a_field_preserves_wiring_and_the_title_is_separately_editable() {
    let g = parse(DELIVERY).unwrap();
    let m = g.dot.as_ref().unwrap();
    let fresh = m.add_port(DELIVERY, &g, 2, "Extra | input").unwrap();
    assert_eq!(
        fresh,
        DELIVERY.replace("Hold}}\"", "Hold}}|<p1> Extra \\| input\"")
    );
    let edited = parse(&fresh).unwrap();
    assert_eq!(edited.nodes[2].members.len(), 3);
    let next = m.rename(DELIVERY, &g, 2.into(), "Transactions").unwrap();
    assert_eq!(next, DELIVERY.replace("{Orders|", "{Transactions|"));
    render(Graphviz, &fresh);
}

#[test]
fn dragging_reuses_the_authored_identifier_span_and_compatible_port() {
    let s = "digraph {\r\n  node [shape=record, label=\"<e> End|<out> Send\"];\r\n  a; \"new node\"; b; edge [headport=\"e:w\"];\r\n  a /* source */ :\"out\":e -> b [dir=back,arrowtail=diamond];\r\n}";
    let g = parse(s).unwrap();
    let m = g.dot.as_ref().unwrap();
    let tail = m.rewire(s, &g, 0, 0, 1, None).unwrap();
    assert_eq!(tail, s.replace("a /*", "\"new node\" /*"));
    let head = m.rewire(s, &g, 0, 1, 1, None).unwrap();
    assert_eq!(head, s.replace("-> b", "-> \"new node\""));
    let moved = parse(&head).unwrap();
    assert_eq!(moved.links[0].rows, [Some(1), Some(0)]);
    assert_eq!(connection::attachment(&g.nodes[0], "e"), ("e", ""));
    render(Graphviz, &head);
}

#[test]
fn explicitly_changing_a_field_is_one_edit_and_preserves_the_compass() {
    let s = "digraph { a[shape=record,label=\"<q> Q\"]; b; c; edge [tailport=w]; a:q:e -> b; }";
    let g = parse(s).unwrap();
    let m = g.dot.as_ref().unwrap();
    assert!(m.rewire(s, &g, 0, 0, 2, None).is_err());
    let moved = m.rewire(s, &g, 0, 0, 2, Some("e")).unwrap();
    assert_eq!(moved, s.replace("a:q:e", "c:e"));
    let cleared = m.rewire(s, &g, 0, 0, 2, Some("")).unwrap();
    let next = parse(&cleared).unwrap();
    let index = next.dot.as_ref().unwrap();
    assert_eq!(
        index.statements[0].port(&cleared, &index.segments[0].ends[0], 0),
        ""
    );
    assert!(m.rewire(s, &g, 0, 0, 2, Some("x\", color=\"red")).is_err());
    render(Graphviz, &moved);
}

#[test]
fn a_chain_exposes_only_its_two_terminal_handles() {
    let s = "digraph { d; a -> b -> c:n [label=\"path\"]; }";
    let g = parse(s).unwrap();
    let m = g.dot.as_ref().unwrap();
    assert_eq!(m.editable_ends(s, 0), [true, false]);
    assert_eq!(m.editable_ends(s, 1), [false, true]);
    assert!(m.rewire(s, &g, 0, 1, 0, None).is_err());
    assert!(m.reverse(s, &g, 1).is_err());
    let next = m.rewire(s, &g, 1, 1, 0, None).unwrap();
    assert_eq!(next, s.replace("a -> b -> c:n", "c; a -> b -> d:n"));
    render(Graphviz, &next);
}

#[test]
fn reversing_preserves_node_ports_and_does_not_change_siblings_or_arrow_styles() {
    let s = r#"digraph {
        edge [tailport="e",headport="nw"];
        a->b;
        c:se /* important */ -> d [headport=w,dir=both,arrowtail=dot,arrowhead=vee];
    }"#;
    let g = parse(s).unwrap();
    let m = g.dot.as_ref().unwrap();
    let inherited = m.reverse(s, &g, 0).unwrap();
    assert_eq!(
        inherited,
        s.replace("a->b", r#"b->a [tailport="nw", headport="e"]"#)
    );
    let explicit = m.reverse(s, &g, 1).unwrap();
    assert_eq!(
        explicit,
        s.replace("c:se /* important */ -> d", "d /* important */ -> c:se")
            .replace("headport=w", r#"headport="se""#)
            .replace("arrowhead=vee", r#"arrowhead=vee, tailport="w""#)
    );
    for text in [inherited, explicit] {
        render(Graphviz, &text);
    }
}

#[test]
fn rewire_and_reverse_respect_strict_pairs_and_compound_boundaries() {
    let s = "strict digraph { a -> b; b -> a; a -> c; c -> d [lhead=cluster_node]; a -> {d}; }";
    let g = parse(s).unwrap();
    let m = g.dot.as_ref().unwrap();
    assert!(m.reverse(s, &g, 0).is_err());
    assert!(m.rewire(s, &g, 0, 1, 2, None).is_err());
    assert!(m.rewire(s, &g, 3, 1, 0, None).is_err());
    assert_eq!(m.editable_ends(s, 3), [true, false]);
    assert_eq!(m.editable_ends(s, 4), [false, false]);
    let s = "strict graph { a -- b; c -- a; }";
    let g = parse(s).unwrap();
    let m = g.dot.as_ref().unwrap();
    assert!(m.rewire(s, &g, 0, 1, 2, None).is_err());
    assert!(m.reverse(s, &g, 0).is_err());
}

#[test]
fn delivery_drops_keep_cluster_members_without_redeclaring_them_in_root() {
    let g = parse(DELIVERY).unwrap();
    let m = g.dot.as_ref().unwrap();
    let moved = m.rewire(DELIVERY, &g, 5, 1, 7, None).unwrap();
    assert_eq!(
        moved,
        DELIVERY.replace("orders:ok -> pack", "orders:ok -> review")
    );
    let reversed = m.reverse(DELIVERY, &g, 5).unwrap();
    assert_eq!(
        reversed,
        DELIVERY.replace("orders:ok -> pack", "pack -> orders:ok")
    );
    let selected = m.rewire(DELIVERY, &g, 5, 0, 2, Some("hold")).unwrap();
    assert_eq!(selected, DELIVERY.replace("orders:ok", "orders:hold"));
    for text in [moved, reversed, selected] {
        render(Graphviz, &text);
    }
}

#[test]
fn routing_uses_the_last_root_setting_and_keeps_nested_styles() {
    let s = "digraph G {\r\n\tsplines=curved; graph [splines=\"FALSE\"];\r\n\tsubgraph cluster_x {splines=polyline; a -> b;}\r\n}";
    let g = parse(s).unwrap();
    let m = g.dot.as_ref().unwrap();
    assert_eq!(m.routing(s), "line");
    for name in ["line", "polyline", "ortho", "spline", "curved"] {
        let next = m.route(s, name);
        assert_eq!(next, s.replace("FALSE", name));
        assert_eq!(parse(&next).unwrap().dot.unwrap().routing(&next), name);
        render(Graphviz, &next);
    }
    let m = parse(DELIVERY).unwrap().dot.unwrap();
    assert_eq!(m.routing(DELIVERY), "spline");
    let routed = m.route(DELIVERY, "ortho");
    assert!(routed.ends_with("    splines=ortho;\n}\n"));
    render(Graphviz, &routed);
}

#[test]
fn grips_on_the_board_and_artwork_share_port_changes_and_escape() {
    let s = DELIVERY.replace("orders:ok", "orders:ok:e");
    let mut g = parse(&s).unwrap();
    let mut m = g.dot.take().unwrap();
    let mut view = View::default();
    let paid = Port {
        node: 2,
        row: Some(0),
    };
    let held = Port {
        node: 2,
        row: Some(1),
    };
    let select = |to| Gesture::Reconnect(5, 0, to);
    assert!(m.respond(&mut g, &mut view, &s, select(paid)).is_none());
    let changed = m.respond(&mut g, &mut view, &s, select(held)).unwrap();
    assert_eq!(changed, s.replace("orders:ok:e", "orders:hold:e"));
    assert_eq!(view.focus.as_deref(), Some("#link5"));
    let cleared = m.respond(&mut g, &mut view, &s, select(0.into())).unwrap();
    assert_eq!(cleared, s.replace("orders:ok:e", "basket:e"));
    let cluster = m.places.len();
    assert!(
        m.respond(&mut g, &mut view, &s, select(cluster.into()))
            .is_none()
    );
    assert!(g.note.as_deref().unwrap().contains("cluster"));
    g.native.changed = Some((5, 0, held));
    assert!(g.owns_escape());
    g.cancel();
    assert!(!g.owns_escape());
    render(Graphviz, &changed);
}

#[test]
fn creation_palette_builds_each_symbol_in_a_single_renderable_graph() {
    let mut s = String::from("digraph G {\n}");
    for &(name, shape) in SHAPES {
        let mut g = parse(&s).unwrap();
        g.name = name.to_owned();
        let (_, next) = g
            .dot
            .as_ref()
            .unwrap()
            .add(&g, &s, shape, None, None)
            .unwrap();
        s = next;
    }
    let g = parse(&s).unwrap();
    assert_eq!(g.nodes.len(), SHAPES.len());
    assert_eq!(g.nodes[1].members.len(), 2);
    assert_eq!(g.shapes().len(), SHAPES.len() - 2);
    assert!(
        g.shapes()
            .iter()
            .all(|(_, shape)| !matches!(*shape, "" | "record"))
    );
    render(Graphviz, &s);
}

#[test]
fn a_record_field_move_preserves_local_quoting_and_checks_compass_collisions() {
    let s = r#"digraph {
        a [shape=record,label="<first> First|<e> East"]; b; c;
        "a":first:w -> b; b -> c:e;
    }"#;
    let g = parse(s).unwrap();
    let m = g.dot.as_ref().unwrap();
    let next = m
        .drop_port(
            s,
            &g,
            0,
            0,
            Port {
                node: 0,
                row: Some(1),
            },
        )
        .unwrap();
    assert_eq!(next, s.replace(":first:w", ":e:w"));
    assert!(m.rewire(s, &g, 1, 1, 0, None).is_err());
    assert!(m.drop_port(s, &g, 1, 1, 0.into()).is_err());
    let picked = m
        .drop_port(
            s,
            &g,
            1,
            1,
            Port {
                node: 0,
                row: Some(1),
            },
        )
        .unwrap();
    assert_eq!(picked, s.replace("b -> c:e", "b -> a:e:e"));
    render(Graphviz, &picked);
}

#[test]
fn a_caption_only_row_is_not_a_whole_record_drop() {
    let s = r#"digraph { a [shape=record,label="User|Email|<id> ID"]; b; c; b -> c; }"#;
    let mut g = parse(s).unwrap();
    g.name = "Audit".into();
    let m = g.dot.as_ref().unwrap();
    let email = Port {
        node: 0,
        row: Some(0),
    };
    let id = Port {
        node: 0,
        row: Some(1),
    };
    assert!(m.connect(s, &g, email, 1.into()).is_err());
    assert!(m.add(&g, s, "box", None, Some(email)).is_err());
    assert!(m.drop_port(s, &g, 0, 1, email).is_err());
    let next = m.drop_port(s, &g, 0, 1, id).unwrap();
    assert_eq!(next, s.replace("b -> c", "b -> a:id"));
    render(Graphviz, &next);
}
