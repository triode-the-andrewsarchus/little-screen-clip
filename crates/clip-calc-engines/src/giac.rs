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
        _ if variable(s) || s.parse::<f64>().is_ok_and(f64::is_finite) => s.into(),
        _ => return Err(format!("Unknown symbol {s}")),
    })
}
fn variable(s: &str) -> bool {
    s.len() == 1 && s.as_bytes()[0].is_ascii_lowercase()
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
fn render(Expr(op, children): &Expr) -> Result<String> {
    if children.is_empty() {
        return atom(op);
    }
    let args = children.iter().map(render).collect::<Result<Vec<_>>>()?;
    let body = args.join(",");
    Ok(match (op.as_str(), args.as_slice()) {
        ("list", _) => format!("[{body}]"),
        ("neg", [x]) => format!("(-{x})"),
        ("==", [a, b]) => format!("({a}={b})"),
        ("+" | "-" | "*" | "/" | "^", [a, b]) => format!("({a}{op}{b})"),
        ("matrix" | "vector", [x]) => x.clone(),
        ("integrate" | "integral", [f, b]) if children[1].0 == "list" => {
            format!("integrate({f},{})", &b[1..b.len() - 1])
        }
        ("log", [x, base]) => format!("(ln({x})/ln({base}))"),
        _ => format!("{}({body})", operation(op)?),
    })
}
fn evaluate(req: Request) -> Result<Value> {
    let ctx = Context::new();
    let code = render(&req.expr)?;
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
