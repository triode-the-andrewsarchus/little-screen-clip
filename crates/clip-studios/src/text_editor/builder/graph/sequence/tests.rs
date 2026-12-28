use super::super::super::tests::render;
use super::*;
#[test]
fn drag_moves_all_intervening_messages_and_preserves_crlf_and_final_newline() {
    let s = "sequenceDiagram\r\n  A->>B: First\r\n  B->>B: Think\r\n  B-->>A: Done";
    let graph = Graph::parse(Format::Mermaid, s).unwrap();
    let next = graph.reorder(s, 0, 2).unwrap();
    assert_eq!(
        next,
        "sequenceDiagram\r\n  B->>B: Think\r\n  B-->>A: Done\r\n  A->>B: First"
    );
    assert_eq!(
        Graph::parse(Format::Mermaid, &next)
            .unwrap()
            .reorder(&next, 2, 0)
            .unwrap(),
        s
    );
    render(Format::Mermaid, &next);
}
#[test]
fn activations_and_groups_are_barriers() {
    let s =
        "sequenceDiagram\nA->>+B: Go\nB->>B: Step\nB-->>-A: OK\nloop Poll\nA->>B: Status\nend\n";
    let g = Graph::parse(Format::Mermaid, s).unwrap();
    assert_eq!(
        g.lanes.activations,
        vec![Activity {
            lane: 1,
            depth: 0,
            start: 0,
            end: 3
        }]
    );
    assert!(g.reorder(s, 1, 0).is_none());
    assert!(g.reorder(s, 1, 3).is_none());
    render(Format::Mermaid, s);
}
#[test]
fn alias_changes_keep_the_original_participant_identity() {
    let s = "sequenceDiagram\n  actor A\n  participant B as App\n  A->>B: Open";
    let mut g = Graph::parse(Format::Mermaid, s).unwrap();
    g.rename = "John".into();
    assert_eq!(
        g.participant_name(0, s).unwrap(),
        s.replace("actor A", "actor A as John")
    );
    assert_eq!(
        g.participant_name(1, s).unwrap(),
        s.replace("as App", "as John")
    );
}

const NESTED: &str = include_str!("../../../../../../../docs/examples/diagrams/orders.seqdiag");
const MERMAID: &str = include_str!("../../../../../../../docs/examples/diagrams/dispatch.mermaid");
const REQUEST: &str = include_str!("../../../../../../../docs/examples/diagrams/request.seqdiag");

