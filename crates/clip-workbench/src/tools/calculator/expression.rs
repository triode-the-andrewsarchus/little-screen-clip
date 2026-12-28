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
            && let Ok(expr) = parse(body)
            && contains_free_var(&expr, "x", &mut Vec::new())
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
        self.resolve_with_bound(expr, &[], budget, depth)
    }

    fn resolve_slot(
        &self,
        slot: &mut Expr,
        bound: &[String],
        budget: &mut usize,
        depth: usize,
    ) -> Result<()> {
        let taken = std::mem::replace(slot, Expr(String::new(), vec![]));
        *slot = self.resolve_with_bound(taken, bound, budget, depth)?;
        Ok(())
    }

    fn resolve_with_bound(
        &self,
        expr: Expr,
        bound: &[String],
        budget: &mut usize,
        depth: usize,
    ) -> Result<Expr> {
        if *budget == 0 || depth > 36 {
            return Err("Expression or tape reference is too complex.".into());
        }
        *budget -= 1;
        let Expr(op, mut args) = expr;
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
        let is_bound = bound.iter().any(|b| b == &op);
        let source = reference
            .and_then(|i| self.refs.entries().get(&i))
            .or_else(|| (!is_bound).then(|| self.vars.get(&op)).flatten());
        if args.is_empty()
            && let Some(text) = source
        {
            return Self::default().resolve(parse_internal(text)?, budget, depth + 1);
        }

        let with_bound = |var_name: &str| {
            let mut next = bound.to_vec();
            next.push(var_name.to_owned());
            next
        };

        match (op.as_str(), args.as_mut_slice()) {
            (
                "sum"
                | "product"
                | "indexed_union"
                | "indexed_intersect"
                | "indexed_direct_sum"
                | "indexed_tensor_product",
                [body, var, lo, hi],
            ) if var.1.is_empty() => {
                let inner = with_bound(&var.0);
                self.resolve_slot(lo, bound, budget, depth + 1)?;
                self.resolve_slot(hi, bound, budget, depth + 1)?;
                self.resolve_slot(body, &inner, budget, depth + 1)?;
                return Ok(Expr(op, args));
            }
            ("integrate" | "integral" | "nintegrate", [body, var]) if var.1.is_empty() => {
                let inner = with_bound(&var.0);
                self.resolve_slot(body, &inner, budget, depth + 1)?;
                return Ok(Expr(op, args));
            }
            ("integrate" | "integral" | "nintegrate", [body, var, lo, hi]) if var.1.is_empty() => {
                let inner = with_bound(&var.0);
                self.resolve_slot(lo, bound, budget, depth + 1)?;
                self.resolve_slot(hi, bound, budget, depth + 1)?;
                self.resolve_slot(body, &inner, budget, depth + 1)?;
                return Ok(Expr(op, args));
            }
            ("integrate" | "integral" | "nintegrate" | "plot", [body, list])
                if list.0 == "list" && list.1.len() == 3 && list.1[0].1.is_empty() =>
            {
                let inner = with_bound(&list.1[0].0);
                self.resolve_slot(&mut list.1[1], bound, budget, depth + 1)?;
                self.resolve_slot(&mut list.1[2], bound, budget, depth + 1)?;
                self.resolve_slot(body, &inner, budget, depth + 1)?;
                return Ok(Expr(op, args));
            }
            ("diff" | "derivative", [body, var]) if var.1.is_empty() => {
                let inner = with_bound(&var.0);
                self.resolve_slot(body, &inner, budget, depth + 1)?;
                return Ok(Expr(op, args));
            }
            ("diff" | "derivative", [body, var, order]) if var.1.is_empty() => {
                let inner = with_bound(&var.0);
                self.resolve_slot(order, bound, budget, depth + 1)?;
                self.resolve_slot(body, &inner, budget, depth + 1)?;
                return Ok(Expr(op, args));
            }
            ("limit", [body, eq, rest @ ..])
                if eq.0 == "==" && eq.1.len() == 2 && eq.1[0].1.is_empty() =>
            {
                let inner = with_bound(&eq.1[0].0);
                self.resolve_slot(&mut eq.1[1], bound, budget, depth + 1)?;
                for extra in rest {
                    self.resolve_slot(extra, bound, budget, depth + 1)?;
                }
                self.resolve_slot(body, &inner, budget, depth + 1)?;
                return Ok(Expr(op, args));
            }
            ("solve", [eq, var]) if var.1.is_empty() => {
                let inner = with_bound(&var.0);
                self.resolve_slot(eq, &inner, budget, depth + 1)?;
                return Ok(Expr(op, args));
            }
            ("taylor", [body, var, pt, order]) if var.1.is_empty() => {
                let inner = with_bound(&var.0);
                self.resolve_slot(pt, bound, budget, depth + 1)?;
                self.resolve_slot(order, bound, budget, depth + 1)?;
                self.resolve_slot(body, &inner, budget, depth + 1)?;
                return Ok(Expr(op, args));
            }
            _ => {}
        }

        let children = args
            .into_iter()
            .map(|e| self.resolve_with_bound(e, bound, budget, depth + 1))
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
    parse_with_limits(text, 8192, 64, 100)
}

