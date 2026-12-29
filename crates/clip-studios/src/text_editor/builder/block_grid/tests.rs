use super::*;
use edit::{Command::*, New, Place, STENCILS};

const SAMPLE: &str = include_str!("../../../../../../docs/examples/diagrams/blocks.mermaid");
fn read(s: &str) -> Blocks {
    Blocks::read(s).unwrap_or_else(|e| panic!("{e}\n{s}"))
}
fn edit(s: &str, op: edit::Command) -> String {
    let mut editor = read(s);
    let out = editor
        .execute(s, &mut View::default(), op)
        .expect("applicable command");
    read(&out);
    out
}
fn render(s: &str) {
    super::super::tests::render(Format::Mermaid, s)
}

#[test]
fn both_headers_use_the_registered_editor_and_native_renderer() {
    for s in [SAMPLE.to_owned(), SAMPLE.replacen("block-beta", "block", 1)] {
        assert_eq!(title(Format::Mermaid, &s), Some("Block diagram"));
        let b = read(&s);
        let items = &b.grid.items;
        assert_eq!(items.len(), 8);
        assert_eq!(items[4].children, [5, 6, 7]);
        assert_eq!(items[4].span, 3);
        assert_eq!(b.grid.links[3].ends, [5, 7]);
        assert_eq!(items[7].tint, Some(Color32::from_rgb(214, 245, 227)));
        assert_eq!(items[3].tint, Some(Color32::from_rgb(253, 227, 209)));
        assert!(b.separated.is_none());
        render(&s);
    }
}

#[test]
fn exact_crlf_frontmatter_comments_and_quoted_label_spans() {
    let s = "---\r\ntitle: Grid\r\n---\r\nblock\r\n  columns auto\r\n  α[\"\x60a ] end\x60\"]:2  b  %% keep me\r\n  α--\"wire\"-->b\r\n";
    let t = edit(s, Label(1.into(), "Compile".into()));
    assert_eq!(t, s.replace("a ] end", "Compile"));
    let t = edit(&t, Columns(0, Some(4)));
    assert_eq!(
        edit(&t, Label(Pick::Link(0), "stage".into())),
        t.replace("wire", "stage")
    );
    let t = edit(&t, Span(1, 3));
    assert!(t.contains("\"]:3  b  %% keep me\r\n"));
    assert!(t.contains("columns 4\r\n"));
    render(&t)
}

#[test]
fn exact_implicit_endpoints_become_movable_without_losing_the_link() {
    let s = "block-beta\n  columns 3\n  a[\"One\"]--\"push\"-->b  c\n";
    let labelled = edit(s, Label(2.into(), "Two".into()));
    assert_eq!(labelled, s.replace("b  c", "b[\"Two\"]  c"));
    let moved = edit(&labelled, Move(2, Place::Swap(3)));
    assert_eq!(
        moved,
        "block-beta\n  columns 3\n  a[\"One\"] c  b[\"Two\"]\n  a --\"push\"--> b\n"
    );
    assert_eq!(read(&moved).grid.links[0].ends, [1, 3]);
    assert_eq!(
        edit(s, Delete(Pick::Link(0))),
        "block-beta\n  columns 3\n  a[\"One\"] b  c\n"
    );
    render(&moved)
}

#[test]
fn editing_an_explicit_link_preserves_spacing_elsewhere() {
    let original = SAMPLE.replace("cache --> pack", "cache -- \"artifacts\" --> pack");
    let switched = edit(&original, Reverse(3));
    assert_eq!(
        switched,
        original.replace(
            "cache -- \"artifacts\" --> pack",
            "pack -- \"artifacts\" --> cache"
        )
    );
    let bidirectional = edit(&switched, Marker(3, "<-->"));
    let t = edit(&bidirectional, Label(Pick::Link(3), String::new()));
    assert_eq!(t, switched.replace("-- \"artifacts\" -->", "<-->"));
    render(&t);
    let t = edit(SAMPLE, Connect(3, 7));
    assert_eq!(t, format!("{SAMPLE}  alerts --> pack\n"));
    render(&t);
}