#[test]
fn nested_calls_retain_their_own_labels_and_replay_returns_in_reverse_order() {
    let g = Graph::parse(Format::Seqdiag, NESTED).unwrap();
    let labels = g
        .links
        .iter()
        .map(|e| (e.from, e.to, e.label.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        labels,
        [
            (0, 1, "Open file"),
            (1, 2, "Find source"),
            (2, 1, "Hit"),
            (1, 0, "HTML"),
            (1, 2, "Update"),
            (2, 1, "Updated")
        ]
    );
    assert_eq!(g.lanes.teams[0].members, vec![1, 2]);
    assert_eq!(g.lanes.bands.len(), 3);
    assert!(g.reorder(NESTED, 2, 3).is_none());
    let edit = g.label_message(NESTED, 2, "On disk").unwrap();
    assert_eq!(edit, NESTED.replace("return=\"Hit\"", "return=\"On disk\""));
    render(Format::Seqdiag, &edit);
}

#[test]
fn lifelines_follow_first_appearance_and_support_explicit_column_order() {
    let g = Graph::parse(Format::Seqdiag, REQUEST).unwrap();
    assert_eq!(g.nodes[0].name, "browser");
    assert_eq!(g.lanes.activations.len(), 3);
    assert_eq!(
        g.lanes.activations[2],
        Activity {
            lane: 2,
            start: 1,
            end: 3,
            depth: 0
        }
    );
    let changed = g.order(REQUEST, 2, 0).unwrap();
    let new = Graph::parse(Format::Seqdiag, &changed).unwrap();
    assert_eq!(
        new.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
        ["cache", "browser", "service"]
    );
    assert_eq!(new.links[0].from, 1);
    assert!(changed.ends_with(&REQUEST[REQUEST.find("  browser ->").unwrap()..]));
    render(Format::Seqdiag, &changed);
    let fill = g.participant_fill(REQUEST, 2, "#ffee55");
    let new = Graph::parse(Format::Seqdiag, &fill).unwrap();
    assert_eq!(new.nodes[2].id, "cache");
    render(Format::Seqdiag, &fill);
}

#[test]
fn changing_a_return_endpoint_preserves_reverse_spelling_and_quoted_options() {
    let g = Graph::parse(Format::Seqdiag, REQUEST).unwrap();
    let draft = g.redirect_message(REQUEST, 2, 1, 0).unwrap();
    assert_eq!(
        draft,
        REQUEST.replace("service <-- cache", "browser <-- cache")
    );
    let note = g.message_at(REQUEST, 1, 0, Position::End, true).unwrap();
    assert!(note.ends_with("  browser <-- service [label = \"Message\"];\n}\n"));
    let wrapped = g
        .wrap_messages(REQUEST, "loop", 1, 2, "Cache miss")
        .unwrap();
    render(Format::Seqdiag, &wrapped);
    let g = Graph::parse(Format::Seqdiag, &wrapped).unwrap();
    assert_eq!(g.lanes.bands.len(), 2);
    assert!(g.reorder(&wrapped, 0, 1).is_none());
}

#[test]
fn branches_keep_notes_actors_and_activation_boundaries() {
    let g = Graph::parse(Format::Mermaid, MERMAID).unwrap();
    assert_eq!(g.links.len(), 6);
    assert_eq!(g.lanes.bands.len(), 4);
    assert_eq!(g.lanes.actors, [0]);
    assert_eq!(g.lanes.activations.len(), 2);
    assert!(g.reorder(MERMAID, 3, 4).is_none());
    assert!(g.redirect_message(MERMAID, 0, 0, 1).is_none());
    let draft = g.redirect_message(MERMAID, 3, 1, 2).unwrap();
    assert_eq!(
        draft,
        MERMAID.replace("App-->>Dev: Diagram", "App-->>IO: Diagram")
    );
    render(Format::Mermaid, &draft);
    let order = g.order(MERMAID, 1, 0).unwrap();
    assert!(order.starts_with(
        "sequenceDiagram\n    participant App as Workbench\n    actor Dev as Developer\n"
    ));
    render(Format::Mermaid, &order);
}

#[test]
fn label_edits_on_participants_dont_eat_the_keyword_or_fill() {
    let s = "@startuml\nactor a #aaccdd\nparticipant b\na -> b: Hi\n@enduml";
    let mut g = Graph::parse(Format::Plantuml, s).unwrap();
    g.rename = "Ada".to_owned();
    let edit = g.participant_name(0, s).unwrap();
    assert_eq!(edit, s.replace("actor a ", "actor \"Ada\" as a "));
    assert_eq!(
        g.participant_fill(s, 0, "#abc123"),
        s.replace("#aaccdd", "#abc123")
    );
    render(Format::Plantuml, &edit);
}

#[test]
fn group_removal_preserves_member_options_and_the_surrounding_source() {
    for s in [
        "seqdiag { a; group { label = \"Storage\"; b [color=\"#abcdef\"]; c; } a -> b; }",
        "seqdiag {\r\n  a;\r\n  group {\r\n    label = \"Storage\";\r\n    b [color=\"#abcdef\"];\r\n    c;\r\n  }\r\n  a -> b;\r\n}",
    ] {
        let g = Graph::parse(Format::Seqdiag, s).unwrap();
        let draft = g.ungroup(s, 0).unwrap();
        assert!(draft.contains("b [color=\"#abcdef\"];"));
        assert!(!draft.contains("    b "));
        assert!(!draft.contains("group") && !draft.contains("Storage"));
        let next = Graph::parse(Format::Seqdiag, &draft).unwrap();
        assert_eq!(next.nodes.len(), 3);
        assert_eq!(next.links.len(), 1);
        render(Format::Seqdiag, &draft);
    }
}

#[test]
fn pair_creation_provides_two_editable_labels() {
    let mut g = Graph::parse(Format::Seqdiag, REQUEST).unwrap();
    g.lanes.paired = true;
    g.lanes.return_text = "Result".into();
    let draft = g.message_at(REQUEST, 0, 1, Position::End, false).unwrap();
    let g = Graph::parse(Format::Seqdiag, &draft).unwrap();
    assert_eq!(g.links.len(), 6);
    assert_eq!(
        replace(&draft, g.pair_range(&draft, 5).unwrap(), ""),
        REQUEST
    );
    let edit = g.label_message(&draft, 5, "HTML").unwrap();
    assert_eq!(
        edit,
        draft.replace("return = \"Result\"", "return = \"HTML\"")
    );
    render(Format::Seqdiag, &edit);
}

#[test]
fn header_selection_is_read_only_until_explicitly_armed() {
    use egui::Key;
    let mut g = Graph::parse(Format::Seqdiag, REQUEST).unwrap();
    let mut v = View::default();
    for i in [0, 2, 1] {
        g.pick_event(REQUEST, Some(Drag::Participant(i)));
        assert!(g.board.connect.is_none());
        assert_eq!(g.selected_node, Some(i));
    }
    g.lane_key(REQUEST, &mut v, Key::C);
    g.lane_key(REQUEST, &mut v, Key::ArrowRight);
    assert_eq!(g.board.connect, Some(1.into()));
    assert_eq!(g.selected_node, Some(2));
    let next = g.lane_key(REQUEST, &mut v, Key::Enter).unwrap();
    assert_eq!(
        next,
        REQUEST.replace("\n}\n", "\n  service -> cache [label = \"Message\"];\n}\n")
    );
    assert_eq!(v.focus, Some(Drag::Message(4).key()));
    assert!(g.board.connect.is_none());
    g.lane_key(REQUEST, &mut v, Key::C);
    g.cancel();
    assert!(g.lane_key(REQUEST, &mut v, Key::Enter).is_none());
    assert!(g.native.rename_focus);
    render(Format::Seqdiag, &next);
}

#[test]
fn outline_finds_full_names_aliases_notes_and_the_specific_return() {
    let mut g = Graph::parse(Format::Seqdiag, NESTED).unwrap();
    for alias in ["client", "  Browser "] {
        g.filter = alias.into();
        let (people, rows) = g.outline_rows(NESTED);
        assert_eq!(people, [0]);
        assert!(matches!(
            rows.as_slice(),
            [Event::Message(0), Event::Message(3)]
        ));
    }
    for (term, id) in [("hit", 2), ("ASYNC", 4)] {
        g.filter = term.into();
        let (people, rows) = g.outline_rows(NESTED);
        assert!(people.is_empty());
        assert!(matches!(rows.as_slice(), [Event::Message(i)] if *i == id));
    }
    g.filter = "refresh".into();
    assert!(matches!(
        g.outline_rows(NESTED).1.as_slice(),
        [Event::Band(_)]
    ));
}

#[test]
fn matching_pair_shortcuts_navigate_nested_calls_and_preserve_the_selected_slot() {
    use egui::Key;
    let mut g = Graph::parse(Format::Seqdiag, NESTED).unwrap();
    let mut v = View::default();
    g.pick_event(NESTED, Some(Drag::Message(0)));
    g.lane_key(NESTED, &mut v, Key::P);
    assert_eq!(g.selected, Some(3));
    g.lane_key(NESTED, &mut v, Key::ArrowUp);
    assert_eq!(g.selected, Some(2));
    g.lane_key(NESTED, &mut v, Key::P);
    assert_eq!(g.selected, Some(1));
    g.lane_key(NESTED, &mut v, Key::Insert);
    assert_eq!(g.board.connect, Some(2.into()));
    assert_eq!(g.lanes.insertion, Position::Inside(2));
    g.lane_key(NESTED, &mut v, Key::ArrowLeft);
    let edit = g.lane_key(NESTED, &mut v, Key::Enter).unwrap();
    assert_eq!(v.focus, Some(Drag::Message(2).key()));
    assert_eq!(
        edit,
        NESTED.replace(
            "return=\"Hit\"];",
            "return=\"Hit\"] {\n      cache -> api [label = \"Message\"];\n    }"
        )
    );
    let next = Graph::parse(Format::Seqdiag, &edit).unwrap();
    assert_eq!(next.lanes.messages[1].mate, Some(3));
    assert_eq!(next.lanes.messages[0].mate, Some(4));
    render(Format::Seqdiag, &edit);
}

#[test]
fn insertion_around_outer_call_treats_nested_rows_as_one_scope() {
    let s = NESTED.replace('\n', "\r\n");
    let mut g = Graph::parse(Format::Seqdiag, &s).unwrap();
    g.lanes.paired = true;
    g.message = "Sync".into();
    g.lanes.return_text = "Saved".into();
    assert_eq!(g.insertion_choices(0), g.insertion_choices(3));
    for (index, place) in [
        (0, Position::Before(0)),
        (3, Position::Inside(3)),
        (4, Position::After(3)),
    ] {
        let edit = g.message_at(&s, 1, 2, place, false).unwrap();
        let parsed = Graph::parse(Format::Seqdiag, &edit).unwrap();
        let p = &parsed.links[index];
        assert_eq!(p.label, "Sync");
        assert_eq!(parsed.links[index + 1].label, "Saved");
        assert_eq!(parsed.lanes.messages[index].mate, Some(index + 1));
        assert_eq!(
            replace(&edit, parsed.pair_range(&edit, index).unwrap(), ""),
            s
        );
        render(Format::Seqdiag, &edit);
    }
    assert!(g.pair_range(&s, 0).is_none());
    assert!(g.redirect_message(&s, 0, 1, 2).is_none());
}

#[test]
fn pair_reconnect_changes_both_arrows_by_replacing_one_endpoint() {
    let mut g = Graph::parse(Format::Seqdiag, NESTED).unwrap();
    g.selected = Some(1);
    g.lanes.handle = Some(1);
    assert_eq!(g.preview_ends(1, Some(0)), [1, 0]);
    assert_eq!(g.preview_ends(2, Some(0)), [0, 1]);
    assert_eq!(g.preview_ends(1, None), [1, 2]);
    let expected = NESTED.replace("api => cache", "api => client");
    assert_eq!(g.redirect_message(NESTED, 1, 1, 0).unwrap(), expected);
    assert_eq!(g.redirect_message(NESTED, 2, 0, 0).unwrap(), expected);
    assert!(g.redirect_message(NESTED, 2, 0, 2).is_none());
    let expected_bars = Graph::parse(Format::Seqdiag, &expected)
        .unwrap()
        .lanes
        .activations;
    assert_ne!(g.lanes.activations, expected_bars);
    assert_eq!(g.activities(vec![], Some(0)), expected_bars);
    g.selected = Some(2);
    g.lanes.handle = Some(0);
    assert_eq!(g.activities(vec![], Some(0)), expected_bars);
    render(Format::Seqdiag, &expected);
}

#[test]
fn redirected_sender_and_self_message_project_the_reparsed_activation_stack() {
    for (statement, side, target) in [
        ("a <- b", 1, 2),
        ("a -> a", 1, 2),
        ("a -> b", 1, 0),
        ("a => b", 1, 0),
        ("a -> b [noactivate]", 0, 2),
    ] {
        let source = format!("seqdiag {{ a; b; c; {statement}; b -> c; }}");
        let mut g = Graph::parse(Format::Seqdiag, &source).unwrap();
        let changed = g.redirect_message(&source, 0, side, target).unwrap();
        let parsed = Graph::parse(Format::Seqdiag, &changed).unwrap();
        g.selected = Some(0);
        g.lanes.handle = Some(side);
        assert_eq!(
            g.activities(vec![], Some(target)),
            parsed.lanes.activations,
            "{changed}"
        );
    }
}

#[test]
fn aliases_comments_and_chained_pairs_do_not_lose_source_on_graphical_edits() {
    let s = r#"seqdiag { "a" [label="One"]; a => b => c [label="Together"]; b => a /* keep */ [return="OK"]; }"#;
    let g = Graph::parse(Format::Seqdiag, s).unwrap();
    assert_eq!(g.nodes.len(), 3);
    assert_eq!(g.nodes[0].name, "One");
    assert_eq!(g.lanes.messages[0].mate, Some(3));
    assert_eq!(g.lanes.messages[1].mate, Some(2));
    assert!(g.insertion_choices(0).is_empty());
    assert!(g.pair_range(s, 4).is_none());
    let next = g.label_message(s, 5, "Approved").unwrap();
    assert_eq!(next, s.replace("OK", "Approved"));
    render(Format::Seqdiag, &next);
}

#[test]
fn inserting_between_messages_preserves_the_indentation_and_final_newline_policy() {
    let s = "sequenceDiagram\r\n  A->>B: First\r\n  B-->>A: Last";
    let g = Graph::parse(Format::Mermaid, s).unwrap();
    let a = g.message_at(s, 1, 1, Position::After(0), false).unwrap();
    let b = g.message_at(s, 1, 1, Position::Before(1), false).unwrap();
    assert_eq!(a, b);
    assert_eq!(a, s.replace("  B-->>A", "  B->>B: Message\r\n  B-->>A"));
    let after = g.message_at(s, 0, 1, Position::After(1), false).unwrap();
    assert_eq!(after, format!("{s}\r\n  A->>B: Message"));
    render(Format::Mermaid, &a);
    let g = Graph::parse(Format::Mermaid, MERMAID).unwrap();
    assert!(g.editable_ends_for_message(0).is_none());
}
