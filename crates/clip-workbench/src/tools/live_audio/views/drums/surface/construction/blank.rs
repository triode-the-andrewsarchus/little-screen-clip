//! First solve the smooth stock in separate Fourier orders. For a
//! circular, unworked blank this is already the final eigensystem.
use super::{Alloy, Disc, Mesh, TAU, metalwork::Face};
use super::{CONTACT_BANDS, CONTACT_WAVES, CUP_START, ContactBand, Plate};

pub(super) const MAX_ORDER: usize = 40;
const ELEMENTS: usize = 24;

#[derive(Clone, Copy, PartialEq)]
pub struct Stock {
    pub diameter: f32,
    pub thickness: f32,
    pub alloy: usize,
    pub plate: Plate,
}

impl Stock {
    pub fn disc(self) -> Disc {
        let (density, young, poisson) = match self.alloy {
            1 => (8804., 123., 0.344),  // B8
            2 => (8440., 110., 0.34),   // brass
            3 => (8700., 125., 0.33),   // nickel silver estimate
            _ => (8607., 112.6, 0.342), // B20
        };
        Disc {
            alloy: Alloy {
                density,
                young: young * 1e9,
                poisson,
            },
            radius: f64::from(self.diameter) * 0.0127,
            thickness: f64::from(self.thickness) * 0.001,
            taper: f64::from(self.plate.taper),
            bore: 0.006,
            // Compliant washer, not a built-in boundary at the bell.
            support: 1000. + f64::from(self.plate.mount).powi(2) * 180_000.,
        }
    }

    pub fn mesh(self, face: &Face) -> Mesh {
        let g = face.profile(self.plate);
        let folds = [f64::from(g.bell), 1. - f64::from(g.lip)];
        let curve = |r| {
            let [_, s, k] = g.section(r);
            [s, k]
        };
        // Thickness measures the stock before cutting shallow grooves.
        // The depth profile is estimated, not a second taper control.
        let stock = |r: f64| 1. - 0.055 * f64::from(face.lathe.at(r as f32));
        Mesh::profile(&self.disc(), ELEMENTS, &folds, curve, stock)
    }
}

pub(super) struct Trial {
    pub order: usize,
    pub squared: f64,
    pub vector: Vec<f64>,
    pub strength: f64,
}

impl Trial {
    pub fn hz(&self) -> f64 {
        self.squared.sqrt() / TAU
    }
}

fn flexural(mesh: &Mesh, m: usize, vector: &[f64]) -> bool {
    let mut axial = 0.;
    let mut translation = 0.;
    let mut norm = 0.;
    for point in &mesh.points {
        let w = point.evaluate(m, vector).displacement[2];
        axial += point.mass * w * w;
        let rigid = if m == 0 { 1. } else { point.r };
        translation += point.mass * rigid * w;
        norm += point.mass * rigid * rigid;
    }
    // Avoid in-plane/torsional motion and the rigid washer bounce and
    // tilt. Mass-normalization gives the total kinetic integral as one.
    axial > 0.42 && (m >= 2 || translation * translation < 0.67 * axial * norm)
}

pub(super) fn candidates(mesh: &Mesh, cancel: &impl Fn() -> bool) -> Option<Vec<Trial>> {
    let mut out = Vec::new();
    for order in 0..=MAX_ORDER {
        if cancel() {
            return None;
        }
        let system = mesh.forms(order).solve()?;
        for (k, &squared) in system.squared.iter().enumerate() {
            if !((TAU * 16.).powi(2)..(TAU * 22_000.).powi(2)).contains(&squared) {
                continue;
            }
            let v = system.vectors.column(k);
            if !flexural(mesh, order, v.as_slice()) {
                continue;
            }
            let mut vector = v.as_slice().to_vec();
            // Fix the phase convention for repeatable coupled strikes.
            if mesh.axial(1., &vector) < 0. {
                vector.iter_mut().for_each(|x| *x = -*x);
            }
            out.push(Trial {
                order,
                squared,
                strength: visibility(mesh, &vector, order, squared.sqrt()),
                vector,
            });
        }
    }
    out.sort_by(|a, b| a.squared.total_cmp(&b.squared));
    Some(out)
}

// Estimate coupling to the air before reducing the basis. For a smooth
// order m, angular integration of a plane wave gives J_m(kr sin θ).
// A tap on the bell, bow and edge should all find responsive modes.
fn visibility(mesh: &Mesh, v: &[f64], order: usize, omega: f64) -> f64 {
    let ka = omega * mesh.radius / f64::from(super::placement::SOUND_SPEED);
    let mut rays = [0.; 5];
    let mut area = 0.;
    let mut power = 0.;
    for p in &mesh.points {
        let s = p.evaluate(order, v);
        let axial = s.displacement[2] - p.slope * s.displacement[0];
        let weight = p.volume / (p.thickness * p.slope.hypot(1.));
        let q = weight * axial;
        power += q * axial;
        area += weight;
        for (i, value) in rays.iter_mut().enumerate() {
            let z = (i as f64 + 0.5) / 5.;
            *value += q * libm::jn(order as i32, p.r * ka * (1. - z * z).sqrt());
        }
    }
    let efficiency = 0.5 * ka * ka * rays.into_iter().map(|x| x * x).sum::<f64>()
        / (5. * area * power.max(1e-15));
    let response = (0.024 + efficiency.min(1.)).sqrt();
    response / (1. + (omega / (TAU * 3700.)).powi(2))
}

