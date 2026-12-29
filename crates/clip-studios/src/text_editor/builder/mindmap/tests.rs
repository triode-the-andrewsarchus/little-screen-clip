use super::*;
pub(super) const IDEAS: &str =
    include_str!("../../../../../../docs/examples/diagrams/ideas.mermaid");
fn checked(s: &str) -> Tree {
    let tree = Tree::read(s).unwrap_or_else(|error| panic!("{s}\n{error}"));
    super::super::tests::render(Format::Mermaid, s);
    tree
}
#[test]
fn reparent_preserves_multilevel_branches_decorations_comments_and_endings() {
    let s = "mindmap\r\n  root((Root))\r\n    ab[Alpha]\r\n      ::icon(fa fa-book)\r\n      :::hot\r\n      Child\r\n        Leaf\r\n    %% retained\r\n    Beta\r\n      End\r\n";
    let tree = checked(s);

    let (after, cursor) = tree.apply(s, Change::Move { from: 1, parent: 4 }).unwrap();
    assert_eq!(
        after,
        "mindmap\r\n  root((Root))\r\n    %% retained\r\n    Beta\r\n      End\r\n      ab[Alpha]\r\n        ::icon(fa fa-book)\r\n        :::hot\r\n        Child\r\n          Leaf\r\n"
    );
    let tree = checked(&after);
    assert_eq!(cursor.selected, 3);
    assert_eq!(tree.topics[3].parent, Some(1));
    assert_eq!(tree.topics[5].parent, Some(4));
    assert!(
        tree.apply(&after, Change::Move { from: 1, parent: 4 })
            .is_err()
    );
    assert!(
        tree.apply(&after, Change::Move { from: 0, parent: 1 })
            .is_err()
    );
    let (up, _) = tree
        .apply(&after, Change::Move { from: 3, parent: 0 })
        .unwrap();
    assert!(up.ends_with("    ab[Alpha]\r\n      ::icon(fa fa-book)\r\n      :::hot\r\n      Child\r\n        Leaf\r\n"));
    checked(&up);
}
#[test]
fn all_shapes_keep_ids_and_explicit_title_ranges() {
    let mut tree = checked(IDEAS);
    tree.select(1);
    for form in 0..FORMS.len() {
        let (changed, _) = tree.apply(IDEAS, Change::Shape(form)).unwrap();
        let next = checked(&changed);
        assert_eq!(next.topics[1].form, form);
        assert_eq!(next.topics[1].name, "Inspect");
    }
    tree.select(0);
    assert!(tree.apply(IDEAS, Change::Shape(0)).is_err());
    let (renamed, _) = tree.apply(IDEAS, Change::Rename("作業")).unwrap();
    assert!(renamed.contains("root((作業))"));
    checked(&renamed);
}
#[test]
fn sibling_reorder_and_insert_work_on_whole_topics() {
    let mut tree = Tree::read(IDEAS).unwrap();

    tree.select(1);
    let (draft, cursor) = tree.apply(IDEAS, Change::Reorder(true)).unwrap();
    let moved = checked(&draft);
    assert_eq!(moved.topics[1].name, "Edit");
    assert_eq!(moved.topics[5].name, "Preview");
    assert_eq!(cursor.selected, 4);

    for (sibling, parent) in [(true, 0), (false, 1)] {
        let (added, cursor) = tree
            .apply(
                IDEAS,
                Change::Add {
                    sibling,
                    name: "Search",
                    form: 0,
                    again: true,
                },
            )
            .unwrap();
        let mut next = checked(&added);
        next.restore(cursor);
        assert_eq!(next.selected, 4);
        assert_eq!(next.topics[4].parent, Some(parent));
        assert!(matches!(
            next.editor,
            Some(Draft {
                intent: Intent::Sibling,
                ..
            })
        ));
    }
}

