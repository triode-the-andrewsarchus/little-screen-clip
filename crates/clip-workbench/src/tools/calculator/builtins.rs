//! Built-in Statistics, Distributions, Finance/Economics, and Number-Theory/Combinatorics
//! function lowering into validated algebraic/native ASTs for multi-engine evaluation.

use super::{Result, check, expression::Expr};

fn num_expr(v: f64) -> Result<Expr> {
    if !v.is_finite() {
        return Err("Numerical calculation overflowed or produced an invalid value.".into());
    }
    let clean = if v == 0.0 { 0.0 } else { v };
    Ok(Expr(format!("{clean:.15}"), vec![]))
}

fn eval_const(e: &Expr, ctx: &str) -> Result<f64> {
    check::value(e, "", 0.0)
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

/// Recursively lower built-in statistics, distribution, finance, and number-theory aliases.
pub(super) fn lower_builtins(expr: Expr) -> Result<Expr> {
    if expr.1.is_empty() {
        return Ok(expr);
    }
    let op = expr.0;
    let args: Vec<Expr> = expr
        .1
        .into_iter()
        .map(lower_builtins)
        .collect::<Result<Vec<_>>>()?;

    match op.as_str() {
        // ---- Number Theory & Combinatorics ----
        "nPr" | "npr" | "perm" => {
            if args.len() != 2 {
                return Err("perm(n, k) expects 2 arguments.".into());
            }
            Ok(Expr("perm".into(), args))
        }
        "nCr" | "ncr" | "comb" => {
            if args.len() != 2 {
                return Err("comb(n, k) expects 2 arguments.".into());
            }
            Ok(Expr("binomial".into(), args))
        }
        "phi" => {
            if args.len() != 1 {
                return Err("phi(n) expects 1 argument.".into());
            }
            Ok(Expr("totient".into(), args))
        }
        "primefactors" => {
            if args.len() != 1 {
                return Err("primefactors(n) expects 1 argument.".into());
            }
            Ok(Expr("factorint".into(), args))
        }
        "isprime" | "nextprime" | "totient" => {
            if args.len() != 1 {
                return Err(format!("{op}(n) expects 1 argument."));
            }
            Ok(Expr(op, args))
        }
        "modpow" => {
            if args.len() != 3 {
                return Err("modpow(a, e, m) expects 3 arguments.".into());
            }
            Ok(Expr("modpow".into(), args))
        }
        "modinv" => {
            if args.len() != 2 {
                return Err("modinv(a, m) expects 2 arguments.".into());
            }
            Ok(Expr("modinv".into(), args))
        }

        // ---- Distributions (exact closed-form ASTs for 3-engine agreement) ----
        "normpdf" => {
            let (x, mu, sigma) = match args.as_slice() {
                [x] => (
                    x.clone(),
                    Expr("0".into(), vec![]),
                    Expr("1".into(), vec![]),
                ),
                [x, mu, sigma] => {
                    if let Some(s) = check::value(sigma, "", 0.0)
                        && s <= 0.0
                    {
                        return Err("normpdf requires sigma > 0.".into());
                    }
                    (x.clone(), mu.clone(), sigma.clone())
                }
                _ => return Err("normpdf(x[, mu, sigma]) expects 1 or 3 arguments.".into()),
            };
            let z = Expr(
                "/".into(),
                vec![Expr("-".into(), vec![x, mu]), sigma.clone()],
            );
            let exp_arg = Expr(
                "neg".into(),
                vec![Expr(
                    "/".into(),
                    vec![
                        Expr("^".into(), vec![z, Expr("2".into(), vec![])]),
                        Expr("2".into(), vec![]),
                    ],
                )],
            );
            let denom = Expr(
                "*".into(),
                vec![
                    sigma,
                    Expr(
                        "sqrt".into(),
                        vec![Expr(
                            "*".into(),
                            vec![Expr("2".into(), vec![]), Expr("pi".into(), vec![])],
                        )],
                    ),
                ],
            );
            Ok(Expr(
                "/".into(),
                vec![Expr("exp".into(), vec![exp_arg]), denom],
            ))
        }
        "normcdf" => {
            let (x, mu, sigma) = match args.as_slice() {
                [x] => (
                    x.clone(),
                    Expr("0".into(), vec![]),
                    Expr("1".into(), vec![]),
                ),
                [x, mu, sigma] => {
                    if let Some(s) = check::value(sigma, "", 0.0)
                        && s <= 0.0
                    {
                        return Err("normcdf requires sigma > 0.".into());
                    }
                    (x.clone(), mu.clone(), sigma.clone())
                }
                _ => return Err("normcdf(x[, mu, sigma]) expects 1 or 3 arguments.".into()),
            };
            let denom = Expr(
                "*".into(),
                vec![sigma, Expr("sqrt".into(), vec![Expr("2".into(), vec![])])],
            );
            let z = Expr("/".into(), vec![Expr("-".into(), vec![x, mu]), denom]);
            Ok(Expr(
                "/".into(),
                vec![
                    Expr(
                        "+".into(),
                        vec![Expr("1".into(), vec![]), Expr("erf".into(), vec![z])],
                    ),
                    Expr("2".into(), vec![]),
                ],
            ))
        }
        "binompdf" => {
            if args.len() != 3 {
                return Err("binompdf(k, n, p) expects 3 arguments.".into());
            }
            let (k, n, p) = (&args[0], &args[1], &args[2]);
            if let Some(pv) = check::value(p, "", 0.0)
                && !(0.0..=1.0).contains(&pv)
            {
                return Err("binompdf requires 0 <= p <= 1.".into());
            }
            if let Some(nv) = check::value(n, "", 0.0)
                && nv < 0.0
            {
                return Err("binompdf requires n >= 0.".into());
            }
            let q = Expr("-".into(), vec![Expr("1".into(), vec![]), p.clone()]);
            let bin = Expr("binomial".into(), vec![n.clone(), k.clone()]);
            Ok(Expr(
                "*".into(),
                vec![
                    Expr(
                        "*".into(),
                        vec![bin, Expr("^".into(), vec![p.clone(), k.clone()])],
                    ),
                    Expr(
                        "^".into(),
                        vec![q, Expr("-".into(), vec![n.clone(), k.clone()])],
                    ),
                ],
            ))
        }
        "binomcdf" => {
            if args.len() != 3 {
                return Err("binomcdf(k, n, p) expects 3 arguments.".into());
            }
            let kv = eval_const(&args[0], "binomcdf")?;
            let nv = eval_const(&args[1], "binomcdf")?;
            let pv = eval_const(&args[2], "binomcdf")?;
            if !(0.0..=1.0).contains(&pv) {
                return Err("binomcdf requires 0 <= p <= 1.".into());
            }
            let k = kv.floor() as i64;
            let n = nv.round() as i64;
            if !(0..=500).contains(&n) {
                return Err("binomcdf requires integer 0 <= n <= 500.".into());
            }
            if k < 0 {
                return num_expr(0.0);
            }
            let k_hi = k.min(n);
            let mut sum = 0.0;
            for i in 0..=k_hi {
                let mut c = 1.0_f64;
                let r = i.min(n - i);
                for j in 0..r {
                    c = c * (n - j) as f64 / (j + 1) as f64;
                }
                sum += c * pv.powi(i as i32) * (1.0 - pv).powi((n - i) as i32);
            }
            num_expr(sum)
        }
        "poissonpdf" => {
            if args.len() != 2 {
                return Err("poissonpdf(k, lambda) expects 2 arguments.".into());
            }
            if let Some(lam) = check::value(&args[1], "", 0.0)
                && lam < 0.0
            {
                return Err("poissonpdf requires lambda >= 0.".into());
            }
            let (k, lam) = (args[0].clone(), args[1].clone());
            Ok(Expr(
                "/".into(),
                vec![
                    Expr(
                        "*".into(),
                        vec![
                            Expr("^".into(), vec![lam.clone(), k.clone()]),
                            Expr("exp".into(), vec![Expr("neg".into(), vec![lam])]),
                        ],
                    ),
                    Expr("factorial".into(), vec![k]),
                ],
            ))
        }
        "poissoncdf" => {
            if args.len() != 2 {
                return Err("poissoncdf(k, lambda) expects 2 arguments.".into());
            }
            let kv = eval_const(&args[0], "poissoncdf")?;
            let lam = eval_const(&args[1], "poissoncdf")?;
            if lam < 0.0 {
                return Err("poissoncdf requires lambda >= 0.".into());
            }
            let k = kv.floor() as i64;
            if k < 0 {
                return num_expr(0.0);
            }
            if k > 500 {
                return Err("poissoncdf supports k <= 500.".into());
            }
            let mut sum = 0.0;
            let mut term = (-lam).exp();
            for i in 0..=k {
                sum += term;
                term *= lam / (i + 1) as f64;
            }
            num_expr(sum)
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
