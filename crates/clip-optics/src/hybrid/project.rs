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

pub(super) struct Projection {
    pub grid: Grid,
    mid: Vector2<f64>,
}

impl Projection {
    pub fn new(side: usize, nm: f64, terms: &[Term]) -> Result<Self, String> {
        let mut min = Vector2::repeat(f64::INFINITY);
        let mut max = Vector2::repeat(f64::NEG_INFINITY);
        for t in terms {
            min = min.inf(&t.q);
            max = max.sup(&t.q);
        }
        let mid = (min + max) * 0.5;
        let pitch = (max - min).max() / (side / 2 - 2) as f64;
        Ok(Self {
            grid: Grid::new(side, pitch, nm)?,
            mid,
        })
    }

    /// Deposit scalar powers and polarization operators in the exact same
    /// direction bins. The Fourier kernel is negative, hence −q/λ.
    pub fn weights(&self, t: &Term) -> impl Iterator<Item = (usize, f64)> + use<> {
        let side = self.grid.side();
        let a = (self.mid - t.q) / self.grid.pitch_mm() + Vector2::repeat((side / 2) as f64);
        let power = t.ray.power;
        crate::sampling::bilinear([side; 2], a.x, a.y).map(move |(i, w)| (i, w * power))
    }

    pub fn bin(&self, terms: &[Term]) -> Vec<Cell> {
        let mut bins = vec![Cell::default(); self.grid.size()];
        for t in terms {
            for (i, w) in self.weights(t) {
                bins[i].add(t.path, w);
            }
        }
        bins
    }
}

/// Retain isolated bright cells for the spread diagnostic. The illuminated
/// region is wholly inside the central half of the grid, so the right and
/// lower neighbors always exist.
pub(super) fn illuminated(
    cells: &[Cell],
    grid: Grid,
) -> impl Iterator<Item = (usize, impl Iterator<Item = usize> + '_)> {
    let min = 1e-5 * cells.iter().map(|s| s.weight).fold(0., f64::max);
    let bright = move |&i: &usize| cells[i].weight > min;
    (0..cells.len())
        .filter(bright)
        .map(move |i| (i, [i + 1, i + grid.side()].into_iter().filter(bright)))
}

pub(super) fn sampling(cells: &[Cell], grid: Grid, z: f64) -> (f64, f64) {
    let mut step = 0f64;
    let mut spread = 0f64;
    for (i, adjacent) in illuminated(cells, grid) {
        spread = spread.max(cells[i].variance(z));
        for j in adjacent {
            step = step.max((cells[j].mean(z) - cells[i].mean(z)).abs());
        }
    }
    (
        step / grid.wavelength_mm(),
        spread.sqrt() / grid.wavelength_mm(),
    )
}
