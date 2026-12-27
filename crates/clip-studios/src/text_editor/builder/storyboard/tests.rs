use super::*;
use crate::text_editor::builder::tests::render;

const SPRINT: &str = include_str!("../../../../../../docs/examples/diagrams/sprint.mermaid");
const REVIEW: &str = include_str!("../../../../../../docs/examples/diagrams/review.mermaid");
const RELEASE: &str = include_str!("../../../../../../docs/examples/diagrams/release.mermaid");

fn check(s: &str) -> Board {
    let model = Board::read(s).unwrap_or_else(|error| panic!("{error}\n{s}"));
    render(Format::Mermaid, s);
    model
}

#[test]
fn cards_move_without_losing_ids_or_metadata() {
    let mut board = check(SPRINT);
    assert_eq!(board.groups[0].items, 0..2);
    let v = &mut View::default();
    let next = board.move_item(SPRINT, v, 0, 1, 3).unwrap();
    let card = "    docs[Write guide]@{ assigned: 'Ada', priority: 'High' }\n";
    assert_eq!(
        next,
        SPRINT
            .replace(card, "")
            .replace("  done", &format!("{card}  done"))
    );
    let mut moved = check(&next);
    moved.restore(v);
    assert_eq!(moved.selected, Pick::from(2));
    assert_eq!(moved.current(), 1);
    let Details::Card(meta) = &moved.items[2].body else {
        panic!()
    };
    assert_eq!(meta.assigned, "Ada");
    let ticket = meta.change(&next, 1, "UX-123");
    check(&ticket);
    assert!(ticket.contains("priority: 'High', ticket: 'UX-123'"));
    let urgent = meta.change(&next, 2, "Very High");
    assert_eq!(urgent, next.replace("'High'", "'Very High'"));
    check(&urgent);
}

#[test]
fn duplicate_labels_and_unknown_properties_keep_independent_slots() {
    let s = "kanban\r\n  a[To do]\r\n    one[Review]@{ points: 8, assigned: 'Ada' }\r\n  b[Done]\r\n    two[Review]\r\n";
    let mut board = check(s);
    let Details::Card(meta) = &board.items[0].body else {
        panic!()
    };
    let changed = meta.change(s, 0, "Sam");
    assert_eq!(changed, s.replace("Ada", "Sam"));
    check(&changed);
    board.select(Pick::from(1));
    board.draft.title = "Verify".into();
    let changed = board.rename(s).unwrap();
    assert_eq!(changed, s.replace("two[Review]", "two[Verify]"));
    check(&changed);
    let reordered = board.move_group(s, &mut View::default(), 1, 0).unwrap();
    let next = check(&reordered);
    assert_eq!(next.heading(0), "Done");
    assert!(reordered.contains("points: 8, assigned: 'Ada'"));
    assert_eq!(reordered.matches("\r\n").count(), 5);
}

#[test]
fn score_and_roles_belong_to_one_journey_step() {
    let board = check(REVIEW);
    assert_eq!(board.actors, ["Author", "Reviewer"]);
    let v = &mut View::default();
    let score = board.score(REVIEW, 1, 5, v).unwrap();
    assert_eq!(score, REVIEW.replace("Read diff: 3", "Read diff: 5"));
    check(&score);
    let Details::Step(first) = &board.items[0].body else {
        panic!()
    };
    let one_role = first.participants(REVIEW, Some(0), "");
    assert_eq!(one_role, REVIEW.replace("Author, Reviewer", "Reviewer"));
    check(&one_role);
    let s = "journey\n  Test: 3\n  section Ship\n    Post: 5: Reviewer\n";
    let mut board = check(s);
    let Details::Step(step) = &board.items[0].body else {
        panic!()
    };
    let joined = step.participants(s, None, "Author");
    assert_eq!(joined, s.replace("Test: 3", "Test: 3: Author"));
    check(&joined);
    let moved = board.move_item(s, v, 0, 1, 1).unwrap();
    assert_eq!(check(&moved).groups.len(), 1);
}

#[test]
fn moving_events_keeps_delimiters_and_multiline_periods_together() {
    let mut board = check(RELEASE);
    let v = &mut View::default();
    let moved = board.move_event(RELEASE, v, (0, 1), Some((1, 1))).unwrap();
    assert_eq!(
        moved,
        RELEASE
            .replace(" : Order parts", "")
            .replace("Assemble", "Assemble : Order parts")
    );
    let mut next = check(&moved);
    next.restore(v);
    assert_eq!(next.selected, event(1, 1));
    let s = "timeline\n  2025 : Start\n       : Evolve\n  section Release\n    2026 : Ship\n";
    let mut board = check(s);
    let swapped = board.move_event(s, v, (0, 0), Some((0, 2))).unwrap();
    assert_eq!(
        swapped,
        s.replace("Start\n       : Evolve", "Evolve\n       : Start")
    );
    check(&swapped);
    let moved = board.move_item(s, v, 0, 1, 2).unwrap();
    assert!(moved.ends_with("    2025 : Start\n         : Evolve\n"));
    assert_eq!(check(&moved).items[1].events().len(), 2);
}

#[test]
fn reserved_names_cannot_silently_turn_periods_into_directives() {
    for name in [
        "section QA",
        "Title new phase",
        "accTitle metadata",
        " accDescr phases ",
    ] {
        assert!(Kind::Timeline.reserved(name));
        assert!(Kind::Journey.reserved(name));
        assert!(!Kind::Kanban.reserved(name));
    }
    assert!(!Kind::Timeline.reserved("Review section"));
}

#[test]
fn a_fresh_empty_column_accepts_renamed_cards_and_clearable_properties() {
    let s = "kanban\n  Todo\n    Plan\n  Done\n";
    let mut board = check(s);
    board.draft.title = "Pick date".into();
    let labeled = board.rename(s).unwrap();
    assert_eq!(labeled, s.replace("Plan", "Plan[Pick date]"));
    check(&labeled);
    board.draft.new_item = "Report".into();
    let added = board.new_item(s, 1, &mut View::default());
    let next = check(&added);
    let Details::Card(card) = &next.items[1].body else {
        panic!()
    };
    let set = card.change(&added, 2, "High");
    let Details::Card(card) = &check(&set).items[1].body else {
        panic!()
    };
    let cleared = card.change(&set, 2, "");
    let Details::Card(card) = &check(&cleared).items[1].body else {
        panic!()
    };
    let reset = card.change(&cleared, 2, "Medium");
    assert_eq!(reset, set.replace("High", "Medium"));
    check(&reset);
}