fn parse_internal(text: &str) -> Result<Expr> {
    parse_with_limits(text, 32768, 256, 512)
}

fn parse_with_limits(
    text: &str,
    max_bytes: usize,
    max_parens: usize,
    max_ops: usize,
) -> Result<Expr> {
    if text.len() > max_bytes
        || text.matches(['(', '[']).count() > max_parens
        || text.matches(['+', '-', '*', '/', '^', '!']).count() > max_ops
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
            if kind == Rule::call && name == "limit" && args.len() == 3 && args[2].1.is_empty() {
                match args[2].0.as_str() {
                    "from_above" => args[2].0 = "+".into(),
                    "from_below" => args[2].0 = "-".into(),
                    _ => {}
                }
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
            ("set", []) => "set()".into(),
            ("list", _) => format!("[{}]", self.joined()),
            (_, []) => name.clone(),
            ("limit", [f, eq, dir]) if dir.1.is_empty() && matches!(dir.0.as_str(), "+" | "-") => {
                let d = if dir.0 == "+" {
                    "from_above"
                } else {
                    "from_below"
                };
                format!("limit({},{},{d})", f.source(), eq.source())
            }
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
                    && let Some(v) = first_free_variable(cond, &mut Vec::new())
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
            _ => {
                let mut bound = Vec::new();
                if contains_free_var(self, "x", &mut bound) {
                    "x"
                } else {
                    first_free_variable(self, &mut bound).unwrap_or("x")
                }
            }
        }
    }
}

fn first_free_variable<'a>(expr: &'a Expr, bound: &mut Vec<&'a str>) -> Option<&'a str> {
    visit_free_variables(expr, bound, &mut Some)
}

fn contains_free_var<'a>(expr: &'a Expr, target: &str, bound: &mut Vec<&'a str>) -> bool {
    visit_free_variables(expr, bound, &mut |v| (v == target).then_some(())).is_some()
}

