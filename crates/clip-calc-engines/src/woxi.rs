//! Line-oriented calculator sidecar. Only emit Wolfram syntax from typed,
//! allow-listed math operations. Never splice raw calculator source into it.
use clip_calc_engines::{Expr, Request, Result, expand_indexed, is_matrix_expr, render_arguments};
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
        _ if clip_calc_engines::is_numeric_literal(s) => Ok(s.replace(['E', 'e'], "*^")),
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
        "nthroot" => "Surd",
        "abs" => "Abs",
        "floor" => "Floor",
        "ceil" => "Ceiling",
        "round" => "Round",
        "sign" | "sgn" => "Sign",
        "factorial" => "Factorial",
        "binomial" => "Binomial",
        "gcd" => "GCD",
        "lcm" => "LCM",
        "isprime" => "PrimeQ",
        "nextprime" => "NextPrime",
        "totient" => "EulerPhi",
        "min" => "Min",
        "max" => "Max",
        "len" => "Length",
        "mean" => "Mean",
        "variance" => "Variance",
        "factor" => "Factor",
        "factorint" => "FactorInteger",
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
        "bitand" => "BitAnd",
        "bitor" => "BitOr",
        "bitxor" => "BitXor",
        "bitnot" => "BitNot",
        "shl" => "BitShiftLeft",
        "shr" => "BitShiftRight",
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
        None => format!("Piecewise[{{{}}},Indeterminate]", pairs.join(",")),
    })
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
        if children.is_empty() && !matches!(op.as_str(), "list" | "set") {
            return symbol(op);
        }
        if op == "piecewise" {
            return wolfram_piecewise(children);
        }
        if op.starts_with("indexed_") {
            return expand_indexed(op, children, eval_int_bound)?.wolfram();
        }
        let args = render_arguments(op, children, Self::wolfram)?;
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
            ("*", [a, b]) if children.iter().all(is_matrix_expr) => format!("Dot[{a},{b}]"),
            ("^", [a, b]) if is_matrix_expr(&children[0]) => format!("MatrixPower[{a},{b}]"),
            ("+" | "-" | "*" | "/" | "^" | "==" | "<" | "<=" | ">" | ">=" | "!=", [a, b]) => {
                format!("({a}{op}{b})")
            }
            ("and", [a, b]) => format!("({a}&&{b})"),
            ("or", [a, b]) => format!("({a}||{b})"),
            ("matrix" | "vector", [x]) => x.clone(),
            ("direct_sum", _) if !args.is_empty() => format!(
                "With[{{dsArgs={{{body}}}}},If[MatrixQ[First[dsArgs]],Normal[BlockDiagonalMatrix[dsArgs]],Apply[Join,dsArgs]]]"
            ),
            ("limit", [f, x, point]) => {
                let suffix = match children.as_slice() {
                    [_, _] => "",
                    [_, _, d] if d.1.is_empty() && d.0 == "+" => ",Direction->\"FromAbove\"",
                    [_, _, d] if d.1.is_empty() && d.0 == "-" => ",Direction->\"FromBelow\"",
                    _ => return Err("Invalid limit direction".into()),
                };
                format!("Limit[{f},{x}->{point}{suffix}]")
            }
            ("sum" | "product", [f, x, a, b]) => {
                let head = if op == "sum" { "Sum" } else { "Product" };
                format!("{head}[{f},{{{x},{a},{b}}}]")
            }
            ("sum", [x]) => format!("Total[{x}]"),
            ("derivative" | "diff", [f, x, n]) => format!("D[{f},{{{x},{n}}}]"),
            ("subst", [f, x, v]) if children[1].1.is_empty() => {
                if !clip_calc_engines::is_variable(&children[1].0) {
                    return Err("Expected a symbolic variable".into());
                }
                format!("(({f}) /. ({x} -> ({v})))")
            }
            ("integrate" | "integral" | "nintegrate", [f, x, a, b]) => {
                format!("{}[{f},{{{x},{a},{b}}}]", function(op)?)
            }
            ("taylor", [f, x, a, n]) => format!("Normal[Series[{f},{{{x},{a},{n}}}]]"),
            ("log", [x, base]) => format!("Log[{base},{x}]"),
            ("perm", [n, k]) => format!("(Factorial[{n}]/Factorial[({n})-({k})])"),
            ("modpow", [a, e, m]) => format!("PowerMod[{a},{e},{m}]"),
            ("modinv", [a, m]) => format!("PowerMod[{a},-1,{m}]"),
            ("N" | "n", [x, _]) => {
                let digits = eval_int_bound(&children[1])?.clamp(1, 500);
                format!("N[{x},{digits}]")
            }
            ("shl" | "shr", [x, _]) => {
                let shift = eval_int_bound(&children[1])?;
                if !(0..=4096).contains(&shift) {
                    return Err("Bit shift count must be between 0 and 4096".into());
                }
                // Woxi's BitShiftRight truncates negative quotients toward
                // zero. An arithmetic right shift rounds toward -infinity.
                if op == "shr" {
                    format!("Floor[({x})/(2^{shift})]")
                } else {
                    format!("BitShiftLeft[{x},{shift}]")
                }
            }
            _ => format!("{}[{body}]", function(op)?),
        })
    }
}
// Wolfram writes precision *between* the mantissa and exponent, e.g.
// 1.`30.*^20. Only normalize scalar literals, never truncate a list or formula.
fn scalar_literal(raw: &str) -> Option<String> {
    let (mantissa, exponent) = raw
        .split_once("*^")
        .map_or((raw, None), |(m, e)| (m, Some(e)));
    let number = if let Some((number, precision)) = mantissa.split_once('`') {
        if !precision.is_empty() && precision.parse::<f64>().is_err() {
            return None;
        }
        number
    } else {
        mantissa
    };
    number.parse::<f64>().ok()?;
    let number = match number.split_once('.') {
        Some((whole, frac)) if !whole.is_empty() && frac.bytes().all(|c| c == b'0') => whole,
        _ => number,
    };
    match exponent {
        None => Some(number.to_owned()),
        Some(e) => Some(format!("{number}e{}", e.parse::<i32>().ok()?)),
    }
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
    let run = |code: &str| {
        woxi::interpret_with_stdout(&format!("calcValue=({code})")).map_err(|e| e.to_string())
    };
    let Some((arg, precision)) = req.explicit_precision() else {
        let result = run(&req.expr.wolfram()?)?;
        return format_answer(req, result);
    };
    let digits = eval_int_bound(precision)?.clamp(1, 500) as usize;
    let value = arg.wolfram()?;
    let working = clip_calc_engines::working_digits(&value, digits);
    let result = run(&format!("N[{value},{working}]"))?;
    if result.warnings.is_empty()
        && matches!(result.expr, Some(woxi::syntax::Expr::BigFloat(..)))
        && let Some(text) = scalar_literal(&result.result)
        && let Some(answer) = clip_calc_engines::precision_output(&text, digits, working)
    {
        return Ok(answer);
    }
    // Let Woxi format lists, symbolic answers and complex numbers at the
    // requested precision without evaluating the original operation twice.
    let mut display = run(&format!("N[calcValue,{digits}]"))?;
    display.warnings.extend(result.warnings);
    format_answer(req, display)
}

