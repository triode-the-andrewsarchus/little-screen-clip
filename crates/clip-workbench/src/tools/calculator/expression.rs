//! Only this small math language crosses the worker boundary. Cassette also
//! supports raw Python, which must never execute from the workbench.
use super::Result;
use friendly_compiler::{CompileResult, TapeReferenceTable, compile_with_refs};
use num_rational::BigRational;
use num_traits::{ToPrimitive, Zero};
use pest::{Parser, iterators::Pair};
use std::collections::HashMap;

#[derive(pest_derive::Parser)]
#[grammar = "tools/calculator/math.pest"]
struct Math;

pub(super) const MAX_EXPANSION_NODES: usize = 512;

// Count materialized nodes, including every copy of a substituted argument.
pub(super) fn charge_node(remaining: &mut usize, depth: usize) -> Result<()> {
    if *remaining == 0 || depth > 36 {
        return Err("Expression or function expansion is too complex.".into());
    }
    *remaining -= 1;
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize)]
pub struct Expr(pub String, pub Vec<Expr>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionDef {
    pub params: Vec<String>,
    pub body: Expr,
}

#[derive(Default)]
pub struct Scope {
    pub refs: TapeReferenceTable,
    pub vars: HashMap<String, String>,
    pub funcs: HashMap<String, FunctionDef>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlainInterpretation {
    pub expanded: Option<String>,
    pub notes: Vec<String>,
    pub approx: Option<f64>,
    pub warning: Option<String>,
    pub error: Option<String>,
    pub incomplete: bool,
}

#[derive(Clone, Copy)]
pub enum PlotTarget {
    New,
    Overlay(Option<usize>),
}

pub struct Input {
    pub target: PlotTarget,
    pub expr: Expr,
    pub binding: Option<String>,
    pub func_binding: Option<(String, FunctionDef)>,
    pub unit_output: Option<super::units::UnitOutput>,
    pub quantity_source: Option<String>,
    pub post: super::modifiers::PostProcess,
    pub lowered: String,
}

fn normalized_plain(raw: &str) -> Result<String> {
    let text = degrees(&rewrite_plain_inverse_trig(&normalize(raw)));
    if text.is_empty() || text.len() > 1024 {
        return Err("Enter a calculation up to 1024 bytes.".into());
    }
    if text.matches(['(', '[']).count() > 32
        || text
            .matches(['+', '-', '*', '/', '^', '!', '%', '~', '&', '|', '<', '>'])
            .count()
            > 100
    {
        return Err("Expression is too complex.".into());
    }
    desugar_base_literals(&text)
}

fn normalize(input: &str) -> String {
    input
        .trim()
        .replace('π', "pi")
        .replace(['×', '·', '⋅'], "*")
        .replace('÷', "/")
        .replace('−', "-")
        .replace('∞', "oo")
        .replace('′', "'")
        .replace('″', "''")
        .replace('‴', "'''")
        .replace("**", "^")
}

fn rewrite_plain_inverse_trig(input: &str) -> String {
    const FNS: &[(&str, &str)] = &[
        ("sinh", "asinh"),
        ("cosh", "acosh"),
        ("tanh", "atanh"),
        ("sin", "asin"),
        ("cos", "acos"),
        ("tan", "atan"),
    ];
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let prev_ok = i == 0 || (!bytes[i - 1].is_ascii_alphabetic() && bytes[i - 1] != b'_');
        let mut matched = None;
        if prev_ok {
            for &(name, inv) in FNS {
                if bytes[i..].starts_with(name.as_bytes()) {
                    let mut j = i + name.len();
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if bytes.get(j) == Some(&b'^') {
                        j += 1;
                        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                            j += 1;
                        }
                        let after_exp = if bytes[j..].starts_with(b"(-1)") {
                            Some(j + 4)
                        } else if bytes[j..].starts_with(b"-1") {
                            Some(j + 2)
                        } else {
                            None
                        };
                        if let Some(mut k) = after_exp {
                            while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                                k += 1;
                            }
                            if bytes.get(k) == Some(&b'(') {
                                matched = Some((inv, k));
                                break;
                            }
                        }
                    }
                }
            }
        }
        if let Some((inv, open_paren)) = matched {
            out.push_str(inv);
            i = open_paren;
        } else {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ImplicitTok {
    Number,
    Ident,
    LParen,
    RParen,
    Bang,
    HashRef,
    Prime,
    DotDot,
    Whitespace,
    Other,
}

fn is_plain_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "solve"
            | "plot"
            | "onplot"
            | "diff"
            | "derivative"
            | "integral"
            | "integrate"
            | "limit"
            | "sum"
            | "product"
            | "factor"
            | "expand"
            | "simplify"
            | "taylor"
            | "for"
            | "wrt"
            | "to"
            | "in"
            | "as"
            | "from"
            | "where"
            | "and"
            | "or"
            | "not"
            | "mod"
            | "if"
            | "else"
            | "otherwise"
    )
}

/// Decimal input shared with the bit inspector. Bound the exponent before
/// constructing a power of ten, regardless of the input length.
pub fn decimal(text: &str) -> Option<BigRational> {
    if text.len() > 1024 {
        return None;
    }
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    if number_len(unsigned) != Some(unsigned.len()) {
        return None;
    }
    let (digits, exponent) = super::check::decimal_parts(text)?;
    if exponent.unsigned_abs() > 1500 {
        return None;
    }
    let n = BigRational::from_integer(digits.parse().ok()?);
    Some(n * BigRational::from_integer(10.into()).pow(exponent))
}

// Only for checking constant arguments. Bound the cost of exponentiation
// independently of the input node limit, especially for nested powers.
pub(super) fn exact_constant(expr: &Expr) -> Option<BigRational> {
    const MAX_BITS: u64 = 4096;
    let (a, b) = match expr.1.as_slice() {
        [] => return decimal(&expr.0),
        [a] if expr.0 == "neg" => return Some(-exact_constant(a)?),
        [a, b] => (exact_constant(a)?, exact_constant(b)?),
        _ => return None,
    };
    let value = match expr.0.as_str() {
        "*" => a * b,
        "/" if !b.is_zero() => a / b,
        "+" => a + b,
        "-" => a - b,
        "^" if b.is_integer() => {
            let exponent = b.numer().to_i32()?;
            let bits = a.numer().bits().max(a.denom().bits());
            if bits * u64::from(exponent.unsigned_abs()) > MAX_BITS
                || (a.is_zero() && exponent <= 0)
            {
                return None;
            }
            a.pow(exponent)
        }
        _ => return None,
    };
    (value.numer().bits().max(value.denom().bits()) <= MAX_BITS).then_some(value)
}

/// One numeric token, including a decimal and an optional signed exponent.
/// A pair of dots belongs to a plot range.
pub(super) fn number_len(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut end = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    if bytes.get(end) == Some(&b'.') && bytes.get(end + 1) != Some(&b'.') {
        end += 1;
        end += bytes[end..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
    }
    if end == 0 || &s[..end] == "." {
        return None;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let start = end + 1 + usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
        let digits = bytes[start..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits > 0 {
            end = start + digits;
        }
    }
    Some(end)
}

fn insert_implicit_multiplication(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut tokens: Vec<(ImplicitTok, usize, usize)> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let start = i;
        let ch = input[i..].chars().next().unwrap();
        let kind = if ch.is_ascii_whitespace() {
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            ImplicitTok::Whitespace
        } else if bytes[i..].starts_with(b"..") {
            i += 2;
            ImplicitTok::DotDot
        } else if let Some(len) = number_len(&input[i..]) {
            i += len;
            ImplicitTok::Number
        } else if bytes[i] == b'#' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            ImplicitTok::HashRef
        } else if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            ImplicitTok::Ident
        } else if bytes[i] == b'(' {
            i += 1;
            ImplicitTok::LParen
        } else if bytes[i] == b')' {
            i += 1;
            ImplicitTok::RParen
        } else if bytes[i] == b'!' && bytes.get(i + 1) != Some(&b'=') {
            i += 1;
            ImplicitTok::Bang
        } else if bytes[i] == b'\'' {
            while i < bytes.len() && bytes[i] == b'\'' {
                i += 1;
            }
            ImplicitTok::Prime
        } else {
            i += ch.len_utf8();
            ImplicitTok::Other
        };
        tokens.push((kind, start, i));
    }

    let mut out = String::with_capacity(input.len() + 8);
    let mut prev: Option<(ImplicitTok, usize, usize)> = None;
    for (kind, start, end) in tokens {
        if let Some((pk, _, pend)) = prev
            && pend == start
        {
            let cur_kw = kind == ImplicitTok::Ident && is_plain_keyword(&input[start..end]);
            let need_mul = matches!(
                (pk, kind),
                (
                    ImplicitTok::Number,
                    ImplicitTok::Ident | ImplicitTok::LParen | ImplicitTok::HashRef
                ) | (
                    ImplicitTok::RParen | ImplicitTok::Bang | ImplicitTok::HashRef,
                    ImplicitTok::LParen
                        | ImplicitTok::Number
                        | ImplicitTok::HashRef
                        | ImplicitTok::Ident
                )
            ) && !cur_kw;
            if need_mul {
                out.push('*');
            }
        }
        out.push_str(&input[start..end]);
        prev = if kind == ImplicitTok::Whitespace {
            None
        } else {
            Some((kind, start, end))
        };
    }
    out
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

pub(crate) fn is_reserved_function_name(name: &str) -> bool {
    matches!(
        name,
        "pi" | "e"
            | "i"
            | "I"
            | "oo"
            | "infinity"
            | "true"
            | "false"
            | "ans"
            | "sin"
            | "cos"
            | "tan"
            | "csc"
            | "sec"
            | "cot"
            | "sinh"
            | "cosh"
            | "tanh"
            | "csch"
            | "sech"
            | "coth"
            | "asin"
            | "acos"
            | "atan"
            | "arcsin"
            | "arccos"
            | "arctan"
            | "asinh"
            | "acosh"
            | "atanh"
            | "sqrt"
            | "cbrt"
            | "nthroot"
            | "exp"
            | "ln"
            | "log"
            | "abs"
            | "sign"
            | "sgn"
            | "floor"
            | "ceil"
            | "round"
            | "factorial"
            | "binomial"
            | "gcd"
            | "lcm"
            | "min"
            | "max"
            | "mean"
            | "avg"
            | "variance"
            | "len"
            | "factor"
            | "expand"
            | "simplify"
            | "simplify_full"
            | "solve"
            | "diff"
            | "derivative"
            | "integral"
            | "integrate"
            | "nintegrate"
            | "limit"
            | "sum"
            | "product"
            | "taylor"
            | "subst"
            | "prime"
            | "plot"
            | "onplot"
            | "matrix"
            | "vector"
            | "det"
            | "transpose"
            | "inverse"
            | "rref"
            | "rank"
            | "eigenvalues"
            | "trace"
            | "piecewise"
            | "branch"
            | "set"
            | "list"
            | "union"
            | "intersect"
            | "set_diff"
            | "direct_sum"
            | "tensor_product"
            | "indexed_union"
            | "indexed_intersect"
            | "indexed_direct_sum"
            | "indexed_tensor_product"
            | "erf"
            | "gamma"
            | "mod"
            | "N"
            | "n"
            | "and"
            | "or"
            | "not"
            | "neg"
            | "__casette_convert"
    )
}

pub(crate) fn expr_calls_function(expr: &Expr, name: &str) -> bool {
    (!expr.1.is_empty() && expr.0 == name)
        || expr.1.iter().any(|child| expr_calls_function(child, name))
}