fn visit_free_variables<'a, R>(
    expr: &'a Expr,
    bound: &mut Vec<&'a str>,
    f: &mut impl FnMut(&'a str) -> Option<R>,
) -> Option<R> {
    if expr.1.is_empty() {
        return (is_variable(&expr.0) && !bound.contains(&expr.0.as_str()))
            .then(|| f(&expr.0))
            .flatten();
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
        ) if v.1.is_empty() => {
            if let Some(hit) = visit_free_variables(lo, bound, f) {
                return Some(hit);
            }
            if let Some(hit) = visit_free_variables(hi, bound, f) {
                return Some(hit);
            }
            bound.push(&v.0);
            let res = visit_free_variables(body, bound, f);
            bound.pop();
            return res;
        }
        ("integrate" | "integral" | "nintegrate", [body, v]) if v.1.is_empty() => {
            bound.push(&v.0);
            let res = visit_free_variables(body, bound, f);
            bound.pop();
            return res;
        }
        ("integrate" | "integral" | "nintegrate", [body, v, lo, hi]) if v.1.is_empty() => {
            if let Some(hit) = visit_free_variables(lo, bound, f) {
                return Some(hit);
            }
            if let Some(hit) = visit_free_variables(hi, bound, f) {
                return Some(hit);
            }
            bound.push(&v.0);
            let res = visit_free_variables(body, bound, f);
            bound.pop();
            return res;
        }
        ("integrate" | "integral" | "nintegrate" | "plot", [body, list])
            if list.0 == "list" && list.1.len() == 3 && list.1[0].1.is_empty() =>
        {
            if let Some(hit) = visit_free_variables(&list.1[1], bound, f) {
                return Some(hit);
            }
            if let Some(hit) = visit_free_variables(&list.1[2], bound, f) {
                return Some(hit);
            }
            bound.push(&list.1[0].0);
            let res = visit_free_variables(body, bound, f);
            bound.pop();
            return res;
        }
        ("diff" | "derivative", [body, v]) if v.1.is_empty() => {
            bound.push(&v.0);
            let res = visit_free_variables(body, bound, f);
            bound.pop();
            return res;
        }
        ("diff" | "derivative", [body, v, order]) if v.1.is_empty() => {
            if let Some(hit) = visit_free_variables(order, bound, f) {
                return Some(hit);
            }
            bound.push(&v.0);
            let res = visit_free_variables(body, bound, f);
            bound.pop();
            return res;
        }
        ("limit", [body, eq, rest @ ..])
            if eq.0 == "==" && eq.1.len() == 2 && eq.1[0].1.is_empty() =>
        {
            if let Some(hit) = visit_free_variables(&eq.1[1], bound, f) {
                return Some(hit);
            }
            for extra in rest {
                if let Some(hit) = visit_free_variables(extra, bound, f) {
                    return Some(hit);
                }
            }
            bound.push(&eq.1[0].0);
            let res = visit_free_variables(body, bound, f);
            bound.pop();
            return res;
        }
        ("solve", [eq, v]) if v.1.is_empty() => {
            bound.push(&v.0);
            let res = visit_free_variables(eq, bound, f);
            bound.pop();
            return res;
        }
        ("taylor", [body, v, pt, order]) if v.1.is_empty() => {
            if let Some(hit) = visit_free_variables(pt, bound, f) {
                return Some(hit);
            }
            if let Some(hit) = visit_free_variables(order, bound, f) {
                return Some(hit);
            }
            bound.push(&v.0);
            let res = visit_free_variables(body, bound, f);
            bound.pop();
            return res;
        }
        _ => {}
    }
    expr.1
        .iter()
        .find_map(|child| visit_free_variables(child, bound, f))
}

