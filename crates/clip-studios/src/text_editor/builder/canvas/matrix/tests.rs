use super::*;

#[test]
fn interleaved_headings_keep_original_card_and_wire_ids() {
    let section = || Card {
        section: true,
        ..Card::default()
    };
    let board = Board {
        cards: vec![Card::new("Source"), section(), Card::new("Sink"), section()],
        wires: vec![Wire::new(0, 2, "data"), Wire::new(3, 2, "note")],
        ..Default::default()
    };
    let m = Matrix::new(&board);
    assert_eq!(m.axes, [0, 2, 3]);
    assert!(matches!(
        m.action(Target::Cell([0, 1])),
        Some(Gesture::Select(Some(Pick::Link(0))))
    ));
    assert!(matches!(
        m.action(Target::Cell([2, 1])),
        Some(Gesture::Select(Some(Pick::Link(1))))
    ));
    assert!(
        matches!(m.action(Target::Cell([1,0])),Some(Gesture::Join(a,b)) if a.node==2 && b.node==0)
    );
    assert!(m.action(Target::Cell([1, 2])).is_none());
    assert!(
        matches!(m.action(Target::Axis(1)),Some(Gesture::Select(Some(Pick::Port(p)))) if p.node==2)
    );
}

#[test]
fn repeated_inspection_cycles_parallel_links_in_either_direction() {
    let mut board = Board {
        cards: vec![Card::new("A"), Card::new("B")],
        wires: vec![
            Wire::new(0, 1, "One"),
            Wire::new(1, 1, "Loop"),
            Wire::new(1, 0, "Two"),
        ],
        undirected: true,
        ..Default::default()
    };
    for (cell, id) in [([0, 1], 0), ([1, 0], 2), ([0, 1], 0), ([1, 1], 1)] {
        let m = Matrix::new(&board);
        assert_eq!(m.entries([1, 1]), [1]);
        let Some(Gesture::Select(pick)) = m.action(Target::Cell(cell)) else {
            panic!()
        };
        assert_eq!(pick, Some(Pick::Link(id)));
        board.selected = pick;
    }
}

#[test]
fn pinned_headers_and_cells_pick_the_same_source_indices_after_both_axes_scroll() {
    // A partial first row / column is visible. Its covered pixels belong to
    // the pinned headers, while the rest belongs to that original cell.
    let viewport = Rect::from_min_size(pos2(273., 534.), vec2(530., 430.));
    let origin = Pos2::ZERO - viewport.min.to_vec2();
    let grid = Grid {
        viewport,
        origin,
        header: vec2(175., 36.),
        step: vec2(36., 35.),
        c: WorkbenchColors::from_palette(&Default::default()),
    };
    let corner = grid.corner();
    assert_eq!(corner.min, Pos2::ZERO);
    assert_eq!(grid.hit(corner.center(), 36), None);
    let first = grid.cell([15, 7]).center();
    assert_eq!(grid.hit(pos2(82., first.y), 36), Some(Target::Axis(15)));
    let seen = grid.cell([18, 17]).center();
    assert_eq!(grid.hit(pos2(seen.x, 14.), 36), Some(Target::Axis(17)));
    assert_eq!(grid.hit(pos2(22., seen.y), 36), Some(Target::Axis(18)));
    assert_eq!(grid.hit(seen, 36), Some(Target::Cell([18, 17])));
    assert_eq!(grid.hit(seen, 18), None);
}

#[test]
fn empty_and_dangling_models_never_invent_a_visible_link() {
    let board = Board {
        cards: vec![Card::new("Single")],
        wires: vec![
            Wire::new(0, 42, "missing"),
            Wire::new(usize::MAX, 0, "missing"),
        ],
        ..Default::default()
    };
    let m = Matrix::new(&board);
    assert!(m.entries([0, 0]).is_empty());
    assert!(m.action(Target::Cell([0, 0])).is_none());
    assert!(Matrix::new(&Board::default()).axes.is_empty());
}
