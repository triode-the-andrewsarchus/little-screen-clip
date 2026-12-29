use super::*;
use forms::Form;

const SAMPLE: &str = include_str!("../../../../../../docs/examples/diagrams/requirements.mermaid");
const BLANK: &str = "requirementDiagram\n  requirement r {\n  }\n  element e {\n  }\n";

fn plan(s: &str) -> Plan {
    Plan::read(s).unwrap_or_else(|e| panic!("{e}\n{s}"))
}
fn native(s: &str) {
    super::super::tests::render(Format::Mermaid, s);
}

fn mixed() -> String {
    r#"---
title: safety trip
---
%% safety trip
requirementDiagram
    direction RL # hi
    functionalRequirement "safety trip":::critical { # first
        id   : REQ-001
        text : "Trigger # when %%
}
safety trip" # note
        risk : medium
        verifyMethod: analysis
    } # notes
    element probe {
        type: unit test
        docRef: "tests/signal.rs"
    }
    "safety trip" <- verifies - "probe"  # before
    classDef critical fill:#faa, stroke:#fc0
    style "safety trip", probe fill:#ffaa33, stroke:#cdf
    class "safety trip",probe critical
"#
    .replace('\n', "\r\n")
}

#[test]
fn starter_dispatches_in_native_case_and_lowercase() {
    for text in [
        SAMPLE.to_string(),
        SAMPLE.replace("requirementDiagram", "requirementdiagram"),
    ] {
        assert_eq!(title(Format::Mermaid, &text), Some("Requirements"));
        let p = plan(&text);
        assert_eq!(p.requirements, 2);
        assert_eq!(p.nodes[1].record.kind, "Performance Requirement");
        assert_eq!(p.nodes[2].record.values[1], "Design 4.2");
        assert_eq!(p.coverage(0, "verifies").collect::<Vec<_>>(), [2]);
        assert_eq!(p.coverage(1, "verifies").count(), 0);
        assert_eq!(p.coverage(1, "satisfies").count(), 1);
        assert!(parse(Format::Mermaid, &text).is_ok());
        native(&text);
    }
}

#[test]
fn rename_edits_declaration_relationships_and_class_lists_but_not_mentions() {
    let s = mixed();
    let p = plan(&s);
    let mut r = p.nodes[0].record.clone();
    r.name = "Sécurité 1".into();
    let t = p.revise(&s, 0, &r);
    assert_eq!(t, s.replace("\"safety trip\"", "\"Sécurité 1\""));
    assert_eq!(plan(&t).name(0), "Sécurité 1");
    native(&t);
}

#[test]
fn mixed_quoting_and_class_shorthand_do_not_rename_the_class() {
    let s = format!(
        "{BLANK}  r - contains -> \"e\"\n  classDef e fill:#dedede\n  e:::e\n  class e e\n"
    );
    let p = plan(&s);
    let mut e = p.nodes[1].record.clone();
    e.name = "Source-1".into();
    let t = p.revise(&s, 1, &e);
    assert!(t.contains("element \"Source-1\" {"));
    assert!(t.contains("r - contains -> \"Source-1\""));
    assert!(t.contains("classDef e fill:#dedede"));
    assert!(t.contains("\"Source-1\":::e"));
    assert!(t.contains("class \"Source-1\" e"));
    assert_eq!(plan(&t).name(1), e.name);
    native(&t);
}

#[test]
fn reverse_syntax_keeps_arrow_spacing_and_moves_the_endpoints() {
    let s = mixed();
    let p = plan(&s);
    assert_eq!(
        p.links[0].relation,
        Relation {
            from: 1,
            to: 0,
            verb: "verifies"
        }
    );
    let relation = Relation {
        from: 0,
        to: 1,
        verb: "refines",
    };
    let t = p.relationship(&s, Some(0), relation);
    assert_eq!(
        t,
        s.replace(
            "\"safety trip\" <- verifies - \"probe\"",
            "\"probe\" <- refines - \"safety trip\""
        )
    );
    assert_eq!(plan(&t).links[0].relation, relation);
    native(&t);
}

#[test]
fn field_changes_preserve_crlf_comments_and_multiline_boundaries() {
    let s = mixed();
    let p = plan(&s);
    let mut r = p.nodes[0].record.clone();
    assert_eq!(p.revise(&s, 0, &r), s);
    r.kind = "Design Constraint";
    r.values[1] = "Stop at 20%\n} is plain text".into();
    r.values[2] = "High".into();
    let t = p.revise(&s, 0, &r);
    let expected = s
        .replace("functionalRequirement", "designConstraint")
        .replace(
            "Trigger # when %%\r\n}\r\nsafety trip",
            "Stop at 20%\r\n} is plain text",
        )
        .replace("risk : medium", "risk : High");
    assert_eq!(t, expected);
    assert_eq!(plan(&t).nodes[0].record.values, r.values);
    native(&t);
}

