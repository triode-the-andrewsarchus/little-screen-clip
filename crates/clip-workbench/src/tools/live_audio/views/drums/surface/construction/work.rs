//! Project fabrication onto the smooth shell with angular Fourier
//! moments. Order m and n interact only through moments |m-n| and m+n.
//! The zero term also gives the mass left at each quadrature station.
use super::{
    TAU,
    blank::MAX_ORDER,
    metalwork::{Pt, Sheet, unit},
};
use rustfft::{Fft, FftPlanner, num_complex::Complex};
use std::sync::Arc;

const LIMIT: usize = 2 * MAX_ORDER;
const TERMS: usize = 6;
type Values = [f64; TERMS];
pub(super) struct Moments {
    cosine: Vec<Values>,
    sine: Vec<Values>,
}

pub(super) struct Integration<'a> {
    sheet: &'a Sheet,
    order: usize,
    fft: Arc<dyn Fft<f64>>,
    grid: Vec<Pt>,
    density: Option<Perforations>,
}

impl<'a> Integration<'a> {
    pub fn new(sheet: &'a Sheet) -> Self {
        let order = sheet.symmetry.max(1);
        // Reconstruct a periodic plate from one complete sector. Never
        // introduce splitting by rasterizing rotated copies differently.
        let n = 2048_usize.div_ceil(order).max(16).next_power_of_two();
        let fft = FftPlanner::new().plan_fft_forward(n);
        let grid = (0..n)
            .map(|i| unit((TAU * i as f64 / (order * n) as f64) as f32))
            .collect();
        Self {
            sheet,
            order,
            fft,
            grid,
            density: Perforations::new(sheet),
        }
    }

    pub fn homogenized(&self) -> bool {
        self.density.is_some()
    }

    fn sample(&self, r: f32, axis: Pt, inv_h2: f64) -> Values {
        let p = r * axis;
        let theta = axis.y.atan2(axis.x);
        if r > self.sheet.outline.radius(theta) {
            return [0.; TERMS];
        }
        if let Some(i) = self.sheet.cut_at(p)
            && (self.density.is_none() || self.sheet.cuts[i].bore.extent() > FINE)
        {
            return [0.; TERMS];
        }
        let porosity = self.density.as_ref().map_or(0., |d| d.at(r, theta));
        let mut mass = 1. - porosity;
        let e = effective_modulus(porosity);
        // Bending is less affected than membrane stiffness. Interpolate
        // between the perforated sheet modulus and the Voigt bound.
        let mut bend = (mass * e).sqrt();
        let mut stress = [0.; 3];
        for m in self.sheet.impressions(p) {
            let v = p - Pt::from(m.center);
            let scale = 4. * self.sheet.radius_mm / m.diameter_mm;
            let x = f64::from(v.dot(&axis) * scale);
            let y = f64::from(axis.perp(&v) * scale);
            let t = x * x + y * y;
            if t > 16. {
                continue;
            }
            // Gaussian Airy potential. Radial stress is compressive,
            // hoop stress changes sign outside one standard deviation.
            // This local self-equilibrating estimate stands in for a
            // plastic-forming analysis. Axes here are those of the blank.
            let amp = f64::from(m.stress_mpa) * 1e6 * (-0.5 * t).exp();
            stress[0] += amp * (y * y - 1.);
            stress[1] += amp * (x * x - 1.);
            stress[2] -= amp * x * y;

            // Long-wave bending about the local neutral surface includes
            // the second moment of the shallow worked relief. For a dent
            // d(1-r²)^3 its disk variance is 9d²/112, with mean square
            // d²/7. Store 12*variance in m² for division by h² below.
            let relief = f64::from(m.depth_mm) * 0.001 * (1. - t * 0.25).max(0.).powi(3);
            bend += 12. * (9. / 16.) * relief * relief * inv_h2;
        }
        let edge = self.sheet.outline;
        if edge.waves > 0 && edge.lift_mm > 0. && r > 0.7 {
            let z = f64::from(edge.lift(r, theta)) * 0.001;
            let grad = (f64::from(edge.lift(r, theta + 0.001) - edge.lift(r, theta - 0.001))
                / (0.002 * f64::from(r * self.sheet.radius_mm)))
            .clamp(-2., 2.);
            mass *= grad.hypot(1.);
            // Only the component across the flutes is fully stiffened.
            bend *= 1. + 3. * z * z * inv_h2;
        }
        [
            mass,
            e,
            bend,
            stress[0] * mass,
            stress[1] * mass,
            stress[2] * mass,
        ]
    }