#[test]
fn quoted_and_markdown_labels_are_never_reconstructed_from_sanitized_text() {
    let s = "---\ntitle: Notes\n---\nmindmap\n  root((Root))\n    q[\"A (B)\"]\n      :::accent\n    r[\"`**Plan**`\"]\n      ::icon(star)\n    C";
    let mut tree = checked(s);
    tree.select(1);
    assert_eq!(tree.topics[1].id, "q");
    let (changed, _) = tree.apply(s, Change::Rename("Refine [part 2]")).unwrap();
    assert_eq!(changed, s.replace("A (B)", "Refine [part 2]"));
    assert_eq!(checked(&changed).topics[1].name, "Refine [part 2]");
    tree.select(2);
    assert!(tree.apply(s, Change::Rename("simplify")).is_err());
    let (hex, _) = tree.apply(s, Change::Shape(6)).unwrap();
    assert_eq!(hex, s.replace("r[\"`**Plan**`\"]", "r{{\"`**Plan**`\"}}"));
    let tree = checked(&hex);
    let (moved, _) = tree
        .apply(&hex, Change::Move { from: 2, parent: 3 })
        .unwrap();
    assert!(moved.ends_with("    C\n      r{{\"`**Plan**`\"}}\n        ::icon(star)"));
    assert!(checked(&moved).topics[3].text.is_none());
}

#[test]
fn lifted_branch_keeps_crlf_without_gaining_a_final_newline() {
    let s = "mindmap\r\n  Root\r\n    A\r\n      B\r\n        C\r\n      D\r\n    E";
    let mut tree = checked(s);
    tree.select(2);
    let (lifted, cursor) = tree.apply(s, Change::Promote).unwrap();
    let mut next = checked(&lifted);
    next.restore(cursor);
    assert_eq!(
        lifted,
        "mindmap\r\n  Root\r\n    A\r\n      D\r\n    B\r\n      C\r\n    E"
    );
    assert_eq!(next.selected, 3);
    let (back, _) = next
        .apply(&lifted, Change::Move { from: 3, parent: 1 })
        .unwrap();
    assert_eq!(
        back,
        "mindmap\r\n  Root\r\n    A\r\n      D\r\n      B\r\n        C\r\n    E"
    );
    assert!(next.apply(&lifted, Change::Promote).is_err());
    let (pruned, _) = next.apply(&lifted, Change::Remove).unwrap();
    assert_eq!(pruned, "mindmap\r\n  Root\r\n    A\r\n      D\r\n    E");
    next.select(5);
    let (extended, _) = next
        .apply(
            &lifted,
            Change::Add {
                sibling: false,
                name: "One [1]",
                form: 2,
                again: false,
            },
        )
        .unwrap();
    assert_eq!(extended, format!("{lifted}\r\n      [\"One [1]\"]"));
    assert_eq!(checked(&extended).topics[6].name, "One [1]");
}

#[test]
fn edits_transfer_folds_selection_and_isolated_branch_by_position() {
    let mut tree = Tree::read(IDEAS).unwrap();
    tree.fold(4);
    tree.fold(7);
    tree.isolate(1);
    tree.details = true;
    let (s, cursor) = tree.apply(IDEAS, Change::Reorder(true)).unwrap();
    let mut next = checked(&s);
    next.restore(cursor);
    assert!(next.details);
    assert_eq!((next.root, next.selected), (4, 4));
    assert!(next.topics[1].folded && next.topics[7].folded);
    let (draft, cursor) = next.apply(&s, Change::Remove).unwrap();
    let mut short = checked(&draft);
    short.restore(cursor);
    assert_eq!((short.root, short.selected), (0, 0));
    assert_eq!(short.results(), vec![0, 1, 4]);
    assert_eq!(short.topics[4].name, "Share");
}

