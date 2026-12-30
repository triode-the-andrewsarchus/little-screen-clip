//! Bounded real samples for plotting and spot checks. No algebraic rewrites.
use super::{expression::Expr, workers::Answer};
use num_complex::Complex64;
const X: [f64; 6] = [-1.37, -0.43, 0.23, 0.71, 1.31, 2.1];
const H: f64 = 1e-5;
const VALUE_BUDGET: usize = 4096;
// Beyond this point an f64 may have already discarded the low bits needed
// for an integer preview. Defer these operations to the exact workers.
const MAX_SAFE_INTEGER: i64 = (1 << 53) - 1;

pub fn value(e: &Expr, var: &str, x: f64) -> Option<f64> {
    value_in(e, &|s| (s == var).then_some(x))
}

pub(super) fn value_in(e: &Expr, env: &dyn Fn(&str) -> Option<f64>) -> Option<f64> {
    let mut budget = VALUE_BUDGET;
    value_with(e, env, &mut budget)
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
        "subst" if e.1.len() == 3 && e.1[1].1.is_empty() => {
            let sub_val = value_with(&e.1[2], env, budget)?;
            let var_name = e.1[1].0.as_str();
            return value_with(
                &e.1[0],
                &|s| if s == var_name { Some(sub_val) } else { env(s) },
                budget,
            );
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
                "e" => env("e").unwrap_or(std::f64::consts::E),
                s => env(s).or_else(|| s.parse().ok())?,
            },
            [a] => unary(&e.0, value_with(a, env, budget)?)?,
            [left, right] => binary(
                &e.0,
                value_with(left, env, budget)?,
                value_with(right, env, budget)?,
            )?,
            _ => return None,
        },
    };
    v.is_finite().then_some(v)
}

fn binary(op: &str, a: f64, b: f64) -> Option<f64> {
    Some(match op {
        "+" => a + b,
        "-" => a - b,
        "*" => a * b,
        "/" => a / b,
        "^" => a.powf(b),
        "log" => a.log(b),
        "bitand" => {
            (as_small_int(a, -MAX_SAFE_INTEGER, MAX_SAFE_INTEGER)?
                & as_small_int(b, -MAX_SAFE_INTEGER, MAX_SAFE_INTEGER)?) as f64
        }
        "bitor" => {
            (as_small_int(a, -MAX_SAFE_INTEGER, MAX_SAFE_INTEGER)?
                | as_small_int(b, -MAX_SAFE_INTEGER, MAX_SAFE_INTEGER)?) as f64
        }
        "bitxor" => {
            (as_small_int(a, -MAX_SAFE_INTEGER, MAX_SAFE_INTEGER)?
                ^ as_small_int(b, -MAX_SAFE_INTEGER, MAX_SAFE_INTEGER)?) as f64
        }
        "shl" => {
            let v = as_small_int(a, -MAX_SAFE_INTEGER, MAX_SAFE_INTEGER)?;
            let n = as_small_int(b, 0, 52)?;
            (i128::from(v) << n) as f64
        }
        "shr" => {
            let v = as_small_int(a, -MAX_SAFE_INTEGER, MAX_SAFE_INTEGER)?;
            let n = as_small_int(b, 0, 62)?;
            (v >> n) as f64
        }
        "nthroot" if b == 0. || b.fract() != 0. => return None,
        "nthroot" if a < 0. && b.abs() % 2. == 1. => -(-a).powf(b.recip()),
        "nthroot" => a.powf(b.recip()),
        _ => return None,
    })
}

