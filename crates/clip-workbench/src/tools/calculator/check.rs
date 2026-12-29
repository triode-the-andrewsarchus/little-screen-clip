//! Bounded real samples for plotting and spot checks. No algebraic rewrites.
use super::{expression::Expr, workers::Answer};
use num_complex::Complex64;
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
            [base_expr, exp_expr] => {
                let a = value_with(base_expr, env, budget)?;
                match e.0.as_str() {
                    "+" => a + value_with(exp_expr, env, budget)?,
                    "-" => a - value_with(exp_expr, env, budget)?,
                    "*" => a * value_with(exp_expr, env, budget)?,
                    "/" => a / value_with(exp_expr, env, budget)?,
                    "^" => {
                        if a < 0.0
                            && let Some((p, q)) = rational_exp(exp_expr, env, budget)
                        {
                            if q % 2 == 1 {
                                let mag = (-a).powf(p as f64 / q as f64);
                                if p.abs() % 2 == 1 { -mag } else { mag }
                            } else {
                                return None;
                            }
                        } else {
                            let b = value_with(exp_expr, env, budget)?;
                            a.powf(b)
                        }
                    }
                    "log" => a.log(value_with(exp_expr, env, budget)?),
                    _ => return None,
                }
            }
            _ => return None,
        },
    };
    v.is_finite().then_some(v)
}

fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.max(1)
}

fn rational_exp(
    expr: &Expr,
    env: &dyn Fn(&str) -> Option<f64>,
    budget: &mut usize,
) -> Option<(i64, i64)> {
    match (expr.0.as_str(), expr.1.as_slice()) {
        ("neg", [inner]) => {
            let (p, q) = rational_exp(inner, env, budget)?;
            Some((-p, q))
        }
        ("/", [num, den]) => {
            let p_raw = as_small_int(value_with(num, env, budget)?, -1_000_000, 1_000_000)?;
            let q_raw = as_small_int(value_with(den, env, budget)?, -1_000_000, 1_000_000)?;
            if q_raw == 0 {
                return None;
            }
            let (p, q) = if q_raw < 0 {
                (-p_raw, -q_raw)
            } else {
                (p_raw, q_raw)
            };
            let g = gcd_u64(p.unsigned_abs(), q.unsigned_abs()) as i64;
            Some((p / g, q / g))
        }
        _ => None,
    }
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
    if let (Some(za), Some(zb)) = (
        parse_complex_approx(&a.plain),
        parse_complex_approx(&b.plain),
    ) {
        return Some(close(za.re, zb.re) && close(za.im, zb.im));
    }
    if let Some(res) = structured_collection_agree(&a.plain, &b.plain, 0) {
        return Some(res);
    }
    compare(
        a.samples
            .iter()
            .zip(&b.samples)
            .filter_map(|(&x, &y)| x.zip(y)),
    )
}

fn normalize_complex_text(text: &str) -> String {
    let base = text.trim().replace('−', "-").replace("*^", "e");
    let bytes = base.as_bytes();
    let mut out = String::with_capacity(base.len() + 4);
    for (idx, ch) in base.char_indices() {
        let next = bytes.get(idx + 1).copied();
        if matches!(ch, 'i' | 'I')
            && idx > 0
            && matches!(bytes[idx - 1], b'0'..=b'9' | b'.')
            && !next.is_some_and(|b| b.is_ascii_alphanumeric())
        {
            out.push('*');
        }
        out.push(ch);
    }
    out
}

fn parse_complex_approx(text: &str) -> Option<Complex64> {
    let normalized = normalize_complex_text(text);
    let expr = super::expression::parse(&normalized).ok()?;
    eval_complex(&expr, 0)
}

