//! Backtracking is a replay of forward light transport. It does not assume
//! that a lossy, polarizing or splitting apparatus has a unique inverse.
use super::{
    Part, V,
    fresnel::{self, Frame, Incidence, Outcome, Scatter},
    lens::Vec3,
    light::Stokes,
    trace,
};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Query {
    pub x: u32,
    pub y: u32,
    pub channel: usize,
}

/// Both physical ports before any stochastic weight or branch cut.
/// Stored only during a selected path replay. Stokes values use the
/// shared local s axis, with p recomputed along each propagation direction.
#[derive(Clone, Debug)]
pub(super) struct Interface {
    pub face: Option<usize>,
    pub incident: Outcome,
    pub s: Vec3,
    pub event: Scatter,
}

impl Interface {
    fn new(incidence: Incidence, mut event: Scatter, face: Option<usize>) -> Self {
        let frame = Frame::incident(incidence.dir, incidence.facet, incidence.light);
        for port in std::iter::once(&mut event.reflected).chain(event.transmitted.iter_mut()) {
            port.light.rotate(-fresnel::angle(port.direction, frame.s));
        }
        Self {
            face,
            incident: Outcome {
                direction: incidence.dir,
                light: frame.local,
            },
            s: frame.s,
            event,
        }
    }

    // The history before a split is shared. Identify the selected exit
    // from its successor only when the directions distinguish the ports.
    pub fn recorded_reflection(&self, next: &Leg) -> Option<bool> {
        let follows = |port: Outcome| (next.direction - port.direction).norm_squared() < 1e-14;
        let reflected = follows(self.event.reflected);
        let transmitted = self.event.transmitted.is_some_and(follows);
        (reflected != transmitted).then_some(reflected)
    }

