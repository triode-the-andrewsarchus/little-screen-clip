use super::*;
use crate::text_editor::builder::tests::render;
use weights::UNIT;

pub(super) const STORAGE: &str =
    include_str!("../../../../../../docs/examples/diagrams/storage.mermaid");

fn change(s: &str, selected: usize, op: Edit) -> Document {
    let doc = Document::read(s).unwrap();
    let (edited, next) = doc.change(Cursor { root: 0, selected }, op).unwrap();
    let output = Document::read(&edited).unwrap_or_else(|error| panic!("{error}\n{edited}"));
    assert!(output.descendants(next.root).contains(&next.selected));
    render(Format::Mermaid, &edited);
    output
}

#[test]
fn both_headers_have_native_weights_order_and_class_spans() {
    for s in [
        STORAGE.to_owned(),
        STORAGE.replace("treemap-beta", "treemap"),
    ] {
        let tree = Document::read(&s).unwrap();
        assert_eq!(tree.nodes[0].children, [1, 5, 10]);
        assert_eq!(
            tree.weights.iter().map(|v| v / UNIT).collect::<Vec<_>>(),
            [100, 60, 30, 18, 12, 26, 12, 14, 8, 6, 14, 9, 5]
        );
        assert_eq!(tree.class(6), Some("cache"));
        assert_eq!(tree.path(9), [0, 5, 7, 9]);
        assert_eq!(&s[tree.nodes[6].value.clone().unwrap()], "12");
        assert_eq!(
            tree.classes.get("cache"),
            Some(&Some(Color32::from_rgb(253, 227, 176)))
        );
        render(Format::Mermaid, &s);
    }
}

#[test]
fn decimals_have_exact_units_and_ambiguous_or_excessive_data_is_refused() {
    for (s, expected) in [
        ("1,000.250", "1000.25"),
        (".5", "0.5"),
        ("0.000001", "0.000001"),
        ("0", "0"),
    ] {
        assert_eq!(weights::show(weights::read(s).unwrap()), expected);
    }
    for s in [
        "NaN",
        "0.0000001",
        "-5",
        "+3",
        "1__2",
        "1,0",
        "1000000000001",
        ".",
        "",
    ] {
        assert!(weights::read(s).is_err(), "{s}");
    }
    for line in [
        "'Bad': 1_9",
        "'a\nb': 2",
        "'': 1",
        "'A': 1000000000000\n'B': 1",
    ] {
        assert!(
            Document::read(&format!("treemap\n{line}\n")).is_err(),
            "{line}"
        );
    }
}

#[test]
fn exact_edits_choose_the_intended_duplicate_and_preserve_metadata() {
    let s = concat!(
        "---\r\ntitle: Usage\r\n---\r\ntreemap\r\n",
        "accTitle: Ignore labels here\r\n",
        "  'Photo' , 1,000.250 %% Photo\r\n  'Photo': 1,000.250  :::  store\r\n",
        "  classDef store fill:#0099ff\r\n"
    );
    let renamed = change(s, 1, Edit::Rename("Rider's photos".into()));
    assert_eq!(
        renamed.source,
        s.replace("'Photo' ,", "\"Rider's photos\" ,")
    );
    let edited = change(s, 2, Edit::Weight(151 * UNIT));
    assert_eq!(edited.source, s.replace("1,000.250  :::", "151  :::"));
    let removed = change(s, 1, Edit::Remove);
    assert_eq!(removed.source, s.replace("'Photo' , 1,000.250 ", ""));
}

#[test]
fn percentages_are_real_reallocations_that_conserve_the_requested_total() {
    let scaled = change(STORAGE, 1, Edit::Weight(45 * UNIT));
    assert_eq!(scaled.weights[1], 45 * UNIT);
    assert_eq!(scaled.weights[0], 85 * UNIT);
    assert!(
        scaled
            .source
            .ends_with(STORAGE.split_once("\"Projects\"").unwrap().1)
    );
    let s = "treemap\n'Empty'\n  'A': 0\n  'B': 0\n  'C': 0\n'Full': 12\n";
    let filled = change(s, 1, Edit::Weight(1_000_001));
    assert_eq!(filled.weights[1], 1_000_001);
    assert_eq!(filled.weights[2..5].iter().sum::<u64>(), 1_000_001);
    assert!(filled.weights[2..5].iter().all(|&w| w > 0));
    let skewed = "treemap\n'Group'\n  'Big': 99\n  'Small': 1\n";
    let reduced = change(skewed, 1, Edit::Weight(5 * UNIT));
    assert_eq!(reduced.weights[2..], [4_950_000, 50_000]);
}

