//! Shared two-degree buckets for offline river geometry and masks.

pub(super) const COLUMNS: usize = 180;
pub(super) const ROWS: usize = 90;

fn cell(shifted: f64, dimension: usize) -> usize {
    ((shifted / 2.0).floor() as i32).clamp(0, dimension as i32 - 1) as usize
}

pub(super) fn cell_x(lon: f64) -> usize {
    cell(lon + 180.0, COLUMNS)
}

pub(super) fn cell_y(lat: f64) -> usize {
    cell(lat + 90.0, ROWS)
}

pub(super) fn index_points(
    cells: &mut [Vec<u32>],
    id: u32,
    points: &[[f32; 2]],
    remaining: usize,
) -> Option<usize> {
    let bounds = points
        .iter()
        .fold([180.0_f32, 90.0, -180.0, -90.0], |b, p| {
            [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ]
        });
    let x = |lon: f32| cell(f64::from(lon + 180.0), COLUMNS);
    let y = |lat: f32| cell(f64::from(lat + 90.0), ROWS);
    let count = (y(bounds[3]) - y(bounds[1]) + 1) * (x(bounds[2]) - x(bounds[0]) + 1);
    if count > remaining {
        return None;
    }
    for gy in y(bounds[1])..=y(bounds[3]) {
        for gx in x(bounds[0])..=x(bounds[2]) {
            cells[gy * COLUMNS + gx].push(id);
        }
    }
    Some(count)
}
