use super::super::tests::render;
use super::*;
use Format::{Bytefield, Packetdiag, Rackdiag};

const RACK: &str = include_str!("../../../../../../docs/examples/diagrams/server.rackdiag");
const PACKET: &str = include_str!("../../../../../../docs/examples/diagrams/header.packetdiag");
const BYTES: &str = include_str!("../../../../../../docs/examples/diagrams/packet.bytefield");

#[test]
fn first_available_gap_roundtrips() {
    for (f, s, at) in [
        (Packetdiag, PACKET, 64),
        (Rackdiag, RACK, 1),
        (Bytefield, BYTES, 8),
    ] {
        let book = Book::read(f, s).unwrap();
        let form = Form {
            name: "Extra".into(),
            place: Place {
                track: 0,
                first: at,
                size: 1,
            },
            ..Default::default()
        };
        if !book.stream() {
            assert!(
                book.insert_at(Place {
                    first: 0,
                    ..form.place
                })
                .is_err()
            );
        }
        let plan = book.insert_at(form.place).unwrap();
        let (next, selected) = book.commit(s, plan, Some((&form, 0))).unwrap();
        let edited = Book::read(f, &next).unwrap();
        let i = edited.find(0, at).unwrap();
        assert_eq!(selected, Some(Target::Item(i, 0)));
        assert_eq!(edited.items[i].label, "Extra");
        assert_eq!(edited.remove(&next, i).unwrap().0, s);
        render(f, &next);
    }
}

#[test]
fn rack_drag_height_and_options_do_not_disturb_unrelated_attributes() {
    let book = Book::read(Rackdiag, RACK).unwrap();
    let slide = book
        .place(
            0,
            Place {
                first: 1,
                ..book.items[0].place
            },
        )
        .unwrap();
    assert_eq!(
        book.commit(RACK, slide, None).unwrap().0,
        RACK.replace("1: Switch", "2: Switch")
    );
    let plan = book.resize(1, Edge::End, 4).unwrap();
    let edit = book.commit(RACK, plan, None).unwrap().0;
    assert_eq!(edit, RACK.replace("Render [2U", "Render [3U"));
    assert!(book.resize(1, Edge::End, 5).is_err());
    let mut form = Form::read(RACK, &book, 0, 0);
    form.name = "Edge switch".into();
    form.amps = 0.5;
    form.kg = 1.8;
    form.place.size = 2;
    let plan = book.place(0, form.place).unwrap();
    let next = book.commit(RACK, plan, Some((&form, 0))).unwrap().0;
    assert_eq!(
        next,
        RACK.replace(
            "Switch [color = \"#d9e8fb\"]",
            "\"Edge switch\" [color = \"#d9e8fb\", 2U, 0.5A, 1.8kg]"
        )
    );
    let edited = Book::read(Rackdiag, &next).unwrap();
    assert_eq!(edited.items[0].place.size, 2);
    assert_eq!(Form::read(&next, &edited, 0, 0).kg, 1.8);
    render(Rackdiag, &next);
}

#[test]
fn moving_between_cabinets_preserves_name_color_and_power() {
    let s = "rackdiag {\r\n  rack { 12U; ascending = true; 1: First; 4: Edge switch [2U, 0.5A, color = \"#ffaacc\"]; }\r\n  rack { 18U; 2: Store [4U]; }\r\n}\r\n";
    let book = Book::read(Rackdiag, s).unwrap();
    assert!(book.tracks[0].reverse);
    assert_eq!(book.tracks.len(), 2);
    assert_eq!(book.items[1].label, "Edge switch");
    let mut place = Place {
        first: 4,
        track: 1,
        size: 2,
    };
    assert!(book.place(1, place).is_err());
    place.first = 7;
    let (next, selection) = book.commit(s, book.place(1, place).unwrap(), None).unwrap();
    assert_eq!(selection, Some(Target::Item(2, 0)));
    assert!(next.contains("8: Edge switch [2U, 0.5A, color = \"#ffaacc\"];"));
    assert_eq!(Book::read(Rackdiag, &next).unwrap().items[2].place, place);
    render(Rackdiag, &next);
}

#[test]
fn automatic_entries_are_pinned_when_their_predecessor_changes() {
    let s = "rackdiag { rack { 8U; * Switch; * Store [2U]; * Load; } }";
    let book = Book::read(Rackdiag, s).unwrap();
    let plan = book
        .place(
            0,
            Place {
                first: 6,
                ..book.items[0].place
            },
        )
        .unwrap();
    let next = book.commit(s, plan, None).unwrap().0;
    assert_eq!(
        next,
        "rackdiag { rack { 8U; 7: Switch; 2: Store [2U]; * Load; } }"
    );
    let after = Book::read(Rackdiag, &next).unwrap();
    assert_eq!(after.items[2].place, book.items[2].place);
    render(Rackdiag, &next);
}

