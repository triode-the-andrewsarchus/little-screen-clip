pub(super) fn summary(v: &mut [f64]) -> Option<[f64; 7]> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len() as f64;
    let q = |p: f64| {
        let i = p * (n - 1.);
        let l = i.floor() as usize;
        v[l] + (v[i.ceil() as usize] - v[l]) * i.fract()
    };
    let mean = v.iter().sum::<f64>() / n;
    let sd = if n > 1. {
        (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.)).sqrt()
    } else {
        f64::NAN
    };
    Some([v[0], q(0.25), q(0.5), q(0.75), v[v.len() - 1], mean, sd])
}
pub(super) fn correlation(v: &[[f64; 2]]) -> f64 {
    let x = v.iter().map(|p| p[0]).sum::<f64>() / v.len() as f64;
    let y = v.iter().map(|p| p[1]).sum::<f64>() / v.len() as f64;
    let (mut xx, mut xy, mut yy) = (0., 0., 0.);
    for &[a, b] in v {
        xx += (a - x).powi(2);
        xy += (a - x) * (b - y);
        yy += (b - y).powi(2);
    }
    xy / (xx.sqrt() * yy.sqrt())
}
pub(super) struct Fit {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub mean: f64,
    pub r2: f64,
}
impl Fit {
    pub fn predict(&self, x: f64) -> f64 {
        let t = x - self.mean;
        self.a + t * (self.b + t * self.c)
    }
}
/// Orthogonalize the centered quadratic against the intercept and slope.
pub(super) fn fit(v: &[[f64; 2]], quadratic: bool) -> Option<Fit> {
    if v.len() < if quadratic { 3 } else { 2 } {
        return None;
    }
    let n = v.len() as f64;
    let mean = v.iter().map(|p| p[0]).sum::<f64>() / n;
    let y = v.iter().map(|p| p[1]).sum::<f64>() / n;
    let scale = v
        .iter()
        .map(|p| (p[0] - mean).abs())
        .fold(0.0_f64, f64::max);
    if scale == 0. || !scale.is_finite() {
        return None;
    }
    let t = |x: f64| (x - mean) / scale;
    let xx = v.iter().map(|p| t(p[0]).powi(2)).sum::<f64>();
    let b = v.iter().map(|p| t(p[0]) * (p[1] - y)).sum::<f64>() / xx;
    let (k, c) = if quadratic {
        let k = v.iter().map(|p| t(p[0]).powi(3)).sum::<f64>() / xx;
        let q = |x: f64| t(x).powi(2) - xx / n - k * t(x);
        let qq = v.iter().map(|p| q(p[0]).powi(2)).sum::<f64>();
        if qq <= f64::EPSILON * xx * xx {
            return None;
        }
        (k, v.iter().map(|p| q(p[0]) * (p[1] - y)).sum::<f64>() / qq)
    } else {
        (0., 0.)
    };
    let mut f = Fit {
        a: y - c * xx / n,
        b: (b - k * c) / scale,
        c: c / scale / scale,
        mean,
        r2: 0.,
    };
    if ![f.a, f.b, f.c].iter().all(|x| x.is_finite()) {
        return None;
    }
    f.r2 = 1.
        - v.iter()
            .map(|p| (p[1] - f.predict(p[0])).powi(2))
            .sum::<f64>()
            / v.iter().map(|p| (p[1] - y).powi(2)).sum::<f64>();
    Some(f)
}
#[test]
fn quadratic_with_offset() {
    let points = (0..10)
        .map(|i| [1e9 + i as f64, (i * i + i + 1) as f64])
        .collect::<Vec<_>>();
    let f = fit(&points, true).unwrap();
    assert!((f.predict(1e9 + 3.) - 13.).abs() < 1e-8);
    assert_eq!(f.r2, 1.);
    assert!(fit(&[[0., 1.], [1., 3.], [1., 2.]], true).is_none());
}
#[test]
fn quartiles_and_correlation() {
    assert_eq!(summary(&mut [1., 4., 3., 2.]).unwrap()[1], 1.75);
    assert!((correlation(&[[0., 3.], [1., 2.], [2., 1.]]) + 1.).abs() < 1e-12);
}

#[test]
fn linear_fit_stays_finite_on_large_scales() {
    let f = fit(&[[0., 1.], [1e165, 3.], [2e165, 5.]], false).unwrap();
    assert!((f.predict(1.5e165) - 4.).abs() < 1e-12);
    assert_eq!(f.r2, 1.);
}
