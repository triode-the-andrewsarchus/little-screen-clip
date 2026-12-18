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
