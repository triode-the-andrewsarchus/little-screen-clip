use super::*;
use LinkEdit::{Connect, Marker, Update};
use SignalEdit::*;
use TraceEdit::*;

fn cell(row: usize, index: usize) -> Cell {
    Cell { row, index }
}
fn change(source: &str, edit: Edit) -> String {
    let draft = Document::parse(source).unwrap().edit(source, edit).unwrap();
    Document::parse(&draft).unwrap();
    draft
}

#[test]
fn fast_drags_fill_in_both_directions_and_preserve_surrounding_holds() {
    let source = "{signal:[{wave:'0.....'}]}";
    for (a, b) in [(1, 4), (4, 1)] {
        let result = change(source, Edit::Trace(0, Paint(a, b, b'1')));
        assert_eq!(result, source.replace("0.....", "01...0"));
    }
    for (a, b, code, wave) in [
        (0, 0, b'1', "10...."),
        (1, 4, b'0', "0....."),
        (1, 2, b'|', "0||..."),
        (0, 5, b'P', "P....."),
    ] {
        assert_eq!(
            change(source, Edit::Trace(0, Paint(a, b, code))),
            source.replace("0.....", wave)
        );
    }
}

#[test]
fn retagging_an_interval_keeps_clock_gaps_markers_and_ordered_labels() {
    let source = "{signal:[{wave:'3|..4|.0',data:'one two',node:'...a.b..'}]}";
    let changed = change(source, Edit::Trace(0, Interval(5, b'3')));
    assert_eq!(changed, source.replace("3|..4|.0", "3|..3|.0"));
    let clock = change(source, Edit::Trace(0, Interval(2, b'P')));
    assert_eq!(
        clock,
        source
            .replace("3|..4|.0", "P|..4|.0")
            .replace("one two", "two")
    );
    let doc = Document::parse(source).unwrap();
    assert!(!doc.named_group(5));
    for edit in [Interval(2, b'|'), Interval(55, b'0'), Delete(0)] {
        assert!(doc.edit(source, Edit::Trace(0, edit)).is_err());
    }
}

