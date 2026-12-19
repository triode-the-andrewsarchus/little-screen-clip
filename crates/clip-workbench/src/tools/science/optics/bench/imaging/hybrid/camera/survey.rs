use super::{super::measure::Profile, *};
use clip_optics::hybrid::{Pupil, vector::VectorPupil};

pub(super) struct Measurement {
    pub profile: Profile,
    pub focus_mm: Option<f64>,
    pub rim: f64,
    pub operator_step: f64,
    pub averaging_loss: f64,
    pub aliased: bool,
}

pub(super) struct Band {
    pub nm: f64,
    pub fields: Vec<Option<Measurement>>,
    pub models: [Atlas; 3],
    pub source_gain: f64,
}

pub(super) struct Survey {
    pub key: Optics,
    pub bands: Vec<Band>,
    pub object: [f64; 2],
    pub plate: [f64; 2],
    pub negative: bool,
    pub model: Model,
    pub mixed: bool,
    pub coating: bool,
    pub plate_gain: f64,
}

impl Optics {
    fn budget(&self) -> Result<usize, String> {
        let count = self.grid * self.grid * self.lines.len();
        let nodes = count * self.side * self.side;
        // Two sampled f32 PSFs and one sparse array of weighted ray
        // intercepts per knot. The inscribed launch disk and two axial
        // OTF cuts share the remaining six bytes per pupil grid point.
        // A vector knot also retains four compact complex amplitudes per
        // sample on both grids and on each ray in the entrance disk.
        let limit = if self.polarized {
            2_621_440
        } else {
            16_777_216
        };
        if nodes > limit {
            return Err("This field grid exceeds the 224 MiB pupil-table limit. Reduce field points, pupil size or wavelength count.".into());
        }
        Ok(count)
    }
}

impl Survey {
    pub fn new(key: Optics, progress: &Progress, cancel: &AtomicBool) -> Result<Self, String> {
        let count = key.budget()?;
        let train = Train::build(&key.scene, &key.settings).map_err(|e| e.1)?;
        let sampler = if key.polarized {
            Method::Jones(Polarized::new(&train)?)
        } else {
            Method::Scalar(Sampler::new(&train)?)
        };
        let object = [2. * train.source.half * key.aspect, 2. * train.source.half];
        // Same plate geometry and relative entrance-area exposure as
        // the geometric camera. The object remains a flat plane.
        let plate = [object[0], 2. * train.plate.half];
        let negative = train.source.negative;
        let (radius, distance) = train.entrance();
        let plate_gain = train.plate.light.power * (radius / distance * 140. / 29.).powi(2);
        progress.begin("Tracing field pupils", count);
        let mut bands = Vec::new();
        for &nm in &key.lines {
            let source_gain = train.source.light.power * train.source.transmission(nm);
            bands.push(Band::sample(
                &sampler,
                &key,
                object,
                nm,
                progress,
                cancel,
                source_gain,
            )?);
        }
        let sampler = match &sampler {
            Method::Scalar(s) => s,
            Method::Jones(s) => s.geometry(),
        };
        let (model, mixed, coating) = (sampler.model, sampler.mixed, sampler.coating);
        Ok(Self {
            key,
            bands,
            object,
            plate,
            negative,
            model,
            mixed,
            coating,
            plate_gain,
        })
    }

    pub fn band(&self, rgb_index: usize) -> &Band {
        &self.bands[rgb_index.min(self.bands.len() - 1)]
    }
}

enum Method<'a> {
    Scalar(Sampler<'a>),
    Jones(Polarized<'a>),
}

struct Node {
    metrics: Measurement,
    spreads: [Spot; 3],
}
impl Node {
    fn at(
        s: &Method<'_>,
        point: V,
        nm: f64,
        key: &Optics,
        cancel: &AtomicBool,
    ) -> Result<Option<Self>, String> {
        let result = match s {
            Method::Scalar(s) => s
                .field_point(point, nm, key.side, cancel)
                .and_then(|p| p.map(|p| Self::scalar(p, key.z_mm)).transpose()),
            Method::Jones(s) => s
                .field_point(point, nm, key.side, cancel)
                .and_then(|p| p.map(|p| Self::vector(p, key.z_mm, cancel)).transpose()),
        };
        result.map_err(|e| {
            format!(
                "{nm:.1} nm, field ({:.2}, {:.2}) mm · {e}",
                point.x, point.y
            )
        })
    }

    fn scalar(p: Pupil, z: f64) -> Result<Self, String> {
        let (actual, response) = Spot::with_response(&p, z, false)?;
        let metrics = Measurement::at(&p, None, z, &response, &actual);
        let spreads = [
            Spot::geometric(&p, z),
            Spot::diffraction(&p, z, true)?,
            actual,
        ];
        Ok(Self { metrics, spreads })
    }

    fn vector(p: VectorPupil, z: f64, cancel: &AtomicBool) -> Result<Self, String> {
        let (actual, response) = Spot::polarized_wave(&p, z, false, cancel)?;
        let metrics = Measurement::at(p.geometry(), Some(&p), z, &response, &actual);
        let spreads = [
            Spot::polarized_geometric(&p, z),
            Spot::polarized_wave(&p, z, true, cancel)?.0,
            actual,
        ];
        Ok(Self { metrics, spreads })
    }
}

impl Measurement {
    fn at(
        p: &Pupil,
        vector: Option<&VectorPupil>,
        z: f64,
        response: &clip_optics::pupil::Response,
        actual: &Spot,
    ) -> Self {
        let profile = Profile::new(p, z, response);
        let aliased = vector.map_or_else(
            || profile.stats.aliased(),
            |v| v.sampling_risk(profile.stats, false),
        );
        Self {
            profile,
            focus_mm: p.minimum_rms_shift_mm(),
            rim: actual.edge_fraction(),
            operator_step: vector.map_or(0., VectorPupil::step_turns),
            averaging_loss: vector.map_or(0., VectorPupil::averaging_loss),
            aliased,
        }
    }
}

impl Band {
    fn sample(
        s: &Method<'_>,
        key: &Optics,
        object: [f64; 2],
        nm: f64,
        progress: &Progress,
        cancel: &AtomicBool,
        source_gain: f64,
    ) -> Result<Self, String> {
        let n = key.grid;
        let mut fields = Vec::with_capacity(n * n);
        let mut banks: [Vec<_>; 3] = std::array::from_fn(|_| Vec::with_capacity(n * n));
        for i in 0..n * n {
            check(cancel)?;
            let [x, y] = [i % n, i / n].map(|v| v as f64 / (n - 1) as f64 - 0.5);
            let point = V::new(object[0] * x, object[1] * y);
            // Keep the same holes in each bank for vignetted fields.
            let (metrics, spreads) = Node::at(s, point, nm, key, cancel)?
                .map(|node| (Some(node.metrics), node.spreads.map(Some)))
                .unwrap_or_default();
            fields.push(metrics);
            for (bank, spot) in banks.iter_mut().zip(spreads) {
                bank.push(spot);
            }
            progress.advance();
        }
        let [geo, ideal, actual] = banks.map(|knots| Atlas::new(n, knots));
        Ok(Self {
            nm,
            fields,
            models: [geo?, ideal?, actual?],
            source_gain,
        })
    }
}