fn is_identifier(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn validate_function_def(name: &str, params: &[String], body: &Expr) -> Result<()> {
    if name.len() > 16 || !is_identifier(name) {
        return Err(format!("Invalid function name '{name}'."));
    }
    if is_reserved_function_name(name) {
        return Err(format!("Cannot redefine built-in '{name}'."));
    }
    if params.is_empty() || params.len() > 8 {
        return Err("Functions must take between 1 and 8 parameters.".into());
    }
    let mut seen = std::collections::HashSet::new();
    for param in params {
        if !is_variable(param) {
            return Err(format!("Invalid function parameter '{param}'."));
        }
        if !seen.insert(param.as_str()) {
            return Err(format!("Duplicate parameter '{param}' in '{name}'."));
        }
    }
    if expr_calls_function(body, name) {
        return Err(format!("Recursive function '{name}' is not supported."));
    }
    Ok(())
}

/// Local values are resolved in order. The main expression sees them all at
/// once, ahead of globals and without capturing a sum or integral's index.
#[derive(Default)]
pub(super) struct WhereClause {
    bindings: Vec<(String, Expr)>,
    constraints: Vec<super::modifiers::DomainConstraint>,
}

impl WhereClause {
    fn names(&self) -> Vec<String> {
        self.bindings.iter().map(|(name, _)| name.clone()).collect()
    }

    pub(super) fn push(&mut self, scope: &Scope, clause: Expr) -> Result<()> {
        if clause.0 == "=="
            && let [var, value] = clause.1.as_slice()
            && var.1.is_empty()
            && is_variable(&var.0)
        {
            if self.bindings.iter().any(|(name, _)| name == &var.0) {
                return Err(format!("Duplicate where binding for {}.", var.0));
            }
            let value = self.resolve(scope, value.clone())?;
            self.bindings.push((var.0.clone(), value));
        } else if let Some(c) = super::modifiers::parse_constraint_expr(&clause) {
            self.constraints.push(c);
        } else {
            return Err("Unsupported where clause. Use var = value or var > value.".into());
        }
        Ok(())
    }

    fn resolve(&self, scope: &Scope, body: Expr) -> Result<Expr> {
        let mut bound = self.names();
        if body.0 == "=="
            && let [var, rhs] = body.1.as_slice()
            && var.1.is_empty()
            && is_variable(&var.0)
            && rhs.has_free(&var.0)
        {
            bound.push(var.0.clone());
        }
        let resolved = scope.resolve_with_bound(body, &bound, &mut { MAX_EXPANSION_NODES }, 0)?;
        if resolved.0 != "==" && expr_has_op(&resolved, "prime") {
            return Err(
                "Define the function before differentiating it, or use dsolve for an ODE.".into(),
            );
        }
        if self.bindings.is_empty() {
            return Ok(resolved);
        }
        let mapping = self
            .bindings
            .iter()
            .map(|(name, value)| (name.as_str(), value))
            .collect();
        subst_params(&resolved, &mapping, &mut { MAX_EXPANSION_NODES }, 0)
    }
}

impl Input {
    pub(super) fn preview_value(&self) -> Option<f64> {
        let value = super::check::value(&self.expr, "", 0.)?;
        if self.post.modifier == Some(super::modifiers::OutputModifier::Dms)
            && self.unit_output.is_some()
        {
            Some(value.to_degrees())
        } else {
            Some(value)
        }
    }

    pub(super) fn new(expr: Expr) -> Self {
        Self {
            target: PlotTarget::New,
            lowered: expr.source(),
            expr,
            quantity_source: None,
            binding: None,
            func_binding: None,
            unit_output: None,
            post: super::modifiers::PostProcess::default(),
        }
    }
}

impl Scope {
    #[cfg(test)]
    pub fn preview(&self, input: &str) -> Option<f64> {
        self.interpret_plain(input).approx
    }

    pub fn interpret_plain(&self, raw: &str) -> PlainInterpretation {
        let mut view = PlainInterpretation::default();
        if raw.trim().is_empty() {
            return view;
        }
        match self.prepare_plain(raw, &mut view) {
            Ok(input) if input.func_binding.is_none() => {
                if input.expr.0 == "solve" {
                    view.notes
                        .push(format!("Solve for {}", input.expr.variable()));
                }
                if let Some(m) = &input.post.modifier {
                    view.notes.push(format!("Format: {}", m.label()));
                }
                view.approx = input.preview_value();
                view.warning = input.unit_output.and_then(|u| u.warning);
            }
            Err(message) => {
                view.incomplete |=
                    is_incomplete_syntax_error(&message) || has_unbalanced_delimiters(raw);
                view.error = Some(message);
            }
            _ => {}
        }
        view
    }

    pub fn compile(&self, input: &str) -> Result<Input> {
        self.prepare_plain(input, &mut PlainInterpretation::default())
    }

    fn prepare_plain(&self, raw: &str, view: &mut PlainInterpretation) -> Result<Input> {
        let normalized = normalized_plain(raw)?;
        let (lhs, clauses, to) = super::modifiers::split_clauses(&normalized);
        if to.is_none() && clauses.is_none() {
            if let Some((name, params, rhs)) = self.split_function_definition(lhs) {
                return self.compile_function(name, params, rhs, view);
            }
            if let Some(result) = self.plain_plot(lhs, None) {
                view.expanded = Some(lhs.to_owned());
                let compiled = result?;
                view.notes.push(format!("Plot ({})", compiled.expr.0));
                return Ok(compiled);
            }
            if let Some(args) = split_dsolve_call(lhs) {
                view.incomplete = args.trim().is_empty();
                view.notes.push("ODE solve".into());
                view.expanded = Some(lhs.to_owned());
                return self.compile_dsolve(&self.prepare_text(args, &[]));
            }
        }
        let locals = self.plain_locals(clauses)?;
        let input = self.prepare_text(lhs, &locals.names());
        let input = default_plot_range(strip_plot_dependent_lhs(lower_primes(&input, self)?));
        if input.trim_end() == "plot" {
            view.expanded = Some("plot …".into());
            view.incomplete = true;
            return Err("Enter a plot expression.".into());
        }
        let (binding, parsed) = self.parse_plain_math(&input)?;
        let result = self.finish_input(parsed.clone(), binding.clone(), &locals, to);
        let unit_ctx = result.as_ref().ok().is_none_or(|i| i.unit_output.is_some());
        let (mut expanded, mut notes) =
            super::units::format_expanded_expr(&parsed, to, self, unit_ctx);
        if let Some(name) = binding {
            expanded = format!("{name} = {expanded}");
        }
        notes.extend(
            locals
                .bindings
                .iter()
                .map(|(n, v)| format!("{n} = {}", v.source())),
        );
        notes.extend(
            locals
                .constraints
                .iter()
                .map(|c| format!("where {}", c.format_display())),
        );
        view.expanded = Some(expanded);
        view.notes = notes;
        result
    }

    fn plain_locals(&self, clauses: Option<&str>) -> Result<WhereClause> {
        let mut locals = WhereClause::default();
        for clause in clauses
            .into_iter()
            .flat_map(super::modifiers::split_where_clauses)
        {
            let prepared = self.prepare_text(clause, &locals.names());
            let lowered = lower_primes(&prepared, self)?;
            let parsed = parse(&normalize_single_eq(&lowered))
                .map_err(|e| format!("Invalid where clause '{clause}': {e}"))?;
            locals.push(self, parsed)?;
        }
        Ok(locals)
    }

    fn parse_plain_math(&self, input: &str) -> Result<(Option<String>, Expr)> {
        // Some shorthand bypasses the friendly compiler's plot detector.
        // Give it the same default interval and unit handling as other plots.
        if let Some(body) = input.strip_prefix("plot ")
            && !body.contains("..")
            && let Ok(expr) = parse(body)
            && expr.has_free("x")
        {
            let plot = Expr("plot".into(), vec![expr, parse("[x,-pi,pi]")?]);
            return Ok((None, plot));
        }
        self.parse_friendly(input)
    }

    pub(super) fn compile_overlay(&self, function: &str, bounds: &Expr) -> Result<Input> {
        let text = normalized_plain(function)?;
        if let Some(plot) = self.plain_plot(&format!("plot {text}"), Some(bounds)) {
            return plot;
        }
        let text = self.prepare_text(&text, std::slice::from_ref(&bounds.1[0].0));
        let body = self.compile_plain_expr(&lower_primes(&text, self)?)?;
        self.finish_input(
            Expr("plot".into(), vec![body, bounds.clone()]),
            None,
            &WhereClause::default(),
            None,
        )
    }

    fn plain_plot(&self, text: &str, inherited: Option<&Expr>) -> Option<Result<Input>> {
        special_plot(text, self, inherited, &mut |s, bound| {
            let prepared = self.prepare_text(s, bound);
            self.compile_plain_expr(&lower_primes(&prepared, self)?)
        })
    }

    fn prepare_text(&self, source: &str, bound: &[String]) -> String {
        let text = desugar_bitwise_ops(source);
        insert_implicit_multiplication(&super::units::desugar_spaced_units(&text, self, bound))
    }

    fn compile_function(
        &self,
        name: String,
        params: Vec<String>,
        rhs: &str,
        view: &mut PlainInterpretation,
    ) -> Result<Input> {
        let signature = format!("{name}({})", params.join(", "));
        if rhs.trim().is_empty() {
            view.incomplete = true;
            view.expanded = Some(format!("{signature} ="));
            return Err("Enter a function body.".into());
        }
        let text = self.prepare_text(rhs, &params);
        let parsed = self.compile_plain_expr(&lower_primes(&text, self)?)?;
        let (expanded, mut notes) = super::units::format_expanded_expr(&parsed, None, self, false);
        notes.retain(|note| {
            !note
                .strip_prefix("Unknown: ")
                .is_some_and(|n| params.iter().any(|p| p == n.trim()))
        });
        view.expanded = Some(format!("{signature} = {expanded}"));
        view.notes = notes;
        self.bind_function(name, params, parsed)
    }

    pub(super) fn bind_function(
        &self,
        name: String,
        params: Vec<String>,
        parsed: Expr,
    ) -> Result<Input> {
        let signature = format!("{name}({})", params.join(", "));
        let body = self.resolve_with_bound(parsed, &params, &mut { MAX_EXPANSION_NODES }, 0)?;
        validate_function_def(&name, &params, &body)?;
        let mut input = Input::new(body.clone());
        input.func_binding = Some((name, FunctionDef { params, body }));
        input.lowered = format!("{signature} = {}", input.lowered);
        Ok(input)
    }

    // Plain text and LaTeX share resolution, dimensional analysis, equation
    // inference and output conversion. Worker input may be dimensionless
    // even when the reusable quantity on the tape is not.
    pub(super) fn finish_input(
        &self,
        mut body: Expr,
        mut binding: Option<String>,
        locals: &WhereClause,
        to: Option<&str>,
    ) -> Result<Input> {
        if let Some(name) = binding.take_if(|name| body.has_free(name)) {
            body = Expr("==".into(), vec![Expr(name, vec![]), body]);
        }
        use super::modifiers::OutputModifier;
        let mut modifier = to.and_then(super::modifiers::parse_output_modifier);
        let unit_target = to.filter(|_| modifier.is_none());
        let mut expr = super::builtins::lower_builtins(
            locals.resolve(self, body)?,
            &mut { MAX_EXPANSION_NODES },
            0,
        )?;
        let angle = modifier == Some(OutputModifier::Dms) && super::units::is_angle(&expr, self);
        let mut unit_output = None;
        let mut quantity_source = None;
        if let Some((unit_ast, out)) = super::units::analyze_and_lower(&expr, unit_target, self)? {
            // On data sizes "decimal" and "binary" select the prefix family.
            if let (super::units::DimExp::DATA, Some(OutputModifier::Decimal)) =
                (out.quantity_dim, &modifier)
            {
                modifier = Some(OutputModifier::UnitDecimalPrefix);
            }
            if unit_ast.0 == "solve" {
                binding = None;
            } else {
                quantity_source = Some(expr.source());
            }
            expr = unit_ast;
            unit_output = Some(out);
        } else if binding.is_none() {
            expr = infer_solve(expr)?;
        }
        super::modifiers::validate_output(
            &expr,
            &locals.constraints,
            modifier.as_ref(),
            unit_output.as_ref(),
            angle,
        )?;
        if modifier == Some(OutputModifier::Factors) {
            expr = Expr("factorint".into(), vec![expr]);
        }
        Ok(Input {
            binding,
            quantity_source,
            unit_output,
            post: super::modifiers::PostProcess {
                modifier,
                constraints: locals.constraints.clone(),
            },
            ..Input::new(expr)
        })
    }

    fn compile_plain_expr(&self, input: &str) -> Result<Expr> {
        let (binding, body) = self.parse_friendly(input)?;
        if binding.is_some() {
            return Err("Function bodies cannot contain chained assignments.".into());
        }
        Ok(body)
    }

    fn parse_friendly(&self, input: &str) -> Result<(Option<String>, Expr)> {
        let lowered = match compile_with_refs(input, &self.refs) {
            CompileResult::Success { generated_sage, .. } => generated_sage,
            CompileResult::Bypass { raw_sage } => raw_sage,
            CompileResult::Ambiguous { candidates } => {
                return Err(format!(
                    "Choose a variable. Try {}",
                    candidates.join(" or ")
                ));
            }
            CompileResult::Error(e) => {
                return Err(
                    format!("{} {}", e.message, e.suggestion.unwrap_or_default())
                        .trim()
                        .to_owned(),
                );
            }
        };
        let (binding, body) = assignment(&lowered);
        let mut parsed = parse(body)?;
        if parsed.0 == "__casette_convert" && parsed.1.len() == 1 {
            parsed = parsed.1.remove(0);
        }
        Ok((binding, parsed))
    }

    fn compile_dsolve(&self, raw_args: &str) -> Result<Input> {
        let parts = split_top_level_args(raw_args)?;
        if parts.is_empty() {
            return Err("dsolve expects an ODE, e.g. dsolve(y'' - 4y' - 12y = 3*exp(5t)).".into());
        }
        let mut parsed_args = Vec::with_capacity(parts.len());
        for part in parts {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                return Err("Empty argument in dsolve(...).".into());
            }
            let lowered = lower_primes(trimmed, self)?;
            let normalized_eq = normalize_single_eq(&lowered);
            parsed_args.push(parse(&normalized_eq)?);
        }
        build_dsolve_expr(parsed_args).map(Input::new)
    }

    fn split_function_definition<'a>(
        &self,
        input: &'a str,
    ) -> Option<(String, Vec<String>, &'a str)> {
        let open = input.find('(')?;
        let name = input[..open].trim();
        if !is_identifier(name) {
            return None;
        }
        let close = find_matching_paren(input, open).ok()?;
        let tail = input[close + 1..].trim_start();
        let (rhs, explicit) = if let Some(rhs) = tail.strip_prefix(":=") {
            (rhs.trim(), true)
        } else {
            (tail.strip_prefix('=')?.trim(), false)
        };
        if rhs.starts_with('=') {
            return None;
        }
        let params: Vec<_> = input[open + 1..close]
            .split(',')
            .map(str::trim)
            .map(str::to_owned)
            .collect();
        // A call on the left can also be an equation. Only := forces
        // definition semantics for a constant body or an invalid signature.
        if !explicit {
            if is_reserved_function_name(name) || !params.iter().all(|p| is_identifier(p)) {
                return None;
            }
            if self.funcs.contains_key(name)
                && let Ok(rhs_expr) = parse(rhs)
                && !params.iter().any(|p| rhs_expr.has_free(p))
            {
                return None;
            }
        }
        Some((name.to_owned(), params, rhs))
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

    // Differentiate the function first. Differentiating sin(0) itself
    // would differentiate a constant and give the wrong value.
    fn primed_call(&self, call: &Expr, order: &Expr, bound: &[String]) -> Result<Option<Expr>> {
        let name = call.0.as_str();
        let parameter = if let Some(def) = self.funcs.get(name) {
            let [p] = def.params.as_slice() else {
                return Err(format!(
                    "Prime notation requires a single-variable function, but '{name}' takes {} parameters.",
                    def.params.len()
                ));
            };
            p.as_str()
        } else if matches!(
            name,
            "sin"
                | "cos"
                | "tan"
                | "asin"
                | "acos"
                | "atan"
                | "arcsin"
                | "arccos"
                | "arctan"
                | "sinh"
                | "cosh"
                | "tanh"
                | "exp"
                | "ln"
                | "log"
                | "sqrt"
                | "erf"
                | "gamma"
                | "abs"
        ) {
            "x"
        } else {
            return Ok(None); // ODE dependent variable
        };
        let (var, point) = match call.1.as_slice() {
            [] => (parameter.to_owned(), None),
            [arg]
                if arg.1.is_empty()
                    && is_variable(&arg.0)
                    && (!self.vars.contains_key(&arg.0) || bound.contains(&arg.0)) =>
            {
                (arg.0.clone(), None)
            }
            [arg] => {
                let var = if arg.contains_atom(parameter) || self.vars.contains_key(parameter) {
                    pick_fresh_diff_var(arg, &self.vars)
                } else {
                    parameter.to_owned()
                };
                (var, Some(arg))
            }
            _ => return Err(format!("Function '{name}' expects 1 argument.")),
        };
        let v = Expr(var, vec![]);
        let mut args = vec![Expr(name.into(), vec![v.clone()]), v.clone()];
        if order.0 != "1" {
            args.push(order.clone());
        }
        let derivative = Expr("diff".into(), args);
        Ok(Some(if let Some(point) = point {
            Expr("subst".into(), vec![derivative, v, point.clone()])
        } else {
            derivative
        }))
    }

    fn resolve_atom(
        &self,
        atom: Expr,
        bound: &[String],
        budget: &mut usize,
        depth: usize,
    ) -> Result<Expr> {
        if bound.contains(&atom.0) {
            return Ok(atom);
        }
        let name = &atom.0;
        let refs = self.refs.entries();
        let index = if name == "ans" {
            Some(*refs.keys().max().ok_or("No reusable answer yet.")?)
        } else {
            name.strip_prefix("__casette_tape_refs[")
                .and_then(|n| n.strip_suffix(']'))
                .and_then(|n| n.parse::<usize>().ok())
        };
        let source = match index {
            Some(i) => refs
                .get(&i)
                .ok_or_else(|| format!("No reusable answer for #{i}."))?,
            None => match self.vars.get(name) {
                Some(value) => value,
                None => return Ok(atom),
            },
        };
        // A reference is a snapshot. Later assignments must not change it.
        Self::default().resolve(parse_internal(source)?, budget, depth + 1)
    }

    fn resolve_binder(
        &self,
        expr: &mut Expr,
        variable: String,
        bound: &[String],
        budget: &mut usize,
        depth: usize,
    ) -> Result<()> {
        let [body, declaration, extras @ ..] = expr.1.as_mut_slice() else {
            unreachable!("a binder has a body and a declaration")
        };
        if matches!(
            expr.0.as_str(),
            "diff" | "derivative" | "integral" | "integrate"
        ) && declaration.1.is_empty()
            && matches!(variable.as_str(), "i" | "I" | "e" | "pi")
        {
            return Err("Use a variable such as x or t for symbolic calculus.".into());
        }
        // As in visit_free_variables, only the body sees the declared name.
        // The endpoints of a range, a limit point and derivative orders use
        // the enclosing scope. Count the declaration and any nested name.
        charge_node(budget, depth + 1)?;
        if !declaration.1.is_empty() {
            charge_node(budget, depth + 2)?;
            for endpoint in &mut declaration.1[1..] {
                self.resolve_slot(endpoint, bound, budget, depth + 2)?;
            }
        }
        for extra in extras {
            self.resolve_slot(extra, bound, budget, depth + 1)?;
        }
        let mut inner = bound.to_vec();
        inner.push(variable);
        self.resolve_slot(body, &inner, budget, depth + 1)
    }

    pub(crate) fn resolve_with_bound(
        &self,
        mut expr: Expr,
        bound: &[String],
        budget: &mut usize,
        depth: usize,
    ) -> Result<Expr> {
        charge_node(budget, depth)?;
        if expr.1.is_empty() {
            return self.resolve_atom(expr, bound, budget, depth);
        }
        if expr.0 == "prime"
            && let [target, order] = expr.1.as_slice()
            && let Some(derivative) = self.primed_call(target, order, bound)?
        {
            return self.resolve_with_bound(derivative, bound, budget, depth + 1);
        }
        if let Some(var) = expr.binder() {
            let variable = var.0.clone();
            self.resolve_binder(&mut expr, variable, bound, budget, depth)?;
            return Ok(expr);
        }
        for child in &mut expr.1 {
            self.resolve_slot(child, bound, budget, depth + 1)?;
        }
        if !bound.contains(&expr.0)
            && let Some(func) = self.funcs.get(&expr.0)
        {
            if expr.1.len() != func.params.len() {
                return Err(format!(
                    "Function '{}' expects {} argument(s), got {}.",
                    expr.0,
                    func.params.len(),
                    expr.1.len()
                ));
            }
            let mapping = func
                .params
                .iter()
                .map(String::as_str)
                .zip(&expr.1)
                .collect();
            return subst_params(&func.body, &mapping, budget, depth + 1);
        }
        Ok(expr)
    }
}

