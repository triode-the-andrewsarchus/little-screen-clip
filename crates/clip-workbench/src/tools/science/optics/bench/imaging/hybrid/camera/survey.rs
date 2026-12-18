use super::*;
use clip_optics::hybrid::Pupil;

pub(super) struct Measurement {
    pub rms_um: f64,
    pub focus_mm: Option<f64>,
    pub cutoff: f64,
    pub aliased: bool,
    pub rim: f64,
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
        // intercepts per knot. The latter occupies at most 6 bytes per
        // pupil grid point for the inscribed entrance disk.
        if nodes > 16_777_216 {
            return Err("This field grid exceeds the 224 MiB pupil-table limit. Reduce field points, pupil size or wavelength count.".into());
        }
        Ok(count)
    }
}

impl Survey {
    pub fn new(key: Optics, progress: &Progress, cancel: &AtomicBool) -> Result<Self, String> {
        let count = key.budget()?;
        let train = Train::build(&key.scene, &key.settings).map_err(|e| e.1)?;
        let sampler = Sampler::new(&train)?;
        let object = [2. * train.source.half * key.aspect, 2. * train.source.half];
        // Same plate geometry and relative entrance-area exposure as
        // the geometric camera. The source is an unpolarized plane.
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

    pub fn central(&self) -> &Band {
        &self.bands[self.bands.len() / 2]
    }
}

struct Node {
    metrics: Measurement,
    spreads: [Spot; 3],
}
impl Node {
    fn at(
        s: &Sampler<'_>,
        point: V,
        nm: f64,
        key: &Optics,
        cancel: &AtomicBool,
    ) -> Result<Option<Self>, String> {
        s.field_point(point, nm, key.side, cancel)
            .and_then(|p| p.map(|p| Self::new(p, key.z_mm)).transpose())
            .map_err(|e| {
                format!(
                    "{nm:.1} nm, field ({:.2}, {:.2}) mm · {e}",
                    point.x, point.y
                )
            })
    }

    fn new(p: Pupil, z: f64) -> Result<Self, String> {
        let actual = Spot::diffraction(&p, z, false)?;
        let stats = p.statistics(z);
        let metrics = Measurement {
            rms_um: stats.rms_um,
            focus_mm: p.minimum_rms_shift_mm(),
            cutoff: p.cutoff(),
            aliased: stats.aliased(),
            rim: actual.edge_fraction(),
        };
        let spreads = [
            Spot::geometric(&p, z),
            Spot::diffraction(&p, z, true)?,
            actual,
        ];
        Ok(Self { metrics, spreads })
    }
}

impl Band {
    fn sample(
        s: &Sampler<'_>,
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
            let node = Node::at(s, point, nm, key, cancel)?;
            match node {
                Some(node) => {
                    fields.push(Some(node.metrics));
                    for (bank, spot) in banks.iter_mut().zip(node.spreads) {
                        bank.push(Some(spot));
                    }
                }
                None => {
                    fields.push(None);
                    for bank in &mut banks {
                        bank.push(None);
                    }
                }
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
