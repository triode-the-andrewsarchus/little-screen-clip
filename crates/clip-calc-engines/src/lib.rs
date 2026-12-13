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