fn fresh_binder_name(old: &str, body: &Expr, mapping: &HashMap<&str, &Expr>) -> String {
    let base = old.trim_end_matches(|c: char| c.is_ascii_digit());
    let base = if is_variable(&format!("{base}1")) {
        base
    } else {
        "v"
    };
    for n in 1.. {
        let candidate = format!("{base}{n}");
        if is_variable(&candidate)
            && !mapping.contains_key(candidate.as_str())
            && !body.contains_atom(&candidate)
            && !mapping.values().any(|expr| expr.contains_atom(&candidate))
        {
            return candidate;
        }
    }
    unreachable!("unbounded integer candidates always produce a fresh variable name")
}

// A declaration is either a single name, [name, lo, hi] or name == point.
// Its name may change to avoid capture, but is never replaced by a value.
fn subst_declaration(
    declaration: &Expr,
    binder: &Expr,
    mapping: &HashMap<&str, &Expr>,
    budget: &mut usize,
    depth: usize,
) -> Result<Expr> {
    charge_node(budget, depth)?;
    if declaration.1.is_empty() {
        return Ok(binder.clone());
    }
    charge_node(budget, depth + 1)?;
    let mut parts = vec![binder.clone()];
    for bound in &declaration.1[1..] {
        parts.push(subst_params(bound, mapping, budget, depth + 1)?);
    }
    Ok(Expr(declaration.0.clone(), parts))
}

