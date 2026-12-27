use super::*;
#[test]
fn erasing_blank_space_does_not_extend_the_draft() {
    let src = "keep";
    let grid = Grid::parse(Format::Svgbob, src).unwrap();
    let tools = Tools {
        tool: Tool::Erase,
        ..Default::default()
    };
    assert_eq!(
        grid.apply(src, &tools.draw(&grid, (5, 0), (12, 8)).stamp),
        src
    );
    assert_eq!(
        grid.apply(src, &tools.draw(&grid, (3, 0), (9, 4)).stamp),
        "kee "
    );
}

#[test]
fn drawing_preserves_untouched_unicode_and_line_endings() {
    let src = "●╰──  \r\n\r\nkeep\n";
    let grid = Grid::parse(Format::Svgbob, src).unwrap();
    let tools = Tools {
        tool: Tool::Arrow,
        route: Route::Straight,
        ..Default::default()
    };
    assert_eq!(
        grid.apply(src, &tools.draw(&grid, (4, 1), (1, 1)).stamp),
        "●╰──  \r\n <---\r\nkeep\n"
    );
    assert_eq!(
        Grid::parse(Format::Svgbob, "").unwrap().apply(
            "",
            &Tools {
                tool: Tool::Box,
                ..Default::default()
            }
            .draw(&grid, (3, 2), (0, 0))
            .stamp
        ),
        "+--+\n|  |\n+--+\n"
    );
}

const FLOW: &str = include_str!("../../../../../../docs/examples/diagrams/pipeline.svgbob");
const GOAT: &str = include_str!("../../../../../../docs/examples/diagrams/unicode.goat");
const DITAA: &str = include_str!("../../../../../../docs/examples/diagrams/shapes.ditaa");

#[test]
fn recognized_boxes_cover_each_fixture_even_with_shared_walls() {
    let blocks = Grid::parse(Format::Ditaa, DITAA).unwrap();
    assert_eq!(blocks.boxes.len(), 11, "{:?}", blocks.boxes);
    assert_eq!(blocks.box_at((16, 11)), Some(Area::new((13, 10), (26, 12))));
    let grid = Grid::parse(Format::Svgbob, FLOW).unwrap();
    assert_eq!(grid.boxes.len(), 3);
    assert_eq!(grid.box_at((2, 1)), Some(Area::new((0, 0), (11, 2))));
    assert_eq!(
        grid.read(grid.label_at((32, 1)).unwrap()),
        "Native renderer"
    );
    let goat = Grid::parse(Format::Goat, GOAT).unwrap();
    assert_eq!(goat.boxes.len(), 3);
    assert_eq!(goat.symbols, Symbols::Unicode);
    let ascii = Grid::parse(
        Format::Goat,
        include_str!("../../../../../../docs/examples/diagrams/pipeline.goat"),
    )
    .unwrap();
    assert_eq!(ascii.boxes.len(), 3);
}
#[test]
fn partial_overlap_copy_and_collisions_use_the_original_grid() {
    let s = "abcdef   X\r\nleave me\n";
    let grid = Grid::parse(Format::Svgbob, s).unwrap();
    let a = Area::new((0, 0), (5, 0));
    let moved = grid.transfer(a, a.shifted((1, 0), (3, 0)), false);
    assert!(moved.warning(false).is_none());
    assert_eq!(grid.apply(s, &moved.stamp), "  abcdef X\r\nleave me\n");
    let conflict = grid.transfer(a, a.shifted((0, 0), (4, 0)), false);
    assert_eq!(conflict.conflicts, [(9, 0)]);
    assert!(conflict.warning(false).is_some());
    assert!(conflict.warning(true).is_none());
    let copy = grid.transfer(a, a.shifted((0, 0), (0, 2)), true);
    assert_eq!(grid.apply(s, &copy.stamp), format!("{s}abcdef\r\n"));
    assert_eq!(a.shifted((0, 0), (255, 127)).end(), (255, 127));
}
#[test]
fn unicode_box_resize_preserves_text_and_refuses_clipping() {
    let grid = Grid::parse(Format::Goat, GOAT).unwrap();
    let a = grid.box_at((6, 1)).unwrap();
    let resized = grid.resize(a, (a.right + 2, a.bottom + 1));
    assert!(!resized.conflicts.is_empty());
    let source = "╭─────╮\r\n│猫ABC │\r\n╰─────╯";
    let grid = Grid::parse(Format::Goat, source).unwrap();
    let area = grid.boxes[0];
    let bigger = grid.resize(area, (8, 3));
    let next = grid.apply(source, &bigger.stamp);
    assert_eq!(
        next,
        "╭───────╮\r\n│猫ABC   │\r\n│       │\r\n╰───────╯\r\n"
    );
    assert!(grid.resize(area, (4, 2)).warning(true).is_some());
    super::super::tests::render(Format::Goat, &next);
}
#[test]
fn ditaa_options_survive_styling_and_drawing_before_footer() {
    let src = "\u{feff}@startditaa --no-shadows, scale=0.7\r\n+------+\r\n|cRED A|\r\n+------+\r\n@endditaa\r\n";
    let grid = Grid::parse(Format::Ditaa, src).unwrap();
    assert_eq!(grid.rows.len(), 3);
    let changed = grid.style(grid.boxes[0], Some(Area::new((1, 1), (4, 1))), "cGRE");
    assert_eq!(grid.apply(src, &changed.stamp), src.replace("cRED", "cGRE"));
    let pen = Tools {
        tool: Tool::Box,
        text: "Output".into(),
        shape: 2,
        tint: Some(1),
        ..Default::default()
    };
    let plan = pen.draw(&grid, (0, 4), (11, 7));
    assert!(plan.warning(false).is_none());
    let next = grid.apply(src, &plan.stamp);
    assert!(next.contains("cGRE {s}"));
    assert!(next.ends_with("+----------+\r\n@endditaa\r\n"));
    assert!(next.starts_with("\u{feff}@startditaa --no-shadows, scale=0.7\r\n"));
    assert!(pen.draw(&grid, (0, 4), (3, 6)).warning(true).is_some());
    super::super::tests::render(Format::Ditaa, &next);
}
#[test]
fn attaching_lines_preserves_box_walls_and_draws_appropriate_elbows() {
    let s = "+---+     +---+\n|One|     |Two|\n+---+     +---+";
    let grid = Grid::parse(Format::Svgbob, s).unwrap();
    let arrow = Tools {
        tool: Tool::Arrow,
        route: Route::Straight,
        ..Default::default()
    };
    let line = arrow.draw(&grid, (1, 1), (11, 1));
    assert!(line.conflicts.is_empty());
    let next = grid.apply(s, &line.stamp);
    assert_eq!(next, s.replace("|     |", "|---->|"));
    super::super::tests::render(Format::Svgbob, &next);
    let grid = Grid::parse(Format::Goat, GOAT).unwrap();
    let elbow = Tools {
        route: Route::Across,
        ..arrow
    }
    .draw(&grid, (2, 4), (9, 7));
    assert_eq!(elbow.stamp[&(9, 4)], '┐');
    assert_eq!(elbow.stamp[&(9, 7)], '▼');
    assert!(
        Tools {
            tool: Tool::Box,
            ..Default::default()
        }
        .draw(&grid, (4, 5), (4, 5))
        .stamp
        .is_empty()
    );
    assert!(Grid::parse(Format::Svgbob, &"x\n".repeat(129)).is_err());
}

