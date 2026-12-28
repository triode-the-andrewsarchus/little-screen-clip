//! Bounded real samples for plotting and spot checks. No algebraic rewrites.
use super::{expression::Expr, workers::Answer};
const X: [f64; 6] = [-1.37, -0.43, 0.23, 0.71, 1.31, 2.1];
const H: f64 = 1e-5;
const VALUE_BUDGET: usize = 4096;

pub fn value(e: &Expr, var: &str, x: f64) -> Option<f64> {
    let mut budget = VALUE_BUDGET;
    value_with(e, &|s| (s == var).then_some(x), &mut budget)
}

fn value_with(e: &Expr, env: &dyn Fn(&str) -> Option<f64>, budget: &mut usize) -> Option<f64> {
    if *budget == 0 {
        return None;
    }
    *budget -= 1;
    let v = match e.0.as_str() {
        "piecewise" => {
            for (idx, branch) in e.1.iter().enumerate() {
                if branch.0 != "branch" || branch.1.len() != 2 {
                    return None;
                }
                let cond = &branch.1[1];
                let matches = if cond.0 == "otherwise" && cond.1.is_empty() && idx + 1 == e.1.len()
                {
                    true
                } else {
                    eval_cond(cond, env, budget)?
                };
                if matches {
                    return value_with(&branch.1[0], env, budget);
                }
            }
            return None;
        }
        "binomial" if e.1.len() == 2 => {
            let n = as_small_int(value_with(&e.1[0], env, budget)?, 0, 170)?;
            let k = as_small_int(value_with(&e.1[1], env, budget)?, 0, 170)?;
            if k > n {
                0.0
            } else {
                let k = k.min(n - k);
                let mut acc = 1.0_f64;
                for i in 0..k {
                    acc = acc * (n - i) as f64 / (i + 1) as f64;
                }
                acc
            }
        }
        "sum" | "product" if e.1.len() == 4 => {
            let body = &e.1[0];
            let loop_var = &e.1[1];
            if !loop_var.1.is_empty() {
                return None;
            }
            let lo = as_small_int(value_with(&e.1[2], env, budget)?, -10_000, 10_000)?;
            let hi = as_small_int(value_with(&e.1[3], env, budget)?, -10_000, 10_000)?;
            if hi - lo > 256 {
                return None;
            }
            let is_sum = e.0 == "sum";
            let mut acc = if is_sum { 0.0 } else { 1.0 };
            for k in lo..=hi {
                let v = value_with(
                    body,
                    &|s| {
                        if s == loop_var.0 {
                            Some(k as f64)
                        } else {
                            env(s)
                        }
                    },
                    budget,
                )?;
                if is_sum {
                    acc += v;
                } else {
                    acc *= v;
                }
            }
            acc
        }
        _ => match e.1.as_slice() {
            [] => match e.0.as_str() {
                "pi" => std::f64::consts::PI,
                "e" => std::f64::consts::E,
                s => env(s).or_else(|| s.parse().ok())?,
            },
            [a] => unary(&e.0, value_with(a, env, budget)?)?,
            [a, b] => {
                let (a, b) = (value_with(a, env, budget)?, value_with(b, env, budget)?);
                match e.0.as_str() {
                    "+" => a + b,
                    "-" => a - b,
                    "*" => a * b,
                    "/" => a / b,
                    "^" => a.powf(b),
                    "log" => a.log(b),
                    _ => return None,
                }
            }
            _ => return None,
        },
    };
    v.is_finite().then_some(v)
}

fn as_small_int(v: f64, min: i64, max: i64) -> Option<i64> {
    if !v.is_finite() || (v - v.round()).abs() > 1e-10 {
        return None;
    }
    let n = v.round() as i64;
    (min..=max).contains(&n).then_some(n)
}

