//! Only this small math language crosses the worker boundary. Cassette also
//! supports raw Python, which must never execute from the workbench.
use super::Result;
use friendly_compiler::{CompileResult, TapeReferenceTable, compile_with_refs};
use pest::{Parser, iterators::Pair};
use std::collections::HashMap;

#[derive(pest_derive::Parser)]
#[grammar = "tools/calculator/math.pest"]
struct Math;

#[derive(Clone, Debug, serde::Serialize)]
pub struct Expr(pub String, pub Vec<Expr>);

#[derive(Default)]
pub struct Scope {
    pub refs: TapeReferenceTable,
    pub vars: HashMap<String, String>,
}

pub struct Input {
    pub expr: Expr,
    pub binding: Option<String>,
    pub lowered: String,
}

fn normalize(input: &str) -> String {
    input
        .trim()
        .replace('π', "pi")
        .replace('×', "*")
        .replace('÷', "/")
        .replace('−', "-")
}

const GREEK_VARIABLES: &[&str] = &[
    "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa",
    "lambda", "mu", "nu", "xi", "omicron", "rho", "sigma", "tau", "upsilon", "phi", "chi", "psi",
    "omega", "Delta", "Theta", "Lambda", "Xi", "Sigma", "Upsilon", "Phi", "Psi", "Omega",
];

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

impl Scope {
    pub fn preview(&self, input: &str) -> Option<f64> {
        if input.len() > 192 || input.trim().is_empty() {
            return None;
        }
        let expr = self
            .resolve(parse(&degrees(&normalize(input))).ok()?, &mut 128, 0)
            .ok()?;
        super::check::value(&expr, "", 0.)
    }

    pub fn compile(&self, input: &str) -> Result<Input> {
        let input = normalize(input);
        if input.is_empty() || input.len() > 1024 {
            return Err("Enter a calculation up to 1024 bytes.".into());
        }
        if input.matches(['(', '[']).count() > 32
            || input.matches(['+', '-', '*', '/', '^', '!']).count() > 100
        {
            return Err("Expression is too complex.".into());
        }
        let input = degrees(&input);
        let input = default_plot_range(input);
        if let Some(body) = input.strip_prefix("plot ")
            && !body.contains("..")
            && body.contains('x')
            && let Ok(expr) = parse(body)
        {
            let expr = self.resolve(expr, &mut 512, 0)?;
            let bounds = parse("[x,-pi,pi]")?;
            return Ok(Input {
                expr: Expr("plot".into(), vec![expr, bounds]),
                binding: None,
                lowered: input,
            });
        }
        let lowered = match compile_with_refs(&input, &self.refs) {
            CompileResult::Success { generated_sage, .. } => generated_sage,
            CompileResult::Bypass { raw_sage } => raw_sage,
            CompileResult::Ambiguous { candidates } => {
                return Err(format!(
                    "Choose a variable. Try {}",
                    candidates.join(" or ")
                ));
            }
            CompileResult::Error(e) => {
                return Err(format!(
                    "{} {}",
                    e.message,
                    e.suggestion.unwrap_or_default()
                ));
            }
        };
        let (binding, body) = assignment(&lowered);
        let expr = parse(body)?;
        let mut remaining = 512;
        let mut expr = self.resolve(expr, &mut remaining, 0)?;
        // Casette can infer an electrical unit from a bound variable like A.
        if expr.0 == "__casette_convert" && expr.1.len() == 1 && expr.1[0].constant_math() {
            expr = expr.1.remove(0);
        }
        Ok(Input {
            expr,
            binding,
            lowered,
        })
    }

    pub(crate) fn resolve(&self, expr: Expr, budget: &mut usize, depth: usize) -> Result<Expr> {
        if *budget == 0 || depth > 36 {
            return Err("Expression or tape reference is too complex.".into());
        }
        *budget -= 1;
        let Expr(op, args) = expr;
        let reference = op
            .strip_prefix("__casette_tape_refs[")
            .and_then(|n| n.trim_end_matches(']').parse::<usize>().ok());
        let reference = if op == "ans" && args.is_empty() {
            Some(
                *self
                    .refs
                    .entries()
                    .keys()
                    .max()
                    .ok_or("No reusable answer yet.")?,
            )
        } else {
            reference
        };
        let source = reference
            .and_then(|i| self.refs.entries().get(&i))
            .or_else(|| self.vars.get(&op));
        if args.is_empty()
            && let Some(text) = source
        {
            return Self::default().resolve(parse(text)?, budget, depth + 1);
        }
        let children = args
            .into_iter()
            .map(|e| self.resolve(e, budget, depth + 1))
            .collect::<Result<Vec<_>>>()?;
        Ok(Expr(op, children))
    }
}

