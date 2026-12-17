//! A small set of simultaneous collision constraints, sampled from
//! both edges at construction time. Selecting only the centre of each
//! sector would turn a 16-wave bottom into a perfectly smooth edge.
use super::{Field, PARTS, Skin, Solution, metalwork};
use std::f32::consts::TAU;

pub const SECTORS: usize = 16;
const SAMPLES: usize = 24;

pub struct Rim {
    pub radius: f32,
    pub angle: f32,
    pub x: f32,
    pub height_mm: f32,
    pub field: Field,
}
pub struct Contacts {
    pub points: [usize; SECTORS],
    /// Signed offset needed to seat the pair at its first contact.
    pub seat_mm: f32,
    /// Extra air path due to the edge contour, excluding stand tilt.
    pub air_gap_mm: f32,
}

fn sample(top: &Skin, lower: &Skin, a: f32) -> Rim {
    let u = metalwork::unit(a);
    let radius = top
        .sheet
        .outline
        .radius(a)
        .min(lower.sheet.outline.radius(a));
    // With dissimilar outlines one plate's edge can sit over an
    // aperture in the other. Find metal on both before applying force.
    let dr = 0.5 / top.sheet.radius_mm;
    let mut r = radius;
    while r > top.sheet.hub + dr && !(top.sheet.metal(u * r) && lower.sheet.metal(u * r)) {
        r -= dr;
    }
    let point = u * r;
    let height = |s: &Skin| s.sheet.relief_mm(point) + s.profile.elevation(r) * s.sheet.radius_mm;
    let mut field = [[0.; 2]; PARTS];
    top.expansion.evaluate(r, a, &mut field, 0, 2);
    lower.expansion.evaluate(r, a, &mut field, 1, 2);
    Rim {
        radius: r,
        angle: a,
        x: point.x,
        height_mm: height(top) + height(lower),
        field,
    }
}

pub(super) fn meeting(top: &Skin, bottom: Option<&Skin>) -> Vec<Rim> {
    let Some(lower) = bottom else {
        return Vec::new();
    };
    let step = TAU / (SECTORS * SAMPLES) as f32;
    (0..SECTORS * SAMPLES)
        .map(|i| {
            // Try the sector centre first, then samples on either side.
            let j = i % SAMPLES;
            let d = if j.is_multiple_of(2) {
                (j / 2) as f32
            } else {
                -(j.div_ceil(2) as f32)
            };
            sample(top, lower, ((i - j) as f32 + d) * step)
        })
        .collect()
}

impl Solution {
    pub fn contacts(&self, tilt_deg: f32) -> Contacts {
        let slope = tilt_deg.to_radians().tan() * self.top.sheet.radius_mm;
        let mut out = Contacts {
            points: [0; SECTORS],
            seat_mm: 0.,
            air_gap_mm: 0.,
        };
        let mut min = f32::INFINITY;
        let mut mean = 0.;
        let mut first = f32::INFINITY;
        for (i, sector) in self.rim.as_chunks::<SAMPLES>().0.iter().enumerate() {
            let mut best = f32::INFINITY;
            for (j, pt) in sector.iter().enumerate() {
                mean += pt.height_mm;
                min = min.min(pt.height_mm);
                let gap = pt.height_mm + slope * (1. - pt.x);
                if gap < best {
                    best = gap;
                    out.points[i] = i * SAMPLES + j;
                }
            }
            first = first.min(best);
        }
        if first.is_finite() {
            out.seat_mm = first;
            out.air_gap_mm = (mean / self.rim.len() as f32 - min).max(0.);
        }
        out
    }
}
