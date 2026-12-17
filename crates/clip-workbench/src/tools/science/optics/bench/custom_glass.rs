//! Custom 2D glass optics: closed arc/segment contours and bounded `f(x) < y < g(x)` shapes.
use super::V;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub(super) struct ContourNode {
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub bulge: f64,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub(super) enum CustomGlass {
    Contour {
        nodes: Vec<ContourNode>,
    },
    Inequality {
        lower: String,
        upper: String,
        x_min: f64,
        x_max: f64,
    },
}

impl Default for CustomGlass {
    fn default() -> Self {
        Self::d_lens()
    }
}

impl CustomGlass {
    pub fn d_lens() -> Self {
        Self::Contour {
            nodes: vec![
                ContourNode {
                    x: -6.0,
                    y: -26.0,
                    bulge: 0.45,
                },
                ContourNode {
                    x: -6.0,
                    y: 26.0,
                    bulge: 0.0,
                },
            ],
        }
    }

    pub fn crescent() -> Self {
        Self::Contour {
            nodes: vec![
                ContourNode {
                    x: -6.0,
                    y: -26.0,
                    bulge: 0.48,
                },
                ContourNode {
                    x: -6.0,
                    y: 26.0,
                    bulge: -0.22,
                },
            ],
        }
    }

    pub fn pentaprism() -> Self {
        Self::Contour {
            nodes: vec![
                ContourNode {
                    x: -18.0,
                    y: -22.0,
                    bulge: 0.0,
                },
                ContourNode {
                    x: 8.0,
                    y: -22.0,
                    bulge: 0.0,
                },
                ContourNode {
                    x: 24.0,
                    y: -4.0,
                    bulge: 0.0,
                },
                ContourNode {
                    x: 8.0,
                    y: 22.0,
                    bulge: 0.0,
                },
                ContourNode {
                    x: -18.0,
                    y: 22.0,
                    bulge: 0.0,
                },
            ],
        }
    }

    pub fn right_angle_prism() -> Self {
        Self::Contour {
            nodes: vec![
                ContourNode {
                    x: -18.0,
                    y: -18.0,
                    bulge: 0.0,
                },
                ContourNode {
                    x: 18.0,
                    y: -18.0,
                    bulge: 0.0,
                },
                ContourNode {
                    x: -18.0,
                    y: 18.0,
                    bulge: 0.0,
                },
            ],
        }
    }

    pub fn dove_prism() -> Self {
        Self::Contour {
            nodes: vec![
                ContourNode {
                    x: -26.0,
                    y: 12.0,
                    bulge: 0.0,
                },
                ContourNode {
                    x: 26.0,
                    y: 12.0,
                    bulge: 0.0,
                },
                ContourNode {
                    x: 14.0,
                    y: -12.0,
                    bulge: 0.0,
                },
                ContourNode {
                    x: -14.0,
                    y: -12.0,
                    bulge: 0.0,
                },
            ],
        }
    }

    pub fn porro_prism() -> Self {
        Self::Contour {
            nodes: vec![
                ContourNode {
                    x: -12.0,
                    y: -24.0,
                    bulge: 0.0,
                },
                ContourNode {
                    x: 12.0,
                    y: 0.0,
                    bulge: 0.0,
                },
                ContourNode {
                    x: -12.0,
                    y: 24.0,
                    bulge: 0.0,
                },
            ],
        }
    }

    pub fn axicon() -> Self {
        Self::Contour {
            nodes: vec![
                ContourNode {
                    x: -8.0,
                    y: -26.0,
                    bulge: 0.0,
                },
                ContourNode {
                    x: 10.0,
                    y: 0.0,
                    bulge: 0.0,
                },
                ContourNode {
                    x: -8.0,
                    y: 26.0,
                    bulge: 0.0,
                },
            ],
        }
    }

    pub fn parabolic_lens() -> Self {
        Self::Inequality {
            lower: "-24 + 0.015 * x^2".to_owned(),
            upper: "24 - 0.015 * x^2".to_owned(),
            x_min: -32.0,
            x_max: 32.0,
        }
    }

    pub fn sine_wave() -> Self {
        Self::Inequality {
            lower: "-14 + 3.5 * sin(x / 6)".to_owned(),
            upper: "14 + 3.5 * sin(x / 6)".to_owned(),
            x_min: -24.0,
            x_max: 24.0,
        }
    }

    pub fn valid(&self) -> bool {
        match self {
            Self::Contour { nodes } => {
                (2..=64).contains(&nodes.len())
                    && nodes.iter().all(|n| {
                        n.x.is_finite()
                            && n.y.is_finite()
                            && n.x.abs() <= 500.
                            && n.y.abs() <= 500.
                            && n.bulge.is_finite()
                            && n.bulge.abs() <= 0.95
                    })
            }
            Self::Inequality {
                lower,
                upper,
                x_min,
                x_max,
            } => {
                x_min.is_finite()
                    && x_max.is_finite()
                    && *x_min < *x_max
                    && x_min.abs() <= 500.
                    && x_max.abs() <= 500.
                    && (x_max - x_min) >= 0.5
                    && parse_expr(lower).is_ok()
                    && parse_expr(upper).is_ok()
            }
        }
    }

    pub fn bounds(&self) -> (V, V) {
        let mut pts = self.outlines().into_iter().flatten().peekable();
        if pts.peek().is_none() {
            return (V::new(-10., -10.), V::new(10., 10.));
        }
        let mut lo = V::repeat(f64::INFINITY);
        let mut hi = -lo;
        for p in pts {
            lo = lo.inf(&p);
            hi = hi.sup(&p);
        }
        (lo, hi)
    }

    pub fn outlines(&self) -> Vec<Vec<V>> {
        match self {
            Self::Contour { nodes } => {
                let n = nodes.len();
                if n < 2 {
                    return Vec::new();
                }
                let mut pts = Vec::new();
                for i in 0..n {
                    let a = &nodes[i];
                    let b = &nodes[(i + 1) % n];
                    let pa = V::new(a.x, a.y);
                    let pb = V::new(b.x, b.y);
                    if a.bulge.abs() < 1e-6 {
                        pts.push(pa);
                    } else if let Some(arc) = ArcEdge::new(pa, pb, a.bulge) {
                        const STEPS: usize = 20;
                        for k in 0..STEPS {
                            pts.push(arc.sample(k as f64 / STEPS as f64));
                        }
                    } else {
                        pts.push(pa);
                    }
                }
                vec![pts]
            }
            Self::Inequality {
                lower,
                upper,
                x_min,
                x_max,
            } => {
                let Ok(f) = parse_cached(lower) else {
                    return Vec::new();
                };
                let Ok(g) = parse_cached(upper) else {
                    return Vec::new();
                };
                if *x_min >= *x_max {
                    return Vec::new();
                }
                // Preserve gaps where the two boundaries cross. A single closed
                // polygon would draw glass through the empty intervals.
                const STEPS: usize = 96;
                let mut outlines = Vec::new();
                let mut lower = Vec::new();
                let mut upper = Vec::new();
                for i in 0..=STEPS + 1 {
                    let x = x_min + (x_max - x_min) * i as f64 / STEPS as f64;
                    if i <= STEPS
                        && let Some((lo, hi)) = interval(&f, &g, x)
                    {
                        lower.push(V::new(x, lo));
                        upper.push(V::new(x, hi));
                    } else if !lower.is_empty() {
                        lower.extend(upper.drain(..).rev());
                        outlines.push(std::mem::take(&mut lower));
                    }
                }
                outlines
            }
        }
    }

    pub fn intersect(&self, origin: V, dir: V) -> Option<(f64, V)> {
        match self {
            Self::Contour { nodes } => intersect_contour(nodes, origin, dir),
            Self::Inequality {
                lower,
                upper,
                x_min,
                x_max,
            } => intersect_inequality(origin, dir, lower, upper, *x_min, *x_max),
        }
    }
}

pub(super) fn arc_midpoint(a: V, b: V, bulge: f64) -> V {
    let d = b - a;
    let len = d.norm();
    if len < 1e-9 || bulge.abs() < 1e-9 {
        return (a + b) * 0.5;
    }
    let perp = V::new(d.y, -d.x) / len;
    (a + b) * 0.5 + perp * (bulge * 0.5 * len)
}

pub(super) fn bulge_from_point(a: V, b: V, pt: V) -> f64 {
    let d = b - a;
    let len = d.norm();
    if len < 1e-9 {
        return 0.;
    }
    let perp = V::new(d.y, -d.x) / len;
    let sag = (pt - (a + b) * 0.5).dot(&perp);
    (2. * sag / len).clamp(-0.95, 0.95)
}

struct ArcEdge {
    a: V,
    b: V,
    center: V,
    radius: f64,
    perp_signed: V,
    theta_a: f64,
    delta: f64,
}

impl ArcEdge {
    fn new(a: V, b: V, bulge: f64) -> Option<Self> {
        let d = b - a;
        let len = d.norm();
        let bulge = bulge.clamp(-0.95, 0.95);
        if len < 1e-8 || bulge.abs() < 1e-6 {
            return None;
        }
        let perp = V::new(d.y, -d.x) / len;
        let sag = bulge * 0.5 * len;
        let radius = (0.25 * len * len + sag * sag) / (2. * sag.abs());
        let sign = bulge.signum();
        let center = (a + b) * 0.5 + perp * (sag - radius * sign);
        let theta_a = (a.y - center.y).atan2(a.x - center.x);
        let theta_b = (b.y - center.y).atan2(b.x - center.x);
        let mut delta = (theta_b - theta_a).rem_euclid(TAU);
        if delta > PI {
            delta -= TAU;
        }
        Some(Self {
            a,
            b,
            center,
            radius,
            perp_signed: perp * sign,
            theta_a,
            delta,
        })
    }

    fn sample(&self, u: f64) -> V {
        let th = self.theta_a + u * self.delta;
        self.center + V::new(th.cos(), th.sin()) * self.radius
    }

    fn intersect(&self, origin: V, dir: V) -> Option<(f64, V)> {
        let q = origin - self.center;
        let proj = q.dot(&dir);
        let disc = proj * proj - q.norm_squared() + self.radius * self.radius;
        if disc < 0. {
            return None;
        }
        let s = disc.sqrt();
        let mut best: Option<(f64, V)> = None;
        for t in [-proj - s, -proj + s] {
            if t <= 1e-6 {
                continue;
            }
            let p = origin + dir * t;
            // Minor arc lies on the bulge-signed half-plane of chord a..b, within chord endpoints.
            let half_plane = (p - self.a).dot(&self.perp_signed);
            if half_plane >= -1e-6 || (p - self.a).norm() < 1e-5 || (p - self.b).norm() < 1e-5 {
                let normal = (p - self.center).normalize();
                if best.is_none_or(|(bt, _)| t < bt) {
                    best = Some((t, normal));
                }
            }
        }
        best
    }
}

fn intersect_segment(origin: V, dir: V, a: V, b: V) -> Option<(f64, V)> {
    let v = b - a;
    let den = dir.perp(&v);
    if den.abs() < 1e-10 {
        return None;
    }
    let dist = (a - origin).perp(&v) / den;
    let u = (a - origin).perp(&dir) / den;
    (dist > 1e-6 && (0.0..=1.0).contains(&u)).then(|| (dist, V::new(-v.y, v.x).normalize()))
}

fn intersect_contour(nodes: &[ContourNode], origin: V, dir: V) -> Option<(f64, V)> {
    let n = nodes.len();
    if n < 2 {
        return None;
    }
    let mut best: Option<(f64, V)> = None;
    for i in 0..n {
        let a = V::new(nodes[i].x, nodes[i].y);
        let b = V::new(nodes[(i + 1) % n].x, nodes[(i + 1) % n].y);
        let hit = if let Some(arc) = ArcEdge::new(a, b, nodes[i].bulge) {
            arc.intersect(origin, dir)
        } else {
            intersect_segment(origin, dir, a, b)
        };
        if let Some((t, normal)) = hit
            && best.is_none_or(|(bt, _)| t < bt)
        {
            best = Some((t, normal));
        }
    }
    best
}

fn interval(f: &Expr, g: &Expr, x: f64) -> Option<(f64, f64)> {
    let lo = f.eval(x);
    let hi = g.eval(x);
    (lo.is_finite() && hi.is_finite() && lo <= hi && hi >= -500. && lo <= 500.)
        .then_some((lo.max(-500.), hi.min(500.)))
}

fn ray_domain(origin: V, dir: V, x_min: f64, x_max: f64) -> Option<(f64, f64)> {
    // Only search within the local domain. Clipping both axes keeps
    // grazing rays well conditioned regardless of the launch distance.
    let (mut t_lo, mut t_hi) = (1e-6_f64, f64::INFINITY);
    for (start, velocity, lo, hi) in [
        (origin.x, dir.x, x_min, x_max),
        (origin.y, dir.y, -500., 500.),
    ] {
        if velocity.abs() < 1e-14 {
            if !(lo..=hi).contains(&start) {
                return None;
            }
        } else {
            let a = (lo - start) / velocity;
            let b = (hi - start) / velocity;
            t_lo = t_lo.max(a.min(b));
            t_hi = t_hi.min(a.max(b));
        }
    }
    if t_hi < t_lo || !t_hi.is_finite() {
        return None;
    }
    Some((t_lo, t_hi))
}

fn curve_root(
    eval: &impl Fn(f64) -> f64,
    (mut a, va): (f64, f64),
    (mut b, vb): (f64, f64),
) -> Option<f64> {
    if va == 0. {
        return Some(a);
    }
    if vb == 0. {
        return Some(b);
    }
    if !va.is_finite() || !vb.is_finite() || va.is_sign_negative() == vb.is_sign_negative() {
        return None;
    }
    for _ in 0..36 {
        let mid = 0.5 * (a + b);
        let v = eval(mid);
        if !v.is_finite() {
            return None;
        }
        if v == 0. {
            return Some(mid);
        }
        if va.is_sign_negative() == v.is_sign_negative() {
            a = mid;
        } else {
            b = mid;
        }
    }
    // A sign change across a discontinuity is not a surface.
    let t = 0.5 * (a + b);
    (eval(t).abs() < 1e-4).then_some(t)
}

fn intersect_inequality(
    origin: V,
    dir: V,
    lower_src: &str,
    upper_src: &str,
    x_min: f64,
    x_max: f64,
) -> Option<(f64, V)> {
    if x_min >= x_max {
        return None;
    }
    let f = parse_cached(lower_src).ok()?;
    let g = parse_cached(upper_src).ok()?;
    let mut best: Option<(f64, V)> = None;
    let mut consider = |t: f64, normal: V| {
        if t > 1e-6 && best.is_none_or(|(bt, _)| t < bt) {
            best = Some((t, normal));
        }
    };

    let (t_lo, t_hi) = ray_domain(origin, dir, x_min, x_max)?;
    if dir.x.abs() >= 1e-14 {
        for x in [x_min, x_max] {
            let t = (x - origin.x) / dir.x;
            if let Some((lo, hi)) = interval(&f, &g, x)
                && (lo..=hi).contains(&(origin.y + dir.y * t))
            {
                consider(t, V::x());
            }
        }
    }
    const STEPS: usize = 72;
    for curve in [&f, &g] {
        let eval_phi = |t: f64| {
            let x = (origin.x + dir.x * t).clamp(x_min, x_max);
            let y_curve = curve.eval(x).clamp(-500., 500.);
            let y_ray = origin.y + dir.y * t;
            y_ray - y_curve
        };
        let mut prev_t = t_lo;
        let mut prev_v = eval_phi(prev_t);
        for k in 1..=STEPS {
            let cur_t = t_lo + (t_hi - t_lo) * (k as f64 / STEPS as f64);
            let cur_v = eval_phi(cur_t);
            if let Some(t_hit) = curve_root(&eval_phi, (prev_t, prev_v), (cur_t, cur_v))
                && t_hit > 1e-6
            {
                let x = origin.x + dir.x * t_hit;
                if x >= x_min - 1e-5 && x <= x_max + 1e-5 && interval(&f, &g, x).is_some() {
                    let h = 1e-4;
                    let df = (curve.eval(x + h).clamp(-500., 500.)
                        - curve.eval(x - h).clamp(-500., 500.))
                        / (2. * h);
                    if df.is_finite() {
                        consider(t_hit, V::new(-df, 1.).normalize());
                        break;
                    }
                }
            }
            prev_t = cur_t;
            prev_v = cur_v;
        }
    }
    best
}

use clip_optics::formula::Expr;
pub(super) use clip_optics::formula::parse_expr;

thread_local! {
    static EXPR_CACHE: RefCell<HashMap<String, Expr>> = RefCell::new(HashMap::new());
}

fn parse_cached(src: &str) -> Result<Expr, String> {
    if let Some(expr) = EXPR_CACHE.with(|c| c.borrow().get(src).cloned()) {
        return Ok(expr);
    }
    let expr = parse_expr(src)?;
    EXPR_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        if cache.len() >= 64 {
            cache.clear();
        }
        cache.insert(src.to_owned(), expr.clone());
    });
    Ok(expr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_evaluates_math_precedence_and_enforces_bounds() {
        let expr = parse_expr("-x^2 + 3*sin(pi/2) - sqrt(4)").unwrap();
        assert!((expr.eval(2.0) - (-4.0 + 3.0 - 2.0)).abs() < 1e-10);
        assert!(parse_expr("2x + clamp(x, -1, 1)").is_ok());
        assert!(parse_expr("unknown(x)").is_err());
        assert!(parse_expr("((((((((((((((((((x))))))))))))))))))").is_err());
    }

    #[test]
    fn contour_arc_and_segment_intersections_match_geometry() {
        let glass = CustomGlass::d_lens();
        assert!(glass.valid());
        let hit_flat = glass.intersect(V::new(-30., 0.), V::new(1., 0.)).unwrap();
        assert!((hit_flat.0 - 24.0).abs() < 1e-6);
        assert!(hit_flat.1.x.abs() > 0.99);

        let hit_arc = glass.intersect(V::new(-4.0, 0.), V::new(1., 0.)).unwrap();
        let expected_sag = 0.45 * 26.0;
        assert!(((-4.0 + hit_arc.0) - (-6.0 + expected_sag)).abs() < 1e-5);
        assert!(hit_arc.1.x > 0.99);

        let mid = arc_midpoint(V::new(-6., -26.), V::new(-6., 26.), 0.45);
        assert!((bulge_from_point(V::new(-6., -26.), V::new(-6., 26.), mid) - 0.45).abs() < 1e-9);
    }

    #[test]
    fn inequality_hits_the_last_sample_on_a_clipped_surface() {
        let glass = CustomGlass::Inequality {
            lower: "-500".into(),
            upper: "10".into(),
            x_min: -10.,
            x_max: 10.,
        };
        let (t, normal) = glass.intersect(V::new(0., 0.), -V::y()).unwrap();
        assert_eq!(t, 500.);
        assert!(normal.y.abs() > 0.999);
    }

    #[test]
    fn inequality_respects_distant_rays_and_empty_sections() {
        let mut glass = CustomGlass::Inequality {
            lower: "-2".into(),
            upper: "2".into(),
            x_min: -10.,
            x_max: 10.,
        };
        for d in [V::y(), V::new(0.1, 1.).normalize()] {
            let (t, _) = glass.intersect(-d * 9000., d).unwrap();
            assert!((t - 9000. + 2. / d.y).abs() < 1e-5);
        }
        if let CustomGlass::Inequality { lower, .. } = &mut glass {
            *lower = "3".into();
        }
        assert!(glass.outlines().is_empty());
        assert!(glass.intersect(V::new(-40., 2.5), V::x()).is_none());
    }
    #[test]
    fn inequality_lens_intersects_caps_and_curves_and_roundtrips() {
        let glass = CustomGlass::parabolic_lens();
        assert!(glass.valid());
        let hit_front = glass.intersect(V::new(-50., 6.), V::new(1., 0.)).unwrap();
        let x_hit = -50. + hit_front.0;
        // 24 - 0.015 * x^2 = 6 => x^2 = 1200 => x = -34.64, clamped at x_min = -32 (end cap).
        assert!((x_hit - (-32.)).abs() < 1e-5);

        let sine = CustomGlass::sine_wave();
        let hit_top = sine.intersect(V::new(0., 30.), V::new(0., -1.)).unwrap();
        assert!(((30. - hit_top.0) - 14.0).abs() < 1e-4);

        let json = serde_json::to_vec(&glass).unwrap();
        let decoded: CustomGlass = serde_json::from_slice(&json).unwrap();
        assert_eq!(decoded, glass);
    }
}
