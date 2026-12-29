use super::*;
use crate::text_editor::builder::tests::render;
use settings::OptionEdit;

pub(super) const DATAGRAM: &str =
    include_str!("../../../../../../docs/examples/diagrams/datagram.mermaid");

fn field(name: &str, width: usize, relative: bool) -> NewField {
    NewField {
        name: name.into(),
        width,
        relative,
    }
}

fn change(s: &str, index: usize, op: Edit) -> Document {
    let doc = Document::read(s).unwrap_or_else(|error| panic!("{error}\n{s}"));
    let (text, focus) = doc.change(index, op).unwrap();
    let after = Document::read(&text).unwrap_or_else(|error| panic!("{error}\n{text}"));
    assert!(focus < after.fields.len());
    render(Format::Mermaid, &text);
    after
}

#[test]
fn both_packet_headers_resolve_one_source_field_across_rows() {
    for text in [DATAGRAM.into(), DATAGRAM.replace("packet-beta", "packet")] {
        let doc = Document::read(&text).unwrap();
        assert_eq!(doc.width, 128);
        assert_eq!(doc.layout.columns, 32);
        assert_eq!(doc.fields.len(), 11);
        assert_eq!(doc.fields[6].label, "Device ID");
        assert_eq!(doc.fields[6].bits, 40..72);
        for bit in [40, 63, 64, 71] {
            assert_eq!(doc.field_at(bit), Some(6));
        }
        assert_eq!(doc.field_at(72), Some(7));
        assert_eq!(doc.field_at(128), None);
        assert_eq!(
            &text[doc.fields[6].statement.clone()],
            r#"+32: "Device ID""#
        );
        render(Format::Mermaid, &text);
    }
}

#[test]
fn changing_one_duplicate_preserves_untouched_labels_comments_and_crlf() {
    let s = concat!(
        "packet\r\n",
        "  accTitle: Kind\r\n",
        "  %% Comments may end in a +\r\n",
        "  0 - 3 : \"Kind\" %% Kind\r\n  + 4: 'Kind'\r\n",
        "  +8: 'snow 雪'\r\n  16 - 17: \"tail\" %% end"
    );
    let name = r#"It's a "quote" \ literal %% text"#;
    let edited = change(s, 1, Edit::Describe(field(name, 5, true)));
    let expected = s
        .replace(
            "+ 4: 'Kind'",
            r#"+ 5: 'It\'s a "quote" \\ literal %% text'"#,
        )
        .replace("16 - 17:", "17 - 18:");
    assert_eq!(edited.source, expected);
    assert_eq!(edited.fields[1].label, name);
    let absolute = change(&edited.source, 1, Edit::Describe(field(name, 5, false)));
    assert_eq!(absolute.source, expected.replace("+ 5:", "4-8:"));
}

#[test]
fn wrapping_preserves_escaped_multiline_text_and_distinct_adjacent_owners() {
    let source = "packet\n  +40: 'A\\nB'\n  +40: 'A\nB'\n  80: 'end'\n";
    let doc = Document::read(source).unwrap();
    assert_eq!(doc.fields[0].label, doc.fields[1].label);
    let after = change(source, 1, Edit::Width(41));
    assert_eq!(
        after.source,
        source
            .replace("+40: 'A\nB'", "+41: 'A\nB'")
            .replace("80:", "81:")
    );
}

#[test]
fn redistributing_moves_exactly_one_boundary_and_does_not_shift_the_rest() {
    let doc = change(DATAGRAM, 3, Edit::Boundary(20));
    assert_eq!(
        doc.source,
        DATAGRAM
            .replace("8-15:", "8-19:")
            .replace("+16: \"Length\"", "+12: \"Length\"")
    );
    assert_eq!(doc.width, 128);
    assert_eq!(doc.fields[5].bits.start, 32);
    let back = change(&doc.source, 3, Edit::Boundary(16));
    assert_eq!(back.source, DATAGRAM);
}

#[test]
fn moving_a_field_carries_its_inline_note_and_preserves_unterminated_last_line() {
    let s = "packet-beta\n  0 - 3: \"A\" %% local\n  %% keep\n  +2: 'B'\n  6: \"C\"";
    let moved = change(s, 2, Edit::Move(0));
    assert_eq!(
        moved.source,
        "packet-beta\n  0: \"C\"\n  %% keep\n  1 - 4: \"A\" %% local\n  +2: 'B'"
    );
    assert_eq!(change(&moved.source, 0, Edit::Move(2)).source, s);
}

