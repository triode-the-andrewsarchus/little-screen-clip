//! Built-in Statistics, Distributions, Finance/Economics, and Number-Theory/Combinatorics
//! function lowering into validated algebraic/native ASTs for multi-engine evaluation.

use super::{
    Result, check,
    expression::{Expr, charge_node, decimal, exact_constant, parse, subst_params},
};
use num_rational::BigRational;
use num_traits::{One, ToPrimitive, Zero};
use std::{collections::HashMap, sync::LazyLock};

fn num_expr(v: f64) -> Result<Expr> {
    if !v.is_finite() {
        return Err("Numerical calculation overflowed or produced an invalid value.".into());
    }
    let clean = if v == 0.0 { 0.0 } else { v };
    // Fixed decimal places round small probabilities to zero before any worker sees them.
    Ok(Expr(clean.to_string(), vec![]))
}

fn eval_const(e: &Expr, ctx: &str) -> Result<f64> {
    check::value(e, "", 0.0)
        // A ratio can be representable even if its denominator exceeds f64.
        .or_else(|| exact_constant(e)?.to_f64())
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("{ctx} requires finite numeric arguments."))
}

fn eval_const_list(args: &[Expr], ctx: &str) -> Result<Vec<f64>> {
    let items: &[Expr] = if args.len() == 1 && args[0].0 == "list" {
        &args[0].1
    } else if args.len() == 1
        && args[0].0 == "vector"
        && args[0].1.len() == 1
        && args[0].1[0].0 == "list"
    {
        &args[0].1[0].1
    } else {
        args
    };
    if items.is_empty() {
        return Err(format!("{ctx} requires at least one value."));
    }
    items.iter().map(|e| eval_const(e, ctx)).collect()
}

fn unwrap_list_arg(e: &Expr, ctx: &str) -> Result<Vec<f64>> {
    let items = if e.0 == "list" {
        &e.1
    } else if e.0 == "vector" && e.1.len() == 1 && e.1[0].0 == "list" {
        &e.1[0].1
    } else {
        return Err(format!("{ctx} expects a list of numbers like [1, 2, 3]."));
    };
    if items.is_empty() {
        return Err(format!("{ctx} requires a non-empty list."));
    }
    items.iter().map(|x| eval_const(x, ctx)).collect()
}

fn mean(xs: &[f64]) -> f64 {
    xs.iter().sum::<f64>() / xs.len() as f64
}

fn sample_var(xs: &[f64], ctx: &str) -> Result<f64> {
    if xs.len() < 2 {
        return Err(format!("{ctx} requires at least 2 values."));
    }
    let m = mean(xs);
    Ok(xs.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / (xs.len() as f64 - 1.0))
}

fn sample_cov(xs: &[f64], ys: &[f64], ctx: &str) -> Result<f64> {
    if xs.len() != ys.len() {
        return Err(format!("{ctx} requires two lists of the same length."));
    }
    if xs.len() < 2 {
        return Err(format!("{ctx} requires at least 2 paired values."));
    }
    let mx = mean(xs);
    let my = mean(ys);
    Ok(xs
        .iter()
        .zip(ys)
        .map(|(x, y)| (x - mx) * (y - my))
        .sum::<f64>()
        / (xs.len() as f64 - 1.0))
}