#[test]
fn nested_gap_can_be_filled_and_an_occupied_cell_swapped() {
    let t = edit(
        SAMPLE,
        Add(Place::Gap(6, 0), New::Shape(1), "Link".into(), 1, None),
    );
    assert_eq!(t, SAMPLE.replace("  space  ", "  item1(\"Link\")  "));
    let moved = edit(&t, Move(1, Place::Swap(6)));
    let b = read(&moved);
    assert_eq!(b.grid.items[6].data.id, "push");
    assert_eq!(b.grid.links[0].ends, [6, 2]);
    assert_eq!(b.grid.items[1].parent, 0);
    render(&moved);
}

#[test]
fn spanning_gaps_split_at_the_clicked_cell_and_cross_rows() {
    let s = "block\ncolumns 3\nA space:3\nB\n";
    let t = edit(
        s,
        Add(Place::Gap(2, 1), New::Shape(0), "New".into(), 1, None),
    );
    assert_eq!(t, "block\ncolumns 3\nA space item1[\"New\"] space\nB\n");
    let b = read(s);
    assert_eq!(b.map.tiles[3].row, 1);
    assert_eq!(b.map.tiles[3].col, 1);
    let t = edit(s, Move(3, Place::Gap(2, 0)));
    assert_eq!(t, "block\ncolumns 3\nA B space:2\nspace\n");
    render(&t)
}

#[test]
fn nested_shape_gallery_round_trips_with_the_real_parser() {
    let mut s = "block-beta\n  columns 5\n".to_owned();
    for (k, shape) in STENCILS.iter().enumerate() {
        s = edit(
            &s,
            Add(
                Place::Tail(0, 0),
                New::Shape(k),
                shape.label.into(),
                1,
                None,
            ),
        );
        let b = read(&s);
        assert_eq!(b.grid.items[k + 1].data.block_type, shape.key)
    }
    let t = edit(&s, Direction(STENCILS.len(), "down"));
    assert!(t.ends_with(">(down)\n"));
    render(&t)
}

#[test]
fn deleting_group_keeps_unrelated_class_targets_and_annotations() {
    let t = edit(SAMPLE, Delete(4.into()));
    assert!(t.contains("class push good\n"));
    assert!(t.contains("style alerts"));
    assert!(!t.contains("worker") && !t.contains("cache") && !t.contains("pack"));
    render(&t)
}

#[test]
fn group_wrap_unpack_and_anonymous_ids_keep_valid_structures() {
    let s = "block\n  columns 2\n  a[\"F\"] b\n";
    let t = edit(s, Group(1));
    assert_eq!(read(&t).grid.items[1].children, [2]);
    assert_eq!(edit(&t, Unpack(1)), s);
    let t = edit(
        s,
        Add(Place::Tail(0, 0), New::Group, "Stage".into(), 2, None),
    );
    render(&t);
    let anonymous = "block\n  columns 2\n  block\n    p q\n  end\n";
    let t = edit(anonymous, Span(1, 2));
    assert!(t.contains("block:group1:2"));
    render(&t)
}

#[test]
fn invalid_nesting_spans_and_cyclic_moves_are_not_accepted() {
    assert!(Grid::read("block\ncolumns 0\nx").is_err());
    assert!(Grid::read("block\ncolumns 3\nspace:2500").is_err());
    let b = read(SAMPLE);
    assert!(!b.grid.fits(4, Place::Tail(4, 0)));
    assert!(!b.grid.fits(4, Place::Swap(5)));
    assert!(!b.grid.fits(5, Place::Swap(4)));
    assert!(!b.grid.connectable(1, 2));
    assert!(!b.grid.connectable(5, 6));
    assert!(!b.grid.connectable(2, 2));
}

#[test]
fn layout_hits_nested_items_edges_and_each_spare_cell() {
    let b = read(SAMPLE);
    let map = &b.map;
    for i in [1, 2, 3, 5, 7] {
        let rect = map.tiles[i].rect;
        assert_eq!(map.hit(&b.grid, rect.center()), Some(i.into()));
        assert!(map.tiles[b.grid.items[i].parent].rect.contains_rect(rect));
    }
    for slot in &map.slots {
        assert_eq!(map.plus(slot.rect.center()).unwrap().place, slot.place);
    }
    let label = map.routes[1].label.unwrap();
    assert_eq!(map.hit(&b.grid, label.center()), Some(Pick::Link(1)));
}

