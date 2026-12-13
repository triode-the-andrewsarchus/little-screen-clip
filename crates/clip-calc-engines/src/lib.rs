use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};

#[derive(Deserialize)]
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

/// Native numeric output for closed expressions. Preserve the engine's
/// grouping and solution order. A partially evaluated symbolic expression
/// (for example, Sin[x] + 0.5) is not a numerical answer.
pub fn decimal_output(text: &str, variable: &str) -> Option<String> {
    if text.len() > 16384 || !text.contains('.') {
        return None;
    }
    let text = text.trim_start_matches("list").replace("*^", "e");
    let values = if variable.len() == 1 && variable.as_bytes()[0].is_ascii_alphabetic() {
        text.replace(&format!("{variable} -> "), "")
    } else {
        text.clone()
    };
    let numeric = values
        .split([' ', ',', '{', '}', '[', ']', '*', '(', ')', '\n'])
        .filter(|s| !s.is_empty())
        .all(|s| matches!(s, "I" | "i" | "+" | "-") || s.parse::<f64>().is_ok_and(f64::is_finite));
    numeric.then(|| text.replace(" -> ", " = "))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numerical_sets_keep_grouping_without_leaking_free_parameters() {
        assert_eq!(
            decimal_output("{{x -> -1.414}, {x -> 1.414}}", "x").as_deref(),
            Some("{{x = -1.414}, {x = 1.414}}")
        );
        assert_eq!(
            decimal_output("list[-1.414,1.414]", "x").as_deref(),
            Some("[-1.414,1.414]")
        );
        assert_eq!(decimal_output("0.25 + Sin[x]", "x"), None);
        assert_eq!(decimal_output("sqrt(y)+1.5", "y"), None);
    }
}