fn calc_quantile(mut xs: Vec<f64>, p: f64) -> Result<f64> {
    if !(0.0..=1.0).contains(&p) {
        return Err("Quantile probability p must be between 0 and 1.".into());
    }
    if xs.is_empty() {
        return Err("quantile requires at least one value.".into());
    }
    xs.sort_by(f64::total_cmp);
    if xs.len() == 1 {
        return Ok(xs[0]);
    }
    let pos = p * (xs.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    let frac = pos - lo as f64;
    Ok(xs[lo] * (1.0 - frac) + xs[hi] * frac)
}

fn calc_mode(xs: &[f64]) -> Result<Expr> {
    if xs.is_empty() {
        return Err("mode requires at least one value.".into());
    }
    let mut counts: Vec<(f64, usize)> = Vec::new();
    for &x in xs {
        if let Some((_, c)) = counts
            .iter_mut()
            .find(|(v, _)| (*v - x).abs() <= 1e-12 * (1.0 + x.abs()))
        {
            *c += 1;
        } else {
            counts.push((x, 1));
        }
    }
    let max_count = counts.iter().map(|(_, c)| *c).max().unwrap_or(0);
    let mut modes: Vec<f64> = counts
        .into_iter()
        .filter(|(_, c)| *c == max_count)
        .map(|(v, _)| v)
        .collect();
    modes.sort_by(f64::total_cmp);
    if modes.len() == 1 {
        num_expr(modes[0])
    } else {
        let items = modes
            .into_iter()
            .map(num_expr)
            .collect::<Result<Vec<_>>>()?;
        Ok(Expr("list".into(), items))
    }
}

fn solve_rate(nper: f64, pmt: f64, pv: f64, fv: f64, ptype: f64) -> Result<f64> {
    if nper <= 0.0 {
        return Err("rate requires nper > 0.".into());
    }
    let f = |r: f64| -> f64 {
        if r.abs() < 1e-12 {
            pv + pmt * nper + fv
        } else {
            let g = (1.0 + r).powf(nper);
            pv * g + pmt * (1.0 + r * ptype) * (g - 1.0) / r + fv
        }
    };
    let mut r = 0.05;
    for _ in 0..100 {
        let y = f(r);
        if !y.is_finite() {
            break;
        }
        if y.abs() < 1e-11 {
            return Ok(r);
        }
        let eps = 1e-7 * (1.0 + r.abs());
        let dy = (f(r + eps) - f(r - eps)) / (2.0 * eps);
        if !dy.is_finite() || dy.abs() < 1e-14 {
            break;
        }
        let next = r - y / dy;
        if next <= -0.999999 || !next.is_finite() {
            break;
        }
        if (next - r).abs() < 1e-12 * (1.0 + next.abs()) {
            return Ok(next);
        }
        r = next;
    }
    // Fallback bisection scan across (-0.95, 5.0)
    let mut lo = -0.95_f64;
    let mut hi = 0.0_f64;
    let mut found = false;
    let mut prev_r = lo;
    let mut prev_y = f(lo);
    for k in 1..=200 {
        let cand = -0.95 + (k as f64 / 200.0) * 5.95;
        let y = f(cand);
        if prev_y.is_finite() && y.is_finite() && prev_y.signum() != y.signum() {
            lo = prev_r;
            hi = cand;
            found = true;
            break;
        }
        prev_r = cand;
        prev_y = y;
    }
    if !found {
        return Err("rate could not find a real solution for the given cash flows.".into());
    }
    for _ in 0..100 {
        let mid = 0.5 * (lo + hi);
        let y = f(mid);
        if y.abs() < 1e-12 || (hi - lo).abs() < 1e-13 {
            return Ok(mid);
        }
        if f(lo).signum() == y.signum() {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Ok(0.5 * (lo + hi))
}

fn solve_irr(cashflows: &[f64]) -> Result<f64> {
    if cashflows.len() < 2 {
        return Err("irr requires at least 2 cash flows.".into());
    }
    let has_pos = cashflows.iter().any(|&c| c > 0.0);
    let has_neg = cashflows.iter().any(|&c| c < 0.0);
    if !(has_pos && has_neg) {
        return Err("irr requires at least one positive and one negative cash flow.".into());
    }
    let npv_at = |r: f64| -> f64 {
        cashflows
            .iter()
            .enumerate()
            .map(|(t, &cf)| cf / (1.0 + r).powi(t as i32))
            .sum()
    };
    let mut r = 0.1;
    for _ in 0..100 {
        let y = npv_at(r);
        if !y.is_finite() {
            break;
        }
        if y.abs() < 1e-11 {
            return Ok(r);
        }
        let eps = 1e-7 * (1.0 + r.abs());
        let dy = (npv_at(r + eps) - npv_at(r - eps)) / (2.0 * eps);
        if !dy.is_finite() || dy.abs() < 1e-14 {
            break;
        }
        let next = r - y / dy;
        if next <= -0.999999 || !next.is_finite() {
            break;
        }
        if (next - r).abs() < 1e-12 * (1.0 + next.abs()) {
            return Ok(next);
        }
        r = next;
    }
    let mut prev_r = -0.95_f64;
    let mut prev_y = npv_at(prev_r);
    let mut bracket = None;
    for k in 1..=200 {
        let cand = -0.95 + (k as f64 / 200.0) * 10.95;
        let y = npv_at(cand);
        if prev_y.is_finite() && y.is_finite() && prev_y.signum() != y.signum() {
            bracket = Some((prev_r, cand));
            break;
        }
        prev_r = cand;
        prev_y = y;
    }
    let (mut lo, mut hi) = bracket.ok_or("irr could not find a real root in (-95%, 1000%).")?;
    for _ in 0..100 {
        let mid = 0.5 * (lo + hi);
        let y = npv_at(mid);
        if y.abs() < 1e-12 || (hi - lo).abs() < 1e-13 {
            return Ok(mid);
        }
        if npv_at(lo).signum() == y.signum() {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Ok(0.5 * (lo + hi))
}

/// Sum successive probability masses. Fall back to log space if the first
/// term is subnormal or zero, since later terms may still be representable.
fn cumulative_probability(
    k: i64,
    first: f64,
    log_first: f64,
    ratio: impl Fn(i64) -> (f64, f64),
) -> Result<Expr> {
    let mut sum = 0.;
    let logarithmic = !first.is_normal();
    let mut mass = if logarithmic { log_first } else { first };
    for i in 0..=k {
        if i > 0 {
            let (numerator, denominator) = ratio(i);
            if logarithmic {
                // A ratio itself can overflow while the final mass is tiny.
                mass += numerator.ln() - denominator.ln();
            } else {
                mass *= numerator / denominator;
            }
        }
        sum += if logarithmic { mass.exp() } else { mass };
    }
    if sum == 0. {
        return Err("Probability is smaller than the supported numerical range.".into());
    }
    if !sum.is_finite() {
        return Err("Probability exceeds the supported numerical range.".into());
    }
    num_expr(sum.clamp(0., 1.))
}

fn cdf_floor(arg: &Expr, name: &str) -> Result<i64> {
    if let Some(k) = exact_constant(arg).and_then(|r| r.floor().to_i64()) {
        return Ok(k);
    }
    Ok(eval_const(arg, name)?.floor() as i64)
}

fn poisson_cdf(k: i64, lambda: f64) -> Result<Expr> {
    if lambda < 0. {
        return Err("poissoncdf requires lambda >= 0.".into());
    }
    if k < 0 {
        return num_expr(0.);
    }
    if k > 500 {
        return Err("poissoncdf supports k <= 500.".into());
    }
    cumulative_probability(k, (-lambda).exp(), -lambda, |i| (lambda, i as f64))
}

fn rational_expr(r: &BigRational) -> Expr {
    let numerator = Expr(r.numer().to_string(), vec![]);
    if r.is_integer() {
        numerator
    } else {
        Expr(
            "/".into(),
            vec![numerator, Expr(r.denom().to_string(), vec![])],
        )
    }
}

// Preserve decimal literals as exact ratios for bit operations and N(...).
// An early conversion to a machine float loses digits before the engine
// sees the requested precision, e.g. N(2.1 - 2, 30).
fn normalize_decimal_literals(expr: &mut Expr, budget: &mut usize, depth: usize) -> Result<()> {
    if !expr.1.is_empty() {
        for child in &mut expr.1 {
            normalize_decimal_literals(child, budget, depth + 1)?;
        }
        return Ok(());
    }
    if !expr.0.contains(['.', 'e', 'E'])
        || super::expression::number_len(&expr.0) != Some(expr.0.len())
    {
        return Ok(());
    }
    let r =
        decimal(&expr.0).ok_or("Decimal literal or exponent is outside the supported range.")?;
    if !r.is_integer() {
        charge_node(budget, depth + 1)?;
        charge_node(budget, depth + 1)?;
    }
    *expr = rational_expr(&r);
    Ok(())
}

// Decimal literals and ratios can round to an integer even when they aren't
// integral. Keep the numeric sampler as a fallback for functions and symbols.
fn integer_argument(arg: &Expr, error: &str) -> Result<Option<f64>> {
    let invalid = || error.to_owned();
    if let Some(r) = exact_constant(arg) {
        return r.is_integer().then(|| r.to_f64()).ok_or_else(invalid);
    }
    let value = check::value(arg, "", 0.);
    if value.is_some_and(|x| x.fract() != 0.) {
        return Err(invalid());
    }
    Ok(value)
}

fn bitwise_arguments(op: &str, args: &mut [Expr], budget: &mut usize, depth: usize) -> Result<()> {
    let arity = if op == "bitnot" { 1 } else { 2 };
    if args.len() != arity {
        return Err(format!("{op} needs {arity} integer operand(s)."));
    }
    let error = format!("{op} requires integer operands.");
    for arg in args.iter_mut() {
        integer_argument(arg, &error)?;
        normalize_decimal_literals(arg, budget, depth + 1)?;
    }
    if matches!(op, "shl" | "shr")
        && check::value(&args[1], "", 0.).is_some_and(|n| !(0.0..=4096.0).contains(&n))
    {
        return Err("Bit shift count must be between 0 and 4096.".into());
    }
    Ok(())
}

// Preserve 1-p even when p rounds to 1.0, e.g. 1 - 10^-20.
// Symbolic arguments still go through the ordinary algebraic formula.
fn binomial_complement(p: &Expr, name: &str) -> Result<Option<BigRational>> {
    let invalid = || format!("{name} requires 0 <= p <= 1.");
    if let Some(r) = exact_constant(p) {
        if r < BigRational::zero() || r > BigRational::one() {
            return Err(invalid());
        }
        return Ok(Some(BigRational::one() - r));
    }
    if check::value(p, "", 0.).is_some_and(|v| !(0.0..=1.0).contains(&v)) {
        return Err(invalid());
    }
    Ok(None)
}

fn binomial_probability(args: &[Expr], budget: &mut usize, depth: usize) -> Result<Expr> {
    static PDF: LazyLock<Expr> = LazyLock::new(|| parse("binomial(n,k)*p^k*q^(n-k)").unwrap());
    static COMPLEMENT: LazyLock<Expr> = LazyLock::new(|| parse("1-p").unwrap());
    static NONE: LazyLock<Expr> = LazyLock::new(|| parse("q^n").unwrap());
    static ALL: LazyLock<Expr> = LazyLock::new(|| parse("p^n").unwrap());
    let [k, n, p] = args else {
        return Err("binompdf(k, n, p) expects 3 arguments.".into());
    };
    let q = binomial_complement(p, "binompdf")?;
    let trials = integer_argument(n, "binompdf requires integer n >= 0.")?;
    if trials.is_some_and(|n| n < 0.) {
        return Err("binompdf requires integer n >= 0.".into());
    }
    let count = integer_argument(k, "binompdf requires integer k.")?;
    // Avoid 0^0 at the endpoints without rounding p to 0 or 1.
    let formula = match (count, trials) {
        (Some(k), _) if k < 0. => return num_expr(0.),
        (Some(k), Some(n)) if k > n => return num_expr(0.),
        (Some(0.), Some(0.)) => return num_expr(1.),
        (Some(0.), _) => &NONE,
        (Some(k), Some(n)) if k == n => &ALL,
        _ => &PDF,
    };
    let q = match q {
        Some(r) => rational_expr(&r),
        None => subst_params(&COMPLEMENT, &HashMap::from([("p", p)]), budget, depth)?,
    };
    let values = HashMap::from([("k", k), ("n", n), ("p", p), ("q", &q)]);
    subst_params(formula, &values, budget, depth)
}

fn poisson_probability(args: &[Expr], budget: &mut usize, depth: usize) -> Result<Expr> {
    static PDF: LazyLock<Expr> =
        LazyLock::new(|| parse("lambda^k*exp(-lambda)/factorial(k)").unwrap());
    static ZERO: LazyLock<Expr> = LazyLock::new(|| parse("exp(-lambda)").unwrap());
    let [k, lambda] = args else {
        return Err("poissonpdf(k, lambda) expects 2 arguments.".into());
    };
    if check::value(lambda, "", 0.).is_some_and(|v| v < 0.) {
        return Err("poissonpdf requires lambda >= 0.".into());
    }
    let formula = match integer_argument(k, "poissonpdf requires integer k.")? {
        Some(k) if k < 0. => return num_expr(0.),
        Some(0.) => &ZERO,
        _ => &PDF,
    };
    let values = HashMap::from([("k", k), ("lambda", lambda)]);
    subst_params(formula, &values, budget, depth)
}

/// Recursively lower built-in statistics, distribution, finance, and number-theory aliases.
pub(super) fn lower_builtins(expr: Expr, budget: &mut usize, depth: usize) -> Result<Expr> {
    charge_node(budget, depth)?;
    if expr.1.is_empty() {
        let mut literal = expr;
        // Scientific notation outside the normal range must not silently
        // become zero or infinity in a machine-precision engine.
        if literal.0.parse::<f64>().is_ok_and(|n| !n.is_normal()) {
            normalize_decimal_literals(&mut literal, budget, depth)?;
        }
        return Ok(literal);
    }
    let op = expr.0;
    let args: Vec<Expr> = expr
        .1
        .into_iter()
        .map(|child| lower_builtins(child, budget, depth + 1))
        .collect::<Result<Vec<_>>>()?;

    let primitive = match op.as_str() {
        "nPr" | "npr" | "perm" => Some(("perm", 2)),
        "nCr" | "ncr" | "comb" => Some(("binomial", 2)),
        "phi" => Some(("totient", 1)),
        "primefactors" => Some(("factorint", 1)),
        "isprime" | "nextprime" | "totient" => Some((op.as_str(), 1)),
        "modpow" => Some(("modpow", 3)),
        "modinv" => Some(("modinv", 2)),
        _ => None,
    };
    if let Some((name, arity)) = primitive {
        if args.len() != arity {
            return Err(format!("{op} expects {arity} argument(s)."));
        }
        return Ok(Expr(name.into(), args));
    }
    match op.as_str() {
        "N" | "n" if !args.is_empty() => {
            let mut args = args;
            normalize_decimal_literals(&mut args[0], budget, depth + 1)?;
            Ok(Expr(op, args))
        }
        "shl" | "shr" | "bitand" | "bitor" | "bitxor" | "bitnot" => {
            let mut args = args;
            bitwise_arguments(&op, &mut args, budget, depth)?;
            Ok(Expr(op, args))
        }
        // Use the same simultaneous substitution as user functions. Every
        // repeated argument counts toward the budget before it is copied.
        "normpdf" | "normcdf" => {
            static PDF: LazyLock<Expr> =
                LazyLock::new(|| parse("exp(-(((x-mu)/sigma)^2/2))/(sigma*sqrt(2*pi))").unwrap());
            static CDF: LazyLock<Expr> =
                LazyLock::new(|| parse("(1+erf((x-mu)/(sigma*sqrt(2))))/2").unwrap());
            let zero = Expr("0".into(), vec![]);
            let one = Expr("1".into(), vec![]);
            let (x, mu, sigma) = match args.as_slice() {
                [x] => (x, &zero, &one),
                [x, mu, sigma] => (x, mu, sigma),
                _ => return Err(format!("{op}(x[, mu, sigma]) expects 1 or 3 arguments.")),
            };
            if check::value(sigma, "", 0.).is_some_and(|s| s <= 0.) {
                return Err(format!("{op} requires sigma > 0."));
            }
            let formula = if op == "normpdf" { &PDF } else { &CDF };
            let values = HashMap::from([("x", x), ("mu", mu), ("sigma", sigma)]);
            subst_params(formula, &values, budget, depth)
        }
        "binompdf" => binomial_probability(&args, budget, depth),
        "binomcdf" => {
            if args.len() != 3 {
                return Err("binomcdf(k, n, p) expects 3 arguments.".into());
            }
            let k = cdf_floor(&args[0], "binomcdf")?;
            let nv = integer_argument(&args[1], "binomcdf requires integer 0 <= n <= 500.")?
                .ok_or("binomcdf requires a numeric n.")?;
            let pv = eval_const(&args[2], "binomcdf")?;
            let complement = binomial_complement(&args[2], "binomcdf")?;
            let qv = complement
                .as_ref()
                .and_then(ToPrimitive::to_f64)
                .unwrap_or(1.0 - pv);
            if !(0.0..=500.0).contains(&nv) {
                return Err("binomcdf requires integer 0 <= n <= 500.".into());
            }
            if k < 0 {
                return num_expr(0.0);
            }
            let n = nv as i64;
            if k >= n || pv == 0. {
                return num_expr(1.);
            }
            if qv == 0. {
                if complement.is_some_and(|q| !q.is_zero()) {
                    return Err("Probability is smaller than the supported numerical range.".into());
                }
                return num_expr(0.);
            }
            cumulative_probability(k, qv.powi(n as i32), nv * qv.ln(), |i| {
                ((n - i + 1) as f64 * pv, i as f64 * qv)
            })
        }
        "poissonpdf" => poisson_probability(&args, budget, depth),
        "poissoncdf" => {
            if args.len() != 2 {
                return Err("poissoncdf(k, lambda) expects 2 arguments.".into());
            }
            let k = cdf_floor(&args[0], "poissoncdf")?;
            poisson_cdf(k, eval_const(&args[1], "poissoncdf")?)
        }

        // ---- Statistics ----
        "avg" => {
            let empty_scope = super::expression::Scope::default();
            if args
                .iter()
                .any(|a| super::units::has_any_unit_syntax(a, &empty_scope))
            {
                return Ok(Expr(op, args));
            }
            let items: &[Expr] = if args.len() == 1 && args[0].0 == "list" {
                &args[0].1
            } else if args.len() == 1
                && args[0].0 == "vector"
                && args[0].1.len() == 1
                && args[0].1[0].0 == "list"
            {
                &args[0].1[0].1
            } else {
                &args
            };
            if items.is_empty() {
                return Err("avg requires at least one value.".into());
            }
            let n = items.len();
            let sum = items
                .iter()
                .cloned()
                .reduce(|acc, e| Expr("+".into(), vec![acc, e]))
                .unwrap();
            if n == 1 {
                Ok(sum)
            } else {
                Ok(Expr("/".into(), vec![sum, Expr(n.to_string(), vec![])]))
            }
        }
        "median" => {
            let empty_scope = super::expression::Scope::default();
            if args
                .iter()
                .any(|a| super::units::has_any_unit_syntax(a, &empty_scope))
            {
                return Ok(Expr(op, args));
            }
            let mut xs = eval_const_list(&args, "median")?;
            xs.sort_by(f64::total_cmp);
            let n = xs.len();
            let med = if n % 2 == 1 {
                xs[n / 2]
            } else {
                0.5 * (xs[n / 2 - 1] + xs[n / 2])
            };
            num_expr(med)
        }
        "mode" => {
            let xs = eval_const_list(&args, "mode")?;
            calc_mode(&xs)
        }
        "stdev" | "std" => {
            let xs = eval_const_list(&args, "stdev")?;
            num_expr(sample_var(&xs, "stdev")?.sqrt())
        }
        "cov" => {
            if args.len() != 2 {
                return Err("cov(xs, ys) expects 2 lists.".into());
            }
            let xs = unwrap_list_arg(&args[0], "cov")?;
            let ys = unwrap_list_arg(&args[1], "cov")?;
            num_expr(sample_cov(&xs, &ys, "cov")?)
        }
        "corr" => {
            if args.len() != 2 {
                return Err("corr(xs, ys) expects 2 lists.".into());
            }
            let xs = unwrap_list_arg(&args[0], "corr")?;
            let ys = unwrap_list_arg(&args[1], "corr")?;
            let c = sample_cov(&xs, &ys, "corr")?;
            let sx = sample_var(&xs, "corr")?.sqrt();
            let sy = sample_var(&ys, "corr")?.sqrt();
            if sx == 0.0 || sy == 0.0 {
                return Err("corr is undefined when variance is zero.".into());
            }
            num_expr(c / (sx * sy))
        }
        "linreg" => {
            if args.len() != 2 {
                return Err("linreg(xs, ys) expects 2 lists.".into());
            }
            let xs = unwrap_list_arg(&args[0], "linreg")?;
            let ys = unwrap_list_arg(&args[1], "linreg")?;
            let c = sample_cov(&xs, &ys, "linreg")?;
            let vx = sample_var(&xs, "linreg")?;
            let vy = sample_var(&ys, "linreg")?;
            if vx == 0.0 {
                return Err("linreg is undefined when x variance is zero.".into());
            }
            let slope = c / vx;
            let intercept = mean(&ys) - slope * mean(&xs);
            let r2 = if vy == 0.0 { 1.0 } else { (c * c) / (vx * vy) };
            Ok(Expr(
                "list".into(),
                vec![num_expr(slope)?, num_expr(intercept)?, num_expr(r2)?],
            ))
        }
        "quantile" => {
            if args.len() != 2 {
                return Err("quantile(list, p) expects 2 arguments.".into());
            }
            let xs = unwrap_list_arg(&args[0], "quantile")?;
            let p = eval_const(&args[1], "quantile")?;
            num_expr(calc_quantile(xs, p)?)
        }
        "percentile" => {
            if args.len() != 2 {
                return Err("percentile(list, p) expects 2 arguments.".into());
            }
            let xs = unwrap_list_arg(&args[0], "percentile")?;
            let p = eval_const(&args[1], "percentile")?;
            if !(0.0..=100.0).contains(&p) {
                return Err("percentile p must be between 0 and 100.".into());
            }
            num_expr(calc_quantile(xs, p / 100.0)?)
        }

        // ---- Finance / Economics ----
        "pmt" => {
            if !(3..=5).contains(&args.len()) {
                return Err("pmt(rate, nper, pv[, fv[, type]]) expects 3 to 5 arguments.".into());
            }
            let r = eval_const(&args[0], "pmt")?;
            let n = eval_const(&args[1], "pmt")?;
            let pv = eval_const(&args[2], "pmt")?;
            let fv = args.get(3).map_or(Ok(0.0), |e| eval_const(e, "pmt"))?;
            let ptype = args.get(4).map_or(Ok(0.0), |e| eval_const(e, "pmt"))?;
            if n == 0.0 {
                return Err("pmt requires nper != 0.".into());
            }
            let val = if r.abs() < 1e-12 {
                -(pv + fv) / n
            } else {
                let g = (1.0 + r).powf(n);
                -(pv * g + fv) * r / ((1.0 + r * ptype) * (g - 1.0))
            };
            num_expr(val)
        }
        "fv" => {
            if !(3..=5).contains(&args.len()) {
                return Err("fv(rate, nper, pmt[, pv[, type]]) expects 3 to 5 arguments.".into());
            }
            let r = eval_const(&args[0], "fv")?;
            let n = eval_const(&args[1], "fv")?;
            let pmt = eval_const(&args[2], "fv")?;
            let pv = args.get(3).map_or(Ok(0.0), |e| eval_const(e, "fv"))?;
            let ptype = args.get(4).map_or(Ok(0.0), |e| eval_const(e, "fv"))?;
            let val = if r.abs() < 1e-12 {
                -(pv + pmt * n)
            } else {
                let g = (1.0 + r).powf(n);
                -(pv * g + pmt * (1.0 + r * ptype) * (g - 1.0) / r)
            };
            num_expr(val)
        }
        "pv" => {
            if !(3..=5).contains(&args.len()) {
                return Err("pv(rate, nper, pmt[, fv[, type]]) expects 3 to 5 arguments.".into());
            }
            let r = eval_const(&args[0], "pv")?;
            let n = eval_const(&args[1], "pv")?;
            let pmt = eval_const(&args[2], "pv")?;
            let fv = args.get(3).map_or(Ok(0.0), |e| eval_const(e, "pv"))?;
            let ptype = args.get(4).map_or(Ok(0.0), |e| eval_const(e, "pv"))?;
            let val = if r.abs() < 1e-12 {
                -(fv + pmt * n)
            } else {
                let g = (1.0 + r).powf(n);
                -(fv + pmt * (1.0 + r * ptype) * (g - 1.0) / r) / g
            };
            num_expr(val)
        }
        "nper" => {
            if !(3..=5).contains(&args.len()) {
                return Err("nper(rate, pmt, pv[, fv[, type]]) expects 3 to 5 arguments.".into());
            }
            let r = eval_const(&args[0], "nper")?;
            let pmt = eval_const(&args[1], "nper")?;
            let pv = eval_const(&args[2], "nper")?;
            let fv = args.get(3).map_or(Ok(0.0), |e| eval_const(e, "nper"))?;
            let ptype = args.get(4).map_or(Ok(0.0), |e| eval_const(e, "nper"))?;
            let val = if r.abs() < 1e-12 {
                if pmt == 0.0 {
                    return Err("nper requires pmt != 0 when rate is 0.".into());
                }
                -(pv + fv) / pmt
            } else {
                let num = pmt * (1.0 + r * ptype) - fv * r;
                let den = pmt * (1.0 + r * ptype) + pv * r;
                if num / den <= 0.0 || 1.0 + r <= 0.0 {
                    return Err("nper has no real solution for these inputs.".into());
                }
                (num / den).ln() / (1.0 + r).ln()
            };
            num_expr(val)
        }
        "rate" => {
            if !(3..=5).contains(&args.len()) {
                return Err("rate(nper, pmt, pv[, fv[, type]]) expects 3 to 5 arguments.".into());
            }
            let n = eval_const(&args[0], "rate")?;
            let pmt = eval_const(&args[1], "rate")?;
            let pv = eval_const(&args[2], "rate")?;
            let fv = args.get(3).map_or(Ok(0.0), |e| eval_const(e, "rate"))?;
            let ptype = args.get(4).map_or(Ok(0.0), |e| eval_const(e, "rate"))?;
            num_expr(solve_rate(n, pmt, pv, fv, ptype)?)
        }
        "npv" => {
            if args.len() < 2 {
                return Err("npv(rate, [cf1, cf2, ...]) expects rate and cash flows.".into());
            }
            let r = eval_const(&args[0], "npv")?;
            let cfs = eval_const_list(&args[1..], "npv")?;
            let val: f64 = cfs
                .iter()
                .enumerate()
                .map(|(i, &cf)| cf / (1.0 + r).powi((i + 1) as i32))
                .sum();
            num_expr(val)
        }
        "irr" => {
            let cfs = eval_const_list(&args, "irr")?;
            num_expr(solve_irr(&cfs)?)
        }
        "eff" | "effective_rate" => {
            if args.len() != 2 {
                return Err("eff(nom_rate, periods) expects 2 arguments.".into());
            }
            let nom = eval_const(&args[0], "eff")?;
            let n = eval_const(&args[1], "eff")?;
            if n <= 0.0 {
                return Err("eff requires periods > 0.".into());
            }
            num_expr((1.0 + nom / n).powf(n) - 1.0)
        }
        "nom" | "nominal_rate" => {
            if args.len() != 2 {
                return Err("nom(eff_rate, periods) expects 2 arguments.".into());
            }
            let eff = eval_const(&args[0], "nom")?;
            let n = eval_const(&args[1], "nom")?;
            if n <= 0.0 || 1.0 + eff <= 0.0 {
                return Err("nom requires periods > 0 and eff_rate > -1.".into());
            }
            num_expr(n * ((1.0 + eff).powf(1.0 / n) - 1.0))
        }

        _ => Ok(Expr(op, args)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::calculator::expression::Scope;

    #[test]
    fn decimal_literals_reach_precision_requests_without_float_rounding() {
        let scope = Scope::default();
        let input = scope.compile("N(2.1-2,30)").unwrap();
        let difference = &input.expr.1[0];
        assert_eq!(exact_constant(difference), decimal("0.1"));
        assert_eq!(difference.1[0].0, "/");
        for n in ["1.234567e-400", "1e400", "1e-320"] {
            let expr = scope.compile(n).unwrap().expr;
            assert_eq!(exact_constant(&expr), decimal(n));
            assert_ne!(expr.0, n);
        }
        assert!(scope.compile("N(1e-900000,50)").is_err());
    }

    #[test]
    fn nested_distribution_arguments_obey_the_expansion_limit() {
        let scope = Scope::default();
        let mut formula = "x".to_owned();
        for _ in 0..12 {
            formula = format!("poissonpdf(1,{formula})");
        }
        assert!(scope.compile(&formula).err().unwrap().contains("complex"));
        assert!(scope.interpret_plain(&formula).error.is_some());
    }

    #[test]
    fn small_probabilities_survive_lowering_and_trials_are_integral() {
        let scope = Scope::default();
        for (input, expected) in [
            ("binomcdf(0,100,0.5)", 2_f64.powi(-100)),
            ("binomcdf(0,1,1-10^-20)", 1e-20),
            ("binomcdf(0,2,1-10^-50)", 1e-100),
            ("binomcdf(1-10^-20,2,0.5)", 0.25),
            ("poissoncdf(1-10^-20,1)", (-1_f64).exp()),
            ("binompdf(0,1,1-10^-20)", 1e-20),
            ("binompdf(0,1,0.99999999999999999999)", 1e-20),
            ("poissoncdf(0,40)", (-40_f64).exp()),
        ] {
            let expr = scope.compile(input).unwrap().expr;
            assert_eq!(check::value(&expr, "", 0.), Some(expected), "{input}");
        }
        for function in ["binompdf", "binomcdf"] {
            for args in ["0,2.2,0.5", "0,2.00000000000000001,0.5", "0,1,1+10^-20"] {
                assert!(scope.compile(&format!("{function}({args})")).is_err());
            }
        }
    }

    #[test]
    fn discrete_probability_masses_respect_their_support_and_endpoints() {
        let scope = Scope::default();
        for (input, expected) in [
            ("poissonpdf(0,0)", 1.),
            ("poissonpdf(1,0)", 0.),
            ("poissonpdf(-1,2)", 0.),
            ("binompdf(0,0,0)", 1.),
            ("binompdf(2,2,1)", 1.),
            ("binompdf(3,2,0.5)", 0.),
            ("binompdf(0,2,1)", 0.),
        ] {
            let expr = scope.compile(input).unwrap().expr;
            assert_eq!(check::value(&expr, "", 0.), Some(expected), "{input}");
        }
        for input in ["binompdf(1.2,10,0.5)", "poissonpdf(1.5,2)"] {
            assert!(scope.compile(input).is_err(), "{input}");
        }
    }

    #[test]
    fn cdf_accumulates_representable_tails_even_when_the_first_term_underflows() {
        let scope = Scope::default();
        // Reference sums evaluated independently with 80-digit decimal arithmetic.
        for (input, expected) in [
            ("poissoncdf(500,800)", 2.796425356971385e-30),
            ("poissoncdf(500,1000)", 8.30383406699052e-69),
            ("poissoncdf(500,500)", 0.5118911216987514),
            ("binomcdf(250,500,0.95)", 1.8365915252399646e-182),
            ("binomcdf(470,500,0.9999)", 1.380994588116683e-72),
            ("binomcdf(1,2,1-10^-310)", 2e-310),
            ("binomcdf(1,2,1-1e-310)", 2e-310),
        ] {
            let expr = scope.compile(input).unwrap().expr;
            let actual = check::value(&expr, "", 0.).unwrap();
            assert!(
                (actual / expected - 1.).abs() < 1e-11,
                "{input} gave {actual}"
            );
        }
        for input in [
            "poissoncdf(0,800)",
            "poissoncdf(-1,-1)",
            "binomcdf(0,500,0.99)",
            "binomcdf(0,1,1-10^-400)",
        ] {
            assert!(scope.compile(input).is_err(), "{input}");
        }
    }

    #[test]
    fn bitwise_operations_require_integers_and_preview_without_wrapping() {
        let scope = Scope::default();
        for input in [
            "2.9 << 2",
            "-1.00000000000000001 >> 1",
            "1 << (1+10^-20)",
            "1 << (1+10^-100)",
            "1.00000000000000001 & 1",
            "5.5 & 3",
            "1 >> -2",
            "1 << 4097",
            "~(1/2)",
            "bitnot(1,2)",
        ] {
            assert!(scope.compile(input).is_err(), "{input}");
            assert!(scope.interpret_plain(input).error.is_some(), "{input}");
        }
        for (input, expected) in [
            ("3.0 >> 1", 1.),
            ("(3.5 - 0.5) & 1", 1.),
            ("-5 >> 1", -3.),
            ("(2^45) << 40", 2_f64.powi(85)),
        ] {
            let expr = scope.compile(input).unwrap().expr;
            assert_eq!(check::value(&expr, "", 0.), Some(expected), "{input}");
        }
    }

    #[test]
    fn statistics_distributions_and_edge_cases() {
        let scope = Scope::default();

        assert_eq!(
            check::value(&scope.compile("median(3, 1, 2)").unwrap().expr, "", 0.0),
            Some(2.0)
        );
        assert_eq!(
            check::value(
                &scope.compile("median([1, 2, 3, 4])").unwrap().expr,
                "",
                0.0
            ),
            Some(2.5)
        );
        assert_eq!(
            check::value(&scope.compile("mode([1, 2, 2, 3])").unwrap().expr, "", 0.0),
            Some(2.0)
        );
        assert!(
            (check::value(
                &scope
                    .compile("stdev([2, 4, 4, 4, 5, 5, 7, 9])")
                    .unwrap()
                    .expr,
                "",
                0.0
            )
            .unwrap()
                - 2.138089935299395)
                .abs()
                < 1e-9
        );
        assert!(
            (check::value(
                &scope
                    .compile("quantile([1, 2, 3, 4, 5], 0.25)")
                    .unwrap()
                    .expr,
                "",
                0.0
            )
            .unwrap()
                - 2.0)
                .abs()
                < 1e-12
        );
        assert!(
            (check::value(
                &scope
                    .compile("percentile([10, 20, 30, 40], 50)")
                    .unwrap()
                    .expr,
                "",
                0.0
            )
            .unwrap()
                - 25.0)
                .abs()
                < 1e-12
        );
        assert!(
            (check::value(
                &scope.compile("corr([1, 2, 3], [2, 4, 6])").unwrap().expr,
                "",
                0.0
            )
            .unwrap()
                - 1.0)
                .abs()
                < 1e-12
        );
        let lr = scope.compile("linreg([1, 2, 3], [3, 5, 7])").unwrap().expr;
        assert_eq!(lr.0, "list");
        assert!((check::value(&lr.1[0], "", 0.0).unwrap() - 2.0).abs() < 1e-12);
        assert!((check::value(&lr.1[1], "", 0.0).unwrap() - 1.0).abs() < 1e-12);
        assert!((check::value(&lr.1[2], "", 0.0).unwrap() - 1.0).abs() < 1e-12);

        assert!(
            (check::value(&scope.compile("binomcdf(1, 3, 0.5)").unwrap().expr, "", 0.0).unwrap()
                - 0.5)
                .abs()
                < 1e-12
        );
        assert!(scope.compile("median([])").is_err());
        assert!(scope.compile("normpdf(0, 0, -1)").is_err());
        assert!(scope.compile("cov([1, 2], [1, 2, 3])").is_err());
    }

    #[test]
    fn finance_functions_and_edge_cases() {
        let scope = Scope::default();

        // Monthly payment on $200k 30yr @ 5% APR ≈ -1073.64
        let pmt = check::value(
            &scope.compile("pmt(0.05/12, 360, 200000)").unwrap().expr,
            "",
            0.0,
        )
        .unwrap();
        assert!((pmt + 1073.643246).abs() < 1e-4, "{pmt}");

        // Zero interest rate edge case
        let pmt0 = check::value(&scope.compile("pmt(0, 10, 1000)").unwrap().expr, "", 0.0).unwrap();
        assert!((pmt0 + 100.0).abs() < 1e-12);

        let eff = check::value(&scope.compile("eff(0.12, 12)").unwrap().expr, "", 0.0).unwrap();
        assert!((eff - 0.12682503).abs() < 1e-6);

        let irr =
            check::value(&scope.compile("irr([-100, 60, 60])").unwrap().expr, "", 0.0).unwrap();
        assert!((irr - 0.130662386).abs() < 1e-5, "{irr}");

        // Missing sign change rejected
        assert!(scope.compile("irr([100, 50, 50])").is_err());
    }
}
