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
        "true" => Ok("True".into()),
        "false" => Ok("False".into()),
        _ if clip_calc_engines::is_variable(s) => Ok(s.into()),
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
        "union" => "Union",
        "intersect" => "Intersection",
        "set_diff" => "Complement",
        "tensor_product" => "KroneckerProduct",
        _ => return Err(format!("Unsupported operation {op}")),
    })
}
fn wolfram_piecewise(branches: &[Expr]) -> Result<String> {
    if branches.is_empty() {
        return Err("Piecewise requires at least one branch".into());
    }
    let mut pairs = Vec::new();
    let mut default_val = None;
    for (idx, branch) in branches.iter().enumerate() {
        if branch.0 != "branch" || branch.1.len() != 2 {
            return Err("Invalid piecewise branch".into());
        }
        let val = branch.1[0].wolfram()?;
        let cond = &branch.1[1];
        if cond.0 == "otherwise" && cond.1.is_empty() && idx + 1 == branches.len() {
            default_val = Some(val);
        } else {
            pairs.push(format!("{{{val},{}}}", cond.wolfram()?));
        }
    }
    Ok(match default_val {
        Some(def) if pairs.is_empty() => def,
        Some(def) => format!("Piecewise[{{{}}},{def}]", pairs.join(",")),
        None => format!("Piecewise[{{{}}}]", pairs.join(",")),
    })
}
impl Wolfram for Expr {
    fn wolfram(&self) -> Result<String> {
        let Expr(op, children) = self;
        if children.is_empty() {
            return symbol(op);
        }
        if op == "piecewise" {
            return wolfram_piecewise(children);
        }
        if op == "limit"
            && let Some(eq) = children.get(1)
            && eq.0 == "=="
            && eq.1.len() == 2
        {
            let f = children[0].wolfram()?;
            let var = eq.1[0].wolfram()?;
            let point = eq.1[1].wolfram()?;
            if children.len() == 2 {
                return Ok(format!("Limit[{f},{var}->{point}]"));
            }
            if children.len() == 3 && children[2].1.is_empty() {
                let d = match children[2].0.as_str() {
                    "+" => "\"FromAbove\"",
                    "-" => "\"FromBelow\"",
                    other => return Err(format!("Unsupported limit direction {other}")),
                };
                return Ok(format!("Limit[{f},{var}->{point},Direction->{d}]"));
            }
        }
        let args = children
            .iter()
            .map(Self::wolfram)
            .collect::<Result<Vec<_>>>()?;
        let body = args.join(",");
        Ok(match (op.as_str(), args.as_slice()) {
            ("list", _) => format!("{{{body}}}"),
            ("set", _) => {
                if args.is_empty() {
                    "{}".into()
                } else {
                    format!("Union[{{{body}}}]")
                }
            }
            ("neg", [x]) => format!("(-{x})"),
            ("not", [x]) => format!("(!{x})"),
            ("+" | "-" | "*" | "/" | "^" | "==" | "<" | "<=" | ">" | ">=" | "!=", [a, b]) => {
                format!("({a}{op}{b})")
            }
            ("and", [a, b]) => format!("({a}&&{b})"),
            ("or", [a, b]) => format!("({a}||{b})"),
            ("matrix" | "vector", [x]) => x.clone(),
            ("direct_sum", _) if !args.is_empty() => format!(
                "With[{{dsArgs={{{body}}}}},If[MatrixQ[First[dsArgs]],Normal[BlockDiagonalMatrix[dsArgs]],Apply[Join,dsArgs]]]"
            ),
            ("indexed_union" | "indexed_intersect", [expr, var, lo, hi]) => format!(
                "Apply[{},Table[{expr},{{{var},{lo},{hi}}}]]",
                if op == "indexed_union" {
                    "Union"
                } else {
                    "Intersection"
                }
            ),
            ("indexed_direct_sum", [expr, var, lo, hi]) => format!(
                "With[{{dsArgs=Table[{expr},{{{var},{lo},{hi}}}]}},If[MatrixQ[First[dsArgs]],Normal[BlockDiagonalMatrix[dsArgs]],Apply[Join,dsArgs]]]"
            ),
            ("indexed_tensor_product", [expr, var, lo, hi]) => {
                format!("Apply[KroneckerProduct,Table[{expr},{{{var},{lo},{hi}}}]]")
            }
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
            ("limit", [f, _, dir])
                if children[1].0 == "=="
                    && children[1].1.len() == 2
                    && matches!(dir.as_str(), "+" | "-") =>
            {
                let d = if dir == "+" {
                    "\"FromAbove\""
                } else {
                    "\"FromBelow\""
                };
                format!(
                    "Limit[{f},{}->{},Direction->{d}]",
                    children[1].1[0].wolfram()?,
                    children[1].1[1].wolfram()?
                )
            }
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
    if number.is_none() && clip_calc_engines::is_variable(&req.variable) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn req(expr: Expr, variable: &str) -> Value {
        evaluate(Request {
            expr,
            variable: variable.into(),
            points: vec![],
        })
        .unwrap()
    }

    #[test]
    fn greek_variables_piecewise_limits_sets_and_tensors_evaluate() {
        let e = Expr(
            "+".into(),
            vec![
                Expr(
                    "^".into(),
                    vec![Expr("alpha".into(), vec![]), Expr("2".into(), vec![])],
                ),
                Expr(
                    "*".into(),
                    vec![Expr("2".into(), vec![]), Expr("alpha".into(), vec![])],
                ),
            ],
        );
        let out = req(e, "alpha");
        assert!(out["error"].is_null(), "{out}");

        // Piecewise concrete
        let pw = Expr(
            "piecewise".into(),
            vec![
                Expr(
                    "branch".into(),
                    vec![
                        Expr("10".into(), vec![]),
                        Expr(
                            "<".into(),
                            vec![Expr("3".into(), vec![]), Expr("2".into(), vec![])],
                        ),
                    ],
                ),
                Expr(
                    "branch".into(),
                    vec![Expr("42".into(), vec![]), Expr("otherwise".into(), vec![])],
                ),
            ],
        );
        assert_eq!(req(pw, "x")["plain"], "42");

        // Piecewise symbolic
        let pw_sym = Expr(
            "piecewise".into(),
            vec![
                Expr(
                    "branch".into(),
                    vec![
                        Expr("x".into(), vec![]),
                        Expr(
                            ">=".into(),
                            vec![Expr("x".into(), vec![]), Expr("0".into(), vec![])],
                        ),
                    ],
                ),
                Expr(
                    "branch".into(),
                    vec![
                        Expr("neg".into(), vec![Expr("x".into(), vec![])]),
                        Expr("otherwise".into(), vec![]),
                    ],
                ),
            ],
        );
        let out_sym = req(pw_sym, "x");
        assert!(
            out_sym["warning"].as_str().unwrap_or("").is_empty(),
            "{out_sym}"
        );

        // One-sided limit: lim_{x->0^+} |x|/x = 1, 0^- = -1
        let abs_over_x = Expr(
            "/".into(),
            vec![
                Expr("abs".into(), vec![Expr("x".into(), vec![])]),
                Expr("x".into(), vec![]),
            ],
        );
        let lim_r = Expr(
            "limit".into(),
            vec![
                abs_over_x.clone(),
                Expr(
                    "==".into(),
                    vec![Expr("x".into(), vec![]), Expr("0".into(), vec![])],
                ),
                Expr("+".into(), vec![]),
            ],
        );
        let lim_l = Expr(
            "limit".into(),
            vec![
                abs_over_x,
                Expr(
                    "==".into(),
                    vec![Expr("x".into(), vec![]), Expr("0".into(), vec![])],
                ),
                Expr("-".into(), vec![]),
            ],
        );
        assert_eq!(req(lim_r, "x")["plain"], "1");
        assert_eq!(req(lim_l, "x")["plain"], "-1");

        // Sets and indexed union
        let u = Expr(
            "union".into(),
            vec![
                Expr(
                    "set".into(),
                    vec![Expr("1".into(), vec![]), Expr("2".into(), vec![])],
                ),
                Expr(
                    "set".into(),
                    vec![Expr("2".into(), vec![]), Expr("3".into(), vec![])],
                ),
            ],
        );
        assert_eq!(req(u, "x")["plain"], "{1, 2, 3}");

        let iu = Expr(
            "indexed_union".into(),
            vec![
                Expr(
                    "set".into(),
                    vec![
                        Expr("i".into(), vec![]),
                        Expr(
                            "+".into(),
                            vec![Expr("i".into(), vec![]), Expr("1".into(), vec![])],
                        ),
                    ],
                ),
                Expr("i".into(), vec![]),
                Expr("1".into(), vec![]),
                Expr("2".into(), vec![]),
            ],
        );
        assert_eq!(req(iu, "x")["plain"], "{1, 2, 3}");

        // Direct sum & tensor product
        let m1 = Expr(
            "matrix".into(),
            vec![Expr(
                "list".into(),
                vec![
                    Expr(
                        "list".into(),
                        vec![Expr("1".into(), vec![]), Expr("2".into(), vec![])],
                    ),
                    Expr(
                        "list".into(),
                        vec![Expr("3".into(), vec![]), Expr("4".into(), vec![])],
                    ),
                ],
            )],
        );
        let m2 = Expr(
            "matrix".into(),
            vec![Expr(
                "list".into(),
                vec![Expr("list".into(), vec![Expr("5".into(), vec![])])],
            )],
        );
        let ds = req(Expr("direct_sum".into(), vec![m1.clone(), m2.clone()]), "x");
        assert_eq!(ds["plain"], "{{1, 2, 0}, {3, 4, 0}, {0, 0, 5}}");
        let tp = req(Expr("tensor_product".into(), vec![m1, m2]), "x");
        assert_eq!(tp["plain"], "{{5, 10}, {15, 20}}");
    }
}