fn default_plot_range(input: String) -> String {
    if !input.contains("..")
        && !input.contains('=')
        && let Some(mut plot) = friendly_compiler::ir::PlotFormulaIR::parse(&input)
        && plot.expression == input[4..].trim()
        && !plot.expression.is_empty()
    {
        plot.lower_bound = Some("-pi".into());
        plot.upper_bound = Some("pi".into());
        return plot.friendly_input();
    }
    input
}

fn assignment(source: &str) -> (Option<String>, &str) {
    if let Some((line, name)) = source.split_once('\n')
        && let Some((lhs, body)) = line.split_once('=')
        && lhs.trim() == name
        && name.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return (Some(name.to_owned()), body);
    }
    (None, source)
}

pub fn parse(text: &str) -> Result<Expr> {
    if text.len() > 8192
        || text.matches(['(', '[']).count() > 64
        || text.matches(['+', '-', '*', '/', '^', '!']).count() > 100
    {
        return Err("Expression is too complex.".into());
    }
    let mut pairs = Math::parse(Rule::line, text).map_err(
        |_| "Expected a math expression. Use * for multiplication and parentheses for functions.",
    )?;
    build(pairs.next().unwrap().into_inner().next().unwrap())
}

fn build(p: Pair<Rule>) -> Result<Expr> {
    match p.as_rule() {
        Rule::expression => {
            let mut items = p.into_inner().peekable();
            binary(&mut items, 0)
        }
        Rule::call | Rule::list | Rule::tuple => {
            let kind = p.as_rule();
            let mut parts = p.into_inner();
            let name = if kind == Rule::call {
                parts.next().unwrap().as_str()
            } else {
                "list"
            };
            let mut args = parts.map(build).collect::<Result<Vec<_>>>()?;
            if kind == Rule::tuple && args.len() == 1 {
                return Ok(args.remove(0));
            }
            Ok(Expr(name.into(), args))
        }
        _ => Ok(Expr(p.as_str().into(), vec![])),
    }
}

type Items<'a> = std::iter::Peekable<pest::iterators::Pairs<'a, Rule>>;

// A leading minus binds less tightly than a power, even in x^-2.
fn binary(items: &mut Items, min: u8) -> Result<Expr> {
    let mut term = items.next().unwrap().into_inner().peekable();
    let mut negative = false;
    while term.peek().is_some_and(|p| p.as_rule() == Rule::sign) {
        negative ^= term.next().unwrap().as_str() == "-";
    }
    let mut left = build(term.next().unwrap())?;
    for suffix in term {
        let op = suffix
            .into_inner()
            .next()
            .map_or("factorial", |n| n.as_str());
        left = Expr(op.into(), vec![left]);
    }
    while let Some(pair) = items.peek() {
        let (op, prec) = match pair.as_str() {
            "=" | "==" => ("==", 1),
            "!=" => ("!=", 1),
            "<=" => ("<=", 1),
            ">=" => (">=", 1),
            "<" => ("<", 1),
            ">" => (">", 1),
            "+" => ("+", 2),
            "-" => ("-", 2),
            "*" => ("*", 3),
            "/" => ("/", 3),
            _ => ("^", 4),
        };
        if prec < min {
            break;
        }
        if negative && prec < 4 {
            left = Expr("neg".into(), vec![left]);
            negative = false;
        }
        items.next();
        let right = binary(items, prec + u8::from(prec != 4))?;
        left = Expr(op.into(), vec![left, right]);
    }
    Ok(if negative {
        Expr("neg".into(), vec![left])
    } else {
        left
    })
}

impl Expr {
    fn constant_math(&self) -> bool {
        if self.1.is_empty() {
            self.0.parse::<f64>().is_ok() || matches!(self.0.as_str(), "pi" | "e")
        } else {
            self.1.iter().all(Self::constant_math)
        }
    }

