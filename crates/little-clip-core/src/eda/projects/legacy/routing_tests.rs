use super::*;

fn row(x: i32, y: i32, z: i32) -> Cell {
    [x, y, z]
        .map(i32::to_le_bytes)
        .as_flattened()
        .try_into()
        .unwrap()
}

fn directory(counts: &[(usize, u32)]) -> [u8; 1206] {
    let mut bytes = [0; 1206];
    bytes[..4].copy_from_slice(&[0, 255, 0x27, 0x20]);
    for &(tag, n) in counts {
        let at = 10 + tag * 16;
        bytes[at..at + 4].copy_from_slice(&n.to_le_bytes());
    }
    bytes
}

#[test]
fn pages_and_permutation_assign_paths_to_their_physical_layers() {
    let dir = directory(&[
        (26, 2),
        (27, 2),
        (29, 2),
        (61, 2),
        (62, 2),
        (63, 2),
        (64, 3),
        (69, 3),
    ]);
    let mut s = Sections {
        directory: &dir,
        data: vec![&[]; 75],
    };
    let mut control = [0; 188];
    control[186] = 2;
    s.data[25] = &control;
    // Two serialized nodes in reverse address order.
    let pages = [row(900, 956, 0), row(112, 168, 1)];
    s.data[26] = pages.as_flattened();
    s.data[27] = &[1, 0, 0, 0, 1, 0, 0, 0];
    let handles = [900u32.to_le_bytes(), 112u32.to_le_bytes()];
    s.data[29] = handles.as_flattened();
    let nodes = [row(0, 0, 0x800000); 2];
    s.data[61] = nodes.as_flattened();
    let mut records = [[0; 48]; 2];
    for path in &mut records {
        path[4..8].copy_from_slice(&75_000i32.to_le_bytes());
    }
    records[0][20] = 2;
    records[1][20] = 1;
    s.data[62] = records.as_flattened();
    s.data[63] = &[1, 0, 0, 0];
    // The first path has two straight runs joined diagonally.
    let cells = [
        row(0, 0, 1_500_000),
        row(3_000_000, 1_500_000, 4_500_000),
        row(0, 0, 1_500_000),
    ];
    s.data[64] = cells.as_flattened();
    let mut layers = [0; 12 + 3 * 152];
    layers[152 + 8] = 1;
    layers[152 + 44] = 1;
    layers[304 + 8] = 1;
    s.data[69] = &layers;
    let mut out = Drawing::new("PADS binary PCB", "fixture".into(), "mm");
    let token = AtomicBool::new(false);
    traces(&s, [0.; 2], &mut out, &token).unwrap();
    assert_eq!(out.layers["Bottom copper"], 3);
    assert_eq!(out.layers["Top copper"], 1);
    assert_eq!(out.details[0].1, "4 segments · 0 arcs");
    s.data[29] = &[112, 0, 0, 0, 112, 0, 0, 0];
    assert!(traces(&s, [0.; 2], &mut out, &token).is_err());
    s.data[29] = handles.as_flattened();
    s.data[63] = &[0; 4];
    assert!(traces(&s, [0.; 2], &mut out, &token).is_err());
}

#[test]
fn coordinates_and_arcs_follow_the_saved_axis_and_origin() {
    let cell = row(1_500_000, 3_000_000, 4_500_000);
    assert_eq!(
        endpoints(&cell, [0., 1_500_000.], true),
        [[1., 1.], [3., 1.]]
    );
    assert_eq!(
        endpoints(&cell, [1_500_000., 0.], false),
        [[1., 1.], [1., 3.]]
    );
    let run = [
        row(1_500_000, 0, 1_500_000),
        row(-1_500_000, -1_500_000, 0),
        row(1_500_000, 1_500_000, 162_000_000),
        row(0, 1_500_000, 0),
    ];
    let points = arc(&run, [0.; 2], true).unwrap();
    assert_eq!(points.first(), Some(&[1., 0.]));
    assert_eq!(points.last(), Some(&[0., 1.]));
    assert!(points.iter().all(|[x, y]| (x.hypot(*y) - 1.).abs() < 1e-6));
    assert!(arc(&run[..3], [0.; 2], true).is_err());
}

#[test]
fn duplicate_via_junctions_share_one_pad_and_drill() {
    let dir = directory(&[(4, 1), (14, 1), (16, 1), (23, 1), (60, 3)]);
    let mut s = Sections {
        directory: &dir,
        data: vec![&[]; 75],
    };
    let mut stack = [0; 64];
    stack[..4].copy_from_slice(&600_000i32.to_le_bytes());
    stack[4..8].copy_from_slice(&300_000i32.to_le_bytes());
    stack[28] = 254;
    stack[29] = 3;
    let mut fp = [0; 112];
    fp[64..66].copy_from_slice(&65534u16.to_le_bytes());
    for i in [72, 88, 92] {
        fp[i] = 1;
    }
    s.data[4] = &stack;
    s.data[14] = &fp;
    s.data[16] = &[0; 8];
    let mut via = [0; 64];
    via[27] = 14;
    via[31] = 23;
    via[32] = 2;
    let rows = [via, via, [0; 64]];
    s.data[60] = rows.as_flattened();
    let mut out = Drawing::new("PADS binary PCB", "fixture".into(), "mm");
    vias(&s, [0.; 2], &mut out, &AtomicBool::new(false)).unwrap();
    assert_eq!(out.layers["Vias"], 1);
    assert_eq!(out.layers["Drills"], 1);
}