    fn attenuate(&mut self, gain: f64) {
        self.incident.light.scale(gain);
        self.event.reflected.light.scale(gain);
        if let Some(out) = self.event.transmitted.as_mut() {
            out.light.scale(gain);
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Leg {
    pub start: Vec3,
    pub end: Vec3,
    pub direction: Vec3,
    /// Part at the end of this leg, absent for eikonal substeps.
    pub part: Option<usize>,
    pub light: Stokes,
    pub opl_mm: f64,
    pub interface: Option<Box<Interface>>,
}

impl Leg {
    pub fn inspect(&mut self, incidence: Incidence, event: Scatter, face: Option<usize>) {
        self.interface = Some(Box::new(Interface::new(incidence, event, face)));
    }
}

impl Leg {
    pub fn from_segment(s: trace::Segment, scene: &[Part], nm: f64) -> Self {
        let direction = s.tangents[0].push(0.);
        let interface = match s.interface {
            Some(trace::Interface::Surface(contact)) => s
                .surface(scene, nm)
                .map(|event| Box::new(Interface::new(contact.incidence, event, contact.face))),
            _ => None,
        };
        Self {
            start: s.a.push(0.),
            end: s.b.push(0.),
            direction,
            interface,
            part: s.hit,
            light: s.light,
            opl_mm: (s.b - s.a).norm() * s.medium,
        }
    }
}

/// Each interaction stores one predecessor. A branch never copies a long
/// trajectory through gradient glass, even when it immediately dies.
#[derive(Default)]
pub(super) struct History(Vec<(Option<usize>, Leg)>);

impl History {
    pub fn record(&mut self, prior: Option<usize>, leg: Leg) -> usize {
        self.0.push((prior, leg));
        self.0.len() - 1
    }

    pub fn leg(&mut self, index: usize) -> &mut Leg {
        &mut self.0[index].1
    }

    pub fn chain(&self, mut end: Option<usize>) -> Vec<Leg> {
        let mut legs = vec![];
        while let Some(i) = end {
            let (prior, leg) = &self.0[i];
            legs.push(leg.clone());
            end = *prior;
        }
        legs.reverse();
        legs
    }
}

/// Slide textures are applied during deposition. For a history display,
/// attenuate only the light beyond each slide, in encounter order.
pub(super) fn apply_slides(
    legs: &mut [Leg],
    scene: &[Part],
    mut factors: impl Iterator<Item = f64>,
) {
    let mut transmission = 1.;
    for step in legs {
        step.light.scale(transmission);
        if let Some(event) = &mut step.interface {
            event.attenuate(transmission);
        }
        if let Some(i) = step.part
            && scene[i].kind == super::Kind::Slide
        {
            transmission *= factors.next().unwrap_or(0.);
        }
    }
}

pub(super) struct Path {
    pub source: usize,
    pub uv: Option<V>,
    pub nm: f64,
    pub pupil: Option<V>,
    pub legs: Vec<Leg>,
    /// Displacement from the renderer's interpolated grid landing on
    /// replay. None also covers a missing exact ray near a vignetted cell.
    pub residual_px: Option<f64>,
    pub ghost: bool,
}

#[derive(Default)]
pub(super) struct Report {
    pub signal: f64,
    pub count: usize,
    pub paths: Vec<(f64, Path)>,
    pub notes: Vec<&'static str>,
}

impl Report {
    /// Bound memory independently of image dimensions and pupil samples.
    /// A replay is needed only for paths that can enter the top list.
    pub fn offer(&mut self, power: f64, replay: impl FnOnce() -> Path) {
        if !power.is_finite() || power == 0. {
            return;
        }
        self.signal += power;
        self.count += 1;
        let i = self.paths.partition_point(|(p, _)| p.abs() >= power.abs());
        if i < 24 {
            self.paths.insert(i, (power, replay()));
            self.paths.truncate(24);
        }
    }
}

/// Project each arriving ray in its transported camera basis. Selection
/// happens after branching so a signed sample never enters energy pruning.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) enum Parameter {
    #[default]
    I,
    Q,
    U,
    V,
}
impl Parameter {
    pub fn read(self, light: Stokes) -> f64 {
        match self {
            Self::I => light.i,
            Self::Q => light.q,
            Self::U => light.u,
            Self::V => light.v,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Request<'a, T = Query> {
    pub scene: &'a [Part],
    pub input: super::imaging::Input<'a>,
    pub single: Option<f64>,
    pub quality: super::plate::Quality,
    pub cancel: &'a AtomicBool,
    pub progress: &'a super::plate::Progress,
    pub query: T,
}

pub(super) fn pixel_uv(idx: usize, width: usize, height: usize) -> V {
    V::new((idx % width) as f64 + 0.5, (idx / width) as f64 + 0.5)
        .component_div(&V::new(width as f64, height as f64))
}

/// Convert a physical Stokes sample or a brightness-weighted artistic
/// sample back to an actual launch, without interpreting basis coefficients
/// as independent photons.
pub(super) fn illuminate(s: &mut Stokes, source: &Part, pixel: [f32; 4], measured: bool) {
    let [i, q, u, v] = pixel.map(f64::from);
    if measured {
        let gain = s.i;
        *s = Stokes {
            i: gain * i,
            q: gain * q,
            u: gain * u,
            v: gain * v,
        };
    } else {
        let polarized = if source.light.highlights { q } else { i };
        s.i *= i;
        s.q *= polarized;
        s.u *= polarized;
        s.v *= polarized;
    }
}

/// Linear weights on simulation pixels before sensor electronics. A camera
/// can sample several of them even when the displayed pixel is one photosite.
#[derive(Default)]
pub(super) struct Footprint {
    pub taps: Vec<([usize; 2], f64)>,
}

impl Footprint {
    pub fn pixel(query: Query) -> Self {
        Self {
            taps: vec![([query.x as usize, query.y as usize], 1.)],
        }
    }
    pub fn add(&mut self, at: [usize; 2], weight: f64) {
        if weight <= 0. {
            return;
        }
        if let Some((_, w)) = self.taps.iter_mut().find(|(p, _)| *p == at) {
            *w += weight;
        } else {
            self.taps.push((at, weight));
        }
    }
    pub fn bilinear(&self, x: f32, y: f32) -> f64 {
        self.taps
            .iter()
            .map(|&([i, j], w)| {
                let dx = (x - i as f32).abs();
                let dy = (y - j as f32).abs();
                f64::from((1. - dx).max(0.) * (1. - dy).max(0.)) * w
            })
            .sum()
    }
}