fn eval_complex(e: &Expr, depth: usize) -> Option<Complex64> {
    if depth > 64 {
        return None;
    }
    let mut val = match e.1.as_slice() {
        [] => match e.0.as_str() {
            "i" | "I" => Complex64::i(),
            "pi" => Complex64::new(std::f64::consts::PI, 0.0),
            "e" => Complex64::new(std::f64::consts::E, 0.0),
            s => Complex64::new(s.parse::<f64>().ok()?, 0.0),
        },
        [a] => {
            let x = eval_complex(a, depth + 1)?;
            match e.0.as_str() {
                "neg" => -x,
                "sqrt" => x.sqrt(),
                "abs" => Complex64::new(x.norm(), 0.0),
                "sin" => x.sin(),
                "cos" => x.cos(),
                "tan" => x.tan(),
                "asin" | "arcsin" => x.asin(),
                "acos" | "arccos" => x.acos(),
                "atan" | "arctan" => x.atan(),
                "sinh" => x.sinh(),
                "cosh" => x.cosh(),
                "tanh" => x.tanh(),
                "exp" => x.exp(),
                "ln" | "log" => x.ln(),
                _ => return None,
            }
        }
        [a, b] => {
            let (x, y) = (eval_complex(a, depth + 1)?, eval_complex(b, depth + 1)?);
            match e.0.as_str() {
                "+" => x + y,
                "-" => x - y,
                "*" => x * y,
                "/" => x / y,
                "^" => x.powc(y),
                "log" => x.ln() / y.ln(),
                _ => return None,
            }
        }
        _ => return None,
    };
    if val.re == 0.0 {
        val.re = 0.0;
    }
    if val.im == 0.0 {
        val.im = 0.0;
    }
    val.is_finite().then_some(val)
}

fn split_top_level_commas(inner: &str) -> Option<Vec<&str>> {
    let trimmed = inner.trim();
    if trimmed.is_empty() {
        return Some(Vec::new());
    }
    let mut items = Vec::new();
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut brace = 0usize;
    let mut start = 0usize;
    for (i, ch) in trimmed.char_indices() {
        match ch {
            '(' => paren += 1,
            ')' => paren = paren.checked_sub(1)?,
            '[' => bracket += 1,
            ']' => bracket = bracket.checked_sub(1)?,
            '{' => brace += 1,
            '}' => brace = brace.checked_sub(1)?,
            ',' if paren == 0 && bracket == 0 && brace == 0 => {
                let item = trimmed[start..i].trim();
                if item.is_empty() {
                    return None;
                }
                items.push(item);
                start = i + 1;
            }
            _ => {}
        }
    }
    if paren != 0 || bracket != 0 || brace != 0 {
        return None;
    }
    let last = trimmed[start..].trim();
    if last.is_empty() {
        return None;
    }
    items.push(last);
    Some(items)
}

fn strip_matched_delims(text: &str, open: char, close: char) -> Option<&str> {
    let inner = text.trim().strip_prefix(open)?.strip_suffix(close)?;
    Some(inner)
}

fn parse_matrix_entries(text: &str) -> Option<Vec<Vec<&str>>> {
    let inner =
        strip_matched_delims(text, '[', ']').or_else(|| strip_matched_delims(text, '{', '}'))?;
    let rows = split_top_level_commas(inner)?;
    if rows.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let row_inner =
            strip_matched_delims(row, '[', ']').or_else(|| strip_matched_delims(row, '{', '}'))?;
        out.push(split_top_level_commas(row_inner)?);
    }
    Some(out)
}

fn parse_set_or_list_entries(text: &str) -> Option<(bool, Vec<&str>)> {
    let trimmed = text.trim();
    for (prefix, open, close, explicit_set) in [
        ("FiniteSet", '(', ')', true),
        ("Set", '[', ']', true),
        ("set", '[', ']', true),
        ("list", '[', ']', false),
        ("", '{', '}', false),
        ("", '[', ']', false),
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix)
            && let Some(inner) = strip_matched_delims(rest, open, close)
        {
            let items = split_top_level_commas(inner)?;
            return (items.len() <= 64).then_some((explicit_set, items));
        }
    }
    None
}

