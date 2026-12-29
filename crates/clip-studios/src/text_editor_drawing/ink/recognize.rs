//! Adapted from excalidraw-rs/src/recognize.rs (Venom-a, MIT), itself
//! ported from Excalidraw's packages/element/src/convertToShape.ts.
//! See little-clip-render/third_party/excalidraw-rs-LICENSE.txt.
use super::super::{Bounds, Kind, canvas::segment_distance, distance, resize};
type Pt = [f64; 2];
use std::f64::consts::PI;

const SAMPLES: usize = 64;
/// Strokes smaller than this on screen aren't looked at.
const MIN_SIZE: f64 = 25.0;
const TURN_WINDOW: usize = 3;
const MIN_ARROW: f64 = 60.0;

/// Evenly spaced points along a line.
fn resample(pts: &[Pt], n: usize) -> Vec<Pt> {
    let total: f64 = pts.windows(2).map(|w| distance(w[0], w[1])).sum();
    let step = total / (n - 1) as f64;
    let mut out = vec![pts[0]];
    let mut walked = 0.0;
    for w in pts.windows(2) {
        let l = distance(w[0], w[1]);
        while out.len() < n && l > 0.0 && out.len() as f64 * step <= walked + l + 1e-10 {
            let t = ((out.len() as f64 * step - walked) / l).clamp(0., 1.);
            out.push([0, 1].map(|k| w[0][k] + t * (w[1][k] - w[0][k])));
        }
        walked += l;
    }
    out.resize(n, pts[pts.len() - 1]);
    out
}

fn moment(v: &[f64], n: i32) -> f64 {
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    v.iter().map(|x| (x - mean).powi(n)).sum::<f64>() / v.len() as f64
}

/// The variances along the directions a stroke extends most and least in, and its
/// points' positions along the former.
fn principal(pts: &[Pt]) -> (f64, f64, Vec<f64>) {
    let n = pts.len() as f64;
    let c = [0, 1].map(|k| pts.iter().map(|p| p[k]).sum::<f64>() / n);
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for p in pts {
        let [x, y] = sub(*p, c);
        (xx, xy, yy) = (xx + x * x / n, xy + x * y / n, yy + y * y / n);
    }
    let (mid, half) = ((xx + yy) / 2.0, ((xx - yy) / 2.0).hypot(xy));
    let a = (2.0 * xy).atan2(xx - yy) / 2.0;
    let along = pts
        .iter()
        .map(|p| (p[0] - c[0]) * a.cos() + (p[1] - c[1]) * a.sin())
        .collect();
    (mid + half, (mid - half).max(0.0), along)
}

fn hull_area(pts: &[Pt]) -> f64 {
    let mut p = pts.to_vec();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let half = |it: &mut dyn Iterator<Item = &Pt>| {
        let mut out: Vec<Pt> = vec![];
        for q in it {
            while let [.., a, b] = out[..]
                && (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0]) <= 0.0
            {
                out.pop();
            }
            out.push(*q);
        }
        out.pop();
        out
    };
    let mut hull = half(&mut p.iter());
    hull.extend(half(&mut p.iter().rev()));
    let origin = hull[0];
    let mut twice_area = 0.;
    for pair in hull[1..].windows(2) {
        let [ax, ay] = sub(pair[0], origin);
        let [bx, by] = sub(pair[1], origin);
        twice_area += ax * by - ay * bx;
    }
    twice_area.abs() * 0.5
}

/// How much of all turning happens at the four sharpest corners.
fn corner_share(pts: &[Pt]) -> f64 {
    let w = TURN_WINDOW;
    let mut turns: Vec<f64> = (w..pts.len() - w)
        .map(|i| {
            let (a, b) = (sub(pts[i], pts[i - w]), sub(pts[i + w], pts[i]));
            (a[0] * b[1] - a[1] * b[0])
                .atan2(a[0] * b[0] + a[1] * b[1])
                .abs()
        })
        .collect();
    let total: f64 = turns.iter().sum();
    if total == 0.0 {
        return 0.0;
    }
    let mut top = 0.0;
    for _ in 0..4 {
        let peak =
            (0..turns.len()).fold(0, |best, i| if turns[i] > turns[best] { i } else { best });
        let last = (peak + w).min(turns.len() - 1);
        for t in &mut turns[peak.saturating_sub(w)..=last] {
            top += std::mem::take(t);
        }
    }
    top / total
}

