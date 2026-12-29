use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};

#[derive(Clone, Deserialize)]
pub struct Expr(pub String, pub Vec<Expr>);
#[derive(Deserialize)]
pub struct Request {
    pub expr: Expr,
    pub variable: String,
    pub points: Vec<f64>,
}
pub type Result<T> = std::result::Result<T, String>;

fn serve(evaluate: fn(Request) -> Result<Value>) -> io::Result<()> {
    for line in io::stdin().lock().lines() {
        let response = serde_json::from_str(&line?)
            .map_err(|e| e.to_string())
            .and_then(evaluate)
            .unwrap_or_else(|error| json!({"error":error}));
        println!("{response}");
        io::stdout().flush()?;
    }
    Ok(())
}
pub fn start(evaluate: fn(Request) -> Result<Value>) -> io::Result<()> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || serve(evaluate))?
        .join()
        .map_err(|_| io::Error::other("Calculator worker failed"))?
}

const GREEK_VARIABLES: &[&str] = &[
    "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa",
    "lambda", "mu", "nu", "xi", "omicron", "rho", "sigma", "tau", "upsilon", "phi", "chi", "psi",
    "omega", "Delta", "Theta", "Lambda", "Xi", "Sigma", "Upsilon", "Phi", "Psi", "Omega",
];

/// Returns `true` when `s` is an allow-listed single-letter or Greek calculator
/// variable (optionally with an ASCII digit suffix such as `x1` or `alpha0`).
pub fn is_variable(s: &str) -> bool {
    if s.is_empty() || s.len() > 16 || !s.is_ascii() {
        return false;
    }
    let prefix_len = s.find(|c: char| c.is_ascii_digit()).unwrap_or(s.len());
    let (base, suffix) = s.split_at(prefix_len);
    if !suffix.is_empty() && (suffix.len() > 6 || !suffix.bytes().all(|b| b.is_ascii_digit())) {
        return false;
    }
    let valid_base = (base.len() == 1 && base.as_bytes()[0].is_ascii_lowercase())
        || GREEK_VARIABLES.contains(&base);
    valid_base
        && !matches!(
            s,
            "pi" | "e" | "i" | "I" | "oo" | "infinity" | "true" | "false"
        )
}

/// Bound dummy variables in `\sum`, `\prod`, `\bigcup`, etc. may also use `i` or `e`.
pub fn is_loop_variable(s: &str) -> bool {
    (s.len() == 1 && s.as_bytes()[0].is_ascii_lowercase()) || is_variable(s)
}

pub fn subst_expr(expr: &Expr, var: &str, replacement: &str) -> Expr {
    if expr.1.is_empty() {
        return if expr.0 == var {
            if let Some(positive) = replacement.strip_prefix('-') {
                Expr("neg".into(), vec![Expr(positive.to_owned(), vec![])])
            } else {
                Expr(replacement.to_owned(), vec![])
            }
        } else {
            expr.clone()
        };
    }
    let substitute = |child: &Expr| subst_expr(child, var, replacement);
    // Only the body is shadowed. Orders, limits and bounds still see the outer index.
    let args = match (expr.0.as_str(), expr.1.as_slice()) {
        ("integrate" | "integral" | "nintegrate" | "plot" | "limit", [body, spec, rest @ ..])
            if matches!(spec.0.as_str(), "list" | "==")
                && spec.1.first().is_some_and(|v| v.1.is_empty() && v.0 == var) =>
        {
            let mut bounds = vec![spec.1[0].clone()];
            bounds.extend(spec.1[1..].iter().map(substitute));
            let mut out = vec![body.clone(), Expr(spec.0.clone(), bounds)];
            out.extend(rest.iter().map(substitute));
            out
        }
        (
            "sum"
            | "product"
            | "indexed_union"
            | "indexed_intersect"
            | "indexed_direct_sum"
            | "indexed_tensor_product"
            | "integrate"
            | "integral"
            | "nintegrate"
            | "diff"
            | "derivative"
            | "solve"
            | "taylor"
            | "subst",
            [body, v, rest @ ..],
        ) if v.1.is_empty() && v.0 == var => {
            let mut out = vec![body.clone(), v.clone()];
            out.extend(rest.iter().map(substitute));
            out
        }
        _ => expr.1.iter().map(substitute).collect(),
    };
    Expr(expr.0.clone(), args)
}