    pub fn at(&self, station: &super::element::Station) -> Moments {
        let n = self.grid.len();
        let mut values = vec![Complex::default(); TERMS * n];
        for (i, &axis) in self.grid.iter().enumerate() {
            let fields = self.sample(station.r as f32, axis, 1. / station.thickness.powi(2));
            for (k, v) in fields.into_iter().enumerate() {
                values[k * n + i].re = v;
            }
        }
        self.fft.process(&mut values);
        let mut out = Moments {
            cosine: vec![[0.; TERMS]; LIMIT + 1],
            sine: vec![[0.; TERMS]; LIMIT + 1],
        };
        for k in (0..=LIMIT).step_by(self.order) {
            for j in 0..TERMS {
                let v = values[j * n + k / self.order] / n as f64;
                out.cosine[k][j] = v.re;
                out.sine[k][j] = -v.im;
            }
        }
        out
    }
}

/// ⟨PₘPₙ⟩, ⟨QₘQₙ⟩, ⟨PₘQₙ⟩, ⟨QₘPₙ⟩ where P is the normalized
/// cosine or sine of the chosen family and Q its signed quadrature.
impl Moments {
    pub fn mass(&self) -> f64 {
        self.cosine[0][0]
    }

    pub fn pair(&self, m: usize, n: usize, a: usize, b: usize) -> [Values; 4] {
        let c = self.cosine[m.abs_diff(n)];
        let s = self.sine[m.abs_diff(n)];
        let cs = self.cosine[m + n];
        let ss = self.sine[m + n];
        let gain = 0.5
            * if m == 0 { 1. } else { std::f64::consts::SQRT_2 }
            * if n == 0 { 1. } else { std::f64::consts::SQRT_2 };
        let mut out = [[0.; TERMS]; 4];
        for i in 0..TERMS {
            let sd = if m >= n { s[i] } else { -s[i] };
            let t = [[c[i] + cs[i], ss[i] - sd], [ss[i] + sd, c[i] - cs[i]]];
            let x = if a == 0 { 1. } else { -1. };
            let y = if b == 0 { 1. } else { -1. };
            out[0][i] = gain * t[a][b];
            out[1][i] = gain * x * y * t[1 - a][1 - b];
            out[2][i] = gain * y * t[a][1 - b];
            out[3][i] = gain * x * t[1 - a][b];
        }
        out
    }
}

// Fine arrays only. A large slot in a practice cymbal stays explicit.
// Distribute the exact removed area into annular cells, with a periodic
// linear kernel in angle, to retain broad density gradients.
const FINE: f32 = 0.033;
const RINGS: usize = 16;
const SECTORS: usize = 24;

struct Perforations([[f64; SECTORS]; RINGS]);

impl Perforations {
    fn new(sheet: &Sheet) -> Option<Self> {
        let mut area = Self([[0.; SECTORS]; RINGS]);
        let mut fine = 0;
        for c in &sheet.cuts {
            if c.bore.extent() > FINE {
                continue;
            }
            fine += 1;
            let center = c.bore.center;
            for (i, j, w) in Self::cells(center.norm(), center.y.atan2(center.x)) {
                let cell_area = 0.5 * TAU * (2 * i + 1) as f64 / (SECTORS * RINGS * RINGS) as f64;
                area.0[i][j] += f64::from(c.bore.area()) * w / cell_area;
            }
        }
        (fine >= 256).then_some(area)
    }

    fn cells(r: f32, theta: f32) -> [(usize, usize, f64); 4] {
        let x = (r * RINGS as f32 - 0.5).clamp(0., (RINGS - 1) as f32);
        let y = theta.rem_euclid(std::f32::consts::TAU) * SECTORS as f32 / std::f32::consts::TAU;
        let (i, j) = (x as usize, y as usize % SECTORS);
        let (k, l) = ((i + 1).min(RINGS - 1), (j + 1) % SECTORS);
        let (u, v) = (f64::from(x.fract()), f64::from(y.fract()));
        [
            (i, j, (1. - u) * (1. - v)),
            (i, l, (1. - u) * v),
            (k, j, u * (1. - v)),
            (k, l, u * v),
        ]
    }

    fn at(&self, r: f32, theta: f32) -> f64 {
        Self::cells(r, theta)
            .into_iter()
            .map(|(i, j, w)| w * self.0[i][j])
            .sum::<f64>()
            .min(0.8)
    }
}

// Smooth estimate through the staggered sheet data in IPA's
// Designers, Specifiers and Buyers Handbook, pp. 14–15.
fn effective_modulus(open: f64) -> f64 {
    (1. - open).powi(2) / (1. + 0.5 * open)
}