fn format_answer(req: Request, result: woxi::InterpretResult) -> Result<Value> {
    if result.result.len() > 16384 {
        return Err("Result is too large".into());
    }
    let mut warnings = result.warnings;
    if ["Integrate", "Limit", "Solve", "DSolve", "NIntegrate", "D"]
        .iter()
        .any(|h| has_wolfram_head(&result.result, h))
        || (result.result.contains("Indeterminate") && !result.result.starts_with("Piecewise["))
        || result.result.contains("ComplexInfinity")
    {
        // N[an unevaluated integral] can turn a divergent integral into
        // a plausible-looking finite answer. Keep it out of the vote and UI.
        warnings.push("No conclusive result".into());
        return Ok(json!({"plain":result.result, "warning":warnings.join(" ")}));
    }
    // BigFloat's raw mantissa includes internal guard digits. Format the
    // typed value before removing Wolfram notation, keeping the requested
    // rounding in the visible answer, numeric comparison and clipboard.
    let display = result.expr.as_ref().and_then(|expr| match expr {
        woxi::syntax::Expr::BigFloat(_, precision) if (1.0..=500.0).contains(precision) => {
            Some(woxi::functions::string_ast::to_string_default_form(expr))
        }
        _ => None,
    });
    let scalar = scalar_literal(display.as_deref().unwrap_or(&result.result));
    let latex = scalar
        .as_deref()
        .and_then(|s| match s.split_once('e') {
            Some((m, e)) => Some(format!(r"{m}\times 10^{{{e}}}")),
            None if req.explicit_precision().is_some() => Some(s.to_owned()),
            _ => None,
        })
        .or_else(|| {
            result
                .expr
                .as_ref()
                .map(woxi::functions::string_ast::expr_to_tex)
        });
    let plain = scalar.unwrap_or(result.result);
    Ok(req.finish(
        plain,
        latex,
        &warnings.join(" "),
        || {
            let value = woxi::interpret("N[calcValue]").unwrap_or_default();
            scalar_literal(&value).unwrap_or_else(|| value.replace("*^", "e"))
        },
        |x| {
            let result =
                woxi::interpret(&format!("N[calcValue /. {} -> ({x:.14})]", req.variable)).ok()?;
            scalar_literal(&result)
        },
    ))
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
    fn arithmetic_right_shift_preserves_the_sign_bit() {
        let atom = |n: &str| Expr(n.into(), vec![]);
        for (magnitude, shift, expected) in [("5", "1", "-3"), ("1", "2", "-1"), ("8", "2", "-2")] {
            let negative = Expr("neg".into(), vec![atom(magnitude)]);
            let out = req(Expr("shr".into(), vec![negative, atom(shift)]), "x");
            assert_eq!(out["plain"], expected, "{out}");
        }
    }

    #[test]
    fn precision_markers_do_not_consume_exponents_or_other_values() {
        assert!(scalar_literal("{1.`30., 2.`30.}").is_none());
        let atom = |s: &str| Expr(s.into(), vec![]);
        for (arg, expected) in [
            (atom("pi"), "3.142"),
            (Expr("neg".into(), vec![atom("pi")]), "-3.142"),
            (Expr("/".into(), vec![atom("2"), atom("3")]), "0.6667"),
            (Expr("^".into(), vec![atom("10"), atom("-40")]), "1e-40"),
        ] {
            let out = req(Expr("N".into(), vec![arg, atom("4")]), "x");
            assert_eq!(out["plain"], expected, "{out}");
            assert_eq!(out["approximation"], expected, "{out}");
            if !expected.contains('e') {
                assert_eq!(out["latex"], expected, "{out}");
            }
        }
        for (power, expected) in [("20", 1e20), ("-40", 1e-40)] {
            let exp = Expr("^".into(), vec![atom("10"), atom(power)]);
            let out = req(Expr("N".into(), vec![exp, atom("30")]), "x");
            assert_eq!(out["plain"], format!("1e{power}"), "{out}");
            assert_eq!(out["approximation"], out["plain"]);
            assert_eq!(out["value"], expected);
            assert_eq!(out["latex"], format!(r"1\times 10^{{{power}}}"));
        }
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

        let diff_i = Expr(
            "diff".into(),
            vec![Expr("i".into(), vec![]), Expr("i".into(), vec![])],
        );
        assert!(diff_i.wolfram().is_err());
        let atom = |name: &str| Expr(name.into(), vec![]);
        let matrix = Expr(
            "matrix".into(),
            vec![Expr(
                "list".into(),
                vec![
                    Expr("list".into(), vec![atom("1"), atom("2")]),
                    Expr("list".into(), vec![atom("3"), atom("4")]),
                ],
            )],
        );
        for (op, rhs) in [("*", matrix.clone()), ("^", atom("2"))] {
            let out = req(Expr(op.into(), vec![matrix.clone(), rhs]), "x");
            assert_eq!(out["plain"], "{{7, 10}, {15, 22}}");
        }
        let scalar = Expr("*".into(), vec![atom("2"), matrix]);
        assert_eq!(req(scalar, "x")["plain"], "{{2, 4}, {6, 8}}");
        let root = Expr(
            "nthroot".into(),
            vec![Expr("neg".into(), vec![atom("8")]), atom("3")],
        );
        assert_eq!(req(root, "x")["plain"], "-2");
        let unmatched = Expr(
            "piecewise".into(),
            vec![Expr("branch".into(), vec![atom("1"), atom("false")])],
        );
        assert_ne!(req(unmatched, "x")["warning"], "");
        assert_eq!(req(atom("set"), "x")["plain"], "{}");
    }
}
