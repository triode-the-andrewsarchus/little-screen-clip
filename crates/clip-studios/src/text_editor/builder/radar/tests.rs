use super::*;
use crate::text_editor::builder::tests::render;

pub(super) const COMPARISON: &str =
    include_str!("../../../../../../docs/examples/diagrams/comparison.mermaid");

fn checked(s: &str, series: usize, axis: usize, operation: Edit) -> String {
    let doc = Document::read(s).unwrap();
    let (edited, restored) = doc.change(Point { series, axis }, operation).unwrap();
    let after = Document::read(&edited).unwrap_or_else(|e| panic!("{e}\n{edited}"));
    assert!(restored.series < after.curves.len() && restored.axis < after.axes.len());
    render(Format::Mermaid, &edited);
    edited
}

#[test]
fn coordinates_match_the_canonical_model_and_only_the_intended_token_changes() {
    let doc = Document::read(COMPARISON).unwrap();
    assert_eq!(doc.data.curves[1].entries, [9., 5., 8., 9., 9., 5.]);
    assert!(doc.curves[1].named);
    assert!(!doc.curves[0].named);
    render(Format::Mermaid, COMPARISON);
    let edited = checked(COMPARISON, 1, 4, Edit::Score(8.25));
    assert_eq!(edited, COMPARISON.replace("video: 9", "video: 8.25"));
}

#[test]
fn exchanging_two_spokes_reorders_positions_but_leaves_named_rows_and_comments_alone() {
    let swapped = checked(COMPARISON, 0, 0, Edit::Swap(3));
    assert_eq!(
        swapped,
        COMPARISON
            .replace("image[\"Image quality\"]", "--first--")
            .replace("focus[\"Autofocus\"]", "image[\"Image quality\"]")
            .replace("--first--", "focus[\"Autofocus\"]")
    );
    let swapped = checked(COMPARISON, 1, 1, Edit::Swap(2));
    assert_eq!(
        swapped,
        COMPARISON
            .replace(
                "travel[\"Portability\"], battery[\"Battery\"]",
                "battery[\"Battery\"], travel[\"Portability\"]"
            )
            .replace("7, 9, 6, 7", "7, 6, 9, 7")
    );
}

#[test]
fn quote_style_comments_and_crlf_survive_renaming_and_editing_earlier_references() {
    let source = concat!(
        "radar-beta:\r\n",
        "curve c {C: 2, A: 1, B: 3.50} %% Keep B\r\n",
        "axis A, B['Size'], C[\"Music\"]\r\n",
    );
    let changed = checked(
        source,
        0,
        1,
        Edit::Rename(Part::Axis, "Rider's reach".into()),
    );
    assert_eq!(changed, source.replace("Size", "Rider\\'s reach"));
    let changed = checked(
        source,
        0,
        1,
        Edit::Rename(Part::Series, "A \"test\"".into()),
    );
    assert_eq!(
        changed,
        source.replace("curve c", "curve c[\"A \\\"test\\\"\"]")
    );
    let changed = checked(source, 0, 1, Edit::Score(4.5));
    assert_eq!(changed, source.replace("3.50", "4.5"));
}

#[test]
fn growing_then_shrinking_the_matrix_preserves_both_entry_styles() {
    let extra = checked(
        COMPARISON,
        0,
        0,
        Edit::Add(Part::Axis, "Handling".into(), None),
    );
    assert_eq!(
        extra,
        COMPARISON
            .replace("price[\"Value\"]", "price[\"Value\"], axis1[\"Handling\"]")
            .replace("5, 8}", "5, 8, 7}")
            .replace("image: 9", "image: 9, axis1: 9")
    );
    assert_eq!(checked(&extra, 1, 6, Edit::Remove(Part::Axis)), COMPARISON);
    let copy = checked(
        COMPARISON,
        1,
        2,
        Edit::Add(Part::Series, "Bridge".into(), None),
    );
    assert!(copy.contains("curve series1[\"Bridge\"] {9, 5, 8, 9, 9, 5}"));
    assert_eq!(checked(&copy, 2, 5, Edit::Remove(Part::Series)), COMPARISON);
}

