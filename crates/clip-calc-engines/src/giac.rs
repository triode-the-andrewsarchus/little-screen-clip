//! Build Giac notation only from supported math nodes. A fresh context
//! isolates implicit assignments and the previous-answer history.
use clip_calc_engines::{Expr, Request, Result};
use giacrs::context::Context;
use serde_json::{Value, json};

fn atom(s: &str) -> Result<String> {
    Ok(match s {
        "pi" => "pi".into(),
        "e" => "exp(1)".into(),
        "i" | "I" => "i".into(),
        "oo" | "infinity" => "(+infinity)".into(),
        "true" => "true".into(),
        "false" => "false".into(),
        _ if variable(s) || s.parse::<f64>().is_ok_and(f64::is_finite) => s.into(),
        _ => return Err(format!("Unknown symbol {s}")),
    })
}
fn variable(s: &str) -> bool {
    clip_calc_engines::is_variable(s)
}
fn operation(op: &str) -> Result<&str> {
    const ALLOWED: &str = "sin cos tan asin acos atan sinh cosh tanh log exp sqrt abs floor ceil round sign factorial binomial gcd lcm min max mean variance factor simplify expand solve integrate sum product det transpose inverse eigenvalues rref rank trace erf gamma limit";
    Ok(match op {
        "ln" => "log",
        "diff" | "derivative" => "diff",
        "sgn" => "sign",
        "integral" => "integrate",
        "simplify_full" => "simplify",
        "n" | "N" => "evalf",
        "arcsin" => "asin",
        "arccos" => "acos",
        "arctan" => "atan",
        _ if ALLOWED.split_whitespace().any(|n| n == op) => op,
        _ => return Err(format!("Unsupported operation {op}")),
    })
}
fn fold_left(fn_name: &str, args: &[String]) -> Result<String> {
    let mut iter = args.iter();
    let first = iter
        .next()
        .ok_or_else(|| format!("{fn_name} requires at least one operand"))?
        .clone();
    Ok(iter.fold(first, |acc, item| format!("{fn_name}({acc},{item})")))
}
fn subst_expr(expr: &Expr, var: &str, replacement: &str) -> Expr {
    if expr.1.is_empty() {
        return if expr.0 == var {
            Expr(replacement.to_owned(), vec![])
        } else {
            expr.clone()
        };
    }
    match (expr.0.as_str(), expr.1.as_slice()) {
        (
            "sum"
            | "product"
            | "indexed_union"
            | "indexed_intersect"
            | "indexed_direct_sum"
            | "indexed_tensor_product",
            [body, v, lo, hi],
        ) if v.1.is_empty() && v.0 == var => {
            return Expr(
                expr.0.clone(),
                vec![
                    body.clone(),
                    v.clone(),
                    subst_expr(lo, var, replacement),
                    subst_expr(hi, var, replacement),
                ],
            );
        }
        ("integrate" | "integral" | "nintegrate", [body, v]) if v.1.is_empty() && v.0 == var => {
            return expr.clone();
        }
        ("integrate" | "integral" | "nintegrate", [body, v, lo, hi])
            if v.1.is_empty() && v.0 == var =>
        {
            return Expr(
                expr.0.clone(),
                vec![
                    body.clone(),
                    v.clone(),
                    subst_expr(lo, var, replacement),
                    subst_expr(hi, var, replacement),
                ],
            );
        }
        ("integrate" | "integral" | "nintegrate" | "plot", [body, list])
            if list.0 == "list"
                && list.1.len() == 3
                && list.1[0].1.is_empty()
                && list.1[0].0 == var =>
        {
            return Expr(
                expr.0.clone(),
                vec![
                    body.clone(),
                    Expr(
                        list.0.clone(),
                        vec![
                            list.1[0].clone(),
                            subst_expr(&list.1[1], var, replacement),
                            subst_expr(&list.1[2], var, replacement),
                        ],
                    ),
                ],
            );
        }
        ("diff" | "derivative", [body, v]) if v.1.is_empty() && v.0 == var => {
            return expr.clone();
        }
        ("diff" | "derivative", [body, v, order]) if v.1.is_empty() && v.0 == var => {
            return Expr(
                expr.0.clone(),
                vec![body.clone(), v.clone(), subst_expr(order, var, replacement)],
            );
        }
        ("limit", [body, eq, rest @ ..])
            if eq.0 == "==" && eq.1.len() == 2 && eq.1[0].1.is_empty() && eq.1[0].0 == var =>
        {
            let mut out = vec![
                body.clone(),
                Expr(
                    eq.0.clone(),
                    vec![eq.1[0].clone(), subst_expr(&eq.1[1], var, replacement)],
                ),
            ];
            out.extend(rest.iter().map(|c| subst_expr(c, var, replacement)));
            return Expr(expr.0.clone(), out);
        }
        ("solve", [eq, v]) if v.1.is_empty() && v.0 == var => {
            return expr.clone();
        }
        ("taylor", [body, v, pt, order]) if v.1.is_empty() && v.0 == var => {
            return Expr(
                expr.0.clone(),
                vec![
                    body.clone(),
                    v.clone(),
                    subst_expr(pt, var, replacement),
                    subst_expr(order, var, replacement),
                ],
            );
        }
        _ => {}
    }
    Expr(
        expr.0.clone(),
        expr.1
            .iter()
            .map(|c| subst_expr(c, var, replacement))
            .collect(),
    )
}
fn contains_atom(expr: &Expr, target: &str) -> bool {
    if expr.1.is_empty() {
        return expr.0 == target;
    }
    expr.1.iter().any(|c| contains_atom(c, target))
}
fn pick_safe_loop_var(body: &Expr, raw_var: &str) -> String {
    if !matches!(raw_var, "i" | "e") {
        return raw_var.to_owned();
    }
    for cand in [
        'k', 'j', 'm', 'n', 'p', 'q', 'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z',
    ] {
        let mut buf = [0u8; 1];
        let s = cand.encode_utf8(&mut buf);
        if !contains_atom(body, s) {
            return s.to_owned();
        }
    }
    for idx in 0..100 {
        let cand = format!("k{idx}");
        if !contains_atom(body, &cand) {
            return cand;
        }
    }
    "loopK0".into()
}
fn eval_int_bound(ctx: &Context, expr: &Expr) -> Result<i64> {
    let rendered = render(ctx, expr)?;
    let out = ctx
        .eval(&rendered)
        .map_err(|e| format!("{e:?}"))?
        .to_string();
    out.trim()
        .parse::<i64>()
        .map_err(|_| format!("Expected integer bound, got {out}"))
}
fn is_matrix_expr(expr: &Expr) -> bool {
    match expr.0.as_str() {
        "matrix" => true,
        "list" => !expr.1.is_empty() && expr.1.iter().all(|row| row.0 == "list"),
        "direct_sum" | "tensor_product" => expr.1.iter().any(is_matrix_expr),
        "indexed_direct_sum" | "indexed_tensor_product" => {
            expr.1.first().is_some_and(is_matrix_expr)
        }
        _ => false,
    }
}
fn render_piecewise(ctx: &Context, branches: &[Expr]) -> Result<String> {
    if branches.is_empty() {
        return Err("Piecewise requires at least one branch".into());
    }
    let mut parts = Vec::new();
    for (idx, branch) in branches.iter().enumerate() {
        if branch.0 != "branch" || branch.1.len() != 2 {
            return Err("Invalid piecewise branch".into());
        }
        let val = render(ctx, &branch.1[0])?;
        let cond = &branch.1[1];
        if cond.0 == "otherwise" && cond.1.is_empty() && idx + 1 == branches.len() {
            parts.push(val);
        } else {
            parts.push(render(ctx, cond)?);
            parts.push(val);
        }
    }
    Ok(format!("piecewise({})", parts.join(",")))
}
fn render(ctx: &Context, Expr(op, children): &Expr) -> Result<String> {
    if children.is_empty() {
        return atom(op);
    }
    if op == "piecewise" {
        return render_piecewise(ctx, children);
    }
    if op == "limit"
        && let Some(eq) = children.get(1)
        && eq.0 == "=="
        && eq.1.len() == 2
    {
        if !eq.1[0].1.is_empty() || !clip_calc_engines::is_loop_variable(&eq.1[0].0) {
            return Err("Expected valid limit variable".into());
        }
        let safe_var = pick_safe_loop_var(&children[0], &eq.1[0].0);
        let f = if safe_var == eq.1[0].0 {
            render(ctx, &children[0])?
        } else {
            render(ctx, &subst_expr(&children[0], &eq.1[0].0, &safe_var))?
        };
        let point = render(ctx, &eq.1[1])?;
        if children.len() == 2 {
            return Ok(format!("limit({f},{safe_var},{point})"));
        }
        if children.len() == 3 && children[2].1.is_empty() {
            let d = match children[2].0.as_str() {
                "+" => 1,
                "-" => -1,
                other => return Err(format!("Unsupported limit direction {other}")),
            };
            return Ok(format!("limit({f},{safe_var},{point},{d})"));
        }
    }
    if matches!(op.as_str(), "integrate" | "integral" | "nintegrate") {
        let wrap = |inner: String| {
            if op == "nintegrate" {
                format!("evalf({inner})")
            } else {
                inner
            }
        };
        match children.as_slice() {
            [body, var] if var.1.is_empty() && clip_calc_engines::is_loop_variable(&var.0) => {
                let safe_var = pick_safe_loop_var(body, &var.0);
                let f = if safe_var == var.0 {
                    render(ctx, body)?
                } else {
                    render(ctx, &subst_expr(body, &var.0, &safe_var))?
                };
                return Ok(wrap(format!("integrate({f},{safe_var})")));
            }
            [body, list]
                if list.0 == "list"
                    && list.1.len() == 3
                    && list.1[0].1.is_empty()
                    && clip_calc_engines::is_loop_variable(&list.1[0].0) =>
            {
                let var = &list.1[0];
                let safe_var = pick_safe_loop_var(body, &var.0);
                let f = if safe_var == var.0 {
                    render(ctx, body)?
                } else {
                    render(ctx, &subst_expr(body, &var.0, &safe_var))?
                };
                let lo = render(ctx, &list.1[1])?;
                let hi = render(ctx, &list.1[2])?;
                return Ok(wrap(format!("integrate({f},{safe_var},{lo},{hi})")));
            }
            [body, var, lo, hi]
                if var.1.is_empty() && clip_calc_engines::is_loop_variable(&var.0) =>
            {
                let safe_var = pick_safe_loop_var(body, &var.0);
                let f = if safe_var == var.0 {
                    render(ctx, body)?
                } else {
                    render(ctx, &subst_expr(body, &var.0, &safe_var))?
                };
                let a = render(ctx, lo)?;
                let b = render(ctx, hi)?;
                return Ok(wrap(format!("integrate({f},{safe_var},{a},{b})")));
            }
            _ => {}
        }
    }
    if matches!(op.as_str(), "diff" | "derivative") {
        match children.as_slice() {
            [body, var] if var.1.is_empty() && clip_calc_engines::is_loop_variable(&var.0) => {
                let safe_var = pick_safe_loop_var(body, &var.0);
                let f = if safe_var == var.0 {
                    render(ctx, body)?
                } else {
                    render(ctx, &subst_expr(body, &var.0, &safe_var))?
                };
                return Ok(format!("diff({f},{safe_var})"));
            }
            [body, var, order]
                if var.1.is_empty() && clip_calc_engines::is_loop_variable(&var.0) =>
            {
                let safe_var = pick_safe_loop_var(body, &var.0);
                let f = if safe_var == var.0 {
                    render(ctx, body)?
                } else {
                    render(ctx, &subst_expr(body, &var.0, &safe_var))?
                };
                let n = render(ctx, order)?;
                return Ok(format!("diff({f},{safe_var},{n})"));
            }
            _ => {}
        }
    }
    if matches!(op.as_str(), "sum" | "product")
        && let [body_expr, var_expr, lo_expr, hi_expr] = children.as_slice()
    {
        if !var_expr.1.is_empty() || !clip_calc_engines::is_loop_variable(&var_expr.0) {
            return Err("Expected valid loop variable".into());
        }
        let safe_var = pick_safe_loop_var(body_expr, &var_expr.0);
        let safe_body = if safe_var == var_expr.0 {
            render(ctx, body_expr)?
        } else {
            render(ctx, &subst_expr(body_expr, &var_expr.0, &safe_var))?
        };
        let lo = render(ctx, lo_expr)?;
        let hi = render(ctx, hi_expr)?;
        return Ok(format!("{op}({safe_body},{safe_var},{lo},{hi})"));
    }
    match (op.as_str(), children.as_slice()) {
        (
            "indexed_union" | "indexed_intersect" | "indexed_direct_sum" | "indexed_tensor_product",
            [body, var, lo, hi],
        ) => {
            if !var.1.is_empty() || !clip_calc_engines::is_loop_variable(&var.0) {
                return Err("Expected valid loop variable".into());
            }
            let a = eval_int_bound(ctx, lo)?;
            let b = eval_int_bound(ctx, hi)?;
            let limit = match op.as_str() {
                "indexed_tensor_product" => 10,
                "indexed_direct_sum" => 32,
                _ => 64,
            };
            if b.checked_sub(a).is_none_or(|d| d > limit) {
                return Err(format!(
                    "Indexed range {a}..{b} is empty or exceeds {limit}"
                ));
            }
            let expanded: Vec<Expr> = (a..=b)
                .map(|k| subst_expr(body, &var.0, &k.to_string()))
                .collect();
            let base_op = match op.as_str() {
                "indexed_union" => "union",
                "indexed_intersect" => "intersect",
                "indexed_direct_sum" => "direct_sum",
                _ => "tensor_product",
            };
            return render(ctx, &Expr(base_op.into(), expanded));
        }
        _ => {}
    }
    let args = children
        .iter()
        .map(|c| render(ctx, c))
        .collect::<Result<Vec<_>>>()?;
    let body = args.join(",");
    Ok(match (op.as_str(), args.as_slice()) {
        ("list", _) => format!("[{body}]"),
        ("set", _) => {
            if args.is_empty() {
                "set[]".into()
            } else {
                format!("set[{body}]")
            }
        }
        ("neg", [x]) => format!("(-{x})"),
        ("not", [x]) => format!("(not {x})"),
        ("==", [a, b]) => format!("({a}={b})"),
        ("+" | "-" | "*" | "/" | "^" | "<" | "<=" | ">" | ">=" | "!=", [a, b]) => {
            format!("({a}{op}{b})")
        }
        ("and", [a, b]) => format!("({a} and {b})"),
        ("or", [a, b]) => format!("({a} or {b})"),
        ("matrix" | "vector", [x]) => x.clone(),
        ("union", _) => fold_left("union", &args)?,
        ("intersect", _) => fold_left("intersect", &args)?,
        ("set_diff", [a, b]) => format!("minus({a},{b})"),
        ("direct_sum", _) => {
            let fn_name = if children.iter().any(is_matrix_expr) {
                "diag"
            } else {
                "concat"
            };
            fold_left(fn_name, &args)?
        }
        ("tensor_product", _) => fold_left("kron", &args)?,
        ("log", [x, base]) => format!("(ln({x})/ln({base}))"),
        _ => format!("{}({body})", operation(op)?),
    })
}
fn evaluate(req: Request) -> Result<Value> {
    let ctx = Context::new();
    let code = render(&ctx, &req.expr)?;
    let plain = ctx
        .eval(&format!("calcvalue:={code}"))
        .map_err(|e| format!("{e:?}"))?
        .to_string();
    if plain.len() > 16384 {
        return Err("Result is too large".into());
    }
    let latex = ctx.eval("latex(calcvalue)").ok().and_then(|v| {
        let text = v.to_string();
        Some(text.strip_prefix('"')?.strip_suffix('"')?.to_owned())
    });
    let numeric = |s: &str| {
        ctx.eval(s)
            .ok()?
            .to_string()
            .parse::<f64>()
            .ok()
            .filter(|x| x.is_finite())
    };
    let decimal = ctx
        .eval("evalf(calcvalue)")
        .ok()
        .map(|v| v.to_string())
        .unwrap_or_default();
    let value = decimal.parse::<f64>().ok().filter(|v| v.is_finite());
    let approximation = clip_calc_engines::decimal_output(&decimal, &req.variable);
    let mut samples = vec![];
    if value.is_none() && variable(&req.variable) {
        for x in req.points.into_iter().take(20) {
            samples.push(numeric(&format!(
                "evalf(subst(calcvalue,{},({x:.14})))",
                req.variable
            )));
        }
    }
    let warning = if ["undef", "integrate(", "limit(", "solve(", "?"]
        .iter()
        .any(|k| plain.contains(k))
    {
        "No conclusive result"
    } else {
        ""
    };
    Ok(
        json!({"plain":plain,"latex":latex,"value":value,"approximation":approximation,"samples":samples,"warning":warning}),
    )
}
fn main() -> std::io::Result<()> {
    clip_calc_engines::start(evaluate)
}
