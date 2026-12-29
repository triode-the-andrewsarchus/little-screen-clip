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
fn pick_safe_wolfram_loop_var(body: &Expr, raw_var: &str) -> String {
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
    "clipLoopK".into()
}
fn eval_int_bound(expr: &Expr) -> Result<i64> {
    let code = expr.wolfram()?;
    let out = woxi::interpret(&code).map_err(|e| e.to_string())?;
    out.trim()
        .parse::<i64>()
        .map_err(|_| format!("Expected integer bound, got {out}"))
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
            if !eq.1[0].1.is_empty() || !clip_calc_engines::is_loop_variable(&eq.1[0].0) {
                return Err("Expected valid limit variable".into());
            }
            let safe_var = pick_safe_wolfram_loop_var(&children[0], &eq.1[0].0);
            let f = if safe_var == eq.1[0].0 {
                children[0].wolfram()?
            } else {
                subst_expr(&children[0], &eq.1[0].0, &safe_var).wolfram()?
            };
            let point = eq.1[1].wolfram()?;
            if children.len() == 2 {
                return Ok(format!("Limit[{f},{safe_var}->{point}]"));
            }
            if children.len() == 3 && children[2].1.is_empty() {
                let d = match children[2].0.as_str() {
                    "+" => "\"FromAbove\"",
                    "-" => "\"FromBelow\"",
                    other => return Err(format!("Unsupported limit direction {other}")),
                };
                return Ok(format!("Limit[{f},{safe_var}->{point},Direction->{d}]"));
            }
        }
        if matches!(op.as_str(), "integrate" | "integral" | "nintegrate") {
            match children.as_slice() {
                [body, var] if var.1.is_empty() && clip_calc_engines::is_loop_variable(&var.0) => {
                    let safe_var = pick_safe_wolfram_loop_var(body, &var.0);
                    let f = if safe_var == var.0 {
                        body.wolfram()?
                    } else {
                        subst_expr(body, &var.0, &safe_var).wolfram()?
                    };
                    return Ok(format!("{}[{f},{safe_var}]", function(op)?));
                }
                [body, list]
                    if list.0 == "list"
                        && list.1.len() == 3
                        && list.1[0].1.is_empty()
                        && clip_calc_engines::is_loop_variable(&list.1[0].0) =>
                {
                    let var = &list.1[0];
                    let safe_var = pick_safe_wolfram_loop_var(body, &var.0);
                    let f = if safe_var == var.0 {
                        body.wolfram()?
                    } else {
                        subst_expr(body, &var.0, &safe_var).wolfram()?
                    };
                    let a = list.1[1].wolfram()?;
                    let b = list.1[2].wolfram()?;
                    return Ok(format!("{}[{f},{{{safe_var},{a},{b}}}]", function(op)?));
                }
                [body, var, lo, hi]
                    if var.1.is_empty() && clip_calc_engines::is_loop_variable(&var.0) =>
                {
                    let safe_var = pick_safe_wolfram_loop_var(body, &var.0);
                    let f = if safe_var == var.0 {
                        body.wolfram()?
                    } else {
                        subst_expr(body, &var.0, &safe_var).wolfram()?
                    };
                    let a = lo.wolfram()?;
                    let b = hi.wolfram()?;
                    return Ok(format!("{}[{f},{{{safe_var},{a},{b}}}]", function(op)?));
                }
                _ => {}
            }
        }
        if matches!(op.as_str(), "diff" | "derivative") {
            match children.as_slice() {
                [body, var] if var.1.is_empty() && clip_calc_engines::is_loop_variable(&var.0) => {
                    let safe_var = pick_safe_wolfram_loop_var(body, &var.0);
                    let f = if safe_var == var.0 {
                        body.wolfram()?
                    } else {
                        subst_expr(body, &var.0, &safe_var).wolfram()?
                    };
                    return Ok(format!("D[{f},{safe_var}]"));
                }
                [body, var, order]
                    if var.1.is_empty() && clip_calc_engines::is_loop_variable(&var.0) =>
                {
                    let safe_var = pick_safe_wolfram_loop_var(body, &var.0);
                    let f = if safe_var == var.0 {
                        body.wolfram()?
                    } else {
                        subst_expr(body, &var.0, &safe_var).wolfram()?
                    };
                    let n = order.wolfram()?;
                    return Ok(format!("D[{f},{{{safe_var},{n}}}]"));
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
            let safe_var = pick_safe_wolfram_loop_var(body_expr, &var_expr.0);
            let safe_body = if safe_var == var_expr.0 {
                body_expr.wolfram()?
            } else {
                subst_expr(body_expr, &var_expr.0, &safe_var).wolfram()?
            };
            let lo = lo_expr.wolfram()?;
            let hi = hi_expr.wolfram()?;
            let head = if op == "sum" { "Sum" } else { "Product" };
            return Ok(format!("{head}[{safe_body},{{{safe_var},{lo},{hi}}}]"));
        }
        if let (
            "indexed_union" | "indexed_intersect" | "indexed_direct_sum" | "indexed_tensor_product",
            [body_expr, var_expr, lo_expr, hi_expr],
        ) = (op.as_str(), children.as_slice())
        {
            if !var_expr.1.is_empty() || !clip_calc_engines::is_loop_variable(&var_expr.0) {
                return Err("Expected valid loop variable".into());
            }
            let a = eval_int_bound(lo_expr)?;
            let b = eval_int_bound(hi_expr)?;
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
            let expanded = (a..=b)
                .map(|k| subst_expr(body_expr, &var_expr.0, &k.to_string()).wolfram())
                .collect::<Result<Vec<_>>>()?
                .join(",");
            return Ok(match op.as_str() {
                "indexed_union" => format!("Union[{expanded}]"),
                "indexed_intersect" => format!("Intersection[{expanded}]"),
                "indexed_direct_sum" => format!(
                    "With[{{dsArgs={{{expanded}}}}},If[MatrixQ[First[dsArgs]],Normal[BlockDiagonalMatrix[dsArgs]],Apply[Join,dsArgs]]]"
                ),
                _ => format!("KroneckerProduct[{expanded}]"),
            });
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
            ("sum", [x]) => format!("Total[{x}]"),
            ("derivative" | "diff", [f, x, n]) => format!("D[{f},{{{x},{n}}}]"),
            ("integrate" | "integral" | "nintegrate", [f, x, a, b]) => {
                format!("{}[{f},{{{x},{a},{b}}}]", function(op)?)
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
fn has_wolfram_head(result: &str, head: &str) -> bool {
    let needle = format!("{head}[");
    let bytes = result.as_bytes();
    result
        .match_indices(&needle)
        .any(|(idx, _)| idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric())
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
    if ["Integrate", "Limit", "Solve", "NIntegrate", "D"]
        .iter()
        .any(|h| has_wolfram_head(&result.result, h))
        || result.result.contains("Indeterminate")
        || result.result.contains("ComplexInfinity")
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

        // Shadowing: \bigcup_{i=1}^2 { \sum_{i=1}^3 i } must stay {6}, not substitute inner loop i
        let iu_shadow = Expr(
            "indexed_union".into(),
            vec![
                Expr(
                    "set".into(),
                    vec![Expr(
                        "sum".into(),
                        vec![
                            Expr("i".into(), vec![]),
                            Expr("i".into(), vec![]),
                            Expr("1".into(), vec![]),
                            Expr("3".into(), vec![]),
                        ],
                    )],
                ),
                Expr("i".into(), vec![]),
                Expr("1".into(), vec![]),
                Expr("2".into(), vec![]),
            ],
        );
        assert_eq!(req(iu_shadow, "x")["plain"], "{6}");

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
        let tp = req(Expr("tensor_product".into(), vec![m1.clone(), m2]), "x");
        assert_eq!(tp["plain"], "{{5, 10}, {15, 20}}");

        // Indexed tensor product 1..=2 succeeds; oversized indexed ranges fail early
        let itp_ok = req(
            Expr(
                "indexed_tensor_product".into(),
                vec![
                    m1.clone(),
                    Expr("i".into(), vec![]),
                    Expr("1".into(), vec![]),
                    Expr("2".into(), vec![]),
                ],
            ),
            "x",
        );
        assert!(itp_ok["error"].is_null(), "{itp_ok}");

        let sum_i = req(
            Expr(
                "sum".into(),
                vec![
                    Expr(
                        "^".into(),
                        vec![Expr("i".into(), vec![]), Expr("2".into(), vec![])],
                    ),
                    Expr("i".into(), vec![]),
                    Expr("1".into(), vec![]),
                    Expr("4".into(), vec![]),
                ],
            ),
            "x",
        );
        assert_eq!(sum_i["plain"], "30");

        let itp_too_big = evaluate(Request {
            expr: Expr(
                "indexed_tensor_product".into(),
                vec![
                    m1,
                    Expr("i".into(), vec![]),
                    Expr("1".into(), vec![]),
                    Expr("20".into(), vec![]),
                ],
            ),
            variable: "x".into(),
            points: vec![],
        });
        assert!(itp_too_big.is_err());

        let iu_too_big = evaluate(Request {
            expr: Expr(
                "indexed_union".into(),
                vec![
                    Expr("set".into(), vec![Expr("i".into(), vec![])]),
                    Expr("i".into(), vec![]),
                    Expr("1".into(), vec![]),
                    Expr("100".into(), vec![]),
                ],
            ),
            variable: "x".into(),
            points: vec![],
        });
        assert!(iu_too_big.is_err());

        let int_4 = req(
            Expr(
                "integral".into(),
                vec![
                    Expr("x".into(), vec![]),
                    Expr("x".into(), vec![]),
                    Expr("0".into(), vec![]),
                    Expr("1".into(), vec![]),
                ],
            ),
            "x",
        );
        assert_eq!(int_4["plain"], "1/2");
        assert!(has_wolfram_head("D[f[x], x]", "D"));
        assert!(!has_wolfram_head("GCD[x, y]", "D"));

        let lim_i = req(
            Expr(
                "limit".into(),
                vec![
                    Expr(
                        "^".into(),
                        vec![Expr("i".into(), vec![]), Expr("2".into(), vec![])],
                    ),
                    Expr(
                        "==".into(),
                        vec![Expr("i".into(), vec![]), Expr("3".into(), vec![])],
                    ),
                ],
            ),
            "x",
        );
        assert_eq!(lim_i["plain"], "9", "{lim_i}");

        let int_i = req(
            Expr(
                "integral".into(),
                vec![
                    Expr("i".into(), vec![]),
                    Expr("i".into(), vec![]),
                    Expr("0".into(), vec![]),
                    Expr("2".into(), vec![]),
                ],
            ),
            "x",
        );
        assert_eq!(int_i["plain"], "2", "{int_i}");

        let diff_i = req(
            Expr(
                "diff".into(),
                vec![
                    Expr(
                        "*".into(),
                        vec![Expr("2".into(), vec![]), Expr("i".into(), vec![])],
                    ),
                    Expr("i".into(), vec![]),
                ],
            ),
            "x",
        );
        assert_eq!(diff_i["plain"], "2", "{diff_i}");
    }
}
