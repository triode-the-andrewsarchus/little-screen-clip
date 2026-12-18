//! Interpolation and deposition on finite, nonperiodic detector grids.

/// Weights for a tent reconstruction kernel at pixel-centered indices.
/// Off-array taps are lost. Do not renormalize them at a physical edge.
pub fn bilinear([width, height]: [usize; 2], x: f64, y: f64) -> impl Iterator<Item = (usize, f64)> {
    let (u, v) = (x - x.floor(), y - y.floor());
    [
        (0, 0, (1. - u) * (1. - v)),
        (0, 1, (1. - u) * v),
        (1, 0, u * (1. - v)),
        (1, 1, u * v),
    ]
    .into_iter()
    .filter_map(move |(a, b, w)| {
        let x = (x.floor() as isize).saturating_add(a) as usize;
        let y = (y.floor() as isize).saturating_add(b) as usize;
        (x < width && y < height && w > 0.).then(|| (x + width * y, w))
    })
}

/// Integrate a destination pixel over the corresponding rectangular
/// source pixels. Each fraction is measured in destination pixel area.
pub fn footprint(
    [x, y]: [u32; 2],
    [w, h]: [u32; 2],
    [nw, nh]: [u32; 2],
    mut add: impl FnMut(u32, u32, f64),
) {
    let edges = |i: u32, n: u32, m: u32| {
        let scale = f64::from(n) / f64::from(m);
        let a = i as f64 * scale;
        let b = (i + 1) as f64 * scale;
        ((a as u32)..(b.ceil() as u32).min(n), move |k: u32| {
            (b.min((k + 1) as f64) - a.max(k as f64)) / scale
        })
    };
    let (rows, vertical) = edges(y, h, nh);
    let (cols, horizontal) = edges(x, w, nw);
    for y in rows {
        let wy = vertical(y);
        for x in cols.clone() {
            add(x, y, wy * horizontal(x));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangular_tent_reproduces_a_plane_and_loses_missing_edge_taps() {
        let integral = |x, y| {
            bilinear([7, 3], x, y)
                .map(|(i, w)| (i + 1) as f64 * w)
                .sum::<f64>()
        };
        assert_eq!(integral(4.25, 1.75), 1. + 4.25 + 7. * 1.75);
        assert_eq!(integral(-0.25, 2.), 0.75 * 15.);
        assert_eq!(integral(6.5, 2.5), 0.25 * 21.);
        assert_eq!(integral(3., -2.), 0.);
    }
}