#[test]
fn packet_boundary_changes_both_ranges_as_a_single_edit() {
    let book = Book::read(Packetdiag, PACKET).unwrap();
    let plan = book.resize(0, Edge::End, 5).unwrap();
    let next = book.commit(PACKET, plan, None).unwrap().0;
    assert_eq!(next, PACKET.replace("0-3", "0-5").replace("4-7", "6-7"));
    assert!(book.resize(0, Edge::End, 7).is_err());
    let b = Book::read(Packetdiag, &next).unwrap();
    assert_eq!(
        b.commit(&next, b.resize(1, Edge::Start, 4).unwrap(), None)
            .unwrap()
            .0,
        PACKET
    );
    render(Packetdiag, &next);
    let cross = "packetdiag {scale_direction = rtl; 0-7: Field; 8-27: Long label; 28: Check;}";
    let book = Book::read(Packetdiag, cross).unwrap();
    assert_eq!(book.columns(), 16);
    assert!(book.tracks[0].reverse);
    assert_eq!(book.items[1].place.size, 20);
    assert_eq!(book.items[1].label, "Long label");
    render(Packetdiag, cross);
}

#[test]
fn bytefield_styles_run_values_and_gap_are_independently_editable() {
    let book = Book::read(Bytefield, BYTES).unwrap();
    assert_eq!(book.items.len(), 5);
    assert_eq!(book.items[0].fill, "#b8d8ec");
    assert_eq!(book.items[3].place.first, 8);
    assert_eq!(book.items[4].label, "Payload");
    let plan = book.resize(0, Edge::End, 2).unwrap();
    let next = book.commit(BYTES, plan, None).unwrap().0;
    assert_eq!(
        next,
        BYTES
            .replace(
                "\"Type\" [:header {:span 2}]",
                "\"Type\" [:header {:span 3}]"
            )
            .replace(
                "\"Flags\" [:header {:span 2}]",
                "\"Flags\" [:header {:span 1}]"
            )
    );
    let mut form = Form::read(BYTES, &book, 3, 4);
    assert_eq!(form.name, "41");
    form.name = "ff".into();
    let next = book
        .commit(BYTES, Plan::Set(3, form.place), Some((&form, 4)))
        .unwrap()
        .0;
    assert_eq!(next, BYTES.replace("0x41", "0xff"));
    assert_eq!(
        book.swap_bytes(BYTES, 3, 4, 5).unwrap().0,
        BYTES.replace("0x41 0x42", "0x42 0x41")
    );
    render(Bytefield, &next);
    assert!(
        book.place(
            0,
            Place {
                size: 3,
                ..book.items[0].place
            }
        )
        .is_err()
    );
}

#[test]
fn malformed_and_huge_ranges_are_rejected() {
    for (format, s) in [
        (Packetdiag, "packetdiag {0-3: A; 2-4: B;}"),
        (Packetdiag, "packetdiag {5-4: Invalid;}"),
        (Rackdiag, "rackdiag {0: zero;}"),
        (
            Rackdiag,
            "rackdiag {99999999999999999999999999: too large;}",
        ),
        (
            Bytefield,
            "(draw-box \"bad\" {:span 9999999999999999999999})",
        ),
        (Bytefield, "(draw-box \"bad\" {:span 2])"),
        (Bytefield, "(draw-boxes (range 9))"),
    ] {
        assert!(Book::read(format, s).is_err(), "{s}")
    }
}

#[test]
fn bundled_protocol_examples_keep_styled_text_and_trailing_fields() {
    macro_rules! sample {
        ($key:literal) => {
            include_str!(concat!(
                "../../../../../../vendor/bytefield-svg/doc/modules/ROOT/examples/",
                $key,
                ".edn"
            ))
        };
    }
    for (s, name) in [
        (sample!("tcp"), "SYN"),
        (sample!("udp"), "Checksum"),
        (sample!("ipv4"), "Identification"),
        (sample!("ipv6"), "Traffic class"),
        (sample!("ethernet"), "FCS"),
        (sample!("ccsds"), "type"),
    ] {
        let book = Book::read(Bytefield, s).unwrap_or_else(|e| panic!("{name}: {e}"));
        let i = book
            .items
            .iter()
            .position(|item| item.label == name)
            .unwrap();
        let mut form = Form::read(s, &book, i, 0);
        form.name = "Edited".into();
        let plan = book.place(i, form.place).unwrap();
        let next = book.commit(s, plan, Some((&form, 0))).unwrap().0;
        assert_eq!(next, s.replacen(&format!("\"{name}\""), "\"Edited\"", 1));
        render(Bytefield, &next);
    }
}