pub(super) fn select(modes: &[Trial], n: usize) -> Vec<bool> {
    let mut chosen = vec![false; modes.len()];
    if n == 0 {
        return chosen;
    }
    // Keep the first rim modes for contact, then the lowest branches
    // with appreciable motion over the *interior*. A far-field-only
    // ranking misses pairs audible to the close mic, especially on hats.
    let mut used = 0;
    let mut branches = [0; MAX_ORDER + 1];
    for (i, t) in modes.iter().enumerate() {
        let m = t.order;
        if i < 4 || (m <= 4 && branches[m] < 2) {
            chosen[i] = true;
            used += 1;
        }
        branches[m] += 1;
        if used == n.min(12) {
            break;
        }
    }
    let budget = n - used;
    let max = modes.last().unwrap().hz().min(12_500.);
    for k in 0..budget {
        let t = k as f64 / (budget - 1).max(1) as f64;
        let target = 320. + (max - 320.) * t * (0.21 + 0.79 * t);
        let merit = |i: usize| {
            let penalty = (modes[i].hz() - target) / (115. + 0.06 * target);
            modes[i].strength.sqrt() / (1. + penalty * penalty)
        };
        if let Some(i) = (0..modes.len())
            .filter(|&i| !chosen[i])
            .max_by(|&a, &b| merit(a).total_cmp(&merit(b)))
        {
            chosen[i] = true;
        }
    }
    chosen
}

// The hat shares its modal budget between two plates. A single ride
// needs lower contact branches only on the stiff cup, where the bow's
// retained modes can have almost no displacement.
fn contact_slot(hz: f64, hats: bool, cup: bool) -> Option<usize> {
    let (offset, edges) = if hats && (1100.0..10500.).contains(&hz) {
        (0, [2100., 4000., 6200.])
    } else if !hats && (5500.0..10500.).contains(&hz) {
        (0, [6250., 7350., 8650.])
    } else if cup && (980.0..5500.).contains(&hz) {
        (CUP_START, [1820., 2650., 3450.])
    } else {
        return None;
    };
    Some(offset + edges.partition_point(|&edge| hz >= edge))
}

/// Representative short waves for the unresolved contact response. Rank
/// unused branches by radiated power under a local load. Sample several
/// radii so a nodal circle at any one of them cannot hide a whole band.
pub(super) fn contact_bands(
    mesh: &Mesh,
    bell: f32,
    modes: &[Trial],
    chosen: &[bool],
    hats: bool,
) -> [ContactBand; CONTACT_WAVES] {
    let mut bands = [ContactBand::default(); CONTACT_WAVES];
    let mut best = [0.; CONTACT_WAVES];
    let bow: [f64; 4] =
        std::array::from_fn(|i| f64::from(ContactBand::START + i as f32 * ContactBand::SPACING));
    // Sample the same blank on both sides of the fold. On a flat
    // ride use the bow itself to rank candidates.
    let cup = !hats && bell > 0.;
    let radii = if cup {
        bow.map(|r| r * f64::from(bell))
    } else {
        bow
    };
    for (t, &kept) in modes.iter().zip(chosen) {
        if kept {
            continue;
        }
        let hz = t.hz();
        let Some(k) = contact_slot(hz, hats, cup) else {
            continue;
        };
        let paired = !hats && k < CONTACT_BANDS;
        let patch = radii.map(|r| mesh.axial(r, &t.vector).powi(2));
        let mean = patch.iter().sum::<f64>() * 0.25;
        let power = t.strength.powi(2) * mean;
        let next = k + CONTACT_BANDS;
        let target = if power > best[k] {
            if paired {
                best[next] = best[k];
                bands[next] = bands[k];
            }
            k
        } else if paired && power > best[next] {
            next
        } else {
            continue;
        };
        best[target] = power;
        // One branch represents a neighbourhood, so average its
        // local power with the patch mean before taking amplitude.
        let gains = |samples: [f64; 4]| {
            let mean = samples.iter().sum::<f64>() * 0.25;
            samples.map(|w| (0.5 + 0.5 * w / mean.max(1e-15)).sqrt() as f32)
        };
        bands[target] = ContactBand {
            projection: 1.,
            hz: hz as f32,
            cup: gains(patch),
            bow: if k >= CUP_START {
                // A cup branch is absent on the bow. Do not apply
                // the patch averaging floor to an absent contact.
                [0.; 4]
            } else if cup {
                gains(bow.map(|r| mesh.axial(r, &t.vector).powi(2)))
            } else {
                gains(patch)
            },
        };
    }
    // Partition the band power. Opposed signs approximate cancellation of
    // short waves at launch, before the two branches diverge in phase.
    for k in 0..CONTACT_BANDS {
        let j = k + CONTACT_BANDS;
        let total = best[k] + best[j];
        if total > 0. {
            bands[k].projection = (best[k] / total).sqrt() as f32;
            bands[j].projection = -(best[j] / total).sqrt() as f32;
        }
    }
    bands
}

/// Couple a wider set of neighbours than we keep for playback.
pub(super) fn reduce(mut modes: Vec<Trial>, chosen: &[bool], wide: bool) -> (Vec<Trial>, usize) {
    let n = chosen.iter().filter(|&&keep| keep).count();
    let mut regular = Vec::with_capacity(n);
    let mut support = Vec::new();
    for (i, mode) in modes.drain(..).enumerate() {
        if chosen[i] {
            regular.push(mode);
        } else if wide
            && (i < n * 3 / 2 || chosen.get(i + 1) == Some(&true) || (i > 0 && chosen[i - 1]))
        {
            support.push(mode);
        }
    }
    regular.extend(support);
    (regular, n)
}