#[test]
fn split_join_insert_and_remove_never_leave_gaps_or_overlaps() {
    let s = "packet\n  0-15: \"Word\"\n  16: \"Valid\"\n";
    let split = change(s, 0, Edit::Split(field("Tag", 4, false)));
    assert_eq!(
        split.source,
        s.replace("0-15: \"Word\"", "0-11: \"Word\"\n  12-15: \"Tag\"")
    );
    assert_eq!(change(&split.source, 0, Edit::Join).source, s);
    let insert = change(s, 0, Edit::Insert(1, field("Unit", 8, false)));
    assert_eq!(
        insert.source,
        s.replace("16: \"Valid\"", "16-23: \"Unit\"\n  24: \"Valid\"")
    );
    assert_eq!(change(&insert.source, 1, Edit::Remove).source, s);
    let annotated = insert.source.replace("\"Unit\"", "\"Unit\" %% keep");
    let removed = change(&annotated, 1, Edit::Remove);
    assert_eq!(removed.source, s.replace("  16:", "   %% keep\n  16:"));
}

#[test]
fn a_header_alone_accepts_the_first_absolute_or_relative_field() {
    for (s, relative, expected) in [
        ("packet\n", false, "packet\n    0-7: \"Byte\"\n"),
        ("packet-beta", true, "packet-beta\n    +8: \"Byte\""),
    ] {
        let after = change(s, 0, Edit::Insert(0, field("Byte", 8, relative)));
        assert_eq!(after.source, expected);
    }
}

#[test]
fn new_layout_options_share_one_mapping_without_duplicate_keys() {
    let cols = change(DATAGRAM, 0, Edit::Option(OptionEdit::Columns(16)));
    assert_eq!(
        cols.source,
        format!("---\nconfig:\n  packet:\n    bitsPerRow: 16\n---\n{DATAGRAM}")
    );
    assert_eq!(cols.layout.columns, 16);
    let reversed = change(&cols.source, 0, Edit::Option(OptionEdit::Reverse));
    assert!(reversed.layout.reverse);
    assert_eq!(
        reversed.source,
        cols.source.replace(
            "    bitsPerRow:",
            "    bitOrder: descending\n    bitsPerRow:"
        )
    );
    let hidden = change(&reversed.source, 0, Edit::Option(OptionEdit::Numbers));
    assert!(!hidden.layout.numbers);
    let wide = change(&hidden.source, 0, Edit::Option(OptionEdit::Columns(32)));
    assert_eq!(
        wide.source,
        hidden.source.replace("bitsPerRow: 16", "bitsPerRow: 32")
    );
}

#[test]
fn native_metadata_controls_config_scope_and_preserves_unrelated_yaml_and_directives() {
    let packet = "packet\r\n  +40: \"Body\"\r\n";
    let s = format!("---\r\ntitle: Saved\r\n---\r\n{packet}");
    let changed = change(&s, 0, Edit::Option(OptionEdit::Reverse));
    assert_eq!(
        changed.source,
        s.replace(
            "Saved",
            "Saved\r\nconfig:\r\n  packet:\r\n    bitOrder: descending"
        )
    );
    let s = format!("---\r\nconfig:\r\n    theme: base\r\n---\r\n{packet}");
    let changed = change(&s, 0, Edit::Option(OptionEdit::Columns(24)));
    assert_eq!(
        changed.source,
        s.replace(
            "    theme:",
            "    packet:\r\n      bitsPerRow: 24\r\n    theme:"
        )
    );
    let s = format!(
        "%%{{init: {{ packet: {{ 'bitOrder': 'descending', showBits: false }} }} }}%%\r\n{packet}"
    );
    let changed = change(&s, 0, Edit::Option(OptionEdit::Reverse));
    assert_eq!(changed.source, s.replace("descending", "ascending"));
    assert!(!changed.layout.reverse);
    assert!(!changed.layout.numbers);
}

#[test]
fn invalid_source_and_illegal_changes_are_rejected_before_a_draft_is_submitted() {
    for s in [
        "packet\n0-1: 'A'\n3-6: 'B'",
        "packet\n+0: 'A'",
        "packet\n+4097: 'Too big'",
        "---\nconfig:\n  packet:\n    bitsPerRow: 2.5\n---\npacket\n+8: 'A'",
    ] {
        assert!(Document::read(s).is_err(), "{s}");
    }
    let doc = Document::read(DATAGRAM).unwrap();
    for op in [
        Edit::Width(0),
        Edit::Width(MAX_BITS),
        Edit::Move(100),
        Edit::Boundary(5),
        Edit::Split(field("X", 4, true)),
        Edit::Describe(field("bad\0name", 8, false)),
        Edit::Option(OptionEdit::Columns(0)),
    ] {
        assert!(doc.change(0, op).is_err());
    }
    let mut editor = Packet::new(doc);
    assert!(
        editor
            .apply("stale", &mut View::default(), Edit::Width(5))
            .is_none()
    );
}
