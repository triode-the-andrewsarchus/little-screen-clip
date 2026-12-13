//! Line-oriented calculator sidecar. Only emit Wolfram syntax from typed,
//! allow-listed math operations. Never splice raw calculator source into it.
use clip_calc_engines::{Expr, Request, Result};
use serde_json::{Value, json};
trait Wolfram {
    fn wolfram(&self) -> Result<String>;
}
fn main() -> std::io::Result<()> {
    clip_calc_engines::start(evaluate)
}
fn symbol(s: &str) -> Result<String> {
    match s {
        "pi" => Ok("Pi".into()),
        "e" => Ok("E".into()),
        "oo" | "infinity" => Ok("Infinity".into()),
        "i" | "I" => Ok("I".into()),
        _ if s.len() == 1 && s.as_bytes()[0].is_ascii_lowercase() => Ok(s.into()),
        _ if s.parse::<f64>().is_ok_and(f64::is_finite) => Ok(s.replace(['E', 'e'], "*^")),
        _ => Err(format!("Unknown symbol {s}")),
    }
}
fn function(op: &str) -> Result<&'static str> {
    Ok(match op {
        "sin" => "Sin",
        "cos" => "Cos",
        "tan" => "Tan",
        "asin" | "arcsin" => "ArcSin",
        "acos" | "arccos" => "ArcCos",
        "atan" | "arctan" => "ArcTan",
        "sinh" => "Sinh",
        "cosh" => "Cosh",
        "tanh" => "Tanh",
        "log" | "ln" => "Log",
        "exp" => "Exp",
        "sqrt" => "Sqrt",
        "abs" => "Abs",
        "floor" => "Floor",
        "ceil" => "Ceiling",
        "round" => "Round",
        "sign" | "sgn" => "Sign",
        "factorial" => "Factorial",
        "binomial" => "Binomial",
        "gcd" => "GCD",
        "lcm" => "LCM",
        "min" => "Min",
        "max" => "Max",
        "len" => "Length",
        "mean" => "Mean",
        "variance" => "Variance",
        "factor" => "Factor",
        "simplify" | "simplify_full" => "FullSimplify",
        "expand" => "Expand",
        "solve" => "Solve",
        "derivative" | "diff" => "D",
        "integrate" | "integral" => "Integrate",
        "nintegrate" => "NIntegrate",
        "N" | "n" => "N",
        "det" => "Det",
        "transpose" => "Transpose",
        "inverse" => "Inverse",
        "eigenvalues" => "Eigenvalues",
        "rref" => "RowReduce",
        "rank" => "MatrixRank",
        "trace" => "Tr",
        "erf" => "Erf",
        "gamma" => "Gamma",
        "mod" => "Mod",
        _ => return Err(format!("Unsupported operation {op}")),
    })
}
impl Wolfram for Expr {
    fn wolfram(&self) -> Result<String> {
        let Expr(op, children) = self;
        if children.is_empty() {
            return symbol(op);
        }
        let args = children
            .iter()
            .map(Self::wolfram)
            .collect::<Result<Vec<_>>>()?;
        let body = args.join(",");
        Ok(match (op.as_str(), args.as_slice()) {
            ("list", _) => format!("{{{body}}}"),
            ("neg", [x]) => format!("(-{x})"),
            ("+" | "-" | "*" | "/" | "^" | "==", [a, b]) => format!("({a}{op}{b})"),
            ("matrix" | "vector", [x]) => x.clone(),
            ("sum" | "product", [expr, var, lo, hi]) => format!(
                "{}[{expr},{{{var},{lo},{hi}}}]",
                if op == "sum" { "Sum" } else { "Product" }
            ),
            ("sum", [x]) => format!("Total[{x}]"),
            ("derivative" | "diff", [f, x, n]) => format!("D[{f},{{{x},{n}}}]"),
            ("integrate" | "nintegrate", [f, x, a, b]) => {
                format!("{}[{f},{{{x},{a},{b}}}]", function(op)?)
            }
            ("limit", [f, _]) if children[1].0 == "==" && children[1].1.len() == 2 => format!(
                "Limit[{f},{}->{}]",
                children[1].1[0].wolfram()?,
                children[1].1[1].wolfram()?
            ),
            ("taylor", [f, x, a, n]) => format!("Normal[Series[{f},{{{x},{a},{n}}}]]"),
            ("log", [x, base]) => format!("Log[{base},{x}]"),
            _ => format!("{}[{body}]", function(op)?),
        })
    }
}
fn numeric(code: &str) -> Option<f64> {
    woxi::interpret(&format!("N[{code}]"))
        .ok()?
        .replace("*^", "e")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}
fn evaluate(req: Request) -> Result<Value> {
    woxi::clear_state();
    let code = req.expr.wolfram()?;
    let result =
        woxi::interpret_with_stdout(&format!("calcValue=({code})")).map_err(|e| e.to_string())?;
    if result.result.len() > 16384 {
        return Err("Result is too large".into());
    }
    let mut warnings = result.warnings;
    if [
        "Integrate[",
        "Limit[",
        "Solve[",
        "Indeterminate",
        "NIntegrate[",
        "ComplexInfinity",
        "D[",
    ]
    .iter()
    .any(|s| result.result.contains(s))
    {
        // N[an unevaluated integral] can turn a divergent integral into
        // a plausible-looking finite answer. Keep it out of the vote and UI.
        warnings.push("No conclusive result".into());
        return Ok(json!({"plain":result.result, "warning":warnings.join(" ")}));
    }
    let latex = result
        .expr
        .as_ref()
        .map(woxi::functions::string_ast::expr_to_tex);
    let decimal = woxi::interpret("N[calcValue]")
        .ok()
        .unwrap_or_default()
        .replace("*^", "e");
    let number = decimal.parse::<f64>().ok().filter(|v| v.is_finite());
    let approximation = clip_calc_engines::decimal_output(&decimal, &req.variable);
    let mut samples = vec![];
    if number.is_none()
        && req.variable.len() == 1
        && req.variable.as_bytes()[0].is_ascii_lowercase()
    {
        for x in req.points.into_iter().take(20) {
            samples.push(numeric(&format!(
                "calcValue /. {} -> ({x:.14})",
                req.variable
            )));
        }
    }
    Ok(
        json!({"plain":result.result,"latex":latex,"value":number,"approximation":approximation,"samples":samples,"warning":warnings.join(" ")}),
    )
}
