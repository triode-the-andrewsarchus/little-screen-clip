//! Sample bounded, non-periodic STEP edge curves in homogeneous coordinates.
use super::{Entity, Index, Vec3, placement::vector, refs};
const MAX_DEGREE: usize = 8;
const MAX_POLES: usize = 128;

struct Spline {
    degree: usize,
    poles: Vec<[f32; 4]>,
    knots: Vec<f32>,
}

fn knot_vector(args: &str, count: usize) -> Option<Vec<f32>> {
    let mut lists = args
        .split('(')
        .skip(1)
        .map(|s| s.split(')').next().unwrap_or_default());
    let repeats = lists
        .next()?
        .split(',')
        .map(|n| n.trim().parse::<usize>().ok());
    let values = lists
        .next()?
        .split(',')
        .map(|v| v.trim().parse::<f32>().ok());
    let mut knots = Vec::with_capacity(count);
    for (length, knot) in repeats.zip(values) {
        let (length, knot) = (length?, knot?);
        if length > count - knots.len() || !knot.is_finite() {
            return None;
        }
        knots.extend(std::iter::repeat_n(knot, length));
    }
    (knots.len() == count && knots.is_sorted()).then_some(knots)
}

impl Spline {
    fn read(db: &Index<'_>, curve: Entity<'_>) -> Option<Self> {
        let args = match curve.kind {
            "" => curve.field("B_SPLINE_CURVE")?,
            "QUASI_UNIFORM_CURVE" | "B_SPLINE_CURVE_WITH_KNOTS" | "BEZIER_CURVE" => {
                curve.args.split_once(',')?.1
            }
            _ => return None,
        };
        let degree = args.split_once(',')?.0.trim().parse::<usize>().ok()?;
        if !(1..=MAX_DEGREE).contains(&degree) {
            return None;
        }
        let poles = control_points(db, args, curve)?;
        let n = poles.len();
        if n <= degree {
            return None;
        }
        let count = n + degree + 1;
        let knots = match curve.kind {
            "B_SPLINE_CURVE_WITH_KNOTS" => knot_vector(args.split_once(')')?.1, count)?,
            "" => knot_vector(curve.field("B_SPLINE_CURVE_WITH_KNOTS")?, count)?,
            _ => (0..count)
                .map(|i| i.saturating_sub(degree).min(n - degree) as f32)
                .collect(),
        };
        (knots[degree] < knots[n]).then_some(Self {
            degree,
            poles,
            knots,
        })
    }

    fn point(&self, t: f32) -> Option<Vec3> {
        let d = self.degree;
        let k = self
            .knots
            .partition_point(|&v| v <= t)
            .checked_sub(1)?
            .min(self.poles.len() - 1);
        let start = k.checked_sub(d)?;
        let mut row = [[0.; 4]; MAX_DEGREE + 1];
        row[..=d].copy_from_slice(&self.poles[start..=k]);
        for r in 1..=d {
            for j in (r..=d).rev() {
                let lo = self.knots[start + j];
                let hi = self.knots[start + j + d + 1 - r];
                let alpha = (t - lo) / (hi - lo);
                row[j] = std::array::from_fn(|i| row[j - 1][i] * (1. - alpha) + row[j][i] * alpha);
            }
        }
        let [x, y, z, w] = row[d];
        (w > 0.).then(|| Vec3::new(x / w, y / w, z / w))
    }
}

pub(super) fn sample(db: &Index<'_>, curve: Entity<'_>, points: &mut Vec<Vec3>) -> Option<()> {
    let spline = Spline::read(db, curve)?;
    // Sample each non-empty knot span so short segments remain visible.
    let steps = spline.degree.max(2);
    for pair in spline.knots[spline.degree..=spline.poles.len()].windows(2) {
        if pair[0] < pair[1] {
            for i in 0..steps {
                let t = pair[0] + (pair[1] - pair[0]) * (i as f32 / steps as f32);
                points.push(spline.point(t)?);
            }
        }
    }
    points.push(spline.point(spline.knots[spline.poles.len()])?);
    Some(())
}

fn control_points(db: &Index<'_>, args: &str, curve: Entity<'_>) -> Option<Vec<[f32; 4]>> {
    let mut poles = Vec::new();
    for id in refs(args).take(MAX_POLES + 1) {
        let v = vector(db, id, "CARTESIAN_POINT")?;
        poles.push([v.x, v.y, v.z, 1.]);
    }
    if poles.len() > MAX_POLES {
        return None;
    }
    if let Some(weights) = curve.field("RATIONAL_B_SPLINE_CURVE") {
        weight_poles(&mut poles, weights)?;
    }
    Some(poles)
}

fn weight_poles(poles: &mut [[f32; 4]], weights: &str) -> Option<()> {
    let mut values = weights.strip_prefix('(')?.strip_suffix(')')?.split(',');
    for p in poles {
        let weight = values.next()?.trim().parse::<f32>().ok()?;
        if !weight.is_finite() || weight <= 0. {
            return None;
        }
        *p = p.map(|v| v * weight);
    }
    values.next().is_none().then_some(())
}
