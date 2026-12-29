use super::*;
use crate::text_editor::builder::tests::render;

const REVIEW: &str = include_str!("../../../../../../docs/examples/diagrams/activity.puml");

fn checked(s: &str) -> Flow {
    let model = Flow::read(s).unwrap_or_else(|error| panic!("{error}\n{s}"));
    render(Format::Plantuml, s);
    model
}

#[test]
fn dispatch_is_bounded_and_ignores_messages_comments_actors_and_notes() {
    assert!(matches(REVIEW));
    assert!(matches("@startuml\n#88BBFF:Téstez;\n@enduml"));
    assert!(matches("if (valid?) then (yes)\n:Save;\nendif"));
    assert!(matches("|Review|\nstart\n:Read;\nstop"));
    assert!(matches("(*) --> \"Legacy\""));
    for s in [
        ":Customer: --> (Start)",
        "@startuml\nA -> B: start\nalt a\nelse\nend\n@enduml",
        "@startuml\nnote right of Test\nstart\nend note\nA -> B: stop",
        "/' activity\nstart\n:Action;\n'/\n[*] --> Stop",
        "actor Buyer\n:Submit: --> (Checkout)",
        "component [A]\n[A] --> [B]",
    ] {
        assert!(!matches(s), "{s}");
    }
    assert!(!matches(&format!("{}start", "' comment\n".repeat(200))));
    assert!(!matches(&format!("'{}\nstart", "ø".repeat(15000))));
}

#[test]
fn move_in_and_out_of_a_branch_keeps_the_whole_block_and_focus() {
    let flow = checked(REVIEW);
    let step = &flow.steps[2];
    let [yes, no] = step.arms[..] else { panic!() };
    assert_eq!(flow.paths[yes].items, [3, 4]);
    assert_eq!(flow.paths[no].items, [5]);
    assert!(
        flow.relocate(REVIEW, 2, Gap { path: no, index: 0 })
            .is_err()
    );
    assert!(flow.relocate(REVIEW, 3, Gap { path: 0, index: 0 }).is_err());
    let (body, anchor) = flow
        .relocate(
            REVIEW,
            1,
            Gap {
                path: yes,
                index: 1,
            },
        )
        .unwrap();
    let expected = REVIEW
        .replace(":Open request;\n", "")
        .replace("  :Merge change;", "  :Open request;\n  :Merge change;");
    assert_eq!(body, expected);
    let flow = checked(&body);
    let target = flow.resolve(anchor.unwrap()).unwrap();
    assert_eq!(flow.label(&body, target), "Open request");
    let Target::Step(index) = target else {
        panic!()
    };
    let (original, _) = flow
        .relocate(&body, index, Gap { path: 0, index: 1 })
        .unwrap();
    assert_eq!(original, REVIEW);
}

