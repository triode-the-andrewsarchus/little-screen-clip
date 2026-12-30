//! Build Giac notation only from supported math nodes. A fresh context
//! isolates implicit assignments and the previous-answer history.
use clip_calc_engines::{Expr, Request, Result, expand_indexed, is_matrix_expr, render_arguments};
use giacrs::context::Context;
use serde_json::Value;

fn atom(s: &str) -> Result<String> {
    Ok(match s {
        "pi" => "pi".into(),
        "e" => "exp(1)".into(),
        "i" | "I" => "i".into(),
        "oo" | "infinity" => "(+infinity)".into(),
        "true" => "true".into(),
        "false" => "false".into(),
        _ if variable(s) || clip_calc_engines::is_numeric_literal(s) => s.into(),
        _ => return Err(format!("Unknown symbol {s}")),
    })
}
fn variable(s: &str) -> bool {
    clip_calc_engines::is_variable(s)
}
fn operation(op: &str) -> Result<&str> {
    const ALLOWED: &str = "sin cos tan asin acos atan sinh cosh tanh log exp sqrt abs floor ceil round sign factorial binomial gcd lcm min max mean variance factor simplify expand solve integrate sum product det transpose inverse eigenvalues rref rank trace erf gamma limit bitand bitor bitxor perm isprime nextprime";
    Ok(match op {
        "nthroot" => "surd",
        "ln" => "log",
        "diff" | "derivative" => "diff",
        "sgn" => "sign",
        "integral" => "integrate",
        "simplify_full" => "simplify",
        "factorint" => "ifactor",
        "totient" => "euler",
        "modpow" => "powmod",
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
    if op == "dsolve" {
        return render_dsolve(ctx, children);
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
    if matches!(op.as_str(), "N" | "n") && children.len() == 2 {
        let digits = eval_int_bound(ctx, &children[1])?.clamp(1, 500);
        return Ok(format!("evalf({},{digits})", args[0]));
    }
    if matches!(op.as_str(), "shl" | "shr") && children.len() == 2 {
        let shift = eval_int_bound(ctx, &children[1])?;
        if !(0..=4096).contains(&shift) {
            return Err("Bit shift count must be between 0 and 4096".into());
        }
        return Ok(if op == "shl" {
            format!("(({})*(2^{shift}))", args[0])
        } else {
            format!("iquo(({}),(2^{shift}))", args[0])
        });
    }
    render_operation(op, children, &args)
}

fn render_ode_node(ctx: &Context, expr: &Expr, func: &str, ivar: &str) -> Result<String> {
    if expr.1.is_empty() {
        return atom(&expr.0);
    }
    if expr.0 == func && expr.1.len() == 1 && expr.1[0].1.is_empty() && expr.1[0].0 == ivar {
        return Ok(func.to_owned());
    }
    if matches!(expr.0.as_str(), "diff" | "derivative") && matches!(expr.1.len(), 2 | 3) {
        let target = &expr.1[0];
        let is_y = (target.0 == func && target.1.is_empty())
            || (target.0 == func
                && target.1.len() == 1
                && target.1[0].1.is_empty()
                && target.1[0].0 == ivar);
        if is_y {
            let order = if expr.1.len() == 3 {
                eval_int_bound(ctx, &expr.1[2])?
            } else {
                1
            };
            if !(1..=8).contains(&order) {
                return Err("ODE derivative order must be between 1 and 8".into());
            }
            return Ok(format!("{func}{}", "'".repeat(order as usize)));
        }
    }
    if expr.0 == "prime" && expr.1.len() == 2 {
        let target = &expr.1[0];
        let is_y = (target.0 == func && target.1.is_empty())
            || (target.0 == func
                && target.1.len() == 1
                && target.1[0].1.is_empty()
                && target.1[0].0 == ivar);
        if is_y {
            let order = eval_int_bound(ctx, &expr.1[1])?;
            if !(1..=8).contains(&order) {
                return Err("ODE derivative order must be between 1 and 8".into());
            }
            return Ok(format!("{func}{}", "'".repeat(order as usize)));
        }
    }
    let args = expr
        .1
        .iter()
        .map(|c| render_ode_node(ctx, c, func, ivar))
        .collect::<Result<Vec<_>>>()?;
    render_operation(&expr.0, &expr.1, &args)
}

fn render_ode_ic(ctx: &Context, ic: &Expr, func: &str) -> Result<String> {
    if ic.0 != "==" || ic.1.len() != 2 {
        return Err("Initial condition must be an equation".into());
    }
    let lhs = &ic.1[0];
    let rhs = render(ctx, &ic.1[1])?;
    if lhs.0 == func && lhs.1.len() == 1 {
        let pt = render(ctx, &lhs.1[0])?;
        return Ok(format!("{func}({pt})=({rhs})"));
    }
    if lhs.0 == "prime" && lhs.1.len() == 2 && lhs.1[0].0 == func && lhs.1[0].1.len() == 1 {
        let order = eval_int_bound(ctx, &lhs.1[1])?;
        if !(1..=8).contains(&order) {
            return Err("ODE derivative order must be between 1 and 8".into());
        }
        let pt = render(ctx, &lhs.1[0].1[0])?;
        return Ok(format!(
            "{func}{}({pt})=({rhs})",
            "'".repeat(order as usize)
        ));
    }
    Err("Initial condition must be of the form y(t0)=v or y'(t0)=v".into())
}

fn render_dsolve(ctx: &Context, children: &[Expr]) -> Result<String> {
    if !matches!(children.len(), 3 | 4) {
        return Err("dsolve expects (ode, func, ivar[, ics])".into());
    }
    let (ode, func, ivar) = (&children[0], &children[1], &children[2]);
    if !func.1.is_empty() || !variable(&func.0) || !ivar.1.is_empty() || !variable(&ivar.0) {
        return Err(
            "ODE dependent function and independent variable must be valid variables".into(),
        );
    }
    let ode_str = render_ode_node(ctx, ode, &func.0, &ivar.0)?;
    if children.len() == 4 {
        let ic_list = &children[3];
        if ic_list.0 != "list" {
            return Err("ODE initial conditions must be a list".into());
        }
        if !ic_list.1.is_empty() {
            let mut eqs = vec![ode_str];
            for ic in &ic_list.1 {
                eqs.push(render_ode_ic(ctx, ic, &func.0)?);
            }
            return Ok(format!(
                "desolve([{}],{},{})",
                eqs.join(","),
                ivar.0,
                func.0
            ));
        }
    }
    Ok(format!("desolve({ode_str},{},{})", ivar.0, func.0))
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
        ("tensor_product", _) => {
            // Giac leaves kron(A,B) symbolic. Build the matrix of blocks
            // A[i,j] * B in row-major order, evaluating each operand once.
            const KRONECKER: &str = "((calcLeft,calcRight)->blockmatrix(\
                rowdim(calcLeft),coldim(calcLeft),\
                map(flatten(calcLeft),calcEntry->calcEntry*calcRight)))";
            fold_left(KRONECKER, args)?
        }
        ("log", [x, base]) => format!("(ln({x})/ln({base}))"),
        ("bitnot", [x]) => format!("(-({x})-1)"),
        ("modinv", [a, m]) => format!("powmod({a},-1,{m})"),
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

// Giac uses doubles below 15 digits and can print only 12 significant
// places there. Request guard digits for all real scalar approximations.
fn precision_answer(ctx: &Context, arg: &Expr, precision: &Expr) -> Option<Value> {
    let digits = eval_int_bound(ctx, precision).ok()?.clamp(1, 500) as usize;
    let value = render(ctx, arg).ok()?;
    let working = clip_calc_engines::working_digits(&value, digits);
    let guarded = ctx
        .eval(&format!("evalf({value},{working})"))
        .ok()?
        .to_string();
    clip_calc_engines::precision_output(&guarded, digits, working)
}

fn evaluate(req: Request) -> Result<Value> {
    let ctx = Context::new();
    if let Some((arg, precision)) = req.explicit_precision()
        && let Some(number) = precision_answer(&ctx, arg, precision)
    {
        return Ok(number);
    }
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
    let warning = if ["undef", "integrate(", "limit(", "solve(", "desolve(", "?"]
        .iter()
        .any(|k| plain.contains(k))
    {
        "No conclusive result"
    } else {
        ""
    };
    Ok(req.finish(
        plain,
        latex,
        warning,
        || {
            ctx.eval("evalf(calcvalue)")
                .ok()
                .map(|v| v.to_string())
                .unwrap_or_default()
        },
        |x| {
            ctx.eval(&format!(
                "evalf(subst(calcvalue,{},({x:.14})))",
                req.variable
            ))
            .ok()
            .map(|v| v.to_string())
        },
    ))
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

#[test]
fn precision_retains_significant_digits_and_extreme_exponents() {
    let atom = |s: &str| Expr(s.into(), vec![]);
    let denominator = Expr("^".into(), vec![atom("10"), atom("400")]);
    let arg = Expr("/".into(), vec![atom("pi"), denominator]);
    let result = evaluate(Request {
        expr: Expr("N".into(), vec![arg, atom("6")]),
        variable: "x".into(),
        points: vec![],
    })
    .unwrap();
    assert_eq!(result["plain"], "3.14159e-400");
    assert_eq!(result["latex"], r"3.14159\times 10^{-400}");
    assert_eq!(result["approximation"], result["plain"]);
    assert_eq!(result["value"], Value::Null);
    let pi = evaluate(Request {
        expr: Expr("N".into(), vec![atom("pi"), atom("14")]),
        variable: "x".into(),
        points: vec![],
    })
    .unwrap();
    assert_eq!(pi["plain"], "3.1415926535898");
}

#[test]
fn matrix_tensor_product_evaluates_the_blocks_in_row_major_order() {
    let ctx = Context::new();
    let operands = ["[[1,2],[3,4]]".into(), "[[5,6],[7,8]]".into()];
    let code = render_operation("tensor_product", &[], &operands).unwrap();
    assert_eq!(
        ctx.eval(&code).unwrap().to_string(),
        "[[5,6,10,12],[7,8,14,16],[15,18,20,24],[21,24,28,32]]"
    );
}

#[test]
fn dsolve_renders_general_and_ivp_odes_for_giac() {
    let ctx = Context::new();
    let a = |s: &str| Expr(s.into(), vec![]);
    let yt = Expr("y".into(), vec![a("t")]);
    // y'' - 4*y' - 12*y = 3*exp(5*t)
    let ode = Expr(
        "==".into(),
        vec![
            Expr(
                "-".into(),
                vec![
                    Expr(
                        "-".into(),
                        vec![
                            Expr("diff".into(), vec![yt.clone(), a("t"), a("2")]),
                            Expr(
                                "*".into(),
                                vec![a("4"), Expr("diff".into(), vec![yt.clone(), a("t")])],
                            ),
                        ],
                    ),
                    Expr("*".into(), vec![a("12"), yt]),
                ],
            ),
            Expr(
                "*".into(),
                vec![
                    a("3"),
                    Expr("exp".into(), vec![Expr("*".into(), vec![a("5"), a("t")])]),
                ],
            ),
        ],
    );
    let general = Expr("dsolve".into(), vec![ode.clone(), a("y"), a("t")]);
    let g_code = render(&ctx, &general).unwrap();
    let g_out = ctx.eval(&g_code).unwrap().to_string();
    assert!(
        g_out.contains("exp(6*t)") && g_out.contains("exp(-2*t)"),
        "{g_out}"
    );

    let ics = Expr(
        "list".into(),
        vec![
            Expr("==".into(), vec![Expr("y".into(), vec![a("0")]), a("1")]),
            Expr(
                "==".into(),
                vec![
                    Expr("prime".into(), vec![Expr("y".into(), vec![a("0")]), a("1")]),
                    a("0"),
                ],
            ),
        ],
    );
    let ivp = Expr("dsolve".into(), vec![ode, a("y"), a("t"), ics]);
    let i_code = render(&ctx, &ivp).unwrap();
    let i_out = ctx.eval(&i_code).unwrap().to_string();
    assert!(
        i_out.contains("5/8") && i_out.contains("45/56") && i_out.contains("3*exp(5*t)/7"),
        "{i_out}"
    );
}