/// Normalize both bounded integral forms, sums, products and limits. Only
/// dummy variables can be renamed. Symbolic calculus retains its variable.
pub fn render_arguments(
    op: &str,
    args: &[Expr],
    render: impl Fn(&Expr) -> Result<String>,
) -> Result<Vec<String>> {
    let (var, bounds) = match (op, args) {
        ("limit", [_, eq, ..]) if eq.0 == "==" && eq.1.len() == 2 => (&eq.1[0], &eq.1[1..]),
        ("integral" | "integrate" | "nintegrate", [_, list])
            if list.0 == "list" && list.1.len() == 3 =>
        {
            (&list.1[0], &list.1[1..])
        }
        ("sum" | "product" | "integral" | "integrate" | "nintegrate", [_, var, _, _]) => {
            (var, &args[2..])
        }
        ("diff" | "derivative", [_, var, ..]) | ("integrate" | "integral", [_, var])
            if var.1.is_empty() && !is_variable(&var.0) =>
        {
            return Err("Expected a symbolic variable".into());
        }
        _ => return args.iter().map(render).collect(),
    };
    if !var.1.is_empty() || !is_loop_variable(&var.0) {
        return Err("Expected a valid bound variable".into());
    }
    let name = pick_safe_loop_var(args, &var.0);
    let body = if name == var.0 {
        render(&args[0])?
    } else {
        render(&subst_expr(&args[0], &var.0, &name))?
    };
    let mut values = vec![body, name];
    for bound in bounds {
        values.push(render(bound)?);
    }
    Ok(values)
}

pub fn expand_indexed(
    op: &str,
    args: &[Expr],
    bound: impl Fn(&Expr) -> Result<i64>,
) -> Result<Expr> {
    let [body, var, lo, hi] = args else {
        return Err("Expected indexed operands".into());
    };
    if !var.1.is_empty() || !is_loop_variable(&var.0) {
        return Err("Expected valid loop variable".into());
    }
    let (base, limit) = match op {
        "indexed_union" => ("union", 64),
        "indexed_intersect" => ("intersect", 64),
        "indexed_direct_sum" => ("direct_sum", 32),
        "indexed_tensor_product" => ("tensor_product", 10),
        _ => return Err("Unknown indexed operation".into()),
    };
    let (a, b) = (bound(lo)?, bound(hi)?);
    if b.checked_sub(a).is_none_or(|d| d < 0 || d > limit) {
        return Err(format!(
            "Indexed range {a}..{b} is empty or exceeds {limit}"
        ));
    }
    let expanded = (a..=b)
        .map(|k| subst_expr(body, &var.0, &k.to_string()))
        .collect();
    Ok(Expr(base.into(), expanded))
}

fn contains_atom(expr: &Expr, target: &str) -> bool {
    if expr.1.is_empty() {
        return expr.0 == target;
    }
    expr.1.iter().any(|c| contains_atom(c, target))
}
/// The new dummy must also avoid symbols in bounds and limit points.
fn pick_safe_loop_var(children: &[Expr], raw_var: &str) -> String {
    if !matches!(raw_var, "i" | "e") {
        return raw_var.to_owned();
    }
    [
        "k", "j", "m", "n", "p", "q", "r", "s", "t", "u", "v", "w", "x", "y", "z",
    ]
    .into_iter()
    .map(str::to_owned)
    .chain((0..).map(|idx| format!("k{idx}")))
    .find(|name| !children.iter().any(|child| contains_atom(child, name)))
    .expect("a finite expression cannot contain every name")
}

pub fn is_matrix_expr(expr: &Expr) -> bool {
    match expr.0.as_str() {
        "matrix" => true,
        "list" => !expr.1.is_empty() && expr.1.iter().all(|row| row.0 == "list"),
        "+" | "-" | "*" | "direct_sum" | "tensor_product" => expr.1.iter().any(is_matrix_expr),
        "^"
        | "/"
        | "neg"
        | "inverse"
        | "transpose"
        | "rref"
        | "indexed_direct_sum"
        | "indexed_tensor_product" => expr.1.first().is_some_and(is_matrix_expr),
        _ => false,
    }
}