fn eval_cond(cond: &Expr, env: &dyn Fn(&str) -> Option<f64>, budget: &mut usize) -> Option<bool> {
    if *budget == 0 {
        return None;
    }
    *budget -= 1;
    match (cond.0.as_str(), cond.1.as_slice()) {
        ("true", []) => Some(true),
        ("false", []) => Some(false),
        ("not", [a]) => Some(!eval_cond(a, env, budget)?),
        ("and", [a, b]) => Some(eval_cond(a, env, budget)? && eval_cond(b, env, budget)?),
        ("or", [a, b]) => Some(eval_cond(a, env, budget)? || eval_cond(b, env, budget)?),
        ("<" | "<=" | ">" | ">=" | "==" | "!=", [a, b]) => {
            let (a, b) = (value_with(a, env, budget)?, value_with(b, env, budget)?);
            Some(match cond.0.as_str() {
                "<" => a < b,
                "<=" => a <= b,
                ">" => a > b,
                ">=" => a >= b,
                "==" => (a - b).abs() <= 1e-12,
                "!=" => (a - b).abs() > 1e-12,
                _ => unreachable!(),
            })
        }
        _ => None,
    }
}
fn unary(op: &str, x: f64) -> Option<f64> {
    Some(match op {
        "neg" => -x,
        "sin" => x.sin(),
        "cos" => x.cos(),
        "tan" if x.cos().abs() > 1e-14 => x.tan(),
        "floor" => x.floor(),
        "ceil" | "ceiling" => x.ceil(),
        "round" => x.round(),
        "asin" | "arcsin" => x.asin(),
        "acos" | "arccos" => x.acos(),
        "atan" | "arctan" => x.atan(),
        "exp" => x.exp(),
        "sqrt" => x.sqrt(),
        "ln" | "log" => x.ln(),
        "abs" => x.abs(),
        "sinh" => x.sinh(),
        "cosh" => x.cosh(),
        "tanh" => x.tanh(),
        "sign" | "sgn" => {
            if x > 0.0 {
                1.0
            } else if x < 0.0 {
                -1.0
            } else {
                0.0
            }
        }
        "factorial" => {
            let n = as_small_int(x, 0, 170)?;
            (1..=n).fold(1.0_f64, |acc, k| acc * k as f64)
        }
        _ => return None,
    })
}
fn primitive(e: &Expr) -> bool {
    matches!(e.0.as_str(), "integrate" | "integral")
        && matches!(e.1.as_slice(),[_,v] if v.1.is_empty())
}
pub fn points(e: &Expr) -> Vec<f64> {
    if primitive(e) {
        X.into_iter().flat_map(|x| [x - H, x + H]).collect()
    } else {
        X.to_vec()
    }
}
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-10 + 1e-8 * a.abs().max(b.abs())
}
fn compare(pairs: impl Iterator<Item = (f64, f64)>) -> Option<bool> {
    let mut n = 0;
    for (a, b) in pairs {
        if !close(a, b) {
            return Some(false);
        }
        n += 1
    }
    (n >= 3).then_some(true)
}
pub fn agree(a: &Answer, b: &Answer) -> Option<bool> {
    if let (Some(xs), Some(ys)) = (&a.roots, &b.roots) {
        return Some(xs.len() == ys.len() && xs.iter().zip(ys).all(|(&x, &y)| close(x, y)));
    }
    if a.plain == b.plain {
        return Some(true);
    }
    if let (Some(x), Some(y)) = (a.value, b.value) {
        let integer = |s: &str| {
            s.trim_start_matches('-')
                .bytes()
                .all(|c| c.is_ascii_digit())
        };
        if integer(&a.plain) && integer(&b.plain) {
            return Some(false);
        }
        return Some(close(x, y));
    }
    compare(
        a.samples
            .iter()
            .zip(&b.samples)
            .filter_map(|(&x, &y)| x.zip(y)),
    )
}
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Check {
    #[default]
    None,
    Passed,
    Mismatch,
    Unstable,
}
impl Check {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Passed => "Sample checks passed",
            Self::Mismatch => "Sample mismatch",
            Self::Unstable => "Check inconclusive · possible singularity or poor convergence",
        }
    }
}
pub fn method(e: &Expr) -> &'static str {
    match e.0.as_str() {
        "solve" => {
            "Substitute the reported real roots into the equation. This cannot detect missing roots."
        }
        "diff" | "derivative" => {
            "Compare the derivative with central differences of the original function at sample points."
        }
        _ if primitive(e) => {
            "Compare central differences of the antiderivative with the original integrand at sample points."
        }
        _ => "Compare the result with Simpson’s rule using 1,024 and 4,096 intervals.",
    }
}
pub fn test(e: &Expr, a: &Answer) -> Check {
    if primitive(e) || (matches!(e.0.as_str(), "diff" | "derivative") && e.1.len() == 2) {
        return slopes(e, a);
    }
    if e.0 == "solve" {
        return verify_roots(e, a);
    }
    integral(e, a)
}
fn verify_roots(e: &Expr, a: &Answer) -> Check {
    if let Some(roots) = &a.roots
        && let Some(eq) = e.1.first()
        && eq.0 == "=="
        && eq.1.len() == 2
    {
        let mut checked = 0;
        for &x in roots {
            if let (Some(l), Some(r)) = (
                value(&eq.1[0], e.variable(), x),
                value(&eq.1[1], e.variable(), x),
            ) {
                if !close(l, r) {
                    return Check::Mismatch;
                }
                checked += 1;
            }
        }
        if checked > 0 && checked == roots.len() {
            return Check::Passed;
        }
    }
    Check::None
}
fn integral(e: &Expr, a: &Answer) -> Check {
    if !matches!(e.0.as_str(), "integrate" | "integral" | "nintegrate") {
        return Check::None;
    }
    let Some(result) = a.value else {
        return Check::None;
    };
    let bounds = match e.1.as_slice() {
        [_, v] => v.1.as_slice(),
        [_, rest @ ..] => rest,
        _ => return Check::None,
    };
    let [v, lo, hi] = bounds else {
        return Check::None;
    };
    let (Some(lo), Some(hi)) = (value(lo, "", 0.), value(hi, "", 0.)) else {
        return Check::None;
    };
    let f = |x| value(&e.1[0], &v.0, x);
    if X.iter().all(|x| f(*x).is_none()) && f((lo + hi) * 0.5).is_none() {
        return Check::None;
    }
    let (Some(coarse), Some(fine)) = (simpson(f, lo, hi, 1024), simpson(f, lo, hi, 4096)) else {
        return Check::Unstable;
    };
    if !close(coarse, fine) {
        Check::Unstable
    } else if !close(result, fine) {
        Check::Mismatch
    } else {
        Check::Passed
    }
}
fn slopes(e: &Expr, a: &Answer) -> Check {
    let f = |x| value(&e.1[0], e.variable(), x);
    let sample = |i| a.value.or_else(|| a.samples.get(i).copied().flatten());
    let mut count = 0;
    for (i, x) in X.into_iter().enumerate() {
        let (l, r, y) = if primitive(e) {
            (sample(i * 2), sample(i * 2 + 1), f(x))
        } else {
            (f(x - H), f(x + H), sample(i))
        };
        if let (Some(l), Some(r), Some(y)) = (l, r, y) {
            if ((r - l) / (2. * H) - y).abs() > 1e-6 * (1. + y.abs()) {
                return Check::Mismatch;
            }
            count += 1;
        }
    }
    if count >= 3 {
        Check::Passed
    } else {
        Check::None
    }
}
pub(super) fn simpson(f: impl Fn(f64) -> Option<f64>, lo: f64, hi: f64, n: usize) -> Option<f64> {
    let step = (hi - lo) / n as f64;
    let mut sum = f(lo)? + f(hi)?;
    for i in 1..n {
        let x = lo + i as f64 * step;
        let y = f(x).or_else(|| {
            // Only bridge a hole when both sides approach the same finite value.
            let d = step.abs() * 1e-5;
            let a = f(x - d)?;
            let b = f(x + d)?;
            (close(a, b) && close(a, f(x + d / 2.)?)).then_some(a)
        })?;
        sum += if i % 2 == 0 { 2. * y } else { 4. * y };
    }
    let v = sum * step / 3.;
    v.is_finite().then_some(v)
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Vote {
    Empty,
    Single,
    Agreed,
    Unknown,
    Conflict,
    Split(usize, usize),
    Different,
}
pub fn vote(states: &[super::State]) -> Vote {
    let mut votes = states
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.answer().filter(|a| a.warning.is_empty()).map(|a| (i, a)));
    let Some((i, a)) = votes.next() else {
        return Vote::Empty;
    };
    let Some((j, b)) = votes.next() else {
        return Vote::Single;
    };
    let ab = agree(a, b);
    let Some((k, c)) = votes.next() else {
        return match ab {
            Some(true) => Vote::Agreed,
            Some(false) => Vote::Conflict,
            None => Vote::Unknown,
        };
    };
    // A different symbolic spelling without comparable values is an abstention.
    match (ab, agree(a, c), agree(b, c)) {
        (Some(true), Some(true), Some(true)) => Vote::Agreed,
        (Some(false), Some(false), Some(false)) => Vote::Different,
        (Some(true), Some(false), Some(false)) => Vote::Split(i, j),
        (Some(false), Some(true), Some(false)) => Vote::Split(i, k),
        (Some(false), Some(false), Some(true)) => Vote::Split(j, k),
        (Some(false), _, _) | (_, Some(false), _) | (_, _, Some(false)) => Vote::Conflict,
        _ => Vote::Unknown,
    }
}
