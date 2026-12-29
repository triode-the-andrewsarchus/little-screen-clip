//! Build Giac notation only from supported math nodes. A fresh context
//! isolates implicit assignments and the previous-answer history.
use clip_calc_engines::{Expr, Request, Result, expand_indexed, is_matrix_expr, render_arguments};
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
        "nthroot" => "surd",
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
    if children.is_empty() && !matches!(op.as_str(), "list" | "set") {
        return atom(op);
    }
    if op == "piecewise" {
        return render_piecewise(ctx, children);
    }
    if op.starts_with("indexed_") {
        let expanded = expand_indexed(op, children, |bound| eval_int_bound(ctx, bound))?;
        return render(ctx, &expanded);
    }
    let args = render_arguments(op, children, |c| render(ctx, c))?;
    if op == "limit" {
        let suffix = match children.as_slice() {
            [_, _] => "",
            [_, _, direction] if direction.1.is_empty() && direction.0 == "+" => ",1",
            [_, _, direction] if direction.1.is_empty() && direction.0 == "-" => ",-1",
            _ => return Err("Invalid limit direction".into()),
        };
        return Ok(format!("limit({}{suffix})", args.join(",")));
    }
    if op == "nintegrate" {
        return Ok(format!("evalf(integrate({}))", args.join(",")));
    }
    render_operation(op, children, &args)
}

fn render_operation(op: &str, children: &[Expr], args: &[String]) -> Result<String> {
    let body = args.join(",");
    Ok(match (op, args) {
        ("list", _) => format!("[{body}]"),
        ("set", _) => format!("set[{body}]"),
        ("neg", [x]) => format!("(-{x})"),
        ("not", [x]) => format!("(not {x})"),
        ("==", [a, b]) => format!("({a}={b})"),
        ("+" | "-" | "*" | "/" | "^" | "<" | "<=" | ">" | ">=" | "!=", [a, b]) => {
            format!("({a}{op}{b})")
        }
        ("and", [a, b]) => format!("({a} and {b})"),
        ("or", [a, b]) => format!("({a} or {b})"),
        ("matrix" | "vector", [x]) => x.clone(),
        ("union" | "intersect", _) => args
            .iter()
            .cloned()
            .reduce(|a, b| format!("({a} {op} {b})"))
            .ok_or("Expected set operands")?,
        ("set_diff", [a, b]) => format!("({a} minus {b})"),
        ("direct_sum", _) => {
            let fn_name = if children.iter().any(is_matrix_expr) {
                "diag"
            } else {
                "concat"
            };
            fold_left(fn_name, args)?
        }
        ("tensor_product", _) => fold_left("kron", args)?,
        ("log", [x, base]) => format!("(ln({x})/ln({base}))"),
        ("subst", [f, x, v]) if children[1].1.is_empty() => {
            if !variable(&children[1].0) {
                return Err("Expected a symbolic variable".into());
            }
            format!("subst({f},{x},({v}))")
        }
        _ => format!("{}({body})", operation(op)?),
    })
}
fn expr_has_variable(expr: &Expr) -> bool {
    if expr.1.is_empty() {
        return variable(&expr.0);
    }
    expr.1.iter().any(expr_has_variable)
}

fn evaluate(req: Request) -> Result<Value> {
    let ctx = Context::new();
    let code = if req.expr.0 == "==" && req.expr.1.len() == 2 && !expr_has_variable(&req.expr) {
        let lhs = render(&ctx, &req.expr.1[0])?;
        let rhs = render(&ctx, &req.expr.1[1])?;
        format!("evalb(({lhs})=({rhs}))")
    } else {
        render(&ctx, &req.expr)?
    };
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

#[test]
fn set_operators_use_giac_infix_syntax_and_preserve_negative_bases() {
    let ctx = Context::new();
    let atom = |name: &str| Expr(name.into(), vec![]);
    let set = |name| Expr("set".into(), vec![atom(name)]);
    for (op, expected) in [
        ("union", "set[1,2]"),
        ("intersect", "set[1]"),
        ("set_diff", "set[2]"),
    ] {
        let expr = Expr(
            op.into(),
            vec![Expr("set".into(), vec![atom("1"), atom("2")]), set("1")],
        );
        let code = render(&ctx, &expr).unwrap();
        assert_eq!(ctx.eval(&code).unwrap().to_string(), expected);
    }
    assert_eq!(render(&ctx, &atom("set")).unwrap(), "set[]");
    let power = Expr("^".into(), vec![atom("i"), atom("2")]);
    let code = render(&ctx, &clip_calc_engines::subst_expr(&power, "i", "-2")).unwrap();
    assert_eq!(ctx.eval(&code).unwrap().to_string(), "4");
}