#[test]
fn inserting_on_a_crossing_link_preserves_its_label_and_second_marker() {
    let original = SAMPLE.replace("cache --> pack", "cache -- \"artifacts\" --> pack");
    let b = read(&original);

    let place = Place::Gap(6, 0);
    let slot = b.map.slots.iter().find(|s| s.place == place).unwrap();
    assert_eq!(slot.crossing, Some(3));
    assert!(!b.map.routes[3].label.unwrap().contains(slot.button));
    let t = edit(
        &original,
        Add(place, New::Shape(0), "Route".into(), 1, slot.crossing),
    );
    assert_eq!(
        t,
        original
            .replace("  space  ", "  item1[\"Route\"]  ")
            .replace("--> pack", "--> item1\n  item1 --> pack")
    );
    render(&t)
}

#[test]
fn a_span_at_the_end_of_a_row_must_not_clip_nested_children() {
    let t = edit(SAMPLE, Span(1, 2));
    let b = read(&t);
    for tile in b.map.tiles {
        assert!(b.map.bounds.contains_rect(tile.rect))
    }
    render(&t)
}

#[test]
fn ungrouping_keeps_comments_nested_grids_and_child_directives() {
    let s = "block-beta\n  block:g\n    %% retained\n    columns 2\n    a b\n    style g fill:#666\n    class a,b blue\n  end\n  classDef blue fill:#99ccff\n";
    let t = edit(s, Unpack(1));
    assert!(t.contains("%% retained"));
    assert!(t.contains("class a,b blue"));
    assert!(!t.contains("columns") && !t.contains("style g") && !t.contains("block:g"));
    render(&t);
}

#[test]
fn clipping_deep_or_overwide_inputs_exits_cleanly() {
    let s = format!(
        "block\n{}leaf\n{}",
        "block\n".repeat(50),
        "end\n".repeat(50)
    );
    assert!(Blocks::read(&s).is_err());
    assert!(Blocks::read("block\ncolumns 99999999\nx").is_err());
}

#[test]
fn title_and_composite_labels_edit_independently_from_children() {
    let s = "block-beta\n  columns 2\n  block:job[\"Checkout\"]:2\n    columns 2\n    p[\"Checkout\"] q\n  end\n";
    let t = edit(s, Label(1.into(), "Group".into()));
    assert_eq!(t, s.replacen("Checkout", "Group", 1));
    assert_eq!(
        edit(s, Columns(1, Some(3))),
        s.replace("    columns 2", "    columns 3")
    );
    render(&t);
}

#[test]
fn class_override_and_explicit_fill_do_not_recolor_siblings() {
    let changed = edit(SAMPLE, Fill(3, "#d0ebff".into()));
    assert_eq!(changed, SAMPLE.replace("#fde3d1", "#d0ebff"));
    let second = edit(&changed, Fill(1, "#ffec99".into()));
    assert!(second.ends_with("  style push fill:#ffec99\n"));
    let b = read(&second);
    assert_eq!(b.grid.items[1].tint, Some(Color32::from_rgb(255, 236, 153)));
    assert_eq!(b.grid.items[7].tint, Some(Color32::from_rgb(214, 245, 227)));
    render(&second)
}

#[test]
fn a_diagonal_does_not_take_the_lane_reserved_for_a_straight_connection() {
    let b = read(SAMPLE);
    let hole = b
        .map
        .slots
        .iter()
        .find(|s| s.place == Place::Gap(6, 0))
        .unwrap();
    assert_eq!(hole.crossing, Some(3));
    assert!(
        b.map.routes[2]
            .points
            .windows(2)
            .all(|w| !Rect::from_two_pos(w[0], w[1]).intersects(hole.rect.shrink(8.)))
    );
}

#[test]
fn interleaved_references_keep_first_cell_positions_after_a_move() {
    let s = "block\n  columns 3\n  a b\n  a--\"x\"-->b  %% keep\n  c\n";
    let changed = edit(s, Move(1, Place::Swap(3)));
    let b = read(&changed);
    assert_eq!(b.grid.items[3].data.id, "a");
    assert_eq!(b.grid.links[0].ends, [3, 2]);
    assert!(changed.contains("%% keep"));
    assert!(changed.contains("a --\"x\"--> b"));
    render(&changed)
}