fn elem_agree(a: &str, b: &str, depth: usize) -> Option<bool> {
    if depth > 8 {
        return None;
    }
    if let (Some(za), Some(zb)) = (parse_complex_approx(a), parse_complex_approx(b)) {
        return Some(close(za.re, zb.re) && close(za.im, zb.im));
    }
    if let Some(res) = structured_collection_agree(a, b, depth + 1) {
        return Some(res);
    }
    let norm_a: String = a.chars().filter(|c| !c.is_whitespace()).collect();
    let norm_b: String = b.chars().filter(|c| !c.is_whitespace()).collect();
    (norm_a == norm_b).then_some(true)
}

fn structured_collection_agree(a: &str, b: &str, depth: usize) -> Option<bool> {
    if depth > 8 {
        return None;
    }
    if let (Some(ma), Some(mb)) = (parse_matrix_entries(a), parse_matrix_entries(b)) {
        if ma.len() != mb.len() {
            return Some(false);
        }
        let mut undecided = false;
        for (ra, rb) in ma.iter().zip(&mb) {
            if ra.len() != rb.len() {
                return Some(false);
            }
            for (ca, cb) in ra.iter().zip(rb) {
                match elem_agree(ca, cb, depth + 1) {
                    Some(true) => {}
                    Some(false) => return Some(false),
                    None => undecided = true,
                }
            }
        }
        return (!undecided).then_some(true);
    }
    let (set_a, items_a) = parse_set_or_list_entries(a)?;
    let (set_b, items_b) = parse_set_or_list_entries(b)?;
    if items_a.len() != items_b.len() {
        return Some(false);
    }
    if set_a || set_b {
        let mut used = vec![false; items_b.len()];
        for ea in &items_a {
            let mut matched = false;
            let mut has_unknown = false;
            for (j, eb) in items_b.iter().enumerate() {
                if used[j] {
                    continue;
                }
                match elem_agree(ea, eb, depth + 1) {
                    Some(true) => {
                        used[j] = true;
                        matched = true;
                        break;
                    }
                    None => has_unknown = true,
                    Some(false) => {}
                }
            }
            if !matched {
                return (!has_unknown).then_some(false);
            }
        }
        return Some(true);
    }
    let mut undecided = false;
    for (ea, eb) in items_a.iter().zip(&items_b) {
        match elem_agree(ea, eb, depth + 1) {
            Some(true) => {}
            Some(false) => return Some(false),
            None => undecided = true,
        }
    }
    (!undecided).then_some(true)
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
        if primitive(e) {
            let (Some(l), Some(r), Some(y)) = (sample(i * 2), sample(i * 2 + 1), f(x)) else {
                continue;
            };
            let est = (r - l) / (2. * H);
            let tol = 1e-5 * (1. + y.abs()) + 1e-10 * (l.abs() + r.abs()) / H;
            if (est - y).abs() > tol {
                return Check::Mismatch;
            }
            count += 1;
        } else {
            let (Some(l1), Some(r1), Some(y)) = (f(x - H), f(x + H), sample(i)) else {
                continue;
            };
            let (Some(l2), Some(r2)) = (f(x - 0.5 * H), f(x + 0.5 * H)) else {
                continue;
            };
            let d1 = (r1 - l1) / (2. * H);
            let d2 = (r2 - l2) / H;
            let d_rich = (4. * d2 - d1) / 3.;
            let err = (d2 - d1).abs();
            if err > 1e-2 * (1. + d_rich.abs() + y.abs()) {
                continue;
            }
            let tol = 1e-5 * (1. + y.abs() + d_rich.abs())
                + 10. * err
                + 1e-10 * (l1.abs() + r1.abs()) / H;
            if (d_rich - y).abs() > tol {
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
fn endpoint_value(f: &impl Fn(f64) -> Option<f64>, x: f64, inward_delta: f64) -> Option<f64> {
    f(x).or_else(|| {
        let a = f(x + inward_delta)?;
        let b = f(x + 2.0 * inward_delta)?;
        let c = f(x + 0.5 * inward_delta)?;
        (close(a, b) && close(a, c)).then_some(c)
    })
}
pub(super) fn simpson(f: impl Fn(f64) -> Option<f64>, lo: f64, hi: f64, n: usize) -> Option<f64> {
    let step = (hi - lo) / n as f64;
    let mut sum = endpoint_value(&f, lo, step * 1e-5)? + endpoint_value(&f, hi, -step * 1e-5)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn ans(plain: &str) -> Answer {
        let mut a = Answer::default();
        a.plain = plain.into();
        a
    }

    #[test]
    fn agree_supports_complex_matrix_set_and_vector_equivalence() {
        assert_eq!(agree(&ans("1 + 2*i"), &ans("1+2*I")), Some(true));
        assert_eq!(agree(&ans("sqrt(-1)"), &ans("0 + 1i")), Some(true));
        assert_eq!(agree(&ans("1 + 2*i"), &ans("1 + 3*i")), Some(false));

        assert_eq!(
            agree(&ans("[[1, 2], [3, 4]]"), &ans("{{1, 2}, {3, 4}}")),
            Some(true)
        );
        assert_eq!(
            agree(&ans("[[1, 2], [3, 4]]"), &ans("{{1, 2}, {4, 3}}")),
            Some(false)
        );

        assert_eq!(agree(&ans("set[1, 2, 3]"), &ans("{3, 1, 2}")), Some(true));
        assert_eq!(
            agree(&ans("FiniteSet(1, 2)"), &ans("Set[2, 1]")),
            Some(true)
        );
        assert_eq!(agree(&ans("set[1, 2]"), &ans("{1, 3}")), Some(false));

        assert_eq!(agree(&ans("[1, 2]"), &ans("list[1, 2]")), Some(true));
        assert_eq!(agree(&ans("[1, 2]"), &ans("{2, 1}")), Some(false));
    }

    #[test]
    fn simpson_endpoint_holes_negative_odd_roots_and_high_freq_slopes() {
        let sinc = |x: f64| (x != 0.0).then(|| x.sin() / x);
        let val = simpson(sinc, 0.0, 1.0, 1024).unwrap();
        assert!((val - 0.946083070367183).abs() < 1e-10, "got {val}");
        let pole = |x: f64| (x != 0.0).then(|| 1.0 / x);
        assert!(simpson(pole, 0.0, 1.0, 1024).is_none());

        let expr_cbrt = super::super::expression::parse("(-8)^(1/3)").unwrap();
        assert!((value(&expr_cbrt, "", 0.0).unwrap() + 2.0).abs() < 1e-12);
        let expr_2_3 = super::super::expression::parse("(-8)^(2/3)").unwrap();
        assert!((value(&expr_2_3, "", 0.0).unwrap() - 4.0).abs() < 1e-12);
        let expr_neg = super::super::expression::parse("(-8)^(-1/3)").unwrap();
        assert!((value(&expr_neg, "", 0.0).unwrap() + 0.5).abs() < 1e-12);
        let expr_sqrt = super::super::expression::parse("(-8)^(1/2)").unwrap();
        assert_eq!(value(&expr_sqrt, "", 0.0), None);

        let diff_expr = super::super::expression::parse("diff(sin(100*x), x)").unwrap();
        let mut good = Answer::default();
        good.samples = X.iter().map(|&x| Some(100.0 * (100.0 * x).cos())).collect();
        assert_eq!(test(&diff_expr, &good), Check::Passed);

        let mut bad = Answer::default();
        bad.samples = X.iter().map(|&x| Some(99.0 * (100.0 * x).cos())).collect();
        assert_eq!(test(&diff_expr, &bad), Check::Mismatch);
    }
}