#[test]
fn deleting_updates_shared_directives_and_keeps_standalone_comments() {
    let s = mixed();
    let p = plan(&s);
    let t = p.remove(&s, 0.into());
    assert!(t.contains("title: safety trip\r\n"));
    assert!(t.contains("style probe fill:#ffaa33, stroke:#cdf\r\n"));
    assert!(t.contains("class probe critical\r\n"));
    assert!(!t.contains("verifies"));
    let left = plan(&t);
    assert_eq!(left.nodes.len(), 1);
    assert_eq!(left.requirements, 0);
    native(&t);
}

#[test]
fn clearing_text_removes_shadowed_fields_and_retains_trailing_comments() {
    let s = BLANK.replacen(
        "  }",
        "    text: unused\n    text: \"current\" # keep\n  }",
        1,
    );
    let p = plan(&s);
    let mut r = p.nodes[0].record.clone();
    r.values[1] = "next".into();
    assert_eq!(p.revise(&s, 0, &r), s.replace("current", "next"));
    r.values[1].clear();
    let out = p.revise(&s, 0, &r);
    assert_eq!(out, BLANK.replacen("  }", "    # keep\n  }", 1));
    assert!(plan(&out).nodes[0].record.values[1].is_empty());
}

#[test]
fn add_missing_fields_uses_local_indent_and_record_kind() {
    let p = plan(BLANK);
    let mut r = p.nodes[0].record.clone();
    r.values = ["REQ-01", "Enable at 2%", "Low", "Demonstration"].map(String::from);
    let s = p.revise(BLANK, 0, &r);
    assert!(s.contains("      id: REQ-01\n      text: \"Enable at 2%\"\n      risk: Low\n      verifyMethod: Demonstration\n  }"));
    let mut e = p.nodes[1].record.clone();
    e.values[0] = "Test rig".into();
    e.values[1] = "document #1".into();
    let t = plan(&s).revise(&s, 1, &e);
    assert_eq!(plan(&t).nodes[1].record.values, e.values);
    native(&t);
}

#[test]
fn create_verifying_element_and_link_in_one_revision() {
    let p = plan(SAMPLE);
    let mut e = p.nodes[3].record.clone();
    e.name = "Reset bench".into();
    let t = p.create(SAMPLE, &e, Some(("verifies", 1)));
    assert!(t.ends_with("    \"Reset bench\" - verifies -> \"Reset delay\"\n"));
    let result = plan(&t);
    assert_eq!(result.nodes.len(), 5);
    assert_eq!(result.coverage(1, "verifies").count(), 1);
    assert_eq!(result.links.last().unwrap().relation.from, 4);
    native(&t);
}

#[test]
fn suggestions_duplicates_and_coverage_follow_semantic_direction() {
    let p = plan(SAMPLE);
    assert_eq!(p.suggest(3, 0).verb, "verifies");
    assert_eq!(p.suggest(2, 1).verb, "satisfies");
    assert_eq!(p.suggest(0, 1).verb, "refines");
    assert_eq!(p.suggest(0, 2).verb, "traces");
    let same = p.links[0].relation;
    assert!(p.duplicate(None, same));
    assert!(!p.duplicate(Some(0), same));
    assert!(!p.duplicate(
        None,
        Relation {
            verb: "verifies",
            ..same
        }
    ));
    let reversed = p.relationship(
        SAMPLE,
        Some(2),
        Relation {
            from: 0,
            to: 3,
            verb: "verifies",
        },
    );
    assert_eq!(plan(&reversed).coverage(0, "verifies").count(), 0);
}

#[test]
fn direction_is_replaced_in_place_or_inserted_after_the_header() {
    let s = mixed();
    let t = plan(&s).orient(&s, "BT");
    assert_eq!(t, s.replace("direction RL", "direction BT"));
    let out = plan(BLANK).orient(BLANK, "LR");
    assert_eq!(out, BLANK.replacen('\n', "\n  direction LR\n", 1));
    native(&out);
}

#[test]
fn validation_rejects_conflicting_names_ids_and_unescaped_quotes() {
    let p = plan(SAMPLE);
    let old = p.nodes[1].record.clone();
    assert_eq!(p.validate(Some(1), &old), Ok(()));
    let mut changed = old.clone();
    changed.name = p.name(0).into();
    assert!(p.validate(Some(1), &changed).is_err());
    changed = old.clone();
    changed.values[0] = p.nodes[0].record.values[0].clone();
    assert!(p.validate(Some(1), &changed).is_err());
    changed = old;
    changed.values[1] = "a \"quote\"".into();
    assert!(p.validate(Some(1), &changed).is_err());
}

#[test]
fn duplicate_names_and_undeclared_targets_never_produce_partial_boards() {
    for s in [
        format!("{BLANK}  element r {{\n  }}\n"),
        format!("{BLANK}  requirement r {{\n  }}\n"),
        format!("{BLANK}  r - traces -> absent\n"),
    ] {
        assert!(Plan::read(&s).is_err(), "{s}");
    }
}