#[test]
fn removing_an_axis_matches_each_named_entry_and_keeps_its_neighbors() {
    let source =
        "radar-beta\naxis A, B, C\naxis D %% Keep\ncurve s{1, 2, 3, 4}, v{D 5, A 1, C 2, B 2}\n";
    let removed = checked(source, 1, 3, Edit::Remove(Part::Axis));
    assert_eq!(
        removed,
        "radar-beta\naxis A, B, C\n %% Keep\ncurve s{1, 2, 3}, v{A 1, C 2, B 2}\n"
    );
    let deleted = checked(source, 1, 0, Edit::Remove(Part::Series));
    assert_eq!(deleted, source.replace(", v{D 5, A 1, C 2, B 2}", ""));
}

#[test]
fn edited_options_preserve_authored_groups_and_can_return_to_auto_maximum() {
    let source = COMPARISON.replace("min 0", "ticks 1 %% Keep\n    min 0");
    let mut options = Document::read(&source).unwrap().data.options;
    options.max = None;
    options.ticks = 8.;
    options.graticule = "circle".into();
    options.show_legend = false;
    let changed = checked(&source, 1, 1, Edit::Grid(options));
    assert_eq!(
        changed,
        source
            .replace("max 10, ticks 5", "ticks 8")
            .replace("polygon", "circle")
            .replace("true", "false")
    );
    let after = Document::read(&changed).unwrap();
    assert_eq!(after.maximum, 9.);
}

#[test]
fn counts_duplicates_ambiguous_edits_and_invalid_numbers_are_guarded() {
    for s in [
        "radar-beta\naxis A,B\ncurve c{1,2}",
        "radar-beta\naxis A,B,C\ncurve c{1,2}",
        "radar-beta\naxis A,B,C\ncurve c{A:1,B:2,C:3,C:3}",
        "radar-beta\naxis A,B,A\ncurve c{1,2,3}",
        "radar-beta\naxis A,B,C\ncurve c{1,2,3}\nmin 5, max 1",
    ] {
        assert!(Document::read(s).is_err(), "{s}");
    }
    let doc = Document::read("radar-beta\naxis A,B,C\ncurve x{2,2,3}").unwrap();
    for op in [
        Edit::Remove(Part::Axis),
        Edit::Remove(Part::Series),
        Edit::Score(f64::NAN),
        Edit::Score(-1.),
        Edit::Rename(Part::Series, "bad\nseries".into()),
    ] {
        assert!(doc.change(Point::default(), op).is_err());
    }
}

#[test]
fn metadata_and_repeated_options_cannot_be_confused_with_data() {
    let source = concat!(
        "---\ntitle: Readings\n---\n",
        "radar-beta\naccTitle: axis X, Y, Z\naccDescr: curve hidden{1,2,3}\n",
        "axis X,Y,Z\ncurve reading{1,2,3}\nmax 100 %% original\nmax 10\n"
    );
    let doc = Document::read(source).unwrap();
    assert_eq!(doc.axes.len(), 3);
    let mut options = doc.data.options.clone();
    options.max = Some(20.);
    options.show_legend = false;
    let edited = checked(source, 0, 2, Edit::Grid(options.clone()));
    assert_eq!(
        edited,
        source.replace("max 10\n", "max 20\n    showLegend false\n")
    );
    options.max = None;
    assert!(doc.change(Point::default(), Edit::Grid(options)).is_err());
}

#[test]
fn stale_source_and_cancelled_changes_leave_the_current_draft_alone() {
    let mut radar = Radar::new(Document::read(COMPARISON).unwrap());
    let mut view = View::default();
    let changed = COMPARISON.replace("image: 9", "image: 7");
    assert!(radar.apply(&changed, &mut view, Edit::Score(3.)).is_none());
    assert!(view.field_focus.is_none());
    radar.select(Point { series: 1, axis: 0 });
    let request = radar.apply(COMPARISON, &mut view, Edit::Score(7.)).unwrap();
    assert_eq!(request, changed);
    let mut after = Radar::new(Document::read(&request).unwrap());
    after.restore(view.field_focus.take());
    assert_eq!(after.selected, radar.selected);
    assert_eq!(after.fields.score, "7");
    after.fields.axis = "Unsaved label".into();
    assert!(after.owns_escape());
    after.cancel();
    assert!(!after.owns_escape());
    assert_eq!(after.fields.axis, "Image quality");
}
