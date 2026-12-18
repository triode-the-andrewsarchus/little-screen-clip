//! Spatially varying eigenpolarizations in the physical Fourier plane.
//! The positive azimuth follows S toward P. In image coordinates P is up.
use super::*;

#[derive(Clone, Copy, Default, PartialEq, Debug, Serialize, Deserialize)]
pub enum Orientation {
    #[default]
    Uniform,
    /// Axis angle α₀ + q φ, with φ measured from S toward P.
    Azimuth,
    /// Rotate the eigenaxis half a turn per grating period.
    Grating,
    /// The scalar phase layer encodes twice the eigenaxis rotation.
    Drawing,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pattern {
    pub orientation: Orientation,
    pub center_mm: [f64; 2],
    /// For a q-plate this is 2q, the vortex order for incident positive V.
    pub order: i32,
    /// Positive rows run down in the drawing, as with scalar mask geometry.
    pub direction_deg: f64,
    pub period_mm: f64,
}

impl Default for Pattern {
    fn default() -> Self {
        Self {
            orientation: Orientation::Uniform,
            center_mm: [0.; 2],
            order: 1,
            direction_deg: 0.,
            period_mm: 1.,
        }
    }
}

impl Pattern {
    pub fn valid(self) -> bool {
        self.center_mm.iter().all(|x| x.abs() <= 1e5)
            && (-32..=32).contains(&self.order)
            && self.direction_deg.abs() <= 180.
            && (1e-6..=1e5).contains(&self.period_mm)
    }

    pub fn varies(self) -> bool {
        self.orientation != Orientation::Uniform
    }

    pub fn warning(self, g: Grid) -> Option<String> {
        match self.orientation{
            Orientation::Azimuth if self.order!=0=>{
                let r=g.pitch_mm()*f64::from(self.order).abs()/std::f64::consts::PI;
                Some(format!("Vortex core · orientation changes rapidly inside {:.2} µm. Check convergence with more pupil samples. A sample exactly at the singularity uses the azimuthal average of the field matrix.",r*1000.))
            }
            Orientation::Grating if self.period_mm<2.*g.pitch_mm()=>Some("The polarization grating exceeds pupil Nyquist. Increase its period or reduce the Fourier pitch.".into()),
            _=>None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Matrix(pub [C; 4]);

impl Matrix {
    pub fn apply(self, [s, p]: [C; 2]) -> [C; 2] {
        let [a, b, c, d] = self.0;
        [a * s + b * p, c * s + d * p]
    }

    /// Map an arbitrary coherency matrix as J W J†. Linear in the
    /// input Stokes coordinates, including the signed Mueller basis.
    pub fn transfer(self, [i, q, u, v]: Stokes) -> Stokes {
        let [a, b, c, d] = self.0;
        let (s, p, z) = (0.5 * (i + q), 0.5 * (i - q), 0.5 * C::new(u, v));
        let [x, y] = self.apply([C::from(s), z]);
        let [w, t] = self.apply([z.conj(), C::from(p)]);
        let s = (x * a.conj() + w * b.conj()).re;
        let p = (y * c.conj() + t * d.conj()).re;
        let z = 2. * (y * a.conj() + t * b.conj());
        [s + p, s - p, z.re, z.im]
    }
}

/// Precompute all spatially invariant pupil parameters at one wavelength.
#[derive(Clone, Copy)]
pub(super) struct Plate {
    mask: PolarMask,
    origin: C,
    circular: f64,
    gradient: [f64; 2],
    delay: C,
}

impl Plate {
    pub fn new(mask: PolarMask, nm: f64) -> Self {
        let basis = mask.axis.basis();
        let p = mask.pattern;
        let (s, c) = p.direction_deg.to_radians().sin_cos();
        Self {
            mask,
            origin: C::new(basis.ca, basis.sa) * basis.ce,
            circular: basis.se,
            gradient: [c / p.period_mm, s / p.period_mm],
            delay: phasor(mask.delay_nm / nm),
        }
    }

    /// Q+iU of a unit first eigenpolarization. At the unresolved
    /// singular sample average the Jones projectors around the origin.
    pub fn linear(self, [x, y]: [f64; 2], sample: C) -> C {
        let p = self.mask.pattern;
        let (x, y) = (x - p.center_mm[0], y - p.center_mm[1]);
        let rotation = match p.orientation {
            Orientation::Uniform => return self.origin,
            Orientation::Azimuth if p.order == 0 => return self.origin,
            Orientation::Azimuth if x == 0. && y == 0. => return C::default(),
            Orientation::Azimuth => C::from_polar(1., (-y).atan2(x) * f64::from(p.order)),
            Orientation::Grating => phasor(x * self.gradient[0] + y * self.gradient[1]),
            Orientation::Drawing if sample == C::default() => return self.origin,
            Orientation::Drawing => sample / sample.norm(),
        };
        self.origin * rotation
    }

    pub fn matrix(self, position: [f64; 2], sample: C) -> Matrix {
        let linear = self.linear(position, sample);
        let a = if self.mask.pattern.orientation == Orientation::Drawing {
            C::from(sample.norm())
        } else {
            sample
        };
        let b = self.mask.partner(a, self.delay);
        let mean = 0.5 * (a + b);
        let diff = 0.5 * (a - b);
        let axis = C::new(linear.im, self.circular);
        Matrix([
            mean + diff * linear.re,
            diff * axis.conj(),
            diff * axis,
            mean - diff * linear.re,
        ])
    }
}

impl PolarMask {
    /// Stokes coordinates of the first pupil axis at the given mask
    /// sample. Its linear part vanishes at an unresolved q-plate core.
    /// A completely opaque region has no transmitted axis and returns zero.
    pub fn axes(self, mask: &Field) -> impl Fn(usize) -> Stokes + '_ {
        let grid = mask.grid();
        let plate = Plate::new(self, grid.nm());
        move |index| {
            let sample = mask.samples()[index];
            if sample == C::default() && self.partner(sample, C::from(1.)) == C::default() {
                return [0.; 4];
            }
            let linear = plate.linear(grid.xy(index), sample);
            [1., linear.re, linear.im, plate.circular]
        }
    }

    /// Local transfer before the second lens, excluding other pupil points.
    pub fn transmit(self, incident: Stokes, first: C, nm: f64, position: [f64; 2]) -> Stokes {
        Plate::new(self, nm)
            .matrix(position, first)
            .transfer(incident)
    }
}