fn degrees(text: &str) -> String {
    let mut result = String::new();
    for c in text.chars() {
        if c == '°' {
            let end = result.trim_end().len();
            let start = if result[..end].ends_with(')') {
                let mut depth = 0usize;
                let mut open_idx = end;
                for (i, ch) in result[..end].char_indices().rev() {
                    match ch {
                        ')' => depth += 1,
                        '(' => {
                            depth = depth.saturating_sub(1);
                            if depth == 0 {
                                open_idx = i;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                open_idx
            } else {
                result[..end]
                    .rfind(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '_')
                    .map_or(0, |i| i + result[i..].chars().next().unwrap().len_utf8())
            };
            if start < end {
                result.truncate(end);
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
    for (s, v) in [
        ("ans*2", 10.),
        ("sin(30°)", 0.5),
        ("sin((30+15)°)", std::f64::consts::FRAC_1_SQRT_2),
    ] {
        assert!((scope.preview(s).unwrap() - v).abs() < 1e-10);
        let expr = scope.compile(s).unwrap().expr;
        assert!(
            (super::check::value(&expr, "", 0.).unwrap() - v).abs() < 1e-10,
            "{expr:?}"
        );
    }
    let sym = scope.compile("sin(x°)").unwrap().expr;
    assert!((super::check::value(&sym, "x", 30.).unwrap() - 0.5).abs() < 1e-10);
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

#[test]
fn scope_resolve_respects_bound_variables() {
    let mut scope = Scope::default();
    scope.vars.insert("x".into(), "5".into());
    scope.vars.insert("n".into(), "10".into());

    assert_eq!(
        super::latex::compile(r"\int_0^n x \, dx", &scope)
            .unwrap()
            .expr
            .source(),
        "integrate(x,x,0,10)"
    );
    assert_eq!(
        super::latex::compile(r"\sum_{n=1}^n n^2", &scope)
            .unwrap()
            .expr
            .source(),
        "sum((n^2),n,1,10)"
    );
    assert_eq!(
        super::latex::compile(r"x + \sum_{x=1}^3 x", &scope)
            .unwrap()
            .expr
            .source(),
        "(5+sum(x,x,1,3))"
    );
    assert_eq!(
        super::latex::compile(r"\lim_{x \to n} (x + n)", &scope)
            .unwrap()
            .expr
            .source(),
        "limit((x+10),(x==10))"
    );
    assert_eq!(
        super::latex::compile(r"\frac{d}{dx}(x^2 + n)", &scope)
            .unwrap()
            .expr
            .source(),
        "diff(((x^2)+10),x)"
    );
    assert_eq!(
        scope
            .compile("solve x^2 - n = 0 for x")
            .unwrap()
            .expr
            .source(),
        "solve((((x^2)-10)==0),x)"
    );
    assert_eq!(
        scope
            .compile("plot sin(x) + n, x=-pi..pi")
            .unwrap()
            .expr
            .source(),
        "plot((sin(x)+10),[x,(-pi),pi])"
    );
}

#[test]
fn expr_variable_infers_free_non_x_variables() {
    let scope = Scope::default();
    assert_eq!(
        super::latex::compile(r"\alpha^2 + 2\alpha", &scope)
            .unwrap()
            .expr
            .variable(),
        "alpha"
    );
    assert_eq!(
        scope.compile("factor theta^2 - 1").unwrap().expr.variable(),
        "theta"
    );
    assert_eq!(scope.compile("a*x + b").unwrap().expr.variable(), "x");
    assert_eq!(scope.compile("2 + 3").unwrap().expr.variable(), "x");
    assert_eq!(
        super::latex::compile(r"\sum_{i=1}^n i^2", &scope)
            .unwrap()
            .expr
            .variable(),
        "n"
    );
}

#[test]
fn roundtrip_refs_handle_empty_sets_lists_one_sided_limits_and_large_matrices() {
    let mut scope = Scope::default();

    let empty_set = super::latex::compile(r"\emptyset", &scope).unwrap();
    assert_eq!(empty_set.expr.source(), "set()");
    scope.refs.insert(1, empty_set.expr.source());
    assert_eq!(
        super::latex::compile(r"#1 \cup \{1\}", &scope)
            .unwrap()
            .expr
            .source(),
        "union(set(),set(1))"
    );

    let empty_list = Expr("list".into(), vec![]);
    assert_eq!(empty_list.source(), "[]");
    scope.refs.insert(2, empty_list.source());
    assert_eq!(scope.compile("len(#2)").unwrap().expr.source(), "len([])");

    let lim = super::latex::compile(r"\lim_{x \to 0^+} \frac{|x|}{x}", &scope).unwrap();
    assert_eq!(lim.expr.source(), "limit((abs(x)/x),(x==0),from_above)");
    scope.refs.insert(3, lim.expr.source());
    let reused_lim = super::latex::compile("#3 + 1", &scope).unwrap();
    assert_eq!(reused_lim.expr.1[0].0, "limit");
    assert_eq!(reused_lim.expr.1[0].1[2].0, "+");

    let mut rows = Vec::new();
    for r in 0..8 {
        let row = (0..8)
            .map(|c| {
                Expr(
                    "+".into(),
                    vec![Expr(r.to_string(), vec![]), Expr(c.to_string(), vec![])],
                )
            })
            .collect();
        rows.push(Expr("list".into(), row));
    }
    let big_mat = Expr("matrix".into(), vec![Expr("list".into(), rows)]);
    let big_src = big_mat.source();
    assert!(parse(&big_src).is_err());
    scope.vars.insert("M".into(), big_src);
    let det_m = super::latex::compile(r"\det(M)", &scope).unwrap();
    assert_eq!(det_m.expr.0, "det");
}

#[test]
fn plain_plot_detects_non_x_var_in_exp_and_max() {
    let scope = Scope::default();
    let exp_t = scope.compile("plot exp(t)").unwrap();
    assert_eq!(exp_t.expr.source(), "plot(exp(t),[t,(-pi),pi])");

    let max_t = scope.compile("plot max(t, 0)").unwrap();
    assert_eq!(max_t.expr.source(), "plot(max(t,0),[t,(-pi),pi])");

    let sin_x = scope.compile("plot sin(x)").unwrap();
    assert_eq!(sin_x.expr.source(), "plot(sin(x),[x,(-pi),pi])");
}