#[test]
fn decisions_keep_original_spelling_comments_and_line_endings() {
    let doc = "@startuml\r\n' draft\r\nstart\r\nif (pack(x)?) then;\r\n\t#F0ABCD:Trí;\r\nelse\r\n\t:B;\r\nendif\r\nstop\r\n@enduml";
    let flow = checked(doc);
    let arm = Target::Path(1);
    let (named, anchor) = flow.change(doc, arm, &["oui".into()]).unwrap();
    assert_eq!(named, doc.replace("then;", "then (oui);"));
    let flow = checked(&named);
    assert_eq!(flow.resolve(anchor.unwrap()), Some(arm));
    let (more, anchor) = flow
        .branch(
            &named,
            1,
            false,
            &edit::NewStep {
                label: "Another option?".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let flow = checked(&more);
    assert_eq!(flow.resolve(anchor.unwrap()), Some(Target::Path(2)));
    assert!(more.contains("elseif (Another option?) then (yes)\r\nelse"));
    assert_eq!(flow.remove_path(&more, 2).unwrap().0, named);
    let (renamed, _) = flow
        .change(&more, Target::Step(2), &["Essai!".into()])
        .unwrap();
    assert_eq!(renamed, more.replace("Trí", "Essai!"));
    checked(&renamed);
}

#[test]
fn templates_appear_in_the_expected_slot_and_render_natively() {
    let original = "@startuml\nstart\n:Build;\nstop\n@enduml\n";
    let flow = checked(original);
    for kind in [Action, Decision, Switch, Fork, Split, While, Repeat, Group] {
        let (doc, anchor) = flow
            .insert(
                original,
                flow.before(2),
                kind,
                &edit::NewStep {
                    label: "Review".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        let edited = checked(&doc);
        assert_eq!(edited.steps[2].kind, kind);
        assert_eq!(edited.resolve(anchor.unwrap()), Some(Target::Step(2)));
        assert_eq!(edited.remove(&doc, 2).unwrap().0, original);
        let map = map::Map::layout(&edited, &doc);
        for id in 0..edited.steps.len() {
            let t = Target::Step(id);
            let rect = map.focus(t).unwrap();
            assert_eq!(map.hit(rect.center()), Some(t), "{kind:?}");
        }
    }
}

#[test]
fn invalid_or_ambiguous_sources_do_not_get_partial_controls() {
    for s in [
        "start\nif (yes) then\n:A;",
        "start\nfork\n:A;\nendif",
        "start\nif (yes) then\nelse\nelseif (yes) then\nendif",
        "start\nswitch (x)\n:A;\nendswitch",
        "start\n!include other.puml\nstop",
        "@startuml\nstart\n@enduml\n@startuml\nstart\n@enduml",
        "start\n(*) --> \"Legacy\"",
        "start\nrepeat\nendwhile",
    ] {
        assert!(Flow::read(s).is_err(), "{s}");
    }
    assert!(Flow::read(&":A;\n".repeat(500)).is_err());
    assert!(Flow::read(&"if (a) then\n".repeat(18)).is_err());
}

#[test]
fn a_lane_assignment_changes_only_the_selected_action() {
    let flow = checked(REVIEW);
    let (first, focus) = flow.assign(REVIEW, 4, "Intake").unwrap();
    assert_eq!(first, REVIEW.replace("start\n", "|Intake|\nstart\n"));
    let flow = checked(&first);
    assert_eq!(flow.resolve(focus.unwrap()), Some(Target::Step(4)));
    let (assigned, focus) = flow.assign(&first, 4, "Review").unwrap();
    let flow = checked(&assigned);
    assert_eq!(flow.lane(&assigned, 4), Some("Review"));
    for other in [1, 3, 5, 6] {
        assert_eq!(flow.lane(&assigned, other), Some("Intake"));
    }
    assert_eq!(flow.resolve(focus.unwrap()), Some(Target::Step(4)));
    let (renamed, focus) = flow.rename_lane(&assigned, 5, "Ops").unwrap();
    assert_eq!(renamed, assigned.replace("|Intake|", "|Ops|"));
    let flow = checked(&renamed);
    assert_eq!(flow.resolve(focus.unwrap()), Some(Target::Step(5)));
    assert!(!flow.movable(2));
    assert!(flow.rename_lane(&renamed, 3, "Review").is_err());
}

#[test]
fn attributes_use_active_stereotypes_preserving_comments_and_unrelated_tags() {
    let doc = "@startuml\nstart\n:Read; <<input>> <<#A9D7FF>>\n' retain\n:Write;\nstop\n@enduml";
    let flow = checked(doc);
    let style = flow.steps[1].style.as_ref().unwrap();
    assert_eq!(style.shape(doc), "input");
    let no_color = style.write(doc, &style.color, "");
    assert_eq!(no_color, doc.replace(" <<#A9D7FF>>", ""));
    let color = style.write(doc, &style.color, "#FFE3A7");
    assert_eq!(color, doc.replace("#A9D7FF", "#FFE3A7"));
    checked(&color);
    let input = style.write(doc, &style.shape, "procedure");
    assert_eq!(input, doc.replace("input", "procedure"));
    let style = flow.steps[2].style.as_ref().unwrap();
    let output = style.write(doc, &style.shape, "output");
    assert_eq!(output, doc.replace(":Write;", ":Write; <<output>>"));
    checked(&output);
}

#[test]
fn nested_loops_keep_entry_return_and_exit_labels_with_stable_append_slots() {
    let s = "@startuml\nstart\nwhile (more?)\n  :Read;\n  backward :refresh;\nendwhile\nrepeat :Request;\n  :Try;\nrepeat while (again?)\nstop\n@enduml";
    let flow = checked(s);
    let (edited, _) = flow
        .change(
            s,
            Target::Step(1),
            &["more?".into(), "yes".into(), "done".into(), "reread".into()],
        )
        .unwrap();
    assert!(edited.contains("while (more?) is (yes)"));
    assert!(edited.contains("backward :reread;\nendwhile (done)"));
    let flow = checked(&edited);
    let (next, _) = flow
        .change(
            &edited,
            Target::Step(3),
            &["again?".into(), "yes".into(), "no".into(), "Send".into()],
        )
        .unwrap();
    assert!(next.contains("repeat :Send;"));
    assert!(next.contains("repeat while (again?) is (yes) not (no)"));
    let flow = checked(&next);
    let (inserted, _) = flow
        .insert(
            &next,
            Gap { path: 1, index: 1 },
            Action,
            &edit::NewStep {
                label: "Update".into(),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(inserted.contains(":Update;\n  backward :reread;"));
    checked(&inserted);
}

#[test]
fn moving_an_action_preserves_its_arrow_and_attached_note() {
    let s = "@startuml\nstart\n:Check;\n-> valid;\n:Upload;\nnote right: retain\n:Report;\nstop\n@enduml";
    let flow = checked(s);
    assert_eq!(flow.steps[2].attribute(s, "Arrow"), Some("valid"));
    let (moved, anchor) = flow.relocate(s, 2, flow.before(4)).unwrap();
    assert!(moved.contains(":Report;\n-> valid;\n:Upload;\nnote right: retain\nstop"));
    let flow = checked(&moved);
    assert_eq!(flow.resolve(anchor.unwrap()), Some(Target::Step(3)));
    let (updated, _) = flow
        .change(&moved, Target::Step(3), &["Upload".into(), "done".into()])
        .unwrap();
    assert_eq!(updated, moved.replace("valid", "done"));
}

#[test]
fn action_wrap_is_atomic_and_preserves_mixed_content_and_utf8() {
    let source = "@startuml\r\nstart\r\n:部署;\r\nstop\r\n@enduml";
    let flow = checked(source);
    let (wrapped, focus) = flow
        .wrap(
            source,
            1,
            Decision,
            &edit::NewStep {
                label: "Ready?".into(),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        wrapped,
        source.replace(
            ":部署;",
            "if (Ready?) then (yes)\r\n  :部署;\r\nelse (no)\r\nendif"
        )
    );
    let flow = checked(&wrapped);
    assert_eq!(flow.resolve(focus.unwrap()), Some(Target::Step(1)));
    assert!(
        flow.change(&wrapped, Target::Step(2), &["B;\nstop".into()])
            .is_err()
    );
    let (copy, _) = flow.duplicate(&wrapped, 1).unwrap();
    assert_eq!(copy.matches("if (Ready?)").count(), 2);
    checked(&copy);
}

#[test]
fn sibling_drag_exchanges_actions_but_never_labels_or_switches() {
    let source = REVIEW.replace('\n', "\r\n");
    let flow = checked(&source);
    let (edited, focus) = flow.exchange(&source, 1, 2).unwrap();
    assert!(edited.contains("then (yes)\r\n  :Return diagnostics;\r\nelse (no)\r\n  :Request review;\r\n  :Merge change;"));
    let flow = checked(&edited);
    assert_eq!(flow.resolve(focus.unwrap()), Some(Target::Path(2)));
    assert_eq!(flow.exchange(&edited, 2, 1).unwrap().0, source);
    assert!(flow.exchange(&edited, 0, 1).is_err());
    let lanes = REVIEW
        .replace("start\n", "|Staff|\nstart\n")
        .replace("else (no)\n", "else (no)\n  |Customer|\n");
    let flow = checked(&lanes);
    assert!(flow.exchange(&lanes, 1, 2).is_err());
}

#[test]
fn a_complete_nested_decision_is_created_in_one_edit() {
    let spec = edit::NewStep {
        label: "Final?".into(),
        primary: "Publish".into(),
        secondary: "Queue".into(),
    };
    let flow = checked(REVIEW);
    let (next, focus) = flow
        .insert(REVIEW, flow.before(4), Decision, &spec)
        .unwrap();
    assert_eq!(next,REVIEW.replace("  :Merge change;","  if (Final?) then (yes)\n    :Publish;\n  else (no)\n    :Queue;\n  endif\n  :Merge change;"));
    let flow = checked(&next);
    assert_eq!(flow.resolve(focus.unwrap()), Some(Target::Step(4)));
    assert!(!flow.can_exchange(1, flow.steps[4].arms[0]));
    let (next, focus) = flow
        .branch(
            &next,
            4,
            false,
            &edit::NewStep {
                label: "Blocked?".into(),
                primary: "Hold".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let flow = checked(&next);
    let Target::Path(selected) = flow.resolve(focus.unwrap()).unwrap() else {
        panic!()
    };
    assert_eq!(flow.label(&next, Target::Path(selected)), "Blocked?");
    assert_eq!(
        flow.label(&next, Target::Step(flow.paths[selected].items[0])),
        "Hold"
    );
    let map = map::Map::layout(&flow, &next);
    let nodes = flow
        .steps
        .iter()
        .enumerate()
        .map(|(i, _)| map.focus(Target::Step(i)).unwrap())
        .collect::<Vec<_>>();
    for (i, r) in nodes.iter().enumerate() {
        assert!(map.bounds.contains_rect(*r));
        for other in nodes.iter().skip(i + 1) {
            assert!(!r.intersects(*other));
        }
    }
}

#[test]
fn an_empty_new_block_has_a_hit_target_in_each_path() {
    let flow = checked(REVIEW);
    let spec = edit::NewStep {
        label: "Need more work?".into(),
        ..Default::default()
    };
    for kind in [Decision, Fork, Split, Switch, While, Repeat, Group] {
        let (next, _) = flow.insert(REVIEW, flow.before(1), kind, &spec).unwrap();
        let flow = checked(&next);
        let map = map::Map::layout(&flow, &next);
        for &arm in &flow.steps[1].arms {
            let slot = map.slots.iter().find(|slot| slot.gap.path == arm).unwrap();
            assert!(slot.empty);
            assert_eq!(
                map.closest(slot.rect.center(), false).unwrap().gap,
                slot.gap
            );
        }
    }
}