#[test]
fn all_types_and_relationships_round_trip_through_the_native_grammar() {
    let mut s = "requirementDiagram".to_owned();
    for (i, (kind, _)) in TYPES.into_iter().enumerate() {
        let r = Record {
            name: format!("Req {i}"),
            kind,
            values: [const { String::new() }; 4],
        };
        s = plan(&s).create(&s, &r, None);
        assert_eq!(plan(&s).nodes[i].record.kind, kind);
    }
    for (k, (verb, _)) in VERBS.into_iter().enumerate() {
        let relation = Relation {
            from: k % 5,
            to: (k + 1) % 6,
            verb,
        };
        s = plan(&s).relationship(&s, None, relation);
        assert_eq!(plan(&s).links[k].relation, relation);
    }
    native(&s);
}

#[test]
fn coverage_add_and_keyboard_trace_choose_real_neighbors() {
    let mut surface = Requirements::read(SAMPLE).unwrap();
    surface.evidence(1, "verifies");
    assert!(matches!(
        surface.form,
        Some(Form::Link {
            draft: Relation {
                from: 3,
                to: 1,
                verb: "verifies"
            },
            ..
        })
    ));
    surface.cancel();
    surface.trace(1.into(), false);
    assert_eq!(surface.selected(), Some(Pick::Link(1)));
    surface.trace(Pick::Link(1), false);
    assert_eq!(surface.selected(), Some(2.into()));
    surface.step(true);
    assert_eq!(surface.selected(), Some(3.into()));
    surface.step(true);
    assert_eq!(surface.selected(), Some(0.into()));
}

#[test]
fn interleaved_declarations_keep_their_fields_and_referenced_keyword_names() {
    let s = "requirementDiagram\n  element probe {\n    type: Rig\n  }\n  requirement r {\n    id: R1\n  }\n  probe - verifies -> r\n";
    let p = plan(s);
    assert_eq!(p.name(0), "r");
    assert_eq!(p.name(1), "probe");
    let mut e = p.nodes[1].record.clone();
    e.name = "direction".into();
    e.values[0] = "Bench".into();
    let t = p.revise(s, 1, &e);
    assert_eq!(
        t,
        s.replace("probe", "\"direction\"").replace("Rig", "Bench")
    );
    let changed = plan(&t);
    assert_eq!(changed.coverage(0, "verifies").next(), Some(0));
    native(&t);
}

#[test]
fn one_link_can_change_without_losing_parallel_links_or_shared_targets() {
    let s =
        format!("{BLANK}  e - verifies -> r\n  r <- satisfies - e\n  style e, r, e fill:#ccc\n");
    let p = plan(&s);
    let t = p.remove(&s, Pick::Link(0));
    assert_eq!(t, s.replace("  e - verifies -> r\n", ""));
    let t = plan(&t).remove(&t, 1.into());
    assert_eq!(
        t,
        "requirementDiagram\n  requirement r {\n  }\n  style r fill:#ccc\n"
    );
    assert_eq!(plan(&t).links.len(), 0);
}

#[test]
fn coverage_filters_only_count_direct_incoming_relationships() {
    let p = plan(SAMPLE);
    let n = p.requirements;
    use coverage::Filter::*;
    let count = |filter: coverage::Filter| (0..n).filter(|&i| filter.matches(&p, i)).count();
    assert_eq!(
        [
            count(All),
            count(Verification),
            count(Design),
            count(HighRisk)
        ],
        [2, 1, 0, 1]
    );
}

#[test]
fn entering_a_matrix_cell_needs_a_second_event_to_apply_a_relationship() {
    use egui::{Event, Key, Modifiers};
    let mut editor = Requirements::read(SAMPLE).unwrap();
    let ctx = egui::Context::default();
    let colors = AppPalette::for_appearance(little_clip_core::config::WorkbenchAppearance::Dark);
    let mut view = View::default();
    view.matrix = true;
    editor.evidence(1, "verifies");
    assert!(editor.owns_escape());
    let mut committed = None;
    for frame in 0..2 {
        let mut input = egui::RawInput::default();
        input.events.push(Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        ctx.run_ui(input, |ui| {
            if let Some(next) = editor.show(ui, SAMPLE, &colors, &mut view) {
                committed = Some(next);
            }
        })
        .textures_delta
        .clear();
        if frame == 0 {
            assert!(committed.is_none());
            assert!(editor.owns_escape());
        }
    }
    let t = committed.expect("confirming Enter should propose the edit");
    assert_eq!(plan(&t).coverage(1, "verifies").count(), 1);
    assert!(!editor.owns_escape());
    editor.evidence(1, "verifies");
    editor.cancel();
    assert!(!editor.owns_escape());
}

#[test]
fn toolbar_link_starts_with_a_gap_and_honors_a_selected_source() {
    let mut surface = Requirements::read(SAMPLE).unwrap();
    surface.new_link();
    let Some(Form::Link { draft, .. }) = surface.form else {
        panic!()
    };
    assert_eq!(draft, surface.plan.suggest(3, 1));
    surface.cancel();
    surface.select(2.into());
    surface.new_link();
    let Some(Form::Link { draft, .. }) = surface.form else {
        panic!()
    };
    assert_eq!(draft.from, 2);
    assert_ne!(draft.to, draft.from);
    assert!(!surface.plan.duplicate(None, draft));
}
