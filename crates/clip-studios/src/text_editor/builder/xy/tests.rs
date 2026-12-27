use super::*;
use crate::text_editor::builder::tests::render;

const REVIEWS: &str = include_str!("../../../../../../docs/examples/diagrams/reviews.mermaid");

fn check(s: &str) -> Chart {
    let chart = Chart::read(s).unwrap_or_else(|msg| panic!("{s}\n{msg}"));
    render(Format::Mermaid, s);
    chart
}

#[test]
fn integer_marker_changes_one_value_and_orientation_is_independent() {
    let chart = check(REVIEWS);
    let cell = Cell { row: 0, col: 2 };
    let changed = chart.edit(REVIEWS, cell, 20.);
    assert_eq!(changed, REVIEWS.replace("12, 18", "12, 20"));
    assert_eq!(check(&changed).number(cell), 20.);
    let rotated = chart.turn(REVIEWS);
    assert_eq!(
        rotated,
        REVIEWS.replace("xychart-beta", "xychart-beta horizontal")
    );
    let horizontal = check(&rotated);
    assert!(horizontal.horizontal);
    assert!(!check(&horizontal.turn(&rotated)).horizontal);
}

#[test]
fn moving_and_deleting_columns_preserves_attached_labels_and_quotes() {
    let s = "xychart horizontal\r\n    x-axis \"Place\" [ \"Nice, FR\", Oslo, Bern ]\r\n    y-axis \"Temp\" -15 --> 29\r\n    bar [18, -3, 5]\r\n    line \"Night\" [ 10 \"Low\", -5, -2 \"A, B\" ]";
    let mut chart = check(s);
    assert_eq!(chart.scale.value(0.5), 7.);
    let first = chart.edit(s, Cell { row: 1, col: 0 }, 10.75);
    assert_eq!(first, s.replace("10 \"Low\"", "10.75 \"Low\""));
    assert_eq!(check(&first).series[1].labels[0], "Low");
    let moved = chart.column(s, Some(1));
    assert_eq!(
        moved,
        s.replace("\"Nice, FR\", Oslo", "Oslo, \"Nice, FR\"")
            .replace("18, -3", "-3, 18")
            .replace("10 \"Low\", -5", "-5, 10 \"Low\"")
    );
    assert_eq!(check(&moved).categories[1], "Nice, FR");
    assert_eq!(check(&chart.column(s, None)).series[0].values, [-3., 5.]);
    chart.select(0, 2);
    assert_eq!(
        check(&chart.column(s, None)).categories,
        ["Nice, FR", "Oslo"]
    );
    chart.draft.next = "Bay, CA".into();
    let extended = check(&chart.append(s));
    assert_eq!(extended.categories[3], "Bay, CA");
    assert_eq!(extended.series[1].values, [10., -5., -2., -2.]);
}

#[test]
fn new_series_and_kind_changes_keep_other_data_and_auto_axes() {
    let s = "%% chart\nxychart-beta\n    line [1, 2, 4, 7]\n";
    let mut chart = check(s);
    assert!(chart.names.is_none());
    assert_eq!(chart.categories, ["1", "2", "3", "4"]);
    let series = &chart.series[0];
    let bars = series.kind_edit(s, Kind::Bar);
    assert_eq!(check(&bars).series[0].kind, Kind::Bar);
    assert_eq!(
        check(&series.rename(s, "Measurements")).series[0].name,
        "Measurements"
    );
    chart.draft.next = "Median".into();
    let result = check(&chart.add_plot(s, Kind::Line));
    assert_eq!(result.series[1].name, "Median");
    assert_eq!(result.series[1].values.len(), 4);
    let short = check("xychart\n    x-axis [A,B,C]\n    bar [1,2]\n");
    assert!(!short.complete());
    assert!(Chart::read("xychart\n    x-axis [A,B]\n    bar [1,2,3]\n").is_err());
}
