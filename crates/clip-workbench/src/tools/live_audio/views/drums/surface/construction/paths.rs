//! Representative round trips of *unresolved* flexural waves. These
//! times colour the existing diffuse field, never add more oscillators.
use super::{
    Disc, Plate, Sheet,
    metalwork::{Cut, Cutter, Pt, unit},
};
use std::f32::consts::TAU;

/// Group velocity of a thin bending plate is 2 sqrt(omega sqrt(D/m')).
/// Integrate the round trip now, leaving only division by sqrt(f) at
/// the point where the wash band centres are set.
pub(super) fn flights(sheet: &Sheet, disc: Disc, profile: Plate) -> [f32; 4] {
    let alloy = disc.alloy;
    let c = (alloy.young / (12. * alloy.density * (1. - alloy.poisson.powi(2)))).sqrt();
    let time = disc.radius / (std::f64::consts::TAU * disc.thickness * c).sqrt();
    let mut paths = Vec::new();
    let mut gaps = Vec::new();
    // Leave closely spaced holes to the effective medium. Resolve
    // larger free edges, including long narrow slots in a perforated bow.
    let hub = Cut {
        center: [0.; 2],
        tool: Cutter::round(sheet.hub),
    }
    .bore();
    let holes = std::iter::once(hub)
        .chain(
            sheet
                .cuts
                .iter()
                .filter(|c| c.bore.extent() >= 0.022)
                .map(|c| c.bore),
        )
        .collect::<Vec<_>>();
    let rim = |a: f32| unit(a) * sheet.outline.radius(a);
    for spoke in 0..24 {
        let a = TAU * (spoke as f32 + 0.13) / 48.;
        for offset in -12..12 {
            let w = ((offset as f32 + 0.5) / 12.).acos();
            let p = rim(a - w);
            let d = rim(a + w) - p;
            gaps.clear();
            gaps.extend(holes.iter().filter_map(|b| b.interval(p, d)));
            gaps.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let mut start = 0.;
            for (end, next) in gaps.iter().copied().chain([(1., 1.)]) {
                if end > start {
                    paths.push(transit(sheet, profile, p + start * d, (end - start) * d));
                }
                start = next;
            }
        }
    }
    // Sample the distribution by free path length. A narrow bridge
    // should not carry the same weight as an entire unobstructed chord.
    representatives(paths, time as f32)
}

fn representatives(mut paths: Vec<f32>, time: f32) -> [f32; 4] {
    paths.sort_unstable_by(f32::total_cmp);
    let length = paths.iter().sum::<f32>();
    [0.75, 0.32, 0.94, 0.56].map(|q| {
        let mut remaining = q * length;
        let mut flight = 0.;
        for &t in &paths {
            flight = t;
            remaining -= t;
            if remaining <= 0. {
                break;
            }
        }
        flight * time
    })
}

fn transit(sheet: &Sheet, profile: Plate, p: Pt, d: Pt) -> f32 {
    let arc = d.norm();
    let mut time = 0.;
    for j in 0..12 {
        let x = p + (j as f32 + 0.5) / 12. * d;
        let r = x.norm().max(sheet.hub);
        let slope = profile.section(f64::from(r))[1] as f32;
        let gradient = slope * x.dot(&d) / (arc * r).max(1e-9);
        let t = (1. - r * profile.taper) * (1. - 0.055 * sheet.lathe.at(r));
        time += ((1. + gradient * gradient) / t.max(0.1)).sqrt();
    }
    arc * time / 12.
}