// Substitutions are simultaneous. A replacement is copied with an empty
// mapping, so each of its nodes is charged *before* allocation and none of
// its free variables are themselves substituted.
pub(super) fn subst_params(
    expr: &Expr,
    mapping: &HashMap<&str, &Expr>,
    budget: &mut usize,
    depth: usize,
) -> Result<Expr> {
    if expr.1.is_empty()
        && let Some(replacement) = mapping.get(expr.0.as_str())
    {
        return subst_params(replacement, &HashMap::new(), budget, depth);
    }
    charge_node(budget, depth)?;
    if !mapping.is_empty()
        && let Some(var) = expr.binder()
    {
        let mut inner = mapping.clone();
        inner.remove(var.0.as_str());
        let body = &expr.1[0];
        let fresh;
        let binder = if inner
            .iter()
            .any(|(key, value)| value.has_free(&var.0) && body.has_free(key))
        {
            fresh = Expr(fresh_binder_name(&var.0, body, &inner), vec![]);
            inner.insert(&var.0, &fresh);
            &fresh
        } else {
            var
        };
        let body = subst_params(body, &inner, budget, depth + 1)?;
        let variable = subst_declaration(&expr.1[1], binder, mapping, budget, depth + 1)?;
        let mut args = vec![body, variable];
        for extra in &expr.1[2..] {
            args.push(subst_params(extra, mapping, budget, depth + 1)?);
        }
        return Ok(Expr(expr.0.clone(), args));
    }
    let children = expr
        .1
        .iter()
        .map(|child| subst_params(child, mapping, budget, depth + 1))
        .collect::<Result<Vec<_>>>()?;
    Ok(Expr(expr.0.clone(), children))
}

fn expr_has_op(expr: &Expr, op: &str) -> bool {
    expr.0 == op || expr.1.iter().any(|c| expr_has_op(c, op))
}

fn infer_solve(expr: Expr) -> Result<Expr> {
    if expr.0 != "==" || expr.1.len() != 2 || expr_has_op(&expr, "prime") {
        return Ok(expr);
    }
    let mut vars = Vec::new();
    collect_distinct_free_variables(&expr, &mut vars);
    match vars.as_slice() {
        [] => Ok(expr),
        [var] => Ok(Expr("solve".into(), vec![expr, Expr(var.clone(), vec![])])),
        _ => Err(format!(
            "Multiple unknowns ({}): specify \"solve ... for {}\"",
            vars.join(", "),
            vars[0]
        )),
    }
}

fn strip_plot_dependent_lhs(input: String) -> String {
    let trimmed = input.trim_start();
    let Some(rest) = trimmed
        .strip_prefix("plot ")
        .or_else(|| trimmed.strip_prefix("PLOT "))
    else {
        return input;
    };
    let mut depth = 0usize;
    let mut comma_idx = None;
    for (i, b) in rest.bytes().enumerate() {
        match b {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                comma_idx = Some(i);
                break;
            }
            _ => {}
        }
    }
    let (formula, suffix) = match comma_idx {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    if formula.contains("..") {
        return input;
    }
    if let Ok(Expr(op, mut args)) = parse(formula)
        && op == "=="
        && args.len() == 2
    {
        let rhs = args.pop().unwrap();
        let lhs = args.pop().unwrap();
        let valid_dep = lhs.1.is_empty()
            && (is_variable(&lhs.0)
                || (lhs.0.len() == 1 && lhs.0.as_bytes()[0].is_ascii_alphabetic()));
        if valid_dep && !rhs.has_free(&lhs.0) {
            return format!("plot {}{suffix}", rhs.source());
        }
    }
    input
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
        && !body.starts_with('=')
        && lhs.trim() == name.trim()
    {
        let name = name.trim();
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric()) {
            return (Some(name.to_owned()), body);
        }
        // casette-compiler's simple_assignment_echo echoes any `lhs = rhs`
        // starting with an alphabetic char (e.g. `f(x) = 0\nf(x)`). Strip
        // the echoed second line so `line` parses cleanly as an equation.
        return (None, line);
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
        || text.matches(['+', '-', '*', '/', '^', '!', '%']).count() > max_ops
    {
        return Err("Expression is too complex.".into());
    }
    let mut pairs = Math::parse(Rule::line, text).map_err(
        |_| "Expected a math expression. Use * for multiplication and parentheses for functions.",
    )?;
    let mut expr = build(pairs.next().unwrap().into_inner().next().unwrap())?;
    if text.contains('%') {
        expr.lower_percentages();
    }
    Ok(expr)
}

fn build(p: Pair<Rule>) -> Result<Expr> {
    match p.as_rule() {
        Rule::expression => {
            let mut items = p.into_inner().peekable();
            binary(&mut items, 0)
        }
        Rule::empty_set => Ok(Expr("set".into(), vec![])),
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
        let op = match suffix.as_str() {
            "%" => "%",
            "!" => "factorial",
            _ => suffix.into_inner().next().unwrap().as_str(),
        };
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
    /// Lower postfix percentages after operator precedence has been resolved.
    /// A sum of two percentages stays a percentage. Otherwise A ± B% adjusts
    /// the entire A and only evaluates it once.
    pub(super) fn lower_percentages(&mut self) -> bool {
        if self.0 == "%" {
            self.1[0].lower_percentages();
            self.0 = "/".into();
            self.1.push(Expr("100".into(), vec![]));
            return true;
        }
        if matches!(self.0.as_str(), "+" | "-")
            && let [left, right] = self.1.as_mut_slice()
        {
            let left_pct = left.lower_percentages();
            let right_pct = right.lower_percentages();
            if right_pct && !left_pct {
                let op = std::mem::replace(&mut self.0, "*".into());
                let fraction = self.1.pop().unwrap();
                self.1
                    .push(Expr(op, vec![Expr("1".into(), vec![]), fraction]));
            }
            return left_pct && right_pct;
        }
        if self.0 == "neg"
            && let [inner] = self.1.as_mut_slice()
        {
            return inner.lower_percentages();
        }
        for child in &mut self.1 {
            child.lower_percentages();
        }
        false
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
        if self.0 == "dsolve"
            && let Some(ivar) = self.1.get(2)
            && ivar.1.is_empty()
        {
            return &ivar.0;
        }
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
            _ => self.free_variable().unwrap_or("x"),
        }
    }

    pub(super) fn free_variable(&self) -> Option<&str> {
        if self.has_free("x") {
            Some("x")
        } else {
            first_free_variable(self, &mut Vec::new())
        }
    }

    pub(super) fn contains_atom(&self, name: &str) -> bool {
        (self.1.is_empty() && self.0 == name) || self.1.iter().any(|c| c.contains_atom(name))
    }

    pub(super) fn has_free(&self, name: &str) -> bool {
        visit_free_variables(self, &mut Vec::new(), &mut |v| (v == name).then_some(())).is_some()
    }

    // The first argument is the scope. Bounds and orders are outside it.
    pub(super) fn binder(&self) -> Option<&Expr> {
        let variable = match (self.0.as_str(), self.1.as_slice()) {
            ("integrate" | "integral" | "nintegrate" | "plot", [_, list])
                if list.0 == "list" && list.1.len() == 3 =>
            {
                &list.1[0]
            }
            ("limit", [_, eq, ..]) if eq.0 == "==" && eq.1.len() == 2 => &eq.1[0],
            (
                "integrate"
                | "integral"
                | "nintegrate"
                | "sum"
                | "product"
                | "indexed_union"
                | "indexed_intersect"
                | "indexed_direct_sum"
                | "indexed_tensor_product"
                | "diff"
                | "derivative"
                | "solve"
                | "taylor"
                | "subst",
                [_, v, ..],
            ) => v,
            _ => return None,
        };
        variable.1.is_empty().then_some(variable)
    }
}

fn first_free_variable<'a>(expr: &'a Expr, bound: &mut Vec<&'a str>) -> Option<&'a str> {
    visit_free_variables(expr, bound, &mut |v| is_variable(v).then_some(v))
}

pub(crate) fn collect_distinct_free_variables(expr: &Expr, out: &mut Vec<String>) {
    visit_free_variables::<()>(expr, &mut Vec::new(), &mut |v| {
        if is_variable(v) && !out.iter().any(|existing| existing == v) {
            out.push(v.to_owned());
        }
        None
    });
}

pub(crate) fn pick_fresh_diff_var(
    avoid_expr: &Expr,
    known_vars: &HashMap<String, String>,
) -> String {
    for cand in ["t", "u", "v", "w", "x", "y", "z", "p", "q", "r"] {
        if !avoid_expr.contains_atom(cand) && !known_vars.contains_key(cand) {
            return cand.to_owned();
        }
    }
    for n in 1.. {
        let cand = format!("v{n}");
        if !avoid_expr.contains_atom(&cand) && !known_vars.contains_key(&cand) {
            return cand;
        }
    }
    unreachable!("unbounded integer candidates always produce a fresh variable name")
}

pub(super) fn find_matching_paren(input: &str, open_idx: usize) -> Result<usize> {
    let bytes = input.as_bytes();
    let mut depth = 0usize;
    for (idx, &b) in bytes.iter().enumerate().skip(open_idx) {
        if b == b'(' {
            depth += 1;
        } else if b == b')' {
            depth -= 1;
            if depth == 0 {
                return Ok(idx);
            }
        }
    }
    Err("Unclosed '(' in expression.".into())
}

fn count_primes(bytes: &[u8], start: usize) -> Result<(usize, usize)> {
    let mut end = start;
    while end < bytes.len() && bytes[end] == b'\'' {
        end += 1;
    }
    let order = end - start;
    if order > 8 {
        return Err("Derivative order with primes is limited to 8.".into());
    }
    Ok((order, end))
}

fn desugar_base_literals(input: &str) -> Result<String> {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    let mut boundary = true;
    while let Some(ch) = rest.chars().next() {
        // Only reserve b and o as base markers when digits follow. Otherwise
        // a unit such as bar or ohm can immediately follow a zero.
        let literal = match rest.as_bytes() {
            [b'0', b'x' | b'X', ..] => true,
            [b'0', b'b' | b'B' | b'o' | b'O', d, ..] => d.is_ascii_digit() || *d == b'_',
            _ => false,
        };
        if boundary && literal {
            let end = rest
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count();
            let value = crate::tools::calc_extra::parse_integer(&rest[..end], 10)?;
            out.push_str(&value.to_string());
            rest = &rest[end..];
            boundary = false;
        } else {
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
            boundary = !ch.is_alphanumeric() && ch != '_';
        }
    }
    Ok(out)
}

fn desugar_bitwise_ops(input: &str) -> String {
    if !input.contains('&')
        && !input.contains('|')
        && !input.contains('~')
        && !input.contains("<<")
        && !input.contains(">>")
    {
        return input.to_owned();
    }
    fn parse_bitor(s: &str) -> String {
        let parts = split_top_level_str(s, "|");
        if parts.len() == 1 {
            return parse_bitand(parts[0]);
        }
        parts
            .into_iter()
            .map(parse_bitand)
            .reduce(|acc, item| format!("bitor({acc},{item})"))
            .unwrap()
    }
    fn parse_bitand(s: &str) -> String {
        let parts = split_top_level_str(s, "&");
        if parts.len() == 1 {
            return parse_shift(parts[0]);
        }
        parts
            .into_iter()
            .map(parse_shift)
            .reduce(|acc, item| format!("bitand({acc},{item})"))
            .unwrap()
    }
    fn parse_shift(s: &str) -> String {
        let mut depth = 0usize;
        let bytes = s.as_bytes();
        let mut ops: Vec<(usize, &str)> = Vec::new();
        let mut i = 0usize;
        while i + 1 < bytes.len() {
            match bytes[i] {
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth = depth.saturating_sub(1),
                b'<' if depth == 0 && bytes[i + 1] == b'<' => {
                    ops.push((i, "shl"));
                    i += 2;
                    continue;
                }
                b'>' if depth == 0 && bytes[i + 1] == b'>' => {
                    ops.push((i, "shr"));
                    i += 2;
                    continue;
                }
                _ => {}
            }
            i += 1;
        }
        if ops.is_empty() {
            return parse_bitnot(s);
        }
        let mut acc = parse_bitnot(&s[..ops[0].0]);
        for idx in 0..ops.len() {
            let (pos, op_name) = ops[idx];
            let next_end = ops.get(idx + 1).map_or(s.len(), |(p, _)| *p);
            let rhs = parse_bitnot(&s[pos + 2..next_end]);
            acc = format!("{op_name}({acc},{rhs})");
        }
        acc
    }
    fn parse_bitnot(s: &str) -> String {
        let t = s.trim();
        if let Some(rest) = t.strip_prefix('~') {
            return format!("bitnot({})", parse_bitnot(rest));
        }
        // Recurse inside parenthesized sub-expressions and function args.
        let mut out = String::with_capacity(t.len());
        let bytes = t.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'('
                && let Ok(close) = find_matching_paren(t, i)
            {
                let inner = &t[i + 1..close];
                let inner_parts = split_top_level_str(inner, ",");
                let rewritten: Vec<String> = inner_parts.into_iter().map(parse_bitor).collect();
                out.push('(');
                out.push_str(&rewritten.join(","));
                out.push(')');
                i = close + 1;
                continue;
            }
            let ch = t[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
        out
    }
    fn split_top_level_str<'a>(s: &'a str, sep: &str) -> Vec<&'a str> {
        let mut parts = Vec::new();
        let mut depth = 0usize;
        let mut start = 0usize;
        let mut i = 0usize;
        let bytes = s.as_bytes();
        while i < bytes.len() {
            let ch = s[i..].chars().next().unwrap();
            match ch {
                '(' | '[' => depth += 1,
                ')' | ']' => depth = depth.saturating_sub(1),
                _ if depth == 0 && s[i..].starts_with(sep) => {
                    parts.push(s[start..i].trim());
                    i += sep.len();
                    start = i;
                    continue;
                }
                _ => {}
            }
            i += ch.len_utf8();
        }
        parts.push(s[start..].trim());
        parts
    }
    parse_bitor(input)
}

