//! Direct-path pupil survey and local through-focus analysis. All quantities
//! in this module are computed on workers. Sensor sampling is applied last.
use super::{
    super::super::{Part, V},
    super::{
        Settings,
        train::{Train, wavefront::Sampler},
    },
};
use clip_optics::{
    C,
    field::Field,
    hybrid::{Model, Pupil, Ray, Statistics, image::Geometric},
    pupil::{Aberration, Peak, Response, pixel_transfer},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(PartialEq, Clone)]
pub(super) struct OpticalKey {
    pub scene: Vec<Part>,
    pub settings: Settings,
    pub nm: f64,
    pub side: usize,
    pub end: V,
    pub fraction: f64,
}

pub(super) struct Profile {
    pub stats: Statistics,
    pub cutoff: f64,
    pub strehl: f64,
    transfer: [Vec<C>; 2],
}
impl Profile {
    pub(super) fn new(p: &Pupil, z: f64, r: &Response) -> Self {
        let g = r.psf.grid();
        let center = g.side() / 2;
        let dc = center * g.side() + center;
        let transfer =
            [1, g.side()].map(|stride| (0..center).map(|i| r.otf[dc + i * stride]).collect());
        Self {
            stats: p.statistics(z),
            cutoff: p.cutoff(),
            strehl: r.strehl,
            transfer,
        }
    }
    pub fn at(&self, cycles: f64, pixel_mm: f64) -> [C; 2] {
        if cycles > self.cutoff {
            return [C::default(); 2];
        }
        let x = cycles.max(0.) / self.cutoff * (self.transfer[0].len() - 2) as f64;
        let a = x.floor() as usize;
        let f = x.fract();
        let scale = pixel_transfer(cycles, 0., pixel_mm);
        std::array::from_fn(|k| {
            scale * (self.transfer[k][a] * (1. - f) + self.transfer[k][a + 1] * f)
        })
    }
}

pub(super) struct Focus {
    pub z_mm: f64,
    pub profile: Profile,
    pub wave: Response,
    pub peak: Peak,
    pub field: Field,
    pub geo: Geometric,
    pub energy: Vec<f64>,
    pub opd: Vec<f64>,
    pub fit: Option<Aberration>,
}

impl Focus {
    pub fn new(p: &Pupil, z_mm: f64) -> Result<Self, String> {
        let field = p.field(z_mm, false)?;
        let (wave, peak) = Response::with_peak(&field, 1.)?;
        let profile = Profile::new(p, z_mm, &wave);
        let geo = p.geometric(z_mm, wave.psf.grid());
        let energy = wave.encircled();
        let fit = p.aberration(z_mm);
        let opd = p.opd_um(z_mm);
        Ok(Self {
            z_mm,
            profile,
            wave,
            peak,
            field,
            geo,
            energy,
            opd,
            fit,
        })
    }
}

/// One meridional or sagittal fan. Preserve blocked rays as gaps and
/// reference transverse displacement to the chief ray at this same field.
pub(super) struct Fan {
    chief: Option<Ray>,
    pub cuts: [Vec<Option<Ray>>; 2],
}
impl Fan {
    fn new(s: &Sampler, object: V, nm: f64) -> Self {
        let chief = s.trace(object, V::zeros(), nm);
        let cuts = [V::x(), V::y()].map(|axis| {
            (-64..=64)
                .map(|i| s.trace(object, axis * (i as f64 / 64.), nm))
                .collect()
        });
        Self { chief, cuts }
    }
    pub fn aberration(&self, k: usize, z: f64, longitudinal: bool) -> Vec<f64> {
        self.cuts[k]
            .iter()
            .map(|r| {
                let (Some(r), Some(c)) = (r, self.chief) else {
                    return f64::NAN;
                };
                let v = r.slope[k] - c.slope[k];
                let x = r.point[k] - c.point[k];
                if !longitudinal {
                    return (x + v * z) * 1000.;
                }
                if v.abs() < 1e-9 {
                    return f64::NAN;
                }
                -x / v - z
            })
            .collect()
    }
    pub fn obscured(&self) -> bool {
        self.chief.is_none()
    }
}

pub(super) const FIELDS: usize = 7;
pub(super) const FOCUS: usize = 17;

pub(super) struct Bundle {
    pub key: OpticalKey,
    pub pupil: Arc<Pupil>,
    pub ideal: Response,
    pub fan: Fan,
    pub span_mm: f64,
    pub minimum_mm: Option<f64>,
    pub focus: Vec<Profile>,
    pub fields: Vec<Option<Profile>>,
    pub model: Model,
    pub coating: bool,
    pub mixed: bool,
    pub scan_side: usize,
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Cancelled".into())
    } else {
        Ok(())
    }
}

fn scan(p: &Pupil, span: f64, cancel: &AtomicBool) -> Result<Vec<Profile>, String> {
    (0..FOCUS)
        .map(|i| {
            check(cancel)?;
            let z = span * (2. * i as f64 / (FOCUS - 1) as f64 - 1.);
            let response = p.response(z, false)?;
            Ok(Profile::new(p, z, &response))
        })
        .collect()
}

fn survey(
    s: &Sampler,
    key: &OpticalKey,
    cancel: &AtomicBool,
) -> Result<Vec<Option<Profile>>, String> {
    (0..FIELDS)
        .map(|i| {
            check(cancel)?;
            let fraction = 2. * i as f64 / (FIELDS - 1) as f64 - 1.;
            let Ok(p) = s.sample(key.end * fraction, key.nm, key.side.min(128), cancel) else {
                check(cancel)?;
                return Ok(None);
            };
            let r = p.response(0., false)?;
            Ok(Some(Profile::new(&p, 0., &r)))
        })
        .collect()
}

pub(super) fn focus_range(pupil: &Pupil) -> (f64, Option<f64>) {
    let na = 0.5 * pupil.grid().wavelength_mm() * pupil.cutoff();
    let minimum_mm = pupil.minimum_rms_shift_mm();
    let depth = 4. * pupil.grid().wavelength_mm() / na.powi(2);
    let span_mm = depth
        .max(1.25 * minimum_mm.unwrap_or(0.).abs())
        .clamp(0.002, 30.);
    (span_mm, minimum_mm)
}

impl Bundle {
    pub fn acquire(key: OpticalKey, cancel: &AtomicBool) -> Result<Self, String> {
        let t = Train::build(&key.scene, &key.settings).map_err(|e| e.1)?;
        let s = Sampler::new(&t)?;
        let object = key.end * key.fraction;
        let pupil = Arc::new(s.sample(object, key.nm, key.side, cancel)?);
        let ideal = pupil.response(0., true)?;
        let fan = Fan::new(&s, object, key.nm);
        let scan_side = key.side.min(256);
        let scan_pupil = if key.side == scan_side {
            pupil.clone()
        } else {
            Arc::new(s.sample(object, key.nm, scan_side, cancel)?)
        };
        let (span_mm, minimum_mm) = focus_range(&pupil);
        let focus = scan(&scan_pupil, span_mm, cancel)?;
        let fields = survey(&s, &key, cancel)?;
        let (model, coating, mixed) = (s.model, s.coating, s.mixed);
        Ok(Self {
            key,
            pupil,
            ideal,
            fan,
            span_mm,
            minimum_mm,
            focus,
            fields,
            model,
            coating,
            mixed,
            scan_side,
        })
    }
}
