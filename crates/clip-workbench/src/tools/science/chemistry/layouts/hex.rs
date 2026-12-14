//! The seven periods form walks on a flat-top hex lattice. X is a column,
//! Y counts half rows. Keep the two uncommon-element runs inline.
use super::*;

fn lattice(z: usize) -> (i32, i32) {
    if z == 1 {
        return (0, 0);
    }
    let (group, period) = cell(z);
    let k = period as i32 - 1;
    match group {
        _ if period == 8 => RARE[group - 3],
        _ if period == 9 => HEAVY[group - 3],
        1 => (k, -k),
        2 => (k, 2 - k),
        3 => (k, 4 - k),
        4..=8 => (k, k + 2 * (group as i32 - 4)),
        9 => (k - 1, k + 9),
        10 => (1, 2 * k + 5),
        11 => (0, 2 * k + 6),
        12 => (2 - k, if k == 3 { 11 } else { k + 6 }),
        13..=17 => (-k, 2 * (17 - group as i32) - k),
        _ => (0, -2 * (k + 1)),
    }
}
const RARE: [(i32, i32); 15] = [
    (5, -1),
    (6, 0),
    (7, -1),
    (8, -2),
    (9, -3),
    (10, -2),
    (10, 0),
    (10, 2),
    (10, 4),
    (9, 5),
    (8, 4),
    (7, 3),
    (6, 2),
    (5, 1),
    (5, 3),
];
const HEAVY: [(i32, i32); 15] = [
    (6, -2),
    (7, -3),
    (8, -4),
    (9, -5),
    (10, -4),
    (11, -3),
    (11, -1),
    (11, 1),
    (11, 3),
    (11, 5),
    (10, 6),
    (9, 7),
    (8, 6),
    (7, 5),
    (6, 4),
];
pub(super) fn create(m: &mut Map) {
    let base = 3f32.sqrt() / 2.;
    for z in 1..=118 {
        let (x, y) = lattice(z);
        let c = pos2(x as f32 * base, y as f32 * 0.5);
        let outline = (0..6)
            .map(|i| c + radial(i as f32 * 60.) / (2. * base))
            .collect();
        m.polygon(z, outline, c);
    }
    // A broken line bridges jumps in the outer walk, e.g. noble gas to alkali.
    for (k, end) in [10, 18, 36, 54, 86, 118].into_iter().enumerate() {
        let k = k as i32 + 1;
        let xy = |z| {
            let (x, y) = lattice(z);
            pos2(x as f32 * base, y as f32 * 0.5)
        };
        m.routes.push(vec![xy(end - 1), xy(end)]);
        if k == 4 {
            m.routes.push(vec![xy(39), xy(40)]);
        }
        if end < 118 {
            m.routes.push(vec![xy(end), xy(end + 1)]);
        }
        if k >= 4 {
            let nine = xy(end - 9);
            let ten = xy(end - 8);
            m.routes.push(vec![nine, pos2(2. * base, ten.y + 0.5), ten]);
            let eleven = xy(end - 7);
            let twelve = xy(end - 6);
            m.routes
                .push(vec![eleven, pos2(twelve.x, twelve.y + 1.), twelve]);
        }
        let left = xy(end - 5);
        let right = xy(end - 6);
        let low = pos2(0., (8 + k) as f32 * 0.5);
        let start = pos2(right.x, low.y - right.x / (2. * base));
        if k < 3 {
            m.routes.push(vec![right, start, low, left]);
        } else {
            m.routes.push(vec![right, pos2(left.x, right.y - 1.), left]);
        }
    }
    m.guide(pos2(8.1 * base, 0.55), 3);
    // Place the group labels just beyond their outermost members.
    for (group, z, angle) in [
        (1, 87, -30.),
        (2, 88, -30.),
        (4, 104, 30.),
        (5, 105, 0.),
        (6, 106, 0.),
        (7, 107, 30.),
        (8, 108, 30.),
        (9, 109, 60.),
        (10, 110, 60.),
        (11, 111, 90.),
        (12, 112, 150.),
        (13, 113, 180.),
        (14, 114, 180.),
        (15, 115, 180.),
        (16, 116, 180.),
        (17, 117, 210.),
        (18, 118, -90.),
    ] {
        let (x, y) = lattice(z);
        m.guide(
            pos2(x as f32 * base, y as f32 * 0.5) + radial(angle) * 0.92,
            group,
        );
    }
}