fn emit_diff_call(inner: &str, var: &str, order: usize) -> String {
    if order <= 1 {
        format!("diff({inner}, {var})")
    } else {
        format!("diff({inner}, {var}, {order})")
    }
}

/// Resolve the axis names before the formula. The same typed bounds drive
/// plain text, LaTeX and every overlay on an existing chart.
type PlotParser<'a> = dyn FnMut(&str, &[String]) -> Result<Expr> + 'a;

// Free names in plots normally denote sliders. Only an explicit unit
// suffix (including an angle) should trigger dimensional analysis.
fn lower_plot_units(part: &mut Expr, axes: &[String]) -> Result<()> {
    let marked = visit_free_variables(part, &mut Vec::new(), &mut |name| {
        (name.starts_with("unit__") || matches!(name, "deg" | "rad")).then_some(())
    });
    if marked.is_some() {
        let mut shadow = Scope::default();
        for name in axes {
            shadow.vars.insert(name.clone(), String::new());
        }
        if let Some((lowered, _)) = super::units::analyze_and_lower(part, None, &shadow)? {
            *part = lowered;
        }
    }
    Ok(())
}

fn finish_plot(
    scope: &Scope,
    op: &str,
    mut curves: Vec<Expr>,
    mut ranges: Vec<Expr>,
) -> Result<Input> {
    let axes: Vec<_> = ranges.iter().map(|r| r.1[0].0.clone()).collect();
    let mut budget = MAX_EXPANSION_NODES;
    // The formula and endpoints share the expansion budget. Only the
    // formula binds the axes, so a range can use a saved value.
    let mut resolve = |part: &mut Expr, bound: &[String]| -> Result<()> {
        scope.resolve_slot(part, bound, &mut budget, 0)?;
        lower_plot_units(part, bound)
    };
    for range in &mut ranges {
        for endpoint in &mut range.1[1..] {
            resolve(endpoint, &[])?;
        }
    }
    for curve in &mut curves {
        resolve(curve, &axes)?;
    }
    curves.extend(ranges);
    Ok(Input::new(Expr(op.into(), curves)))
}

fn plot_range(spec: &str, default_var: &str, parser: &mut PlotParser<'_>) -> Result<Expr> {
    let (var, range) = spec
        .split_once('=')
        .map_or((default_var, spec), |(v, r)| (v.trim(), r));
    let var = var.trim_start_matches('\\');
    if !is_variable(var) {
        return Err(format!("Invalid plot variable '{var}'."));
    }
    let (lo, hi) = range
        .split_once("..")
        .ok_or_else(|| format!("Expected a range like {var}=0..1."))?;
    Ok(Expr(
        "list".into(),
        vec![
            Expr(var.into(), vec![]),
            parser(lo.trim(), &[])?,
            parser(hi.trim(), &[])?,
        ],
    ))
}

fn surface_input(body: &str, scope: &Scope, parser: &mut PlotParser<'_>) -> Result<Input> {
    let parts = split_top_level_args(body)?;
    let Some((formula, specs)) = parts.split_first() else {
        return Err("Use plot3d sin(x)*cos(y) or plot z = x^2 - y^2.".into());
    };
    if specs.len() > 2 {
        return Err("A surface accepts one range for x and one for y.".into());
    }
    let mut axes = [None, None];
    for spec in specs {
        let default_axis = if axes[0].is_none() { "x" } else { "y" };
        let bounds = plot_range(spec.trim(), default_axis, parser)?;
        let var = &bounds.1[0].0;
        let index = match var.as_str() {
            "x" => 0,
            "y" => 1,
            _ => return Err(format!("Unknown surface axis '{var}'. Use x or y.")),
        };
        if axes[index].is_some() {
            return Err(format!("Duplicate range for {var}."));
        }
        axes[index] = Some(bounds);
    }
    let [x, y] = axes;
    let bx = x.unwrap_or(parse("[x,-pi,pi]")?);
    let by = y.unwrap_or(parse("[y,-pi,pi]")?);
    let z = parser(formula.trim(), &["x".into(), "y".into()])?;
    finish_plot(scope, "plot3d", vec![z], vec![bx, by])
}

fn curve_input(
    formulas: &[&str],
    range: &str,
    scope: &Scope,
    inherited: Option<&Expr>,
    parser: &mut PlotParser<'_>,
) -> Result<Input> {
    let (op, default_var) = if formulas.len() == 2 {
        ("plot_parametric", "t")
    } else {
        ("plot_polar", "theta")
    };
    let implicit = inherited.is_none() && range.is_empty();
    let mut bounds = if let Some(bounds) = inherited {
        bounds.clone()
    } else if range.is_empty() {
        parse(&format!("[{default_var},0,2*pi]"))?
    } else {
        plot_range(range, default_var, parser)?
    };
    let implicit_polar = implicit && op == "plot_polar";
    let mut bound = vec![bounds.1[0].0.clone()];
    if implicit_polar {
        bound.push("t".into());
    }
    let curves = formulas
        .iter()
        .map(|s| parser(s.trim(), &bound))
        .collect::<Result<Vec<_>>>()?;
    if implicit_polar && curves[0].has_free("t") && !curves[0].has_free("theta") {
        bounds.1[0].0 = "t".into();
    }
    finish_plot(scope, op, curves, vec![bounds])
}

pub(super) fn special_plot(
    input: &str,
    scope: &Scope,
    inherited: Option<&Expr>,
    parser: &mut PlotParser<'_>,
) -> Option<Result<Input>> {
    let trimmed = input.trim().replace('θ', "theta");
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("plot3d") && trimmed[6..].starts_with([' ', '\t', '(']) {
        let body = trimmed[6..].trim();
        let body = body
            .strip_prefix('(')
            .and_then(|s| s.strip_suffix(')'))
            .filter(|_| find_matching_paren(body, 0).ok() == Some(body.len() - 1))
            .unwrap_or(body);
        return Some(surface_input(body, scope, parser));
    }
    if !lower.starts_with("plot ") {
        return None;
    }
    let rest = trimmed[5..].trim();
    let assignment = |axis: char| {
        rest.strip_prefix(axis)?
            .trim_start()
            .strip_prefix('=')
            .filter(|r| !r.starts_with('='))
            .map(str::trim)
    };
    if let Some(body) = assignment('z') {
        return Some(surface_input(body, scope, parser));
    }
    let polar = if rest
        .get(..6)
        .is_some_and(|s| s.eq_ignore_ascii_case("polar ") || s.eq_ignore_ascii_case("polar\t"))
    {
        Some(rest[6..].trim())
    } else {
        assignment('r')
    };
    if let Some(body) = polar {
        return Some((|| {
            let parts = split_top_level_args(body)?;
            let (formula, range) = match parts.as_slice() {
                [r] => (r.trim(), ""),
                [r, spec] if !spec.trim().is_empty() => (r.trim(), spec.trim()),
                _ => return Err("Use plot polar 1 + cos(theta), theta=0..pi.".into()),
            };
            curve_input(&[formula], range, scope, inherited, parser)
        })());
    }
    // Remove delimiter sizing only for locating the parameter pair.
    let pair = rest.replace(r"\left(", "(").replace(r"\right)", ")");
    if !pair.starts_with('(') {
        return None;
    }
    let close = find_matching_paren(&pair, 0).ok()?;
    let parts = split_top_level_args(&pair[1..close]).ok()?;
    let [x, y] = parts.as_slice() else {
        return None;
    };
    let tail = pair[close + 1..].trim();
    let range = tail.strip_prefix(',').unwrap_or(tail).trim();
    Some(curve_input(&[x, y], range, scope, inherited, parser))
}

fn split_dsolve_call(input: &str) -> Option<&str> {
    let trimmed = input.trim();
    let rest = trimmed
        .strip_prefix("dsolve")
        .or_else(|| trimmed.strip_prefix("DSolve"))
        .or_else(|| trimmed.strip_prefix("desolve"))?;
    let rest = rest.trim_start();
    if !rest.starts_with('(') {
        return None;
    }
    let close = find_matching_paren(rest, 0).ok()?;
    if rest[close + 1..].trim().is_empty() {
        Some(&rest[1..close])
    } else {
        None
    }
}