#[test]
fn moving_bus_edges_and_inserting_values_preserves_corresponding_data() {
    let source = "\u{feff}{\r\n signal:[['Bus', {name: 'tx', wave: 'x.3..4x', data: ['cmd', /*keep*/ 'addr',],extra:0x23}]],\r\n}";
    let moved = change(source, Edit::Trace(0, Move(2, 4)));
    assert_eq!(moved, source.replace("x.3..4x", "x...34x"));
    let split = change(source, Edit::Trace(0, Paint(3, 3, b'0')));
    assert!(split.contains("/*keep*/"));
    let document = Document::parse(&split).unwrap();
    assert_eq!(document.lanes[0].wave, "x.3034x");
    assert_eq!(document.lanes[0].data, ["cmd", "cmd", "addr"]);
    let erased = change(source, Edit::Trace(0, Paint(2, 4, b'x')));
    assert_eq!(Document::parse(&erased).unwrap().lanes[0].data, ["addr"]);
    let value = change(source, Edit::Trace(0, Label(4, "status 'ok'".into())));
    assert_eq!(value, source.replace("'cmd'", r#"'status \'ok\''"#));
    assert!(
        Document::parse(source)
            .unwrap()
            .edit(source, Edit::Trace(0, Move(2, 5)))
            .is_err()
    );
}

#[test]
fn multiword_labels_use_arrays_and_new_slots_do_not_consume_neighbor_labels() {
    let source = "{signal:[{wave:'x34',data:'request reply'}]}";
    let inserted = change(source, Edit::Trace(0, Paint(0, 0, b'=')));
    let labels = &Document::parse(&inserted).unwrap().lanes[0].data;
    assert_eq!(labels, &["", "request", "reply"]);
    let named = change(source, Edit::Trace(0, Label(2, "ACK packet".into())));
    assert!(named.contains(r#"data:["request","ACK packet"]"#));
    let one = change(source, Edit::Trace(0, Label(2, "ACK".into())));
    assert!(one.contains("data:'request ACK'"));
    let a = "{signal:[{wave:'0...'}]}";
    let created = change(a, Edit::Trace(0, Paint(1, 2, b'5')));
    let named = change(&created, Edit::Trace(0, Label(2, "A".into())));
    assert_eq!(Document::parse(&named).unwrap().lanes[0].data, ["A"]);
}

#[test]
fn names_durations_and_nested_group_operations_preserve_json_and_comments() {
    let source = r#"{"signal":[{"wave":"p.."},{"wave":"0.."}]}"#;
    let named = change(source, Edit::Signal(0, Rename("ref clk".into())));
    let timed = change(
        &named,
        Edit::Signal(
            0,
            Timing {
                period: 0.5,
                phase: -0.25,
            },
        ),
    );
    let grouped = change(
        &timed,
        Edit::Signal(
            0,
            Group {
                through: 1,
                name: "A".into(),
            },
        ),
    );
    let renamed = change(&grouped, Edit::Signal(1, RenameGroup("B".into())));
    let moved = change(&renamed, Edit::Signal(1, MoveTo(0)));
    let doc = Document::parse(&moved).unwrap();
    assert_eq!(doc.lanes[1].name, "ref clk");
    assert_eq!(doc.lanes[1].period, 0.5);
    assert_eq!(doc.lanes[1].phase, -0.25);
    assert_eq!(doc.lanes[1].groups, ["B"]);
    let flat = change(&moved, Edit::Signal(1, Ungroup));
    let one = change(&flat, Edit::Signal(1, SignalEdit::Remove));
    let more = change(&one, Edit::Signal(0, Add(b'=')));
    for draft in [named, timed, grouped, renamed, moved, flat, one, more] {
        serde_json::from_str::<Value>(&draft).unwrap();
    }
    let commented = "{signal:[['outer',['inner', /* keep */ {wave:'p'},],], {wave:'0'}]}";
    let expanded = change(commented, Edit::Signal(0, Ungroup));
    assert!(expanded.contains("/* keep */"));
    assert_eq!(
        Document::parse(&expanded).unwrap().lanes[0].groups,
        ["outer"]
    );
}

#[test]
fn links_allocate_unique_markers_move_rename_and_protect_references() {
    let source = "{signal:[{wave:'p...',node:'a...'},{wave:'1..0'}],edge:['b->c orphan' /*kept*/]}";
    let linked = change(source, Edit::Link(Connect(cell(0, 0), cell(1, 2))));
    assert!(linked.contains(r#""node": "..d""#));
    assert!(linked.contains(r#""a~>d" /*kept*/"#));
    let renamed = change(&linked, Edit::Link(Marker(cell(0, 0), Some(b'T'))));
    let updated = change(
        &renamed,
        Edit::Link(Update(1, "-|->".into(), "sample".into())),
    );
    let moved = change(&updated, Edit::Link(LinkEdit::Move(cell(1, 2), cell(0, 3))));
    assert!(moved.contains("node:'T..d'"));
    assert!(moved.contains("T-|->d sample"));
    let copy = change(&moved, Edit::Signal(0, Duplicate));
    assert!(Document::parse(&copy).unwrap().lanes[1].nodes.is_empty());
    let doc = Document::parse(&moved).unwrap();
    for edit in [
        Edit::Link(Marker(cell(0, 0), None)),
        Edit::Signal(0, SignalEdit::Remove),
        Edit::Trace(0, Delete(3)),
        Edit::Link(Connect(cell(0, 0), cell(0, 3))),
        Edit::Link(Marker(cell(1, 0), Some(b'd'))),
    ] {
        assert!(doc.edit(&moved, edit).is_err());
    }
    let without = change(&moved, Edit::Link(LinkEdit::Remove(1)));
    let free = change(&without, Edit::Link(Marker(cell(0, 0), None)));
    assert!(free.contains("node:'...d'"));
}

#[test]
fn same_lane_links_and_time_edits_are_atomic_and_preserve_marker_positions() {
    let source = r#"{"signal":[{"wave":"0..1.."}]}"#;
    let linked = change(source, Edit::Link(Connect(cell(0, 1), cell(0, 4))));
    let inserted = change(&linked, Edit::Trace(0, Insert(2)));
    let data: Value = serde_json::from_str(&inserted).unwrap();
    assert_eq!(data["signal"][0]["node"], ".a...b");
    assert_eq!(data["edge"][0], "a~>b");
    assert_eq!(change(&inserted, Edit::Trace(0, Delete(2))), linked);
    assert!(
        Document::parse(&inserted)
            .unwrap()
            .edit(&linked, Edit::Trace(0, Insert(0)))
            .is_err()
    );
}

#[test]
fn unsupported_or_ambiguous_edits_are_rejected() {
    for (source, edit) in [
        (
            "{signal:[{wave:'0<11>0'}]}",
            Edit::Trace(0, Paint(1, 2, b'1')),
        ),
        (
            "{signal:[{wave:'=.',data:[['tspan','Rich']]}]}",
            Edit::Trace(0, Label(0, "new".into())),
        ),
        (
            "{signal:[{wave:'=.',data:'A B'}]}",
            Edit::Trace(0, Paint(0, 1, b'0')),
        ),
        (
            "{signal:[{wave:'0..',node:'a.a'}]}",
            Edit::Link(LinkEdit::Move(cell(0, 0), cell(0, 1))),
        ),
        (
            "{signal:[{wave:'0..',node:'α'}]}",
            Edit::Trace(0, Insert(0)),
        ),
        (
            "{signal:[{wave:'0..'}]}",
            Edit::Signal(
                0,
                Timing {
                    period: f64::NAN,
                    phase: 1.,
                },
            ),
        ),
    ] {
        let doc = Document::parse(source).unwrap();
        assert!(doc.edit(source, edit).is_err(), "{source}");
    }
}
