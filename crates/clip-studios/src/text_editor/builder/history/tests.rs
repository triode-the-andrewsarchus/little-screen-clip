use super::*;
use crate::text_editor::builder::tests::render;

const RELEASE: &str = include_str!("../../../../../../docs/examples/diagrams/changes.mermaid");

fn check(s: &str) -> History {
    let history = History::read(s).unwrap_or_else(|error| panic!("{error}\n{s}"));
    render(Format::Mermaid, s);
    history
}

#[test]
fn branch_and_commit_gestures_build_different_parent_pairs() {
    let h = check(RELEASE);
    assert_eq!(h.lanes[0].head, Some(4));
    assert_eq!(h.lanes[1].head, Some(5));
    assert_eq!(h.lanes[2].fork, Some(2));
    assert_eq!(h.commits[4].parents, [2, 3]);
    let merge = h.join(RELEASE, Pick::Link(1), 0).unwrap();
    assert_eq!(merge, format!("{RELEASE}    merge editor\n"));
    assert_eq!(check(&merge).commits[6].parents, [4, 5]);
    let pick = h.join(RELEASE, 3.into(), 1).unwrap();
    assert_eq!(
        pick,
        format!("{RELEASE}    checkout editor\n    cherry-pick id: \"Focus\"\n")
    );
    assert_eq!(check(&pick).commits[6].parents, [5, 3]);
    assert!(h.join(RELEASE, Pick::Link(1), 1).is_err());
    assert!(h.join(RELEASE, 3.into(), 2).is_err());
}

#[test]
fn fork_from_history_restores_every_intervening_head() {
    let mut h = check(RELEASE);
    h.select(0.into());
    let fork = h.fork(RELEASE, "old docs");
    let next = check(&fork);
    assert_eq!(next.lanes[next.active].fork, Some(0));
    for (a, b) in h.commits.iter().zip(&next.commits) {
        assert_eq!(a.data.id, b.data.id);
        assert_eq!(a.data.parents, b.data.parents);
        assert_eq!(a.data.branch, b.data.branch);
    }
    let edit = next.commit(&fork, next.active);
    let child = check(&edit);
    assert_eq!(child.commits[6].parents, [0]);
    assert_eq!(child.commits[6].data.branch, "old docs");
    assert!(!child.leaf(0));
    assert!(child.leaf(6));
}

#[test]
fn order_config_accessibility_and_inline_comments_are_not_commands() {
    let s = concat!(
        "---\r\nconfig:\r\n  gitGraph:\r\n    mainBranchName: trunk\r\n",
        "    mainBranchOrder: 8\r\n---\r\ngitGraph TB: %% sideways\r\n",
        "  accDescr {\r\n    branch topic\r\n  }\r\n",
        "  commit 'topic' id: 'start'\r\n  branch 'topic' order: 3 %% topic\r\n",
        "  commit id: 'topic' tag: '100%% complete'\r\n  switch trunk\r\n",
        "  merge topic id: 'merged'\r\n  checkout topic\r\n",
    );
    let h = check(s);
    assert_eq!(h.lanes[0].name, "topic");
    assert_eq!(h.lanes[1].name, "trunk");
    let changed = h.rename(s, 0, "full name");
    assert_eq!(
        changed,
        s.replace("branch 'topic'", "branch 'full name'")
            .replace("merge topic", "merge \"full name\"")
            .replace("checkout topic", "checkout \"full name\"")
    );
    let h = check(&changed);
    let rotated = replace(&changed, h.orientation.clone(), " BT:");
    assert!(rotated.contains("gitGraph BT: %% sideways\r\n"));
    assert_eq!(check(&rotated).direction, "BT");
}

#[test]
fn picking_a_merge_assigns_missing_ids_together_and_respects_the_chosen_parent() {
    let s = "gitGraph:\n  commit id: 'C2'\n  branch topic\n  commit %% unnamed\n  checkout main\n  merge topic";
    let mut h = check(s);
    h.select(2.into());
    h.draft.parent = 1;
    let next = h.join(s, 2.into(), 1).unwrap();
    assert!(next.contains("commit id: \"C4\" %% unnamed"));
    assert!(next.contains("merge topic id: \"C3\"\n"));
    assert!(next.ends_with("  checkout topic\n  cherry-pick id: \"C3\" parent: \"C4\"\n"));
    let picked = check(&next);
    assert_eq!(picked.commits[3].parents, [1, 2]);
    assert!(picked.join(&next, 3.into(), 0).is_err());
}