#[test]
fn moving_twice_preserves_the_direction_and_untouched_nodes() {
    let mut text = FLOW.to_owned();
    for target in [(21, 5), (3, 7), (0, 0)] {
        let grid = Grid::parse(Format::Svgbob, &text).unwrap();
        let area = *grid
            .boxes
            .iter()
            .find(|&&a| grid.read(a).contains("Source"))
            .unwrap();
        let dest = area.shifted(area.start(), target);
        let next = grid.linked(area, grid.transfer(area, dest, false));
        assert!(
            next.warning(false).is_none(),
            "{:?} {text}",
            next.warning(false)
        );
        text = grid.apply(&text, &next.stamp);
        assert!(
            text.contains(">| Native renderer +----->| Preview   |"),
            "{text}"
        );
        assert_eq!(text.matches('>').count(), 2);
        super::super::tests::render(Format::Svgbob, &text);
    }
}

#[test]
fn resizing_a_unicode_node_shortens_a_connected_stroke() {
    let grid = Grid::parse(Format::Goat, GOAT).unwrap();
    let area = grid.box_at((5, 1)).unwrap();
    let plan = grid.linked(area, grid.resize(area, (15, 5)));
    assert!(plan.warning(false).is_none(), "{:?}", plan.warning(false));
    let next = grid.apply(GOAT, &plan.stamp);
    assert!(next.contains("○──►│ Source   ├──►│ Render"), "{next}");
    super::super::tests::render(Format::Goat, &next);
}

#[test]
fn automatic_connections_use_free_ports_and_clear_the_middle_box() {
    let grid = Grid::parse(Format::Svgbob, FLOW).unwrap();
    let tool = Tools {
        tool: Tool::Arrow,
        ..Default::default()
    };
    let plan = tool.draw(&grid, (5, 1), (48, 1));
    assert!(plan.warning(false).is_none());
    let result = grid.apply(FLOW, &plan.stamp);
    let mut original = FLOW.to_string();
    let wall = FLOW.rfind("+----------+").unwrap() + 5;
    original.replace_range(wall..wall + 1, "+");
    assert!(result.starts_with(&original), "{result}");
    assert_eq!(result.lines().count(), 6, "{result}");
    assert!(result.contains('^'), "{result}");
    let round_trip = Grid::parse(Format::Svgbob, &result).unwrap();
    assert_eq!(round_trip.boxes.len(), 3, "{result}");
    super::super::tests::render(Format::Svgbob, &result);
}

#[test]
fn one_row_nudges_round_trip_adjacent_elbows() {
    let mut s = FLOW.to_owned();
    for y in 1..4 {
        let grid = Grid::parse(Format::Svgbob, &s).unwrap();
        let area = grid.box_at((19, y)).unwrap();
        let plan = grid.linked(
            area,
            grid.transfer(area, area.shifted((0, 0), (0, 1)), false),
        );
        assert!(
            plan.warning(false).is_none(),
            "{:?} {s}",
            plan.warning(false)
        );
        s = grid.apply(&s, &plan.stamp);
        assert_eq!(s.matches('>').count(), 2, "{s}");
    }
}