/// Native numeric output for closed expressions. Preserve the engine's
/// grouping and solution order. A partially evaluated symbolic expression
/// (for example, Sin[x] + 0.5) is not a numerical answer.
pub fn decimal_output(text: &str, variable: &str) -> Option<String> {
    if text.len() > 16384 || !text.contains('.') {
        return None;
    }
    let text = text.trim_start_matches("list").replace("*^", "e");
    let values = if is_variable(variable) {
        text.replace(&format!("{variable} -> "), "")
    } else {
        text.clone()
    };
    let numeric = !matches!(values.trim_end().as_bytes().last(), Some(b'+' | b'-'))
        && split_decimal_tokens(&values)
            .into_iter()
            .all(|s| matches!(s, "I" | "i") || s.parse::<f64>().is_ok_and(f64::is_finite));
    numeric.then(|| text.replace(" -> ", " = "))
}

fn split_decimal_tokens(values: &str) -> Vec<&str> {
    let bytes = values.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    for (idx, ch) in values.char_indices() {
        let is_delim = matches!(
            ch,
            ' ' | ',' | '{' | '}' | '[' | ']' | '*' | '(' | ')' | '\n'
        );
        let is_bin_sign =
            matches!(ch, '+' | '-') && !(idx > 0 && matches!(bytes[idx - 1], b'e' | b'E'));
        if is_delim || is_bin_sign {
            if start < idx {
                out.push(&values[start..idx]);
            }
            start = idx + ch.len_utf8();
        }
    }
    if start < values.len() {
        out.push(&values[start..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn variable_allow_list_supports_greek_and_numeric_subscripts() {
        for v in ["x", "a1", "alpha", "theta0", "Omega", "lambda12"] {
            assert!(is_variable(v), "{v}");
        }
        for bad in ["pi", "e", "i", "oo", "sin", "alpha_1", "A", "xy", "1x", ""] {
            assert!(!is_variable(bad), "{bad}");
        }
    }
    #[test]
    fn loop_renaming_avoids_bounds_and_preserves_shadowed_indices() {
        let atom = |name: &str| Expr(name.into(), vec![]);
        let inner = Expr(
            "sum".into(),
            vec![atom("i"), atom("i"), atom("1"), atom("i")],
        );
        let args = [inner, atom("i"), atom("k"), atom("j")];
        let fresh = pick_safe_loop_var(&args, "i");
        assert!(!matches!(fresh.as_str(), "k" | "j" | "i"));
        let result = subst_expr(&args[0], "i", &fresh);
        assert_eq!(result.1[0].0, "i");
        assert_eq!(result.1[1].0, "i");
        assert_eq!(result.1[3].0, fresh);
    }

    #[test]
    fn numerical_sets_keep_grouping_without_leaking_free_parameters() {
        assert_eq!(
            decimal_output("{{x -> -1.414}, {x -> 1.414}}", "x").as_deref(),
            Some("{{x = -1.414}, {x = 1.414}}")
        );
        assert_eq!(
            decimal_output("{{alpha -> 1.5}}", "alpha").as_deref(),
            Some("{{alpha = 1.5}}")
        );
        assert_eq!(
            decimal_output("list[-1.414,1.414]", "x").as_deref(),
            Some("[-1.414,1.414]")
        );
        assert_eq!(decimal_output("0.25 + Sin[x]", "x"), None);
        assert_eq!(decimal_output("sqrt(y)+1.5", "y"), None);
        assert_eq!(
            decimal_output("1.5+2.3*i", "x").as_deref(),
            Some("1.5+2.3*i")
        );
        assert_eq!(
            decimal_output("-1.5-2.3*I", "x").as_deref(),
            Some("-1.5-2.3*I")
        );
        assert_eq!(
            decimal_output("1.5e-3+2.3e+4*i", "x").as_deref(),
            Some("1.5e-3+2.3e+4*i")
        );
    }
}