#[test]
fn every_legal_drag_selects_the_moved_topic_and_its_intended_parent() {
    let tree = Tree::read(IDEAS).unwrap();
    for from in 1..tree.topics.len() {
        for parent in 0..tree.topics.len() {
            if tree.target(from, parent).is_err() {
                continue;
            }
            let (draft, cursor) = tree.apply(IDEAS, Change::Move { from, parent }).unwrap();
            let mut next = Tree::read(&draft).unwrap();
            next.restore(cursor);
            let moved = &next.topics[next.selected];
            assert_eq!(moved.name, tree.topics[from].name);
            assert_eq!(
                next.topics[moved.parent.unwrap()].name,
                tree.topics[parent].name
            );
            assert_eq!(moved.end - next.selected, tree.topics[from].end - from);
        }
    }
}

#[test]
fn branch_colors_follow_the_root_order_and_cover_each_descendant() {
    let source = include_str!("../../../../../../docs/examples/diagrams/field-study.mermaid");
    let tree = Tree::read(source).unwrap();
    let root = &tree.topics[0];
    assert_eq!(root.ink, 0);
    assert_eq!(root.children.len(), 4);
    for (ordinal, &child) in root.children.iter().enumerate() {
        let branch = &tree.topics[child..tree.topics[child].end];
        assert!(branch.iter().all(|topic| topic.ink == ordinal + 1));
    }
}

#[test]
fn arrows_follow_the_visible_wings_and_search_reaches_hidden_topics() {
    let mut tree = Tree::read(IDEAS).unwrap();
    tree.fold_branches(true);
    assert_eq!(tree.results(), vec![0, 1, 4, 7]);
    let plan = Plan::new(&tree.topics, 0);
    assert_eq!(tree.navigate(&plan, Key::ArrowLeft), Some(4));
    assert_eq!(tree.navigate(&plan, Key::ArrowRight), Some(1));
    tree.select(1);
    assert_eq!(tree.navigate(&plan, Key::ArrowDown), Some(4));
    assert_eq!(tree.navigate(&plan, Key::ArrowLeft), Some(0));
    tree.isolate(1);
    assert_eq!(tree.results(), vec![1, 2, 3]);
    tree.filter = "ClIPboArd".into();
    assert_eq!(tree.results(), vec![8]);
    tree.jump(8);
    assert_eq!(tree.root, 0);
    assert!(!tree.topics[7].folded);
    assert!(tree.topics[4].folded);
    tree.cancel();
    assert_eq!(tree.results(), vec![0, 1, 2, 3, 4, 7, 8, 9]);
}

#[test]
fn deletion_and_rename_fail_closed_on_ambiguous_source() {
    let s = "mindmap\n  Root\n    A\n      %% Comment\n      Child\n    B\n";
    let mut tree = Tree::read(s).unwrap();
    assert!(tree.apply(s, Change::Remove).is_err());
    tree.select(1);
    assert!(tree.apply(s, Change::Remove).is_err());
    assert!(tree.apply(s, Change::Move { from: 1, parent: 2 }).is_err());
    for text in [
        "",
        "A\nB",
        "[shape]",
        "%% hide",
        "::icon(no)",
        "\"test\"",
        "<br>",
    ] {
        assert!(tree.apply(s, Change::Rename(text)).is_err(), "{text}");
    }
    assert!(Tree::read("mindmap\n  A\n    demo[\"line\n    two\"]").is_err());
}

#[test]
fn repeated_labels_do_not_confuse_selection_and_topic_limit() {
    let s = format!("mindmap\n  Root\n{}", "    A\n      Again\n".repeat(127));
    let mut tree = Tree::read(&s).unwrap();
    tree.select(250);
    let (next, cursor) = tree
        .apply(
            &s,
            Change::Add {
                sibling: true,
                name: "Again",
                form: 0,
                again: false,
            },
        )
        .unwrap();
    let mut tree = Tree::read(&next).unwrap();
    tree.restore(cursor);
    assert_eq!(tree.selected, 251);
    assert_eq!(tree.topics[tree.selected].parent, Some(249));
    assert!(
        tree.apply(
            &next,
            Change::Add {
                sibling: true,
                name: "Again",
                form: 0,
                again: false
            }
        )
        .is_err()
    );
    assert!(Tree::read(&format!("{next}    One too many")).is_err());
}
