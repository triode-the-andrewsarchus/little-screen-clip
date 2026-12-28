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
fn subst_expr(expr: &Expr, var: &str, val: i64) -> Expr {
    if expr.1.is_empty() && expr.0 == var {
        return Expr(val.to_string(), vec![]);
    }
    Expr(
        expr.0.clone(),
        expr.1.iter().map(|c| subst_expr(c, var, val)).collect(),
    )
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
        let f = render(ctx, &children[0])?;
        let var = render(ctx, &eq.1[0])?;
        let point = render(ctx, &eq.1[1])?;
        if children.len() == 2 {
            return Ok(format!("limit({f},{var},{point})"));
        }
        if children.len() == 3 && children[2].1.is_empty() {
            let d = match children[2].0.as_str() {
                "+" => 1,
                "-" => -1,
                other => return Err(format!("Unsupported limit direction {other}")),
            };
            return Ok(format!("limit({f},{var},{point},{d})"));
        }
    }
    match (op.as_str(), children.as_slice()) {
        (
            "indexed_union" | "indexed_intersect" | "indexed_direct_sum" | "indexed_tensor_product",
            [body, var, lo, hi],
        ) => {
            if !var.1.is_empty() || !variable(&var.0) {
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
            let expanded: Vec<Expr> = (a..=b).map(|k| subst_expr(body, &var.0, k)).collect();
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
        ("integrate" | "integral", [f, b]) if children[1].0 == "list" => {
            format!("integrate({f},{})", &b[1..b.len() - 1])
        }
        ("limit", [f, _]) if children[1].0 == "==" && children[1].1.len() == 2 => format!(
            "limit({f},{},{})",
            render(ctx, &children[1].1[0])?,
            render(ctx, &children[1].1[1])?
        ),
        ("limit", [f, _, dir])
            if children[1].0 == "=="
                && children[1].1.len() == 2
                && matches!(dir.as_str(), "+" | "-") =>
        {
            let d = if dir == "+" { 1 } else { -1 };
            format!(
                "limit({f},{},{},{d})",
                render(ctx, &children[1].1[0])?,
                render(ctx, &children[1].1[1])?
            )
        }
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