#[test]
fn renaming_a_commit_updates_pick_and_parent_references_only() {
    let s = concat!(
        "gitGraph\ncommit id: 'root'\nbranch topic\ncommit id: 'a' %% a\n",
        "checkout main\nmerge topic id: 'm' tag: 'a'\ncheckout topic\n",
        "cherry-pick id: 'm' parent: 'a'\ncheckout main\ncherry-pick id: 'a'\n",
    );
    let mut h = check(s);
    h.select(1.into());
    for invalid in ["root", "", "x\" tag: \"oops"] {
        h.draft.name = invalid.to_owned();
        assert!(h.update(s, 1).is_err());
    }
    h.draft.name = "Edit".into();
    let result = patches(s, h.update(s, 1).unwrap().unwrap());
    assert_eq!(
        result,
        s.replace("id: 'a'", "id: 'Edit'")
            .replace("parent: 'a'", "parent: 'Edit'")
    );
    check(&result);
}

#[test]
fn editing_mark_message_and_multiple_tags_preserves_authored_syntax() {
    let s = "gitGraph\n\tcommit 'first'  tag:'one' tag: \"two\" %% note\n";
    let mut h = check(s);
    h.select(0.into());
    h.draft.message = "last".into();
    h.draft.tags = vec![String::new(), "final".into(), "docs".into()];
    h.draft.style = 2;
    let next = patches(s, h.update(s, 0).unwrap().unwrap());
    assert_eq!(
        next,
        "gitGraph\n\tcommit 'last' tag: \"final\" type: HIGHLIGHT tag: \"docs\" %% note\n"
    );
    let h = check(&next);
    assert_eq!(
        replace(&next, h.commits[0].cmd.deletion(&next), ""),
        "gitGraph\n\t%% note\n"
    );
}

#[test]
fn empty_graph_and_inherited_head_can_be_extended_without_fake_commits() {
    let s = "gitGraph";
    let h = History::read(s).unwrap();
    let root = h.commit(s, 0);
    let h = check(&root);
    let topic = h.fork(&root, "topic");
    let h = check(&topic);
    assert!(h.join(&topic, Pick::Link(0), 1).is_err());
    assert_eq!(patches(&topic, h.remove_lane(&topic, 1).unwrap()), root);
    assert!(!h.leaf(0));
}

#[test]
fn ambiguous_or_oversized_sources_are_not_rewritten() {
    for s in [
        "gitGraph\ncommit id: 'x'\ncommit id: 'x'\n",
        "gitGraph\ncommit id: 'old' id: 'new'\n",
        "gitGraph\ncommit 'one\ntwo'\n",
        "gitGraph\nbranch missing\ncheckout unknown\n",
        "gitGraph\ncommit type: REVERSE type: HIGHLIGHT\n",
    ] {
        assert!(History::read(s).is_err(), "{s}");
    }
    assert!(History::read(&format!("gitGraph\n{}", "commit\n".repeat(MAX_COMMITS + 1))).is_err());
}

#[test]
fn moving_a_lane_changes_order_only_and_leaves_repeated_moves_editable() {
    let h = check(RELEASE);
    let down = h.reorder(RELEASE, 1, 2).unwrap();
    assert_eq!(
        down,
        RELEASE.replace("branch editor", "branch editor order: 1")
    );
    let next = check(&down);
    assert_eq!(next.lanes[1].name, "hotfix");
    assert_eq!(next.lanes[2].name, "editor");
    assert_eq!(next.commits[4].parents, [2, 3]);
    assert_eq!(next.commits[4].merged_lane, Some(1));
    let restored = next.reorder(&down, 1, 2).unwrap();
    let h = check(&restored);
    assert_eq!(h.lanes[1].name, "editor");
    assert_eq!(h.lanes[2].name, "hotfix");
    assert_eq!(h.commits[4].parents, [2, 3]);
    assert!(h.reorder(&restored, 1, 0).is_none());
}