    pub fn source(&self) -> String {
        let Self(name, args) = self;
        match (name.as_str(), args.as_slice()) {
            (_, []) => name.clone(),
            ("list", _) => format!("[{}]", self.joined()),
            ("neg", [a]) => format!("(-{})", a.source()),
            ("not", [a]) => format!("not({})", a.source()),
            ("+" | "-" | "*" | "/" | "^" | "==" | "!=" | "<" | "<=" | ">" | ">=", [a, b]) => {
                format!("({}{}{})", a.source(), name, b.source())
            }
            ("and" | "or", [a, b]) => format!("{name}({},{})", a.source(), b.source()),
            ("piecewise", _) => format!("piecewise({})", self.joined()),
            ("branch", [val, cond]) => format!("branch({},{})", val.source(), cond.source()),
            _ => format!("{}({})", name, self.joined()),
        }
    }
    fn joined(&self) -> String {
        self.1
            .iter()
            .map(Self::source)
            .collect::<Vec<_>>()
            .join(",")
    }
    pub fn variable(&self) -> &str {
        if self.0 == "limit"
            && let Some(Self(eq, eq_args)) = self.1.get(1)
            && eq == "=="
            && let Some(v) = eq_args.first()
        {
            return &v.0;
        }
        if self.0 == "piecewise" {
            for branch in &self.1 {
                if let Some(cond) = branch.1.get(1)
                    && let Some(v) = first_variable(cond)
                {
                    return v;
                }
            }
        }
        match self.1.get(1) {
            Some(Self(name, args))
                if matches!(
                    self.0.as_str(),
                    "integrate"
                        | "integral"
                        | "nintegrate"
                        | "derivative"
                        | "diff"
                        | "plot"
                        | "solve"
                ) =>
            {
                args.first().map_or(name, |v| &v.0)
            }
            _ => "x",
        }
    }
}

fn first_variable(expr: &Expr) -> Option<&str> {
    if expr.1.is_empty() && is_variable(&expr.0) {
        return Some(&expr.0);
    }
    expr.1.iter().find_map(first_variable)
}

fn degrees(text: &str) -> String {
    let mut result = String::new();
    for c in text.chars() {
        if c == '°' {
            let end = result.trim_end().len();
            let start = result[..end]
                .rfind(|c: char| !c.is_ascii_digit() && c != '.')
                .map_or(0, |i| i + result[i..].chars().next().unwrap().len_utf8());
            if start < end {
                result.insert(start, '(');
                result.push_str("*pi/180)");
                continue;
            }
        }
        result.push(c);
    }
    result
}

#[test]
fn degree_and_ans() {
    let mut scope = Scope::default();
    scope.refs.insert(1, "2+3".into());
    for (s, v) in [("ans*2", 10.), ("sin(30°)", 0.5)] {
        assert!((scope.preview(s).unwrap() - v).abs() < 1e-10);
        let expr = scope.compile(s).unwrap().expr;
        assert!(
            (super::check::value(&expr, "", 0.).unwrap() - v).abs() < 1e-10,
            "{expr:?}"
        );
    }
}

/// Keep in sync with `clip_calc_engines::is_variable` and `sage_worker.py::is_variable`.
#[test]
fn is_variable_matches_greek_subscripts_and_reserved_exclusions() {
    for valid in [
        "x",
        "y",
        "z",
        "n",
        "t0",
        "x12",
        "alpha",
        "alpha12",
        "beta",
        "gamma",
        "delta",
        "epsilon",
        "zeta",
        "eta",
        "theta",
        "theta007",
        "iota",
        "kappa",
        "lambda",
        "mu",
        "nu",
        "xi",
        "omicron",
        "rho",
        "sigma",
        "tau",
        "upsilon",
        "phi",
        "chi",
        "psi",
        "omega",
        "Delta",
        "Theta",
        "Lambda",
        "Xi",
        "Sigma",
        "Upsilon",
        "Phi",
        "Psi",
        "Omega",
        "Omega999999",
    ] {
        assert!(is_variable(valid), "expected valid variable {valid:?}");
    }
    for invalid in [
        "",
        "pi",
        "e",
        "i",
        "I",
        "oo",
        "infinity",
        "true",
        "false",
        "A",
        "B",
        "xy",
        "Gamma",
        "alpha_1",
        "phi1234567",
        "epsilon1234567890",
        "π",
    ] {
        assert!(
            !is_variable(invalid),
            "expected invalid variable {invalid:?}"
        );
    }
}