fn split_top_level_args(input: &str) -> Result<Vec<&str>> {
    let mut parts = Vec::new();
    let mut depth_paren = 0usize;
    let mut depth_bracket = 0usize;
    let mut start = 0usize;
    for (idx, b) in input.bytes().enumerate() {
        match b {
            b'(' => depth_paren += 1,
            b')' => depth_paren = depth_paren.saturating_sub(1),
            b'[' | b'{' => depth_bracket += 1,
            b']' | b'}' => depth_bracket = depth_bracket.saturating_sub(1),
            b',' if depth_paren == 0 && depth_bracket == 0 => {
                parts.push(&input[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    if depth_paren != 0 || depth_bracket != 0 {
        return Err("Unclosed parenthesis or bracket in argument list.".into());
    }
    let tail = &input[start..];
    if !parts.is_empty() || !tail.trim().is_empty() {
        parts.push(tail);
    }
    Ok(parts)
}

fn normalize_single_eq(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len() + 2);
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'=' {
            let prev = i.checked_sub(1).map(|p| bytes[p]);
            let next = bytes.get(i + 1).copied();
            if !matches!(prev, Some(b'<' | b'>' | b'!' | b'=')) && next != Some(b'=') {
                out.push_str("==");
                i += 1;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn find_ode_func_and_ivar(e: &Expr, funcs: &mut Vec<String>, calls: &mut Vec<(String, String)>) {
    match (e.0.as_str(), e.1.as_slice()) {
        ("prime", [target, _]) => {
            if target.1.is_empty() && is_variable(&target.0) {
                if !funcs.contains(&target.0) {
                    funcs.push(target.0.clone());
                }
            } else if target.1.len() == 1
                && is_variable(&target.0)
                && target.1[0].1.is_empty()
                && is_variable(&target.1[0].0)
            {
                if !funcs.contains(&target.0) {
                    funcs.push(target.0.clone());
                }
                calls.push((target.0.clone(), target.1[0].0.clone()));
            }
            return;
        }
        ("diff" | "derivative", [target, ivar, ..]) => {
            if is_variable(&target.0) && ivar.1.is_empty() && is_variable(&ivar.0) {
                if !funcs.contains(&target.0) {
                    funcs.push(target.0.clone());
                }
                calls.push((target.0.clone(), ivar.0.clone()));
            }
            return;
        }
        _ => {}
    }
    for c in &e.1 {
        find_ode_func_and_ivar(c, funcs, calls);
    }
}

fn normalize_ode_ast(e: Expr, func: &str, ivar: &str) -> Expr {
    if e.1.is_empty() {
        return if e.0 == func {
            Expr(func.to_owned(), vec![Expr(ivar.to_owned(), vec![])])
        } else {
            e
        };
    }
    match (e.0.as_str(), e.1.as_slice()) {
        ("prime", [target, order]) => {
            let is_target = (target.0 == func && target.1.is_empty())
                || (target.0 == func
                    && target.1.len() == 1
                    && target.1[0].1.is_empty()
                    && target.1[0].0 == ivar);
            if is_target {
                let y_of_t = Expr(func.to_owned(), vec![Expr(ivar.to_owned(), vec![])]);
                if order.1.is_empty() && order.0 == "1" {
                    return Expr("diff".into(), vec![y_of_t, Expr(ivar.to_owned(), vec![])]);
                }
                return Expr(
                    "diff".into(),
                    vec![y_of_t, Expr(ivar.to_owned(), vec![]), order.clone()],
                );
            }
        }
        ("diff" | "derivative", [target, v]) if target.0 == func && target.1.is_empty() => {
            let y_of_t = Expr(func.to_owned(), vec![v.clone()]);
            return Expr("diff".into(), vec![y_of_t, v.clone()]);
        }
        ("diff" | "derivative", [target, v, order]) if target.0 == func && target.1.is_empty() => {
            let y_of_t = Expr(func.to_owned(), vec![v.clone()]);
            return Expr("diff".into(), vec![y_of_t, v.clone(), order.clone()]);
        }
        _ => {}
    }
    Expr(
        e.0,
        e.1.into_iter()
            .map(|c| normalize_ode_ast(c, func, ivar))
            .collect(),
    )
}

fn normalize_ic_lhs(lhs: Expr, func: &str) -> Result<Expr> {
    match lhs {
        Expr(op, mut args) if op == func && args.len() == 1 => Ok(Expr(op, vec![args.remove(0)])),
        Expr(op, mut args)
            if op == "*" && args.len() == 2 && args[0].1.is_empty() && args[0].0 == func =>
        {
            Ok(Expr(func.to_owned(), vec![args.remove(1)]))
        }
        Expr(op, mut args) if op == "prime" && args.len() == 2 => {
            let ord = args.remove(1);
            let inner = normalize_ic_lhs(args.remove(0), func)?;
            if inner.0 != func || inner.1.len() != 1 {
                return Err(format!(
                    "Initial condition derivative must be of the form {func}'(t0) = v."
                ));
            }
            Ok(Expr("prime".into(), vec![inner, ord]))
        }
        _ => Err(format!(
            "Initial condition must be of the form {func}(t0) = v or {func}'(t0) = v."
        )),
    }
}

fn normalize_initial_conditions(raw: Vec<Expr>, func: &str) -> Result<Expr> {
    let mut conditions = Vec::with_capacity(raw.len());
    for Expr(op, args) in raw {
        let [lhs, rhs]: [Expr; 2] = args
            .try_into()
            .map_err(|_| "Expected y(0) = 1 or a derivative condition.")?;
        if op != "==" {
            return Err("Initial condition must be an equation like y(0) = 1.".into());
        }
        let lhs = normalize_ic_lhs(lhs, func)?;
        conditions.push(Expr(op, vec![lhs, rhs]));
    }
    // Repeating the same condition must not silently replace the earlier value.
    let mut seen = std::collections::HashSet::new();
    for condition in &conditions {
        let lhs = &condition.1[0];
        if !seen.insert(lhs) {
            return Err(format!("Duplicate initial condition for {}.", lhs.source()));
        }
    }
    Ok(Expr("list".into(), conditions))
}

pub(crate) fn build_dsolve_expr(args: Vec<Expr>) -> Result<Expr> {
    if args.is_empty() {
        return Err("dsolve expects an ODE equation.".into());
    }
    let mut iter = args.into_iter();
    let raw_ode = iter.next().unwrap();
    let rest: Vec<Expr> = iter.collect();

    let ode_eq = if raw_ode.0 == "==" && raw_ode.1.len() == 2 {
        raw_ode
    } else {
        Expr("==".into(), vec![raw_ode, Expr("0".into(), vec![])])
    };

    let mut explicit_func: Option<String> = None;
    let mut explicit_ivar: Option<String> = None;
    let mut raw_ics: Vec<Expr> = Vec::new();

    match rest.as_slice() {
        [] => {}
        [single] if single.1.is_empty() && is_variable(&single.0) => {
            explicit_func = Some(single.0.clone());
        }
        [single]
            if single.1.len() == 1
                && is_variable(&single.0)
                && single.1[0].1.is_empty()
                && is_variable(&single.1[0].0) =>
        {
            explicit_func = Some(single.0.clone());
            explicit_ivar = Some(single.1[0].0.clone());
        }
        [f, t] if f.1.is_empty() && is_variable(&f.0) && t.1.is_empty() && is_variable(&t.0) => {
            explicit_func = Some(f.0.clone());
            explicit_ivar = Some(t.0.clone());
        }
        [f, t, ic_list]
            if f.1.is_empty()
                && is_variable(&f.0)
                && t.1.is_empty()
                && is_variable(&t.0)
                && ic_list.0 == "list" =>
        {
            explicit_func = Some(f.0.clone());
            explicit_ivar = Some(t.0.clone());
            raw_ics.extend(ic_list.1.iter().cloned());
        }
        _ if rest.iter().all(|a| a.0 == "==" || a.0 == "list") => {
            for a in rest {
                if a.0 == "list" {
                    raw_ics.extend(a.1);
                } else {
                    raw_ics.push(a);
                }
            }
        }
        _ if rest.len() >= 2
            && rest[0].1.is_empty()
            && is_variable(&rest[0].0)
            && rest[1].1.is_empty()
            && is_variable(&rest[1].0)
            && rest[2..].iter().all(|a| a.0 == "==") =>
        {
            explicit_func = Some(rest[0].0.clone());
            explicit_ivar = Some(rest[1].0.clone());
            raw_ics.extend(rest[2..].iter().cloned());
        }
        _ => {
            return Err(
                "Use dsolve(ode), dsolve(ode, y(0)=1, y'(0)=0), or dsolve(ode, y, t).".into(),
            );
        }
    }

    let mut found_funcs = Vec::new();
    let mut found_calls = Vec::new();
    find_ode_func_and_ivar(&ode_eq, &mut found_funcs, &mut found_calls);

    let func = explicit_func
        .or_else(|| found_funcs.into_iter().next())
        .ok_or("Could not infer dependent function in dsolve; specify dsolve(ode, y, t).")?;

    let mut free_vars = Vec::new();
    collect_distinct_free_variables(&ode_eq, &mut free_vars);
    free_vars.retain(|v| v != &func);

    let ivar = explicit_ivar
        .or_else(|| {
            found_calls
                .into_iter()
                .find(|(f, _)| f == &func)
                .map(|(_, t)| t)
        })
        .or_else(|| {
            if free_vars.iter().any(|v| v == "t") {
                Some("t".to_owned())
            } else if free_vars.iter().any(|v| v == "x") {
                Some("x".to_owned())
            } else if free_vars.len() == 1 {
                Some(free_vars.remove(0))
            } else if free_vars.is_empty() {
                Some(if func == "t" { "x" } else { "t" }.to_owned())
            } else {
                None
            }
        })
        .ok_or_else(|| {
            format!(
                "Multiple possible independent variables ({}); specify dsolve(ode, {func}, var).",
                free_vars.join(", ")
            )
        })?;

    if func == ivar {
        return Err("ODE dependent function and independent variable must differ.".into());
    }

    let norm_ode = normalize_ode_ast(ode_eq, &func, &ivar);
    let mut children = vec![norm_ode, Expr(func.clone(), vec![]), Expr(ivar, vec![])];
    if !raw_ics.is_empty() {
        children.push(normalize_initial_conditions(raw_ics, &func)?);
    }
    Ok(Expr("dsolve".into(), children))
}

fn lower_prime_expr_target(inner: &str, order: usize, scope: &Scope) -> Result<String> {
    let lowered_inner = lower_primes(inner, scope)?;
    let parsed = scope.compile_plain_expr(&lowered_inner)?;
    let mut remaining = 256;
    let resolved = scope.resolve(parsed, &mut remaining, 0)?;
    let mut free = Vec::new();
    collect_distinct_free_variables(&resolved, &mut free);
    let diff_var = match free.len() {
        0 => "x".to_owned(),
        1 => free.remove(0),
        _ => {
            return Err(format!(
                "Ambiguous prime derivative: multiple variables ({}). Use diff(..., var).",
                free.join(", ")
            ));
        }
    };
    Ok(emit_diff_call(
        &format!("({lowered_inner})"),
        &diff_var,
        order,
    ))
}

fn lower_primes(input: &str, scope: &Scope) -> Result<String> {
    if !input.contains('\'') {
        return Ok(input.to_owned());
    }
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len() + 16);
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let ident_start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let ident = &input[ident_start..i];
            if bytes.get(i) == Some(&b'\'') {
                let (order, after_primes) = count_primes(bytes, i)?;
                if bytes.get(after_primes) == Some(&b'(') {
                    let close_idx = find_matching_paren(input, after_primes)?;
                    let arg_raw = &input[after_primes + 1..close_idx];
                    let lowered_arg = lower_primes(arg_raw, scope)?;
                    out.push_str(&format!("prime({ident}({lowered_arg}), {order})"));
                    i = close_idx + 1;
                } else if is_variable(ident)
                    || scope.funcs.contains_key(ident)
                    || is_reserved_function_name(ident)
                {
                    out.push_str(&format!("prime({ident}, {order})"));
                    i = after_primes;
                } else {
                    return Err(format!(
                        "Cannot apply prime derivative notation to '{ident}'."
                    ));
                }
            } else if bytes.get(i) == Some(&b'(') {
                let close_idx = find_matching_paren(input, i)?;
                if bytes.get(close_idx + 1) == Some(&b'\'') {
                    let (order, after_primes) = count_primes(bytes, close_idx + 1)?;
                    let inner_raw = &input[i + 1..close_idx];
                    let lowered_inner = lower_primes(inner_raw, scope)?;
                    let target = format!("{ident}({lowered_inner})");
                    out.push_str(&lower_prime_expr_target(&target, order, scope)?);
                    i = after_primes;
                } else {
                    out.push_str(ident);
                    out.push('(');
                    i += 1;
                }
            } else {
                out.push_str(ident);
            }
        } else if bytes[i] == b'(' {
            let close_idx = find_matching_paren(input, i)?;
            if bytes.get(close_idx + 1) == Some(&b'\'') {
                let (order, after_primes) = count_primes(bytes, close_idx + 1)?;
                let inner_raw = &input[i + 1..close_idx];
                out.push_str(&lower_prime_expr_target(inner_raw, order, scope)?);
                i = after_primes;
            } else {
                out.push('(');
                i += 1;
            }
        } else if bytes[i] == b'\'' {
            return Err("Unexpected prime '\'' operator.".into());
        } else {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    Ok(out)
}

fn has_unbalanced_delimiters(s: &str) -> bool {
    let mut parens = 0i32;
    let mut brackets = 0i32;
    for ch in s.chars() {
        match ch {
            '(' => parens += 1,
            ')' => parens -= 1,
            '[' => brackets += 1,
            ']' => brackets -= 1,
            _ => {}
        }
        if parens < 0 || brackets < 0 {
            return false;
        }
    }
    parens > 0 || brackets > 0
}

fn is_incomplete_syntax_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("expected")
        || lower.contains("unexpected end")
        || lower.contains("unclosed")
        || lower.contains("missing")
        || lower.contains("incomplete")
        || lower.contains("right-hand side")
}

fn visit_free_variables<'a, R>(
    expr: &'a Expr,
    bound: &mut Vec<&'a str>,
    f: &mut impl FnMut(&'a str) -> Option<R>,
) -> Option<R> {
    if expr.1.is_empty() {
        return (!bound.contains(&expr.0.as_str()))
            .then(|| f(&expr.0))
            .flatten();
    }
    if let Some(var) = expr.binder() {
        let args = &expr.1;
        let bounds = args[1].1.iter().skip(1).chain(&args[2..]);
        for arg in bounds {
            if let Some(hit) = visit_free_variables(arg, bound, f) {
                return Some(hit);
            }
        }
        bound.push(&var.0);
        let result = visit_free_variables(&args[0], bound, f);
        bound.pop();
        result
    } else {
        expr.1
            .iter()
            .find_map(|child| visit_free_variables(child, bound, f))
    }
}

// A degree postfix applies to the entire call, including a function name
// separated from the opening parenthesis by whitespace.
fn angle_start(text: &str) -> usize {
    if !text.ends_with(')') {
        // A range separator cannot be part of a decimal magnitude.
        if let Some((_, end)) = text.rsplit_once("..") {
            return text.len() - end.len() + angle_start(end);
        }
        let token = |c: char| c.is_alphanumeric() || matches!(c, '.' | '_');
        let prefix = text.trim_end_matches(token);
        // A sign belongs to the exponent in 1e-3, but is subtraction in e-3.
        if let Some(head) = prefix.strip_suffix(['+', '-'])
            && head.ends_with(['e', 'E'])
        {
            let start = head.trim_end_matches(token).len();
            if text[start..].parse::<f64>().is_ok() {
                return start;
            }
        }
        return prefix.len();
    }
    let mut depth = 0;
    for (i, ch) in text.char_indices().rev() {
        match ch {
            ')' => depth += 1,
            '(' => depth -= 1,
            _ => continue,
        }
        if depth == 0 {
            let head = text[..i].trim_end();
            let start = head
                .trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_')
                .len();
            return if head[start..].starts_with(|c: char| c.is_ascii_alphabetic()) {
                start
            } else {
                i
            };
        }
    }
    text.len()
}

fn degrees(text: &str) -> String {
    let mut result = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '°' && !matches!(chars.peek(), Some('C' | 'F' | 'R')) {
            let end = result.trim_end().len();
            let start = angle_start(&result[..end]);
            if start < end {
                result.truncate(end);
                result.insert(start, '(');
                result.push_str("*unit__deg)");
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
        ("sin(3.0e+1°)", 0.5),
        ("1E-3°", 0.001_f64.to_radians()),
        ("e-30°", std::f64::consts::E - 30_f64.to_radians()),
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

#[test]
fn user_defined_functions_support_params_shadowing_capture_avoidance_and_calculus() {
    let mut scope = Scope::default();
    scope.vars.insert("a".into(), "10".into());
    scope.vars.insert("x".into(), "99".into());

    // Parameter `x` must shadow global `x = 99` while free `a = 10` is captured.
    let def_f = scope.compile("f(x) = x^2 + a").unwrap();
    let (fname, fdef) = def_f.func_binding.unwrap();
    assert_eq!(fname, "f");
    assert_eq!(fdef.params, vec!["x"]);
    assert_eq!(fdef.body.source(), "((x^2)+10)");
    scope.funcs.insert(fname, fdef);

    // Multi-arg function & composition with f(x)
    let def_g = scope.compile("g(x, y) = sqrt(x^2 + y^2) + f(x)").unwrap();
    let (gname, gdef) = def_g.func_binding.unwrap();
    scope.funcs.insert(gname, gdef);
    let eval_g = scope.compile("g(3, 4)").unwrap();
    assert_eq!(super::check::value(&eval_g.expr, "", 0.0), Some(24.0));

    // Calculus, solving, and plotting over user-defined functions
    assert_eq!(
        scope.compile("diff f(x) wrt x").unwrap().expr.source(),
        "derivative(((x^2)+10),x)"
    );
    assert_eq!(
        scope
            .compile("integral f(t), t=0..2")
            .unwrap()
            .expr
            .source(),
        "integrate(((t^2)+10),[t,0,2])"
    );
    assert_eq!(
        scope
            .compile("solve f(x) = 19 for x")
            .unwrap()
            .expr
            .source(),
        "solve((((x^2)+10)==19),x)"
    );
    assert_eq!(
        scope.compile("f(t) = 0").unwrap().expr.source(),
        "solve((((t^2)+10)==0),t)"
    );
    assert_eq!(
        scope.compile("f(x) = 0").unwrap().expr.source(),
        "(((99^2)+10)==0)"
    );
    assert_eq!(
        scope.compile("plot f(x)").unwrap().expr.source(),
        "plot(((x^2)+10),[x,(-pi),pi])"
    );

    // Capture-avoiding substitution: `fsum(y)` binds inner `k`, so calling `fsum(k)` alpha-renames `k`.
    let def_sum = super::latex::compile(r"fsum(y) = \sum_{k=1}^3 (y + k)", &scope).unwrap();
    let (sname, sdef) = def_sum.func_binding.unwrap();
    scope.funcs.insert(sname, sdef);
    let called = scope.compile("fsum(k)").unwrap();
    assert_eq!(called.expr.variable(), "k");
    assert!((super::check::value(&called.expr, "k", 2.0).unwrap() - 12.0).abs() < 1e-10);

    // Validation guards: arity mismatch, built-in shadowing, duplicate params, direct recursion
    assert!(scope.compile("f(1, 2)").is_err());
    assert!(scope.compile("sin(x) := x + 1").is_err());
    assert!(scope.compile("bad(x, x) = x + 1").is_err());
    assert!(scope.compile("rec(x) = rec(x) + 1").is_err());
}

#[test]
fn shorthand_operators_primes_implicit_mul_and_unicode() {
    let mut scope = Scope::default();

    // Right-associative ** and Unicode operators / infinity
    let pow = scope.compile("2**3**2").unwrap();
    assert_eq!(pow.expr.source(), "(2^(3^2))");
    assert_eq!(super::check::value(&pow.expr, "", 0.0), Some(512.0));
    assert_eq!(scope.preview("2**3**2"), Some(512.0));

    let uni = scope.compile("2·3 × 4 ÷ 2 − 1").unwrap();
    assert_eq!(super::check::value(&uni.expr, "", 0.0), Some(11.0));
    assert_eq!(scope.compile("oo").unwrap().expr.source(), "oo");
    assert_eq!(scope.compile("∞").unwrap().expr.source(), "oo");

    // Plain inverse trig shorthands without disturbing (sin(x))^-1
    let inv_sin = scope.compile("2sin^-1(1/2)").unwrap();
    assert_eq!(inv_sin.expr.source(), "(2*asin((1/2)))");
    let inv_cos = scope.compile("cos**-1(0)").unwrap();
    assert_eq!(inv_cos.expr.source(), "acos(0)");
    let recip = scope.compile("(sin(x))^-1").unwrap();
    assert_eq!(recip.expr.source(), "(sin(x)^(-1))");

    // Implicit multiplication while preserving scientific notation and spaced units
    assert_eq!(
        scope.compile("196x^2").unwrap().expr.source(),
        "(196*(x^2))"
    );
    assert_eq!(
        scope.compile("3x+2=0").unwrap().expr.source(),
        "solve((((3*x)+2)==0),x)"
    );
    assert_eq!(scope.compile("2(x+1)").unwrap().expr.source(), "(2*(x+1))");
    assert_eq!(
        scope.compile("(x+1)(x-1)").unwrap().expr.source(),
        "((x+1)*(x-1))"
    );
    assert_eq!(
        scope.compile("3e^(5t)").unwrap().expr.source(),
        "(3*(e^(5*t)))"
    );
    assert_eq!(scope.compile("1e-3").unwrap().expr.source(), "1e-3");
    assert_eq!(scope.compile("1e-3x").unwrap().expr.source(), "(1e-3*x)");
    let spaced_mi = scope.compile("32 mi").unwrap();
    assert!(spaced_mi.unit_output.is_some());
    assert_eq!(
        spaced_mi.unit_output.unwrap().quantity_dim,
        super::units::DimExp::LENGTH
    );

    // Prime derivatives on defined functions, expressions, and ODE symbols
    let def_f = scope.compile("f(x) = x^3 + 2x").unwrap();
    let (fname, fdef) = def_f.func_binding.unwrap();
    scope.funcs.insert(fname, fdef);

    assert_eq!(
        scope.compile("f'(x)").unwrap().expr.source(),
        "diff(((x^3)+(2*x)),x)"
    );
    assert_eq!(
        scope.compile("f''(x)").unwrap().expr.source(),
        "diff(((x^3)+(2*x)),x,2)"
    );
    assert_eq!(
        scope.compile("f'''(x)").unwrap().expr.source(),
        "diff(((x^3)+(2*x)),x,3)"
    );
    assert_eq!(
        scope.compile("f'(2)").unwrap().expr.source(),
        "subst(diff(((x^3)+(2*x)),x),x,2)"
    );
    assert_eq!(
        scope.compile("(x^3)'").unwrap().expr.source(),
        "diff((x^3),x)"
    );
    assert_eq!(
        scope.compile("(sin(x))''").unwrap().expr.source(),
        "diff(sin(x),x,2)"
    );
    assert_eq!(
        scope.compile("y'' - 4y' = 0").unwrap().expr.source(),
        "((prime(y,2)-(4*prime(y,1)))==0)"
    );
    let ambig_err = scope.compile("(x*y)'").err().unwrap();
    assert!(
        ambig_err.contains("multiple variables"),
        "unexpected error: {ambig_err}"
    );
}

#[test]
fn primes_on_builtin_functions_differentiate_before_substitution() {
    let mut scope = Scope::default();
    for (input, expected) in [
        ("sin'(0)", "subst(diff(sin(x),x),x,0)"),
        ("cos''(0)", "subst(diff(cos(x),x,2),x,0)"),
        ("sin'(t)", "diff(sin(t),t)"),
    ] {
        assert_eq!(scope.compile(input).unwrap().expr.source(), expected);
        for tex in [input.to_owned(), format!(r"\{input}")] {
            assert_eq!(
                super::latex::compile(&tex, &scope).unwrap().expr.source(),
                expected,
                "{tex}"
            );
        }
    }
    scope.vars.insert("x".into(), "0".into());
    assert_eq!(
        scope.compile("sin'(x)").unwrap().expr.source(),
        "subst(diff(sin(t),t),t,0)"
    );
    assert!(scope.compile("sin'(0,1)").is_err());
    assert!(scope.compile("y'(0)").is_err());
}

#[test]
fn implicit_solve_infers_single_unknown_preserves_bindings_and_rejects_multi_unknowns() {
    let mut scope = Scope::default();

    let linear = scope.compile("3*x+2=0").unwrap();
    assert_eq!(linear.expr.source(), "solve((((3*x)+2)==0),x)");
    assert!(linear.binding.is_none());

    let quad = scope.compile("x^2 - 5x + 6 = 0").unwrap();
    assert_eq!(quad.expr.source(), "solve(((((x^2)-(5*x))+6)==0),x)");

    // Self-referential equation must solve for x instead of binding, even if x was bound before.
    scope.vars.insert("x".into(), "99".into());
    let self_eq = scope.compile("x = 2*x - 3").unwrap();
    assert!(self_eq.binding.is_none());
    assert_eq!(self_eq.expr.source(), "solve((x==((2*x)-3)),x)");

    // Simple variable assignment remains a binding when RHS does not mention LHS.
    let assign_a = scope.compile("a = 5").unwrap();
    assert_eq!(assign_a.binding.as_deref(), Some("a"));
    scope.vars.insert("a".into(), "5".into());

    // Substituting known `a = 5` leaves single unknown `t`, which infers solve for `t`.
    let param_eq = scope.compile("a*t - 10 = 0").unwrap();
    assert_eq!(param_eq.expr.source(), "solve((((5*t)-10)==0),t)");

    // Constant equality remains an equality check rather than solve.
    let const_eq = scope.compile("2 + 2 = 4").unwrap();
    assert_eq!(const_eq.expr.source(), "((2+2)==4)");

    // Plot `y = f(x)` still plots cleanly.
    let plot_y = scope.compile("plot y = x^2").unwrap();
    assert_eq!(plot_y.expr.source(), "plot((x^2),[x,(-pi),pi])");

    // Multiple unknowns surface a helpful prompt instead of guessing.
    let multi_err = scope.compile("b*x + c = 0").err().unwrap();
    assert!(multi_err.contains("Multiple unknowns"), "{multi_err}");
}

#[test]
fn plain_interpretation_expands_units_flagship_shadowed_vars_and_semantic_errors() {
    let mut scope = Scope::default();

    // Flagship unit equation expands into readable full unit names + notes.
    let flagship = scope.interpret_plain("10*J/(196x^2)=4*kW/s");
    assert!(flagship.error.is_none(), "unexpected error: {flagship:?}");
    assert!(!flagship.incomplete);
    let expanded = flagship.expanded.as_deref().unwrap();
    assert!(expanded.contains("Joule"), "{expanded}");
    assert!(expanded.contains("kilowatt"), "{expanded}");
    assert!(expanded.contains("second"), "{expanded}");
    assert!(
        flagship
            .notes
            .iter()
            .any(|n| n.contains("Units:") && n.contains("J") && n.contains("kW")),
        "{:?}",
        flagship.notes
    );
    assert!(
        flagship.notes.iter().any(|n| n == "Unknown: x"),
        "{:?}",
        flagship.notes
    );
    assert!(
        flagship.notes.iter().any(|n| n == "Solve for x"),
        "{:?}",
        flagship.notes
    );

    // Shadowed bound variable notes when a variable collides with a unit symbol.
    scope.vars.insert("m".into(), "5".into());
    let shadowed = scope.interpret_plain("2*m + 1*km to m");
    assert!(
        shadowed.error.is_some(),
        "expected unit mismatch when m=5 is bound: {shadowed:?}"
    );
    assert!(
        shadowed
            .notes
            .iter()
            .any(|n| n.contains("m: bound variable (shadows meter)")),
        "{:?}",
        shadowed.notes
    );

    // Semantic unit mismatch preserves expanded expression alongside the error.
    let clean_scope = Scope::default();
    let mismatch = clean_scope.interpret_plain("5*m + 3*kg");
    assert!(mismatch.error.is_some());
    assert!(!mismatch.incomplete);
    let m_exp = mismatch.expanded.as_deref().unwrap();
    assert!(
        m_exp.contains("meter") && m_exp.contains("kilogram"),
        "{m_exp}"
    );

    // Incomplete input flags incomplete without claiming valid completion.
    let wip = clean_scope.interpret_plain("10*J/(196*");
    assert!(wip.incomplete, "{wip:?}");
}

#[test]
fn dsolve_parses_general_ivp_and_infers_func_and_ivar() {
    let scope = Scope::default();
    let general = scope
        .compile("dsolve(y'' - 4y' - 12y = 3*exp(5t))")
        .unwrap();
    assert_eq!(general.expr.0, "dsolve");
    assert_eq!(general.expr.1.len(), 3);
    assert_eq!(general.expr.1[1].0, "y");
    assert_eq!(general.expr.1[2].0, "t");

    let ivp = scope
        .compile("dsolve(y'' - 4y' - 12y = 3*exp(5t), y(0) = 1, y'(0) = 0)")
        .unwrap();
    assert_eq!(ivp.expr.0, "dsolve");
    assert_eq!(ivp.expr.1.len(), 4);
    assert_eq!(ivp.expr.1[3].0, "list");
    assert_eq!(ivp.expr.1[3].1.len(), 2);

    for text in [
        "dsolve(y'=y,y(0)=1,y(0)=2)",
        "dsolve(y''=y,y'(1)=1,y'(1)=2)",
    ] {
        assert!(
            scope
                .compile(text)
                .err()
                .unwrap()
                .contains("Duplicate initial"),
            "{text}"
        );
        assert!(scope.interpret_plain(text).error.is_some());
    }
    assert!(scope.compile("dsolve(y''=y,y(0)=1,y(1)=2)").is_ok());

    let first = scope.compile("dsolve(y' + 2y = 0)").unwrap();
    assert_eq!(first.expr.0, "dsolve");
    assert_eq!(first.expr.1[1].0, "y");
    assert_eq!(first.expr.1[2].0, "t");
}

#[test]
fn locals_preserve_free_variables_and_shadow_globals_in_both_modes() {
    let mut scope = Scope::default();
    for (plain, tex) in [
        ("sum(x,t,1,3) where x=t", r"\sum_{t=1}^{3} x where x=t"),
        ("integrate(x,t,0,1) where x=t", r"\int_0^1 x\,dt where x=t"),
    ] {
        let expr = scope.compile(plain).unwrap().expr;
        assert!(expr.has_free("t"));
        assert_ne!(expr.binder().unwrap().0, "t");
        assert_eq!(expr, super::latex::compile(tex, &scope).unwrap().expr);
    }
    scope.vars.insert("x".into(), "9".into());
    let input = "y+1 where x=2, y=x+1";
    assert_eq!(scope.preview(input), Some(4.));
    assert_eq!(
        super::check::value(&scope.compile(input).unwrap().expr, "", 0.),
        Some(4.)
    );
}

#[test]
fn range_declarations_count_towards_the_node_and_depth_limits() {
    let mut scope = Scope::default();
    scope.vars.insert("x".into(), "42".into());
    let x = parse("7").unwrap();
    let locals = HashMap::from([("x", &x)]);
    for (text, count) in [
        ("integrate(x,[x,0,3])", 6),
        ("sum(x,x,1,3)", 5),
        ("limit(x,x==0)", 5),
    ] {
        let expr = parse(text).unwrap();
        let mut remaining = count;
        assert_eq!(
            scope.resolve(expr.clone(), &mut remaining, 0).unwrap(),
            expr
        );
        assert_eq!(remaining, 0);
        assert!(scope.resolve(expr.clone(), &mut (count - 1), 0).is_err());

        let mut remaining = count;
        assert_eq!(
            subst_params(&expr, &locals, &mut remaining, 0).unwrap(),
            expr
        );
        assert_eq!(remaining, 0);
        assert!(subst_params(&expr, &locals, &mut (count - 1), 0).is_err());
    }
    let expr = parse("integrate(x,[x,0,3])").unwrap();
    let mut budget = MAX_EXPANSION_NODES;
    assert!(scope.resolve(expr.clone(), &mut budget, 35).is_err());
    assert!(subst_params(&expr, &locals, &mut budget, 35).is_err());
}

#[test]
fn function_and_where_replacements_count_the_whole_expanded_tree() {
    let mut scope = Scope::default();
    let (name, def) = scope.compile("f(x)=x+x").unwrap().func_binding.unwrap();
    scope.funcs.insert(name, def);
    assert_eq!(scope.preview("f(f(f(1)))"), Some(8.));
    for source in [
        "f(f(f(f(f(f(f(f(f(1)))))))))",
        "a+a+a+a+a where a=f(f(f(f(f(f(1))))))",
        "x+x where x=f(f(f(f(f(f(1)))))), y=x+x, z=y+y, w=z+z",
    ] {
        assert!(scope.compile(source).is_err(), "{source}");
        let view = scope.interpret_plain(source);
        assert!(
            view.error.as_deref().is_some_and(|e| e.contains("complex")),
            "{view:?}"
        );
        assert!(view.approx.is_none());
    }
    assert!(super::latex::compile("f(f(f(f(f(f(f(f(f(1)))))))))", &scope).is_err());
}

#[test]
fn percentages_apply_to_the_complete_operand_in_both_input_modes() {
    let mut scope = Scope::default();
    scope.vars.insert("a".into(), "200".into());
    for (input, expected) in [
        ("100/2+10%", 55.),
        ("sqrt(100)+10%", 11.),
        ("100+50+10%", 165.),
        ("a+10%", 220.),
        ("(100-20)-25%", 60.),
        ("50%+25%+5%", 0.8),
        ("200+(5+5)%", 220.),
        ("20*10%", 2.),
    ] {
        let expr = scope.compile(input).unwrap().expr;
        let actual = super::check::value(&expr, "", 0.).unwrap();
        assert!((actual - expected).abs() < 1e-10, "{input}: {actual}");
        assert_eq!(scope.interpret_plain(input).approx, Some(actual), "{input}");
    }
    for (tex, expected) in [
        (r"\frac{100}{2}+10\%", 55.),
        (r"\sqrt{100}+10\%", 11.),
        (r"a+10\%", 220.),
    ] {
        let expr = super::latex::compile(tex, &scope).unwrap().expr;
        let actual = super::check::value(&expr, "", 0.).unwrap();
        assert!((actual - expected).abs() < 1e-10, "{tex}: {actual}");
    }
}

#[test]
fn percentages_base_literals_and_bitwise_desugar_cleanly() {
    let scope = Scope::default();

    for invalid in ["0o778", "0b102", "0x", "0xFFzz"] {
        assert!(scope.compile(invalid).is_err(), "{invalid}");
    }
    let wide = "0x200000000000000000000000000000000";
    assert_eq!(
        scope.compile(wide).unwrap().expr.source(),
        (num_bigint::BigInt::from(1) << 129usize).to_string()
    );
    assert_eq!(scope.preview("0xFF_FF"), Some(65535.));

    assert_eq!(
        super::check::value(&scope.compile("20%").unwrap().expr, "", 0.0),
        Some(0.2)
    );
    assert!(
        (super::check::value(&scope.compile("100 + 10%").unwrap().expr, "", 0.0).unwrap() - 110.0)
            .abs()
            < 1e-12
    );
    assert!(
        (super::check::value(&scope.compile("250 - 15%").unwrap().expr, "", 0.0).unwrap() - 212.5)
            .abs()
            < 1e-12
    );
    assert!(
        (super::check::value(&scope.compile("50% + 25%").unwrap().expr, "", 0.0).unwrap() - 0.75)
            .abs()
            < 1e-12
    );

    assert_eq!(
        super::check::value(&scope.compile("0xFF + 0b1010").unwrap().expr, "", 0.0),
        Some(265.0)
    );
    assert_eq!(
        super::check::value(&scope.compile("0o755").unwrap().expr, "", 0.0),
        Some(493.0)
    );
    assert_eq!(
        super::check::value(&scope.compile("0xFF & 0x0F").unwrap().expr, "", 0.0),
        Some(15.0)
    );
    assert_eq!(
        super::check::value(
            &scope.compile("(0b1010 << 2) | 0b11").unwrap().expr,
            "",
            0.0
        ),
        Some(43.0)
    );
    assert_eq!(
        super::check::value(&scope.compile("~0").unwrap().expr, "", 0.0),
        Some(-1.0)
    );
}