#[test]
fn blank_branch_deletion_keeps_comments_and_checks_inherited_dependencies() {
    let src = "gitGraph\r\n  commit\r\n  branch stale %% note\r\n  checkout main\r\n  commit\r\n  switch stale\r\n";
    let h = check(src);
    let deleted = patches(src, h.remove_lane(src, 1).unwrap());
    assert_eq!(
        deleted,
        "gitGraph\r\n  commit\r\n  %% note\r\n  checkout main\r\n  commit\r\n"
    );
    assert_eq!(check(&deleted).lanes.len(), 1);
    let child = format!("{src}  branch child\r\n  commit\r\n");
    assert!(check(&child).remove_lane(&child, 1).is_none());
    let merged = format!("{src}  checkout main\r\n  merge stale\r\n");
    assert!(check(&merged).remove_lane(&merged, 1).is_none());
}

#[test]
fn order_values_and_reference_spacing_survive_unrelated_moves() {
    let src = "gitGraph\n  commit\n  branch 'docs' order:9\n  commit\n  branch foo order:3 %% line\n  commit\n  branch qa order:12\n  commit\n";
    let h = check(src);
    let next = h.reorder(src, 1, 2).unwrap();
    assert_eq!(
        next,
        src.replace("docs' order:9", "docs' order:3")
            .replace("foo order:3", "foo order:9")
    );
    let reordered = check(&next);
    assert_eq!(reordered.lanes[1].name, "docs");
    assert_eq!(reordered.lanes[3].name, "qa");
    assert_eq!(reordered.lanes[2].fork, Some(1));
}

#[test]
fn registered_surface_handles_headers_and_a_restored_selection() {
    for s in [
        "gitGraph\ncommit",
        "gitGraph:\ncommit",
        "gitGraph BT:\ncommit",
        RELEASE,
    ] {
        let kind = drawing::kind(Format::Mermaid, s).unwrap();
        assert_eq!(kind.title, "Git history");
        (kind.parse)(Format::Mermaid, s).unwrap();
    }
    let mut h = check(RELEASE);
    let mut view = View::default();
    view.focus = Some("hotfix".into());
    h.restore(&mut view);
    assert_eq!(h.selected, Pick::Link(2));
    assert!(h.reveal);
    view.field_focus = Some(1.into());
    h.restore(&mut view);
    assert_eq!(h.draft.name, "Layout");
    h.drag = Some(Drag::Join(1.into()));
    h.cancel();
    assert!(h.drag.is_none());
}

#[test]
fn unchanged_escapes_survive_and_new_apostrophes_switch_only_their_quotes() {
    let src = concat!(
        "gitGraph\n  commit id: ' root ' msg: \"line\\nnext\" tag:'beta' %% note\n",
        "  branch topic\n  commit id:'Rev'\n  checkout main\n  cherry-pick id:'Rev'\n"
    );
    let mut h = check(src);
    h.select(0.into());
    assert!(h.update(src, 0).unwrap().is_none());
    h.draft.tags[0] = "Lee's".into();
    let changed = patches(src, h.update(src, 0).unwrap().unwrap());
    assert_eq!(changed, src.replace("'beta'", "\"Lee's\""));
    let mut next = check(&changed);
    next.select(1.into());
    next.draft.name = "Sam's patch".into();
    let renamed = patches(&changed, next.update(&changed, 1).unwrap().unwrap());
    assert_eq!(renamed, changed.replace("'Rev'", "\"Sam's patch\""));
    check(&renamed);
}

#[test]
fn historical_fork_can_be_removed_while_empty_without_retargeting_any_commit() {
    let mut h = check(RELEASE);
    h.select(0.into());
    let fork = h.fork(RELEASE, "stable");
    let history = check(&fork);
    let remove = history.remove_lane(&fork, history.active).unwrap();
    let deleted = patches(&fork, remove);
    assert!(!deleted.contains("stable"));
    let history = check(&deleted);
    assert_eq!(history.lanes.len(), h.lanes.len());
    assert_eq!(history.active, h.active);
    for (old, new) in h.commits.iter().zip(&history.commits) {
        assert_eq!(old.parents, new.parents);
        assert_eq!(old.data.id, new.data.id);
        assert_eq!(old.data.branch, new.data.branch);
    }
}

#[test]
fn inherited_tip_and_configured_rank_are_protected() {
    let source = "---\nconfig:\n  gitGraph:\n    mainBranchOrder: 0\n---\ngitGraph\ncommit\nbranch new\ncheckout main\ncommit\n";
    let h = check(source);
    assert!(h.join(source, Pick::Link(0), 1).is_err());
    assert!(h.ranks.is_none());
    assert!(h.branch_problem("new").is_some());
    assert!(h.branch_problem("x\ncommit").is_some());
    assert!(h.branch_problem("new lane").is_none());
}
