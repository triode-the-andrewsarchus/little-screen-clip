//! Project power into direction space using a triangular kernel. The pupil
//! has more than 2× zero padding to keep its autocorrelation non-periodic
//! over the passband. Average optical paths before taking any phases.
use super::{Grid, Term, Vector2};

#[derive(Clone, Copy, Default)]
pub(super) struct Cell {
    pub weight: f64,
    path: Vector2<f64>,
    moments: [f64; 3],
}

impl Cell {
    fn add(&mut self, path: Vector2<f64>, w: f64) {
        self.weight += w;
        self.path += w * path;
        self.moments[0] += w * path.x * path.x;
        self.moments[1] += w * path.x * path.y;
        self.moments[2] += w * path.y * path.y;
    }

    pub fn mean(&self, z: f64) -> f64 {
        (self.path.x + z * self.path.y) / self.weight
    }

    fn variance(&self, z: f64) -> f64 {
        let [a, b, c] = self.moments;
        ((a + z * (2. * b + z * c)) / self.weight - self.mean(z).powi(2)).max(0.)
    }
}

pub(super) fn bin(side: usize, nm: f64, terms: &[Term]) -> Result<(Grid, Vec<Cell>), String> {
    let mut min = Vector2::repeat(f64::INFINITY);
    let mut max = Vector2::repeat(f64::NEG_INFINITY);
    for t in terms {
        min = min.inf(&t.q);
        max = max.sup(&t.q);
    }
    let mid = (min + max) * 0.5;
    let pitch = (max - min).max() / (side / 2 - 2) as f64;
    let grid = Grid::new(side, pitch, nm)?;
    let mut bins = vec![Cell::default(); grid.size()];
    for t in terms {
        // The FFT has a negative kernel. Input frequency is −q/λ.
        let a = (mid - t.q) / pitch + Vector2::repeat((side / 2) as f64);
        for (i, w) in bilinear(side, a.x, a.y) {
            bins[i].add(t.path, w * t.ray.power);
        }
    }
    Ok((grid, bins))
}

pub(super) fn bilinear(n: usize, x: f64, y: f64) -> impl Iterator<Item = (usize, f64)> {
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
        (x < n && y < n && w > 0.).then(|| (x + n * y, w))
    })
}

pub(super) fn sampling(cells: &[Cell], grid: Grid, z: f64) -> (f64, f64) {
    let n = grid.side();
    let min = 1e-5 * cells.iter().map(|s| s.weight).fold(0., f64::max);
    let mut step = 0f64;
    let mut spread = 0f64;
    for (i, cell) in cells.iter().enumerate() {
        if cell.weight <= min {
            continue;
        }
        spread = spread.max(cell.variance(z));
        // The illuminated region is wholly inside the central half of the grid.
        for j in [i + 1, i + n] {
            if cells[j].weight > min {
                step = step.max((cells[j].mean(z) - cell.mean(z)).abs());
            }
        }
    }
    (
        step / grid.wavelength_mm(),
        spread.sqrt() / grid.wavelength_mm(),
    )
}