#[test]
fn split_carries_the_source_style_and_keeps_totals_exact() {
    let split = change(STORAGE, 6, Edit::Split("Objects".into(), 5 * UNIT));
    assert_eq!(split.weights[0], 100 * UNIT);
    assert_eq!(
        split.source,
        STORAGE.replace(
            "\"Builds\": 12:::cache",
            "\"Builds\": 7:::cache\n        \"Objects\": 5:::cache"
        )
    );
    let clear = change(&split.source, 7, Edit::Style(None));
    assert_eq!(
        clear.source,
        split
            .source
            .replace("\"Objects\": 5:::cache", "\"Objects\": 5")
    );
    assert_eq!(
        change(&clear.source, 7, Edit::Style(Some("cache".into()))).source,
        split.source
    );
}

#[test]
fn moving_or_exchanging_branches_keeps_order_comments_and_the_final_line_ending() {
    let original = STORAGE.replace(
        "            \"Design\"",
        "            %% Keep\n            \"Design\"",
    );
    let from = "        \"Workspace\"\n            %% Keep\n            \"Design\": 8\n            \"Code\": 6\n";
    let moved = change(&original, 7, Edit::Move(Drop::Into(1)));
    let expected = original
        .replace(from, "")
        .replace("    \"Projects\"", &format!("{from}    \"Projects\""));
    assert_eq!(moved.source, expected);
    assert_eq!(moved.nodes[5].parent, 1);
    let back = change(&moved.source, 5, Edit::Move(Drop::Into(8)));
    assert_eq!(back.source, original);
    let s = "treemap\n'Foo'\n   'A': 3\n'Bar': 4";
    assert_eq!(
        change(s, 1, Edit::Move(Drop::Exchange(3))).source,
        "treemap\n'Bar': 4\n'Foo'\n   'A': 3"
    );
}

#[test]
fn additions_go_into_the_open_group_and_delete_removes_only_its_rows() {
    let tree = Document::read(STORAGE).unwrap();
    let cursor = Cursor {
        root: 7,
        selected: 8,
    };
    let add = Edit::Add {
        name: "Archive".into(),
        first: Some("Sketches".into()),
        value: 4 * UNIT,
    };
    let (out, focus) = tree.change(cursor, add).unwrap();
    assert_eq!(
        focus,
        Cursor {
            root: 7,
            selected: 10
        }
    );
    assert_eq!(
        out,
        STORAGE.replace(
            "    \"System\"",
            "            \"Archive\"\n                \"Sketches\": 4\n    \"System\""
        )
    );
    assert_eq!(change(&out, focus.selected, Edit::Remove).source, STORAGE);
    let flat = change(
        "treemap\n'A': 4",
        1,
        Edit::Add {
            name: "B".into(),
            first: None,
            value: 2 * UNIT,
        },
    );
    assert_eq!(flat.source, "treemap\n'A': 4\n\"B\": 2\n");
}

#[test]
fn the_editor_refuses_cycles_last_item_removal_and_stale_source() {
    let mut tree = Treemap::new(Document::read(STORAGE).unwrap());
    let parent = Cursor {
        root: 0,
        selected: 5,
    };
    for op in [
        Edit::Move(Drop::Into(7)),
        Edit::Move(Drop::Exchange(0)),
        Edit::Move(Drop::Into(0)),
        Edit::Rename("Both ' and \"".into()),
        Edit::Weight(weights::MAX + 1),
        Edit::Style(Some("missing".into())),
    ] {
        assert!(tree.doc.change(parent, op).is_err());
    }
    let single = Document::read("treemap\n'x': 1").unwrap();
    assert!(
        single
            .change(
                Cursor {
                    root: 0,
                    selected: 1
                },
                Edit::Remove
            )
            .is_err()
    );
    let mut view = View::default();
    assert!(tree.apply("changed", &mut view, Edit::Weight(1)).is_none());
    assert!(view.field_focus.is_none());
    tree.fields.amount = "0.7".into();
    assert!(tree.owns_escape());
    tree.cancel();
    assert!(!tree.owns_escape());
}