#[test]
fn split_uses_two_compatible_declarations_and_preserves_the_total_extent() {
    for (kind, s, i, size) in [(Packetdiag, PACKET, 2, 6), (Bytefield, BYTES, 2, 2)] {
        let book = Book::read(kind, s).unwrap();
        let split = Partition {
            item: i,
            left: size,
            name: "Extra".into(),
        };
        let (next, choice) = split.apply(&book, s).unwrap();
        assert_eq!(choice, Some(Target::Item(i + 1, 0)));
        let after = Book::read(kind, &next).unwrap();
        let a = &after.items[i];
        let b = &after.items[i + 1];
        assert_eq!(a.label, "Length");
        assert_eq!(b.label, "Extra");
        assert_eq!(a.place.end(), b.place.first);
        assert_eq!(b.fill, a.fill);
        assert_eq!(book.extent(0), after.extent(0));
        render(kind, &next);
    }
}

#[test]
fn empty_rack_is_an_editable_target_and_can_be_removed_without_touching_the_other() {
    let b = Book::read(Rackdiag, RACK).unwrap();
    let (next, target) = b.add_rack(RACK, 0).unwrap();
    assert_eq!(target, Some(Target::Settings(1)));
    let after = Book::read(Rackdiag, &next).unwrap();
    assert_eq!(after.tracks[1].count, 12);
    assert_eq!(after.remove_empty_rack(&next, 1).unwrap().0, RACK);
    assert!(after.remove_empty_rack(&next, 0).is_err());
    render(Rackdiag, &next);
}

#[test]
fn discontinuity_resets_addresses_and_allows_label_plus_fill_in_one_change() {
    let s = "(draw-box \"A\")\n(draw-gap)\n(draw-box \"Tail\" {:span 2})";
    let book = Book::read(Bytefield, s).unwrap();
    assert_eq!(book.items[1].address(Bytefield), "Gap");
    assert_eq!(book.items[2].address(Bytefield), "+00–01");
    let mut form = Form::read(s, &book, 1, 0);
    form.fill = "#ffec99".into();
    let (tinted, _) = book
        .commit(s, Plan::Set(1, form.place), Some((&form, 0)))
        .unwrap();
    assert_eq!(
        tinted,
        s.replace("(draw-gap)", "(draw-gap nil {:fill \"#ffec99\"})")
    );
    assert!(
        Book::read(Bytefield, &tinted).unwrap().items[1]
            .label
            .is_empty()
    );
    render(Bytefield, &tinted);
    form.name = "Padding".into();
    let next = book
        .commit(s, Plan::Set(1, form.place), Some((&form, 0)))
        .unwrap()
        .0;
    assert_eq!(
        next,
        s.replace("(draw-gap)", "(draw-gap \"Padding\" {:fill \"#ffec99\"})")
    );
    render(Bytefield, &next);
}

#[test]
fn rack_and_packet_direction_settings_use_the_renderer_spelling() {
    for (f, s) in [(Rackdiag, RACK), (Packetdiag, PACKET), (Bytefield, BYTES)] {
        let book = Book::read(f, s).unwrap();
        let form = Form {
            reversed: f != Bytefield,
            name: book.tracks[0].title.clone(),
            place: Place {
                size: book.tracks[0].count,
                ..Default::default()
            },
            ..Default::default()
        };
        let next = book.settings(s, 0, &form).unwrap().0;
        assert_ne!(next, s);
        let new = Book::read(f, &next).unwrap();
        if f == Bytefield {
            assert!(!next.contains("draw-column-headers"))
        } else {
            assert!(new.tracks[0].reverse)
        }
        render(f, &next);
    }
}

#[test]
fn default_width_changes_before_headers_even_when_hiding_them() {
    let s = ";; note\r\n  (draw-column-headers)\r\n(draw-box \"Version\")";
    let book = Book::read(Bytefield, s).unwrap();
    for draw in [true, false] {
        let form = Form {
            place: Place {
                size: 8,
                ..Default::default()
            },
            reversed: draw,
            ..Default::default()
        };
        let next = book.settings(s, 0, &form).unwrap().0;
        assert!(next.starts_with(";; note\r\n(def boxes-per-row 8)\r\n"));
        assert_eq!(next.contains("  (draw-column-headers)"), draw);
        assert_eq!(Book::read(Bytefield, &next).unwrap().tracks[0].count, 8);
        render(Bytefield, &next);
    }
}
