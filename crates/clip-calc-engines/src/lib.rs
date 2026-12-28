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
