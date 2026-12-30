//! Global `where` / `/.` local substitutions and domain constraints, plus global
//! `to` / `->` output representation modifiers.

use super::{
    check,
    expression::Expr,
    units::{UnitOutput, format_rat, format_rat_latex},
    workers::Answer,
};
use num_bigint::{BigInt, Sign};
use num_complex::Complex64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutputModifier {
    UnitOptimal,
    UnitBase,
    UnitMixed,
    UnitAutoPrefix(String),
    UnitBinaryPrefix,
    UnitDecimalPrefix,
    Decimal,
    Fraction,
    Factors,
    Polar,
    Rect,
    Dms,
    Base(u32),
    Roman,
}

impl OutputModifier {
    pub fn label(&self) -> String {
        match self {
            Self::UnitOptimal => "optimal".into(),
            Self::UnitBase => "base".into(),
            Self::UnitMixed => "mixed".into(),
            Self::UnitAutoPrefix(u) => format!("?{u}"),
            Self::UnitBinaryPrefix => "b (binary prefixes)".into(),
            Self::UnitDecimalPrefix => "d (decimal prefixes)".into(),
            Self::Decimal => "decimal".into(),
            Self::Fraction => "frac".into(),
            Self::Factors => "factors".into(),
            Self::Polar => "polar".into(),
            Self::Rect => "rect".into(),
            Self::Dms => "dms".into(),
            Self::Base(16) => "hex".into(),
            Self::Base(2) => "bin".into(),
            Self::Base(8) => "oct".into(),
            Self::Base(r) => format!("base {r}"),
            Self::Roman => "roman".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConstraintOp {
    Lt,
    Le,
    Gt,
    Ge,
    Ne,
}

impl ConstraintOp {
    pub fn satisfies(self, lhs: f64, rhs: f64) -> bool {
        let eps = 1e-10 * lhs.abs().max(rhs.abs());
        match self {
            Self::Lt => lhs < rhs - eps,
            Self::Le => lhs <= rhs + eps,
            Self::Gt => lhs > rhs + eps,
            Self::Ge => lhs >= rhs - eps,
            Self::Ne => (lhs - rhs).abs() > eps,
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
            Self::Ne => "!=",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DomainConstraint {
    pub var: String,
    pub op: ConstraintOp,
    pub rhs: f64,
}

impl DomainConstraint {
    pub fn format_display(&self) -> String {
        format!("{} {} {}", self.var, self.op.symbol(), self.rhs)
    }
}

/// Separate display preferences first, then local bindings, so both
/// parsers see the same parts of a prompt such as `x^2=4 where x>0 to decimal`.
pub(super) fn split_clauses(source: &str) -> (&str, Option<&str>, Option<&str>) {
    let (math, target) = split_global_to(source).map_or((source, None), |(l, r)| (l, Some(r)));
    let (math, locals) = split_global_where(math).map_or((math, None), |(l, r)| (l, Some(r)));
    (math, locals, target)
}

#[derive(Clone, Debug, Default)]
pub struct PostProcess {
    pub modifier: Option<OutputModifier>,
    pub constraints: Vec<DomainConstraint>,
}

pub fn parse_output_modifier(rhs: &str) -> Option<OutputModifier> {
    let trimmed = rhs.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Preserve case for single-letter unit modifiers so `to B` (bytes) stays distinct from `to b` (binary prefixes),
    // and `to d` (decimal prefixes) stays distinct from `to D` / day units if any.
    if trimmed == "b" {
        return Some(OutputModifier::UnitBinaryPrefix);
    }
    if trimmed == "d" {
        return Some(OutputModifier::UnitDecimalPrefix);
    }
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "optimal" | "auto" => Some(OutputModifier::UnitOptimal),
        "base" | "si" => Some(OutputModifier::UnitBase),
        "mixed" => Some(OutputModifier::UnitMixed),
        "iec" | "binary" => Some(OutputModifier::UnitBinaryPrefix),
        "decimal" => Some(OutputModifier::Decimal),
        "metric" => Some(OutputModifier::UnitDecimalPrefix),
        "frac" | "fraction" | "rat" | "rational" => Some(OutputModifier::Fraction),
        "factors" | "factor" | "primefactors" => Some(OutputModifier::Factors),
        "polar" => Some(OutputModifier::Polar),
        "rect" | "rectangular" | "cartesian" => Some(OutputModifier::Rect),
        "dms" => Some(OutputModifier::Dms),
        "hex" | "hexadecimal" => Some(OutputModifier::Base(16)),
        "bin" => Some(OutputModifier::Base(2)),
        "oct" | "octal" => Some(OutputModifier::Base(8)),
        "roman" => Some(OutputModifier::Roman),
        _ => {
            if let Some(unit) = trimmed.strip_prefix('?') {
                let u = unit.trim();
                if !u.is_empty() && super::units::lookup_unit(u, true).is_some() {
                    return Some(OutputModifier::UnitAutoPrefix(u.to_owned()));
                }
            }
            None
        }
    }
}

/// Split a trailing top-level `to` / `in` / `->` / `→` (or LaTeX `\to` / `\rightarrow` / `\text{to}`)
/// ignoring inner parentheses/brackets/braces. Returns `(lhs, rhs)` if `rhs` is either a known
/// `OutputModifier` or a valid unit target expression.
pub fn split_global_to(input: &str) -> Option<(&str, &str)> {
    let bytes = input.as_bytes();
    let mut depth = 0usize;
    let mut best: Option<(usize, usize)> = None;
    let mut i = 0usize;
    while i < bytes.len() {
        let ch = input[i..].chars().next()?;
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 => {
                // LaTeX arrow / \text{to}
                for tok in [r"\rightarrow", r"\to", r"\text{to}", r"\operatorname{to}"] {
                    if input[i..].starts_with(tok) {
                        let after = i + tok.len();
                        let ok_after = input[after..]
                            .chars()
                            .next()
                            .is_some_and(|c| c.is_whitespace() || c == '?' || c == '{');
                        if ok_after && !input[..i].trim().is_empty() {
                            best = Some((i, after));
                        }
                    }
                }
                if input[i..].starts_with("->") && !input[..i].trim().is_empty() {
                    let prev = i.checked_sub(1).map(|p| bytes[p]);
                    // Avoid matching inside negative numbers or other operators unnecessarily.
                    if prev != Some(b'-') {
                        best = Some((i, i + 2));
                    }
                } else if input[i..].starts_with('→') && !input[..i].trim().is_empty() {
                    best = Some((i, i + '→'.len_utf8()));
                } else if matches!(bytes[i], b' ' | b'\t') {
                    let rest = &input[i + 1..];
                    for kw in ["to ", "TO ", "To ", "in ", "IN ", "In ", "to\t", "in\t"] {
                        if rest.starts_with(kw) && !input[..i].trim().is_empty() {
                            let target = rest[kw.len()..].trim();
                            if !target.is_empty() {
                                best = Some((i, i + 1 + kw.len()));
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        i += ch.len_utf8();
    }
    let (lhs_end, rhs_start) = best?;
    let lhs = input[..lhs_end].trim_end();
    let rhs = input[rhs_start..].trim();
    if lhs.is_empty() || rhs.is_empty() {
        return None;
    }
    if parse_output_modifier(rhs).is_some() || super::units::is_unit_target_expression(rhs) {
        Some((lhs, rhs))
    } else {
        None
    }
}

/// Split a trailing top-level `where` / `/.` / `\text{where}` / `\operatorname{where}` clause.
pub fn split_global_where(input: &str) -> Option<(&str, &str)> {
    let bytes = input.as_bytes();
    let mut depth = 0usize;
    let mut best: Option<(usize, usize)> = None;
    let mut i = 0usize;
    while i < bytes.len() {
        let ch = input[i..].chars().next()?;
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 => {
                for tok in [r"\text{where}", r"\operatorname{where}", r"\mathrm{where}"] {
                    if input[i..].starts_with(tok) && !input[..i].trim().is_empty() {
                        best = Some((i, i + tok.len()));
                    }
                }
                if input[i..].starts_with("/.") && !input[..i].trim().is_empty() {
                    best = Some((i, i + 2));
                } else if matches!(bytes[i], b' ' | b'\t') {
                    let rest = &input[i + 1..];
                    for kw in ["where ", "WHERE ", "Where ", "where\t"] {
                        if rest.starts_with(kw) && !input[..i].trim().is_empty() {
                            best = Some((i, i + 1 + kw.len()));
                        }
                    }
                }
            }
            _ => {}
        }
        i += ch.len_utf8();
    }
    let (lhs_end, rhs_start) = best?;
    let lhs = input[..lhs_end].trim_end();
    let rhs = input[rhs_start..].trim();
    if lhs.is_empty() || rhs.is_empty() {
        None
    } else {
        Some((lhs, rhs))
    }
}

/// Split comma / semicolon / `and`-separated clauses at paren/bracket/brace depth 0.
pub fn split_where_clauses(rhs: &str) -> Vec<&str> {
    let bytes = rhs.as_bytes();
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let ch = rhs[i..].chars().next().unwrap();
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' | ';' if depth == 0 => {
                let p = rhs[start..i].trim();
                if !p.is_empty() {
                    parts.push(p);
                }
                start = i + 1;
            }
            _ if depth == 0 && matches!(bytes[i], b' ' | b'\t') => {
                let rest = &rhs[i + 1..];
                let mut matched_len = None;
                for kw in [
                    "and ",
                    "AND ",
                    "And ",
                    "and\t",
                    r"\text{and}",
                    r"\land",
                    "&&",
                ] {
                    if rest.starts_with(kw) {
                        matched_len = Some(1 + kw.len());
                        break;
                    }
                }
                if let Some(skip) = matched_len {
                    let p = rhs[start..i].trim();
                    if !p.is_empty() {
                        parts.push(p);
                    }
                    i += skip;
                    start = i;
                    continue;
                }
            }
            _ => {}
        }
        i += ch.len_utf8();
    }
    let tail = rhs[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

/// Parse a relational AST node (`x > 0`, `0 < x`, `x != 2`, etc.) into a `DomainConstraint`.
pub fn parse_constraint_expr(expr: &Expr) -> Option<DomainConstraint> {
    if expr.1.len() != 2 {
        return None;
    }
    let op = match expr.0.as_str() {
        "<" => ConstraintOp::Lt,
        "<=" => ConstraintOp::Le,
        ">" => ConstraintOp::Gt,
        ">=" => ConstraintOp::Ge,
        "!=" => ConstraintOp::Ne,
        _ => return None,
    };
    let flipped = |o: ConstraintOp| match o {
        ConstraintOp::Lt => ConstraintOp::Gt,
        ConstraintOp::Le => ConstraintOp::Ge,
        ConstraintOp::Gt => ConstraintOp::Lt,
        ConstraintOp::Ge => ConstraintOp::Le,
        ConstraintOp::Ne => ConstraintOp::Ne,
    };
    if expr.1[0].1.is_empty() && super::expression::is_variable(&expr.1[0].0) {
        let rhs = check::value(&expr.1[1], "", 0.0)?;
        return Some(DomainConstraint {
            var: expr.1[0].0.clone(),
            op,
            rhs,
        });
    }
    if expr.1[1].1.is_empty() && super::expression::is_variable(&expr.1[1].0) {
        let rhs = check::value(&expr.1[0], "", 0.0)?;
        return Some(DomainConstraint {
            var: expr.1[1].0.clone(),
            op: flipped(op),
            rhs,
        });
    }
    None
}

pub(super) fn validate_output(
    expr: &Expr,
    constraints: &[DomainConstraint],
    modifier: Option<&OutputModifier>,
    units: Option<&UnitOutput>,
    angle: bool,
) -> super::Result<()> {
    for constraint in constraints {
        if expr.0 != "solve" {
            return Err("A where inequality requires an equation to solve.".into());
        }
        if constraint.var != expr.variable() {
            return Err(format!(
                "The constraint is on {}, but this equation solves for {}.",
                constraint.var,
                expr.variable()
            ));
        }
    }
    use super::units::DimExp;
    let dim = units.map(|u| u.quantity_dim);
    match modifier {
        Some(OutputModifier::Dms)
            if units.is_some() && (!angle || dim != Some(DimExp::DIMENSIONLESS)) =>
        {
            Err("DMS needs an angle or a number in decimal degrees.".into())
        }
        Some(
            OutputModifier::Base(_)
            | OutputModifier::Roman
            | OutputModifier::Factors
            | OutputModifier::Polar
            | OutputModifier::Rect,
        ) if units.is_some() => Err("This format requires a number without units.".into()),
        Some(OutputModifier::UnitAutoPrefix(symbol))
            if !super::units::lookup_unit(symbol, true).is_some_and(|u| Some(u.dim) == dim) =>
        {
            Err(format!("Cannot use {symbol} prefixes for this quantity."))
        }
        Some(OutputModifier::UnitBinaryPrefix) if dim != Some(DimExp::DATA) => {
            Err("Binary prefixes require a data size.".into())
        }
        Some(OutputModifier::UnitDecimalPrefix)
            if !matches!(dim, Some(DimExp::DATA | DimExp::TIME)) =>
        {
            Err("Use d for a data size or to convert a duration to days.".into())
        }
        _ => Ok(()),
    }
}

/// Filter solved roots by domain constraints (in base units before `format_unit_answer` scales them).
pub fn filter_roots_by_constraints(
    answer: &mut Answer,
    variable: &str,
    constraints: &[DomainConstraint],
) {
    let keep = |v: f64| constraints.iter().all(|c| c.op.satisfies(v, c.rhs));

    if let Some(roots) = &answer.roots {
        let kept: Vec<f64> = roots.iter().copied().filter(|&v| keep(v)).collect();
        if kept.len() == roots.len() {
            return;
        }
        if kept.is_empty() {
            answer.roots = Some(Vec::new());
            answer.plain = "No roots match constraint".into();
            answer.latex = Some(r"\emptyset".into());
            answer.approximation = None;
            answer.warning = "No real root satisfies the where constraint".into();
            return;
        }
        answer.roots = Some(kept.clone());

        // Also filter exact rational plain/latex entries if parseable.
        if let Some(rats) = super::units::extract_solve_rationals(&answer.plain, variable) {
            let kept_rats: Vec<_> = rats.into_iter().filter(|r| keep(r.to_f64())).collect();
            if !kept_rats.is_empty() {
                let p_vals: Vec<String> = kept_rats
                    .iter()
                    .map(|r| format!("{variable} = {}", format_rat(*r)))
                    .collect();
                let l_vals: Vec<String> = kept_rats
                    .iter()
                    .map(|r| format!("{variable} = {}", format_rat_latex(*r)))
                    .collect();
                answer.plain = if kept_rats.len() == 1 {
                    format!("list[{}]", format_rat(kept_rats[0]))
                } else {
                    format!("[{}]", p_vals.join(", "))
                };
                answer.latex = Some(if l_vals.len() == 1 {
                    l_vals[0].clone()
                } else {
                    format!(r"\left\{{{}\right\}}", l_vals.join(r",\; "))
                });
                let approx_vals: Vec<String> = kept.iter().map(f64::to_string).collect();
                answer.approximation = Some(if kept.len() == 1 {
                    format!("{variable} = {}", approx_vals[0])
                } else {
                    format!("{variable} ∈ {{{}}}", approx_vals.join(", "))
                });
                return;
            }
        }

        let vals: Vec<String> = kept.iter().map(f64::to_string).collect();
        answer.plain = if kept.len() == 1 {
            format!("{variable} = {}", vals[0])
        } else {
            format!("{variable} ∈ {{{}}}", vals.join(", "))
        };
        answer.latex = Some(if kept.len() == 1 {
            format!("{variable} = {}", vals[0])
        } else {
            format!(r"{variable} \in \left\{{{}\right\}}", vals.join(r",\; "))
        });
        answer.approximation = Some(answer.plain.clone());
    }
}

/// Normalize prime factorization outputs across Woxi (`{{2, 3}, {3, 2}, {5, 1}}`),
/// Giac (`2^3*3^2*5`), and Sage (`2^3 * 3^2 * 5`) into canonical `"2^3 * 3^2 * 5"`.
pub fn normalize_factorization(answer: &mut Answer) {
    let s = answer.plain.trim();
    if let Some(inner) = s.strip_prefix("{{").and_then(|r| r.strip_suffix("}}")) {
        let mut factors: Vec<(String, String)> = Vec::new();
        let mut ok = true;
        for pair in inner.split("},") {
            let p = pair.trim().trim_matches(['{', '}', ' ']);
            if let Some((base, exp)) = p.split_once(',') {
                factors.push((base.trim().to_owned(), exp.trim().to_owned()));
            } else {
                ok = false;
                break;
            }
        }
        if ok && !factors.is_empty() {
            let plain_parts: Vec<String> = factors
                .iter()
                .map(|(b, e)| {
                    if e == "1" {
                        b.clone()
                    } else {
                        format!("{b}^{e}")
                    }
                })
                .collect();
            let latex_parts: Vec<String> = factors
                .iter()
                .map(|(b, e)| {
                    if e == "1" {
                        b.clone()
                    } else {
                        format!("{b}^{{{e}}}")
                    }
                })
                .collect();
            answer.plain = plain_parts.join(" * ");
            answer.latex = Some(latex_parts.join(r" \cdot "));
            answer.approximation = None;
            return;
        }
    }
    // Normalize Giac `2^3*3^2*5` spacing to match Sage `2^3 * 3^2 * 5`.
    if !s.contains(" * ")
        && s.contains('*')
        && s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'^' | b'*' | b'-' | b' '))
    {
        let normalized = s.replace('*', " * ").replace("  ", " ").trim().to_owned();
        answer.plain = normalized;
        answer.approximation = None;
    }
}

fn float_to_continued_fraction(x: f64, max_den: i64, tol: f64) -> Option<(i64, i64)> {
    if !x.is_finite() {
        return None;
    }
    let sign = if x < 0.0 { -1i64 } else { 1i64 };
    let val = x.abs();
    let mut a = val.floor();
    let mut h0 = 0i64;
    let mut h1 = 1i64;
    let mut k0 = 1i64;
    let mut k1 = 0i64;
    let mut rem = val;
    for _ in 0..32 {
        let ai = a as i64;
        let h2 = ai.checked_mul(h1)?.checked_add(h0)?;
        let k2 = ai.checked_mul(k1)?.checked_add(k0)?;
        if k2 > max_den {
            break;
        }
        h0 = h1;
        h1 = h2;
        k0 = k1;
        k1 = k2;
        let approx = h1 as f64 / k1 as f64;
        if (approx - val).abs() <= tol * val {
            return Some((sign * h1, k1));
        }
        let frac = rem - a;
        if frac.abs() <= 1e-15 {
            break;
        }
        rem = 1.0 / frac;
        if !rem.is_finite() || rem > 1e15 {
            break;
        }
        a = rem.floor();
    }
    (k1 > 0 && (h1 as f64 / k1 as f64 - val).abs() <= 1e-6 * val).then_some((sign * h1, k1))
}

fn format_radix(n: BigInt, radix: u32) -> String {
    let neg = n.sign() == Sign::Minus;
    let abs = n.magnitude();
    let (prefix, body) = match radix {
        16 => ("0x", format!("{abs:X}")),
        2 => ("0b", format!("{abs:b}")),
        8 => ("0o", format!("{abs:o}")),
        _ => ("", format!("{abs}")),
    };
    if neg {
        format!("-{prefix}{body}")
    } else {
        format!("{prefix}{body}")
    }
}

fn format_roman(n: i64) -> Option<String> {
    if !(1..=3999).contains(&n) {
        return None;
    }
    const TABLE: &[(i64, &str)] = &[
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut rem = n;
    let mut out = String::new();
    for &(val, sym) in TABLE {
        while rem >= val {
            out.push_str(sym);
            rem -= val;
        }
    }
    Some(out)
}

pub fn format_dms_value(deg_total: f64) -> String {
    // Round once at display precision, then split. Rounding the seconds
    // after splitting can produce impossible values such as 89° 59′ 60″.
    const PER_DEGREE: u32 = 36_000_000;
    let abs = deg_total.abs();
    let ticks = (abs.fract() * f64::from(PER_DEGREE)).round() as u32;
    let deg = abs.trunc() + f64::from(ticks / PER_DEGREE);
    let min = (ticks / 600_000) % 60;
    let sec = f64::from(ticks % 600_000) / 10_000.;
    let sign = if deg_total < 0.0 && (deg != 0.0 || ticks != 0) {
        "-"
    } else {
        ""
    };
    format!("{sign}{deg}° {min}′ {sec}″")
}

fn format_short_float(v: f64) -> String {
    if v != 0. && v.abs() < 1e-6 {
        return format!("{v:e}");
    }
    let s = format!("{v:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn parse_answer_int(answer: &Answer) -> Option<BigInt> {
    // A filtered solve can supply a single checked value even when the
    // worker serializes its result as a list. Multiple roots stay a set.
    let text = answer
        .solution_source
        .as_deref()
        .unwrap_or(&answer.plain)
        .trim();
    if let Ok(integer) = text.parse() {
        return Some(integer);
    }
    let rational = super::units::Rat::parse_decimal_or_frac(text)?;
    (rational.den == 1).then(|| rational.num.into())
}

/// Apply numeric representations to a worker scalar before attaching the unit label.
pub fn apply_output_modifier(
    answer: &mut Answer,
    modifier: &OutputModifier,
    unit_output: Option<&UnitOutput>,
) {
    if !answer.warning.is_empty() {
        return;
    }
    match modifier {
        OutputModifier::Factors => normalize_factorization(answer),
        OutputModifier::Fraction => {
            if let Some(r) = super::units::Rat::parse_decimal_or_frac(answer.plain.trim()) {
                answer.plain = format_rat(r);
                answer.latex = Some(format_rat_latex(r));
                return;
            }
            if let Some(v) = answer.value
                && let Some((num, den)) = float_to_continued_fraction(v, 1_000_000, 1e-10)
            {
                let plain = if den == 1 {
                    format!("{num}")
                } else {
                    format!("{num}/{den}")
                };
                let tex = if den == 1 {
                    format!("{num}")
                } else if num < 0 {
                    format!(r"-\frac{{{}}}{{{}}}", -num, den)
                } else {
                    format!(r"\frac{{{num}}}{{{den}}}")
                };
                answer.plain = plain;
                answer.latex = Some(tex);
                answer.approximation = (den != 1).then(|| v.to_string());
            }
        }
        OutputModifier::Polar => {
            let z = check::parse_complex_approx(&answer.plain)
                .or_else(|| answer.value.map(|v| Complex64::new(v, 0.0)));
            if let Some(z) = z {
                let r = z.norm();
                let theta_deg = z.arg().to_degrees();
                let r_s = format_short_float(r);
                let th_s = format_short_float(theta_deg);
                answer.plain = format!("{r_s} ∠ {th_s}°");
                answer.latex = Some(format!(r"{r_s}\,\angle\,{th_s}^\circ"));
            }
        }
        OutputModifier::Rect => {
            if let Some(z) = check::parse_complex_approx(&answer.plain) {
                let (re, im) = (z.re, z.im);
                let plain = if im == 0.0 {
                    format_short_float(re)
                } else if re == 0.0 {
                    format!("{}*i", format_short_float(im))
                } else if im > 0.0 {
                    format!("{} + {}*i", format_short_float(re), format_short_float(im))
                } else {
                    format!("{} - {}*i", format_short_float(re), format_short_float(-im))
                };
                answer.plain = plain.clone();
                answer.latex = Some(plain.replace('*', ""));
            }
        }
        OutputModifier::Dms => {
            let deg = answer.value.or_else(|| {
                super::units::Rat::parse_decimal_or_frac(answer.plain.trim()).map(|r| r.to_f64())
            });
            if let Some(val) = deg.filter(|v| v.is_finite()) {
                let degrees = if unit_output.is_some() {
                    val.to_degrees()
                } else {
                    val
                };
                if !degrees.is_finite() {
                    answer.warning = "Angle exceeds DMS range".into();
                    return;
                }
                let dms = format_dms_value(degrees);
                answer.plain = dms.clone();
                answer.latex = Some(format!(r"\text{{{dms}}}"));
                answer.approximation = None;
            } else {
                answer.warning = "DMS needs a finite, real angle".into();
            }
        }
        OutputModifier::Base(radix) => match parse_answer_int(answer) {
            Some(n) => {
                let s = format_radix(n, *radix);
                answer.plain = s.clone();
                answer.latex = Some(format!(r"\text{{{s}}}"));
                answer.approximation = None;
            }
            None => {
                answer.warning = "Base conversion requires an exact integer result".into();
            }
        },
        OutputModifier::Roman => match parse_answer_int(answer).and_then(|n| i64::try_from(n).ok())
        {
            Some(n) => match format_roman(n) {
                Some(r) => {
                    answer.plain = r.clone();
                    answer.latex = Some(format!(r"\text{{{r}}}"));
                    answer.approximation = None;
                }
                None => {
                    answer.warning = "Roman numerals support integers from 1 to 3999".into();
                }
            },
            None => {
                answer.warning =
                    "Roman numeral conversion requires an integer from 1 to 3999".into();
            }
        },
        OutputModifier::Decimal
        | OutputModifier::UnitOptimal
        | OutputModifier::UnitBase
        | OutputModifier::UnitMixed
        | OutputModifier::UnitAutoPrefix(_)
        | OutputModifier::UnitBinaryPrefix
        | OutputModifier::UnitDecimalPrefix => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_order_handles_global_where_and_to() {
        let (lhs, to_rhs) = split_global_to("(5 ft + 2 in) to cm").unwrap();
        assert_eq!(lhs, "(5 ft + 2 in)");
        assert_eq!(to_rhs, "cm");

        let (lhs, to_rhs) = split_global_to("10*J/(196x^2) = 4*kW/s where x > 0 to ms").unwrap();
        assert_eq!(lhs, "10*J/(196x^2) = 4*kW/s where x > 0");
        assert_eq!(to_rhs, "ms");

        let (expr, where_rhs) = split_global_where(lhs).unwrap();
        assert_eq!(expr, "10*J/(196x^2) = 4*kW/s");
        assert_eq!(where_rhs, "x > 0");

        let clauses = split_where_clauses("x = 3 and y = 4, z > 0");
        assert_eq!(clauses, vec!["x = 3", "y = 4", "z > 0"]);

        assert_eq!(
            parse_output_modifier("mixed"),
            Some(OutputModifier::UnitMixed)
        );
        assert_eq!(parse_output_modifier("hex"), Some(OutputModifier::Base(16)));
        assert_eq!(
            parse_output_modifier("?m"),
            Some(OutputModifier::UnitAutoPrefix("m".into()))
        );
    }

    #[test]
    fn representation_formatters_work() {
        assert_eq!(format_radix(255.into(), 16), "0xFF");
        assert_eq!(format_radix(10.into(), 2), "0b1010");
        assert_eq!(format_radix(493.into(), 8), "0o755");
        assert_eq!(format_roman(2026), Some("MMXXVI".into()));
        assert_eq!(format_roman(4000), None);
        assert_eq!(format_dms_value(12.5), "12° 30′ 0″");
        assert_eq!(format_dms_value(89.999999999), "90° 0′ 0″");
        assert_eq!(format_dms_value(-0.01666666665), "-0° 1′ 0″");

        let mut frac = Answer::default();
        frac.value = Some(0.375);
        frac.plain = "0.375".into();
        apply_output_modifier(&mut frac, &OutputModifier::Fraction, None);
        assert_eq!(frac.plain, "3/8");

        let mut fact = Answer::default();
        fact.plain = "{{2, 3}, {3, 2}, {5, 1}}".into();
        apply_output_modifier(&mut fact, &OutputModifier::Factors, None);
        assert_eq!(fact.plain, "2^3 * 3^2 * 5");

        let mut polar = Answer::default();
        polar.plain = "1 + i".into();
        apply_output_modifier(&mut polar, &OutputModifier::Polar, None);
        assert!(
            polar.plain.contains("1.414214") && polar.plain.contains("45°"),
            "{}",
            polar.plain
        );

        let mut rect = Answer::default();
        rect.plain = "2*exp(i*pi/3)".into();
        apply_output_modifier(&mut rect, &OutputModifier::Rect, None);
        assert!(rect.plain.contains("1 + 1.732051*i"), "{}", rect.plain);
    }
}