fn as_small_int(v: f64, min: i64, max: i64) -> Option<i64> {
    if !v.is_finite() || v.fract() != 0. {
        return None;
    }
    let n = v as i64;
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
        "bitnot" => (!as_small_int(x, -MAX_SAFE_INTEGER, MAX_SAFE_INTEGER)?) as f64,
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
/// Coefficient digits and the exponent of the last printed place. Preserve
/// trailing zeroes so callers can distinguish precision from magnitude.
pub(super) fn decimal_parts(s: &str) -> Option<(String, i32)> {
    let (mantissa, exponent) = match s.split_once(['e', 'E']) {
        Some((m, e)) => (m, e.parse::<i32>().ok()?),
        None => (s, 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let places = i32::try_from(fraction.len()).ok()?;
    Some((format!("{whole}{fraction}"), exponent.checked_sub(places)?))
}

/// Determine whether the coefficient is nonzero without converting its scale.
pub(super) fn nonzero_scalar(text: &str) -> bool {
    let (num, den) = text.trim().split_once('/').unwrap_or((text, "1"));
    let num = num.trim();
    let mantissa = num.split(['e', 'E']).next().unwrap_or_default();
    num.parse::<f64>().is_ok()
        && den.trim().parse::<f64>().is_ok()
        && mantissa.bytes().any(|b| matches!(b, b'1'..=b'9'))
}

fn high_precision_decimal_agree(a: &str, b: &str) -> Option<bool> {
    use num_bigint::BigInt;

    if !a.contains(['.', 'e', 'E']) && !b.contains(['.', 'e', 'E']) {
        return None;
    }
    // Bound both parsing and decimal alignment independently of worker output.
    const MAX_DIGITS: u32 = 1024;
    fn decimal(s: &str) -> Option<(BigInt, i32, usize)> {
        let s = s.trim();
        if s.len() > MAX_DIGITS as usize {
            return None;
        }
        let (digits, power) = decimal_parts(s)?;
        let significant = digits.trim_start_matches(['-', '+', '0']).len();
        Some((digits.parse().ok()?, power, significant))
    }
    let (mut a, mut b) = (decimal(a)?, decimal(b)?);
    if a.2 == 0 || b.2 == 0 {
        return Some(a.2 == b.2);
    }
    if a.1 < b.1 {
        std::mem::swap(&mut a, &mut b);
    }
    let shift = a.1.abs_diff(b.1);
    if shift > MAX_DIGITS {
        return Some(false);
    }
    // Allow rounding in the last shared place, including a carry through
    // several 9s. A string prefix or f64 conversion loses that distinction.
    let scale = BigInt::from(10).pow(shift);
    let left = a.0 * &scale;
    let difference = &left - &b.0;
    if a.2.min(b.2) < 16 {
        // Preserve the normal relative tolerance even outside f64 range.
        // An absolute epsilon would consider all tiny answers equal.
        let larger = left.magnitude().max(b.0.magnitude());
        return Some(&(difference.magnitude() * 100_000_000u32) <= larger);
    }
    Some(difference.magnitude() <= scale.magnitude())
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
    if let Some(hp) = high_precision_decimal_agree(&a.plain, &b.plain) {
        return Some(hp);
    }
    let parse_bool = |s: &str| match s.trim() {
        "True" | "true" => Some(true),
        "False" | "false" => Some(false),
        _ => None,
    };
    if let (Some(ba), Some(bb)) = (parse_bool(&a.plain), parse_bool(&b.plain)) {
        return Some(ba == bb);
    }
    // Different wide integers can round to exactly the same float, even
    // after the output formatter has changed the radix.
    if let (Ok(x), Ok(y)) = (
        crate::tools::calc_extra::parse_integer(&a.plain, 10),
        crate::tools::calc_extra::parse_integer(&b.plain, 10),
    ) {
        return Some(x == y);
    }
    if let (Some(x), Some(y)) = (a.value, b.value) {
        return Some(close(x, y));
    }
    if let (Some(za), Some(zb)) = (
        parse_complex_approx(&a.plain),
        parse_complex_approx(&b.plain),
    ) {
        return Some(close(za.re, zb.re) && close(za.im, zb.im));
    }
    if let Some(res) = structured_collection_agree(collection_text(a), collection_text(b), 0) {
        return Some(res);
    }
    if a.check == Check::Passed && b.check == Check::Passed {
        let ca = count_ode_constants(&a.plain);
        let cb = count_ode_constants(&b.plain);
        if ca > 0 && ca == cb {
            return Some(true);
        }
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

pub(super) fn parse_complex_approx(text: &str) -> Option<Complex64> {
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
            "pi" | "Pi" => Complex64::new(std::f64::consts::PI, 0.0),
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

// Sage displays matrices as whitespace-aligned rows. Its decimal rendering
// provides unambiguous row and column boundaries, even for a single row.
fn collection_text(answer: &Answer) -> &str {
    if answer.plain.starts_with('[')
        && !answer.plain.starts_with("[[")
        && let Some(rows) = answer.approximation.as_deref()
        && rows.starts_with("[[")
        && rows.len() <= 16384
    {
        return rows;
    }
    &answer.plain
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
        "dsolve" => {
            "Substitute the candidate solution and numerical derivatives back into the ODE and any initial conditions."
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
    if e.0 == "dsolve" {
        return verify_dsolve(e, a);
    }
    if primitive(e) || (matches!(e.0.as_str(), "diff" | "derivative") && e.1.len() == 2) {
        return slopes(e, a);
    }
    if e.0 == "solve" {
        return verify_roots(e, a);
    }
    integral(e, a)
}
fn normalize_ode_constants(text: &str) -> String {
    // Replace Sage/Giac/Wolfram integration constants with deterministic nonzero test values.
    let mut s = text.trim().to_owned();
    if let Some((_, rhs)) = s.split_once('=') {
        s = rhs.trim().to_owned();
    }
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + 16);
    let mut i = 0usize;
    let test_vals = ["(1.3)", "(-0.7)", "(0.41)", "(2.1)"];
    let mut seen: Vec<String> = Vec::new();
    while i < bytes.len() {
        let prev_ok = i == 0 || (!bytes[i - 1].is_ascii_alphanumeric() && bytes[i - 1] != b'_');
        if prev_ok && (bytes[i] == b'_' || bytes[i] == b'c' || bytes[i] == b'C') {
            let start = i;
            let mut end = i;
            if bytes[i..].starts_with(b"_K")
                || bytes[i..].starts_with(b"_C")
                || bytes[i..].starts_with(b"c_")
            {
                end += 2;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
                if end > start + 2 || bytes[start..end] == *b"_C" {
                    let name = &s[start..end];
                    let idx = seen
                        .iter()
                        .position(|existing| existing == name)
                        .unwrap_or_else(|| {
                            seen.push(name.to_owned());
                            seen.len() - 1
                        });
                    out.push_str(test_vals[idx % test_vals.len()]);
                    i = end;
                    continue;
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn eval_ode_residual(
    e: &Expr,
    func: &str,
    ivar: &str,
    y_fn: &dyn Fn(f64, usize) -> Option<f64>,
    t: f64,
    budget: &mut usize,
) -> Option<f64> {
    if *budget == 0 {
        return None;
    }
    *budget -= 1;
    if e.1.is_empty() {
        if e.0 == func {
            return y_fn(t, 0);
        }
        return match e.0.as_str() {
            "pi" => Some(std::f64::consts::PI),
            "e" => Some(std::f64::consts::E),
            s if s == ivar => Some(t),
            s => s.parse().ok(),
        };
    }
    match (e.0.as_str(), e.1.as_slice()) {
        (name, [arg]) if name == func => {
            let tv = eval_ode_residual(arg, func, ivar, y_fn, t, budget)?;
            y_fn(tv, 0)
        }
        ("diff" | "derivative", [target, _])
            if target.0 == func
                && (target.1.is_empty()
                    || (target.1.len() == 1
                        && target.1[0].0 == ivar
                        && target.1[0].1.is_empty())) =>
        {
            y_fn(t, 1)
        }
        ("diff" | "derivative", [target, _, order])
            if target.0 == func
                && (target.1.is_empty()
                    || (target.1.len() == 1
                        && target.1[0].0 == ivar
                        && target.1[0].1.is_empty())) =>
        {
            let k = value(order, "", 0.0)? as usize;
            y_fn(t, k)
        }
        ("prime", [target, order])
            if target.0 == func
                && (target.1.is_empty()
                    || (target.1.len() == 1
                        && target.1[0].0 == ivar
                        && target.1[0].1.is_empty())) =>
        {
            let k = value(order, "", 0.0)? as usize;
            y_fn(t, k)
        }
        (_, [a]) => unary(&e.0, eval_ode_residual(a, func, ivar, y_fn, t, budget)?),
        (_, [l, r]) => binary(
            &e.0,
            eval_ode_residual(l, func, ivar, y_fn, t, budget)?,
            eval_ode_residual(r, func, ivar, y_fn, t, budget)?,
        ),
        _ => None,
    }
}

fn count_ode_constants(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut seen: Vec<&str> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let prev_ok = i == 0 || (!bytes[i - 1].is_ascii_alphanumeric() && bytes[i - 1] != b'_');
        if prev_ok
            && (bytes[i..].starts_with(b"_K")
                || bytes[i..].starts_with(b"_C")
                || bytes[i..].starts_with(b"c_"))
        {
            let start = i;
            let mut end = i + 2;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end > start + 2 || &bytes[start..end] == b"_C" {
                let name = &text[start..end];
                if !seen.contains(&name) {
                    seen.push(name);
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
    seen.len()
}

fn verify_dsolve(e: &Expr, a: &Answer) -> Check {
    if !a.warning.is_empty() || a.plain.trim().is_empty() {
        return Check::None;
    }
    let [ode, func_expr, ivar_expr, rest @ ..] = e.1.as_slice() else {
        return Check::None;
    };
    if ode.0 != "==" || ode.1.len() != 2 {
        return Check::None;
    }
    let func = func_expr.0.as_str();
    let ivar = ivar_expr.0.as_str();
    let cleaned = normalize_ode_constants(&a.plain);
    let Ok(sol_expr) = super::expression::parse(&cleaned) else {
        return Check::None;
    };
    let y_val = |t: f64| value(&sol_expr, ivar, t);
    let y_deriv = |t: f64, order: usize| -> Option<f64> {
        let h = 1e-3;
        match order {
            0 => y_val(t),
            1 => {
                let l = y_val(t - h)?;
                let r = y_val(t + h)?;
                Some((r - l) / (2.0 * h))
            }
            2 => {
                let l = y_val(t - h)?;
                let c = y_val(t)?;
                let r = y_val(t + h)?;
                Some((r - 2.0 * c + l) / (h * h))
            }
            _ => None,
        }
    };
    let mut checked = 0usize;
    for t in [-0.7, -0.15, 0.25, 0.6] {
        let mut b1 = VALUE_BUDGET;
        let mut b2 = VALUE_BUDGET;
        let (Some(lhs), Some(rhs)) = (
            eval_ode_residual(&ode.1[0], func, ivar, &y_deriv, t, &mut b1),
            eval_ode_residual(&ode.1[1], func, ivar, &y_deriv, t, &mut b2),
        ) else {
            continue;
        };
        let scale = 1.0 + lhs.abs().max(rhs.abs());
        if (lhs - rhs).abs() > 1e-4 * scale {
            return Check::Mismatch;
        }
        checked += 1;
    }
    if checked < 3 {
        return Check::None;
    }
    if let [ic_list] = rest
        && ic_list.0 == "list"
    {
        for ic in &ic_list.1 {
            if ic.0 != "==" || ic.1.len() != 2 {
                return Check::None;
            }
            let expected = match value(&ic.1[1], "", 0.0) {
                Some(v) => v,
                None => return Check::None,
            };
            let (order, pt_expr) = match (&ic.1[0].0, ic.1[0].1.as_slice()) {
                (name, [pt]) if name == func => (0usize, pt),
                (op, [inner, ord]) if op == "prime" && inner.0 == func && inner.1.len() == 1 => {
                    let Some(k) = value(ord, "", 0.0) else {
                        return Check::None;
                    };
                    (k as usize, &inner.1[0])
                }
                _ => return Check::None,
            };
            let Some(t0) = value(pt_expr, "", 0.0) else {
                return Check::None;
            };
            let Some(actual) = y_deriv(t0, order) else {
                return Check::None;
            };
            let scale = 1.0 + expected.abs().max(actual.abs());
            if (actual - expected).abs() > 1e-4 * scale {
                return Check::Mismatch;
            }
        }
    }
    Check::Passed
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
    fn exact_integer_outputs_outvote_their_lossy_float_approximations() {
        let mut a = ans("0x80000000000000000000000000000002");
        let mut b = ans("0x80000000000000000000000000000000");
        a.value = Some(2_f64.powi(127));
        b.value = a.value;
        assert_eq!(agree(&a, &b), Some(false));
        assert_eq!(agree(&ans("0x100"), &ans("256")), Some(true));
        assert_eq!(binary("bitand", 2_f64.powi(54), 255.), None);
    }

    #[test]
    fn decimal_agreement_compares_values_at_shared_precision() {
        let e = "2.718281828459045235360287471352662497757247093699959574966967";
        let rounded = "2.7182818284590452353602874713526624977572470937000";
        assert_eq!(agree(&ans(e), &ans(rounded)), Some(true));
        for (a, b, expected) in [
            ("1e-400", "0", false),
            ("1.23457e-400", "0.0", false),
            ("1e-40", "2e-40", false),
            ("1e-40", "0.1000e-39", true),
            ("3.1415927e400", "0.31415927e401", true),
            ("-3.00000000000000001e-40", "-0.30000000000000000e-39", true),
            ("9.999999999999999999", "10.0000000000000000", true),
            ("3.00000000000000001e-40", "3.00000000000000001e-41", false),
            ("2.12345678901234567890", "2.12345678901234567893", false),
            ("1.0000000000000000e2147483647", "1.0000000000000000", false),
            ("1.0000000000000000", "-1.0000000000000000", false),
        ] {
            assert_eq!(
                high_precision_decimal_agree(a, b),
                Some(expected),
                "{a} vs {b}"
            );
            assert_eq!(
                high_precision_decimal_agree(b, a),
                Some(expected),
                "{b} vs {a}"
            );
        }
        assert_eq!(
            high_precision_decimal_agree("10000000000000000", "10000000000000001"),
            None
        );
    }

    #[test]
    fn agree_supports_complex_matrix_set_and_vector_equivalence() {
        assert_eq!(agree(&ans("(2*I)*Pi"), &ans("2*I*pi")), Some(true));
        assert_eq!(agree(&ans("1 + 2*i"), &ans("1+2*I")), Some(true));
        assert_eq!(agree(&ans("sqrt(-1)"), &ans("0 + 1i")), Some(true));
        assert_eq!(agree(&ans("(2*I)*Pi"), &ans("2*I*pi")), Some(true));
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

        let root = super::super::expression::parse("nthroot(-8,3)").unwrap();
        assert!((value(&root, "", 0.0).unwrap() + 2.0).abs() < 1e-12);
        // Principal fractional powers are complex here, outside the real preview.
        for input in ["(-8)^(1/3)", "(-8)^(2/3)", "(-8)^(-1/3)", "(-8)^(1/2)"] {
            let power = super::super::expression::parse(input).unwrap();
            assert_eq!(value(&power, "", 0.0), None);
        }

        let diff_expr = super::super::expression::parse("diff(sin(100*x), x)").unwrap();
        let mut good = Answer::default();
        good.samples = X.iter().map(|&x| Some(100.0 * (100.0 * x).cos())).collect();
        assert_eq!(test(&diff_expr, &good), Check::Passed);

        let mut bad = Answer::default();
        bad.samples = X.iter().map(|&x| Some(99.0 * (100.0 * x).cos())).collect();
        assert_eq!(test(&diff_expr, &bad), Check::Mismatch);
    }

    #[test]
    fn dsolve_residual_verification_accepts_valid_and_rejects_wrong_solutions() {
        let ans = |plain: &str| {
            let mut a = Answer::default();
            a.plain = plain.into();
            a
        };
        let scope = super::super::expression::Scope::default();
        let ode = scope
            .compile("dsolve(y'' - 4y' - 12y = 3*exp(5t))")
            .unwrap()
            .expr;
        let good = ans("_K1*e^(6*t) + _K2*e^(-2*t) - 3/7*e^(5*t)");
        assert_eq!(test(&ode, &good), Check::Passed);

        let good_giac = ans("c_0*exp(6*t)+c_1*exp(-2*t)-3*exp(5*t)/7");
        assert_eq!(test(&ode, &good_giac), Check::Passed);

        let mut g1 = good;
        g1.check = Check::Passed;
        let mut g2 = good_giac;
        g2.check = Check::Passed;
        assert_eq!(agree(&g1, &g2), Some(true));

        let bad = ans("_K1*e^(6*t) + _K2*e^(-2*t) + 3/7*e^(5*t)");
        assert_eq!(test(&ode, &bad), Check::Mismatch);

        let ivp = scope
            .compile("dsolve(y'' - 4y' - 12y = 3*exp(5t), y(0) = 1, y'(0) = 0)")
            .unwrap()
            .expr;
        let good_ivp = ans("5/8*e^(6*t) - 3/7*e^(5*t) + 45/56*e^(-2*t)");
        assert_eq!(test(&ivp, &good_ivp), Check::Passed);

        let bad_ic = ans("e^(6*t) - 3/7*e^(5*t)");
        assert_eq!(test(&ivp, &bad_ic), Check::Mismatch);
    }
}