/// How far a stroke strays from the straight way to its farthest point, apart from
/// an arrowhead there.
fn shaft_deviation(pts: &[Pt]) -> f64 {
    let start = pts[0];
    let tip = pts.iter().copied().fold(start, |t, p| {
        if distance(p, start) > distance(t, start) {
            p
        } else {
            t
        }
    });
    let length = distance(start, tip);
    if length == 0.0 {
        return 0.0;
    }
    let off = pts
        .iter()
        .filter(|p| distance(**p, tip) > length * 0.5)
        .map(|p| segment_distance(*p, start, tip))
        .fold(0.0, f64::max);
    off / length
}

fn classify(points: &[Pt]) -> Option<Kind> {
    let pts = resample(points, SAMPLES);
    let length: f64 = pts.windows(2).map(|w| distance(w[0], w[1])).sum();
    if length == 0.0 {
        return None;
    }
    if distance(pts[0], pts[SAMPLES - 1]) / length > 0.15 {
        let (major, minor, along) = principal(&pts);
        if major <= 0. || minor / major > 0.25 || shaft_deviation(&pts) > 0.15 {
            return None;
        }
        // the strokes of an arrowhead pull the points towards one end
        let skew = moment(&along, 3) / moment(&along, 2).powf(1.5);
        return Some(if skew.abs() >= 0.3 {
            Kind::Arrow
        } else {
            Kind::Line
        });
    }
    let b = extent(&pts);
    if b.width.min(b.height) < 1e-9 {
        return None;
    }
    let kurtosis = |k: usize| {
        let v: Vec<f64> = pts.iter().map(|p| p[k]).collect();
        moment(&v, 4) / moment(&v, 2).powi(2)
    };
    let seen = [
        hull_area(&pts) / (b.width * b.height),
        corner_share(&pts),
        kurtosis(0) * kurtosis(1),
    ];
    let shapes = [
        (Kind::Rectangle, [1.0, 0.95, 1.83]),
        (Kind::Diamond, [0.5, 0.95, 3.24]),
        (Kind::Ellipse, [PI / 4.0, 0.55, 2.25]),
    ];
    let mut best = (1.5, None);
    for (kind, typical) in shapes {
        let d = (0..3)
            .map(|i| ((seen[i] - typical[i]) / [0.2, 0.2, 0.7][i]).powi(2))
            .sum::<f64>()
            .sqrt();
        if d < best.0 {
            best = (d, Some(kind));
        }
    }
    best.1
}

fn sub(a: Pt, b: Pt) -> Pt {
    [a[0] - b[0], a[1] - b[1]]
}

fn extent(points: &[Pt]) -> Bounds {
    let mut lo = points[0];
    let mut hi = lo;
    for point in points {
        for k in 0..2 {
            lo[k] = lo[k].min(point[k]);
            hi[k] = hi[k].max(point[k]);
        }
    }
    Bounds {
        x: lo[0],
        y: lo[1],
        width: hi[0] - lo[0],
        height: hi[1] - lo[1],
        angle: 0.,
    }
}

/// Classify a bounded, completed stroke in document coordinates. The size
/// filter stays in screen units so magnifying small details works as expected.
pub(super) fn recognize(points: &[Pt], zoom: f64) -> Option<(Kind, Pt, Pt)> {
    if points.len() < 3 {
        return None;
    }
    let b = extent(points);
    if !b.valid() || b.width.max(b.height) * zoom < MIN_SIZE {
        return None;
    }
    let kind = classify(points)?;
    let start = points[0];
    let last = *points.last()?;
    match kind {
        Kind::Line => (distance(start, last) * zoom >= MIN_SIZE).then_some((kind, start, last)),
        Kind::Arrow => {
            let [cx, cy] = b.center();
            let far = resize::corners(b)
                .into_iter()
                .chain([
                    [cx, b.y],
                    [b.x + b.width, cy],
                    [cx, b.y + b.height],
                    [b.x, cy],
                ])
                .max_by(|p, q| distance(*p, start).total_cmp(&distance(*q, start)))?;
            let end = points
                .iter()
                .copied()
                .min_by(|p, q| distance(*p, far).total_cmp(&distance(*q, far)))?;
            let kind = if distance(start, end) * zoom < MIN_ARROW {
                Kind::Line
            } else {
                kind
            };
            Some((kind, start, end))
        }
        _ => Some((kind, [b.x, b.y], [b.x + b.width, b.y + b.height])),
    }
}
