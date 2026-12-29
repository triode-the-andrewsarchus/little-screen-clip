//! Only this small math language crosses the worker boundary. Cassette also
//! supports raw Python, which must never execute from the workbench.
use super::Result;
use friendly_compiler::{CompileResult, TapeReferenceTable, compile_with_refs};
use pest::{Parser, iterators::Pair};
use std::collections::HashMap;

#[derive(pest_derive::Parser)]
#[grammar = "tools/calculator/math.pest"]
struct Math;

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
    pub post: super::modifiers::PostProcess,
    pub lowered: String,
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
        } else if bytes[i].is_ascii_digit()
            || (bytes[i] == b'.' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit())
        {
            if bytes[i] == b'.' {
                i += 1;
            } else {
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i < bytes.len()
                    && bytes[i] == b'.'
                    && !(i + 1 < bytes.len() && bytes[i + 1] == b'.')
                {
                    i += 1;
                }
            }
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
                let mut exp_i = i + 1;
                if exp_i < bytes.len() && matches!(bytes[exp_i], b'+' | b'-') {
                    exp_i += 1;
                }
                if exp_i < bytes.len() && bytes[exp_i].is_ascii_digit() {
                    while exp_i < bytes.len() && bytes[exp_i].is_ascii_digit() {
                        exp_i += 1;
                    }
                    i = exp_i;
                }
            }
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

pub(crate) fn validate_function_def(name: &str, params: &[String], body: &Expr) -> Result<()> {
    let valid_name = !name.is_empty()
        && name.len() <= 16
        && name.as_bytes()[0].is_ascii_alphabetic()
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if !valid_name {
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

impl Scope {
    pub fn preview(&self, input: &str) -> Option<f64> {
        if input.len() > 192 || input.trim().is_empty() {
            return None;
        }
        let normalized = degrees(&rewrite_plain_inverse_trig(&normalize(input)));
        let (lhs_raw, unit_target) = match super::units::split_trailing_unit_conversion(&normalized)
        {
            Some((l, r)) => (l, Some(r.to_owned())),
            None => (normalized.as_str(), None),
        };
        let desugared = super::units::desugar_spaced_units(lhs_raw, self);
        let prepared = insert_implicit_multiplication(&desugared);
        let prepared = lower_primes(&prepared, self).ok()?;
        let expr = self.resolve(parse(&prepared).ok()?, &mut 128, 0).ok()?;
        let eval_expr = if let Some((unit_ast, _)) =
            super::units::analyze_and_lower(&expr, unit_target.as_deref(), self).ok()?
        {
            unit_ast
        } else {
            expr
        };
        super::check::value(&eval_expr, "", 0.)
    }

    pub fn interpret_plain(&self, raw_input: &str) -> PlainInterpretation {
        if raw_input.trim().is_empty() {
            return PlainInterpretation::default();
        }
        let normalized = degrees(&rewrite_plain_inverse_trig(&normalize(raw_input)));
        if normalized.is_empty() || normalized.len() > 1024 {
            return PlainInterpretation {
                error: Some("Enter a calculation up to 1024 bytes.".into()),
                ..Default::default()
            };
        }
        if normalized.matches(['(', '[']).count() > 32
            || normalized.matches(['+', '-', '*', '/', '^', '!']).count() > 100
        {
            return PlainInterpretation {
                error: Some("Expression is too complex.".into()),
                ..Default::default()
            };
        }
        let (before_to, to_clause) = match super::modifiers::split_global_to(&normalized) {
            Some((l, r)) => (l.to_owned(), Some(r.to_owned())),
            None => (normalized.clone(), None),
        };
        let modifier = to_clause
            .as_deref()
            .and_then(super::modifiers::parse_output_modifier);
        let unit_target = if modifier.is_none() {
            to_clause.clone()
        } else {
            None
        };
        let (lhs_raw, where_clause) = match super::modifiers::split_global_where(&before_to) {
            Some((l, r)) => (l.to_owned(), Some(r.to_owned())),
            None => (before_to, None),
        };
        let lhs_pre = desugar_plain_literals_percents_bitwise(&lhs_raw);
        let input =
            insert_implicit_multiplication(&super::units::desugar_spaced_units(&lhs_pre, self));
        if unit_target.is_none()
            && where_clause.is_none()
            && let Some(special_res) = try_compile_special_plot(&input, self)
        {
            return match special_res {
                Ok(compiled) => PlainInterpretation {
                    expanded: Some(compiled.lowered),
                    notes: vec![format!("Plot ({})", compiled.expr.0)],
                    approx: None,
                    error: None,
                    incomplete: false,
                },
                Err(e) => PlainInterpretation {
                    expanded: Some(input),
                    notes: vec!["Plot".into()],
                    approx: None,
                    incomplete: is_incomplete_syntax_error(&e)
                        || has_unbalanced_delimiters(&normalized),
                    error: Some(e),
                },
            };
        }
        if unit_target.is_none()
            && where_clause.is_none()
            && let Some(dsolve_args_raw) = split_dsolve_call(&input)
        {
            if dsolve_args_raw.trim().is_empty() {
                return PlainInterpretation {
                    expanded: Some("dsolve(…)".into()),
                    incomplete: true,
                    ..Default::default()
                };
            }
            return match self.compile_dsolve(dsolve_args_raw) {
                Ok(compiled) => PlainInterpretation {
                    expanded: Some(compiled.lowered),
                    notes: vec!["ODE solve".into()],
                    approx: None,
                    error: None,
                    incomplete: false,
                },
                Err(e) => PlainInterpretation {
                    expanded: Some(format!("dsolve({dsolve_args_raw})")),
                    notes: vec!["ODE solve".into()],
                    approx: None,
                    incomplete: is_incomplete_syntax_error(&e)
                        || has_unbalanced_delimiters(&normalized),
                    error: Some(e),
                },
            };
        }

        if unit_target.is_none()
            && let Some((name, params, rhs)) = self.split_function_definition(&input)
        {
            if rhs.trim().is_empty() {
                return PlainInterpretation {
                    expanded: Some(format!("{name}({}) =", params.join(", "))),
                    incomplete: true,
                    ..Default::default()
                };
            }
            let lowered_rhs = match lower_primes(rhs, self) {
                Ok(v) => v,
                Err(e) => {
                    return PlainInterpretation {
                        incomplete: is_incomplete_syntax_error(&e)
                            || has_unbalanced_delimiters(&normalized),
                        error: Some(e),
                        ..Default::default()
                    };
                }
            };
            let mut body_expr = match self.compile_plain_expr(&lowered_rhs) {
                Ok(e) => e,
                Err(e) => {
                    return PlainInterpretation {
                        incomplete: is_incomplete_syntax_error(&e)
                            || has_unbalanced_delimiters(&normalized),
                        error: Some(e),
                        ..Default::default()
                    };
                }
            };
            let parsed_for_display = body_expr.clone();
            let mut remaining = 512;
            match self.resolve_with_bound(body_expr, &params, &mut remaining, 0) {
                Ok(e) => body_expr = e,
                Err(e) => {
                    return PlainInterpretation {
                        incomplete: is_incomplete_syntax_error(&e),
                        error: Some(e),
                        ..Default::default()
                    };
                }
            }
            if body_expr.0 == "__casette_convert"
                && body_expr.1.len() == 1
                && body_expr.1[0].constant_math()
            {
                body_expr = body_expr.1.remove(0);
            }
            let (rhs_expanded, mut notes) =
                super::units::format_expanded_expr(&parsed_for_display, None, self, false);
            notes.retain(|note| {
                if let Some(rest) = note.strip_prefix("Unknown: ") {
                    !params.iter().any(|p| p == rest.trim())
                } else {
                    true
                }
            });
            let error = validate_function_def(&name, &params, &body_expr).err();
            return PlainInterpretation {
                expanded: Some(format!("{name}({}) = {rhs_expanded}", params.join(", "))),
                notes,
                approx: None,
                error,
                incomplete: false,
            };
        }

        let input = match lower_primes(&input, self) {
            Ok(v) => v,
            Err(e) => {
                return PlainInterpretation {
                    incomplete: is_incomplete_syntax_error(&e)
                        || has_unbalanced_delimiters(&normalized),
                    error: Some(e),
                    ..Default::default()
                };
            }
        };
        let input = strip_plot_dependent_lhs(input);
        let input = default_plot_range(input);
        if let Some(body) = input.strip_prefix("plot ") {
            if body.trim().is_empty() {
                return PlainInterpretation {
                    expanded: Some("plot …".into()),
                    incomplete: true,
                    ..Default::default()
                };
            }
            if !body.contains("..") {
                match parse(body) {
                    Ok(expr) if expr.has_free("x") => {
                        let (exp, notes) =
                            super::units::format_expanded_expr(&expr, None, self, false);
                        let err = self.resolve(expr, &mut 512, 0).err();
                        return PlainInterpretation {
                            expanded: Some(format!("plot {exp}")),
                            notes,
                            approx: None,
                            error: err,
                            incomplete: false,
                        };
                    }
                    _ => {}
                }
            }
        }

        let lowered = match compile_with_refs(&input, &self.refs) {
            CompileResult::Success { generated_sage, .. } => generated_sage,
            CompileResult::Bypass { raw_sage } => raw_sage,
            CompileResult::Ambiguous { candidates } => {
                return PlainInterpretation {
                    error: Some(format!(
                        "Choose a variable. Try {}",
                        candidates.join(" or ")
                    )),
                    ..Default::default()
                };
            }
            CompileResult::Error(e) => {
                let msg = format!("{} {}", e.message, e.suggestion.unwrap_or_default())
                    .trim()
                    .to_owned();
                return PlainInterpretation {
                    incomplete: is_incomplete_syntax_error(&msg)
                        || has_unbalanced_delimiters(&normalized),
                    error: Some(msg),
                    ..Default::default()
                };
            }
        };
        let (mut binding, body) = assignment(&lowered);
        let mut parsed = match parse(body) {
            Ok(p) => p,
            Err(e) => {
                return PlainInterpretation {
                    incomplete: is_incomplete_syntax_error(&e)
                        || has_unbalanced_delimiters(&normalized),
                    error: Some(e),
                    ..Default::default()
                };
            }
        };
        if parsed.0 == "__casette_convert" && parsed.1.len() == 1 {
            parsed = parsed.1.remove(0);
        }
        let parsed_for_display = parsed.clone();
        let mut remaining = 512;
        let resolved = if let Some(ref name) = binding
            && parsed.has_free(name)
        {
            let bound_name = name.clone();
            binding = None;
            let eq = Expr("==".into(), vec![Expr(bound_name.clone(), vec![]), parsed]);
            self.resolve_with_bound(eq, &[bound_name], &mut remaining, 0)
        } else if binding.is_none()
            && parsed.0 == "=="
            && parsed.1.len() == 2
            && parsed.1[0].1.is_empty()
            && is_variable(&parsed.1[0].0)
            && parsed.1[1].has_free(&parsed.1[0].0)
        {
            let bound_name = parsed.1[0].0.clone();
            self.resolve_with_bound(parsed, &[bound_name], &mut remaining, 0)
        } else {
            self.resolve(parsed, &mut remaining, 0)
        };
        let expr = match resolved {
            Ok(e) => e,
            Err(e) => {
                let (mut expanded, notes) = super::units::format_expanded_expr(
                    &parsed_for_display,
                    unit_target.as_deref(),
                    self,
                    unit_target.is_some(),
                );
                if let Some(ref name) = binding {
                    expanded = format!("{name} = {expanded}");
                }
                return PlainInterpretation {
                    expanded: Some(expanded),
                    notes,
                    approx: None,
                    error: Some(e),
                    incomplete: false,
                };
            }
        };

        let mut unit_ctx = false;
        let mut semantic_error: Option<String> = None;
        let mut inferred_solve_var: Option<String> = None;
        let mut eval_expr = expr.clone();
        let mut where_notes = Vec::new();
        if let Some(ref w_raw) = where_clause {
            match self.parse_where_clause(w_raw) {
                Ok((bindings, constraints)) => {
                    for (name, val) in bindings {
                        where_notes.push(format!("{name} = {}", val.source()));
                        eval_expr = substitute_var_in_expr(eval_expr, &name, &val);
                    }
                    for c in constraints {
                        where_notes.push(format!("where {}", c.format_display()));
                    }
                }
                Err(e) => semantic_error = Some(e),
            }
        }
        if semantic_error.is_none() {
            match super::units::analyze_and_lower(&eval_expr, unit_target.as_deref(), self) {
                Ok(Some((unit_ast, _))) => {
                    unit_ctx = true;
                    if unit_ast.0 == "solve" {
                        if binding.is_some() {
                            binding = None;
                        }
                        if unit_ast.1.len() >= 2 && unit_ast.1[1].1.is_empty() {
                            inferred_solve_var = Some(unit_ast.1[1].0.clone());
                        }
                    }
                    eval_expr = unit_ast;
                }
                Ok(None) => {
                    if binding.is_none() {
                        match classify_top_level_equation(eval_expr.clone()) {
                            EquationDecision::Keep(e) => eval_expr = e,
                            EquationDecision::InferredSolve { expr: solved, var } => {
                                inferred_solve_var = Some(var);
                                eval_expr = solved;
                            }
                            EquationDecision::Ambiguous(vars) => {
                                semantic_error = Some(format!(
                                    "Multiple unknowns ({}): specify \"solve ... for {}\"",
                                    vars.join(", "),
                                    vars[0]
                                ));
                            }
                        }
                    }
                }
                Err(e) => {
                    unit_ctx = true;
                    semantic_error = Some(e);
                }
            }
        }

        let (mut expanded, mut notes) = super::units::format_expanded_expr(
            &parsed_for_display,
            to_clause.as_deref(),
            self,
            unit_ctx,
        );
        if let Some(name) = binding {
            expanded = format!("{name} = {expanded}");
        }
        notes.extend(where_notes);
        if let Some(var) = inferred_solve_var {
            notes.push(format!("Solve for {var}"));
        }
        if let Some(ref m) = modifier {
            notes.push(format!("Format: {}", m.label()));
        }
        let approx = if semantic_error.is_none() {
            super::check::value(&eval_expr, "", 0.)
        } else {
            None
        };
        PlainInterpretation {
            expanded: Some(expanded),
            notes,
            approx,
            error: semantic_error,
            incomplete: false,
        }
    }

    pub fn compile(&self, input: &str) -> Result<Input> {
        let normalized = degrees(&rewrite_plain_inverse_trig(&normalize(input)));
        if normalized.is_empty() || normalized.len() > 1024 {
            return Err("Enter a calculation up to 1024 bytes.".into());
        }
        if normalized.matches(['(', '[']).count() > 32
            || normalized.matches(['+', '-', '*', '/', '^', '!']).count() > 100
        {
            return Err("Expression is too complex.".into());
        }
        let (before_to, to_clause) = match super::modifiers::split_global_to(&normalized) {
            Some((l, r)) => (l.to_owned(), Some(r.to_owned())),
            None => (normalized, None),
        };
        let modifier = to_clause
            .as_deref()
            .and_then(super::modifiers::parse_output_modifier);
        let unit_target = if modifier.is_none() {
            to_clause.clone()
        } else {
            None
        };
        let (lhs_raw, where_clause) = match super::modifiers::split_global_where(&before_to) {
            Some((l, r)) => (l.to_owned(), Some(r.to_owned())),
            None => (before_to, None),
        };
        let (local_bindings, constraints) = if let Some(ref w_raw) = where_clause {
            self.parse_where_clause(w_raw)?
        } else {
            (Vec::new(), Vec::new())
        };
        let lhs_pre = desugar_plain_literals_percents_bitwise(&lhs_raw);
        let input =
            insert_implicit_multiplication(&super::units::desugar_spaced_units(&lhs_pre, self));
        if unit_target.is_none()
            && where_clause.is_none()
            && let Some(special_res) = try_compile_special_plot(&input, self)
        {
            return special_res;
        }
        if unit_target.is_none()
            && where_clause.is_none()
            && let Some(dsolve_args_raw) = split_dsolve_call(&input)
        {
            return self.compile_dsolve(dsolve_args_raw);
        }
        if unit_target.is_none()
            && where_clause.is_none()
            && let Some((name, params, rhs)) = self.split_function_definition(&input)
        {
            let lowered_rhs = lower_primes(rhs, self)?;
            let mut body_expr = self.compile_plain_expr(&lowered_rhs)?;
            let mut remaining = 512;
            body_expr = self.resolve_with_bound(body_expr, &params, &mut remaining, 0)?;
            if body_expr.0 == "__casette_convert"
                && body_expr.1.len() == 1
                && body_expr.1[0].constant_math()
            {
                body_expr = body_expr.1.remove(0);
            }
            validate_function_def(&name, &params, &body_expr)?;
            let def = FunctionDef {
                params: params.clone(),
                body: body_expr.clone(),
            };
            let lowered = format!("{name}({}) = {}", params.join(", "), body_expr.source());
            return Ok(Input {
                target: PlotTarget::New,
                expr: body_expr,
                binding: None,
                func_binding: Some((name, def)),
                unit_output: None,
                post: super::modifiers::PostProcess::default(),
                lowered,
            });
        }
        let input = lower_primes(&input, self)?;
        let input = strip_plot_dependent_lhs(input);
        let input = default_plot_range(input);
        if let Some(body) = input.strip_prefix("plot ")
            && !body.contains("..")
            && let Ok(expr) = parse(body)
            && expr.has_free("x")
        {
            let expr = self.resolve(expr, &mut 512, 0)?;
            let bounds = parse("[x,-pi,pi]")?;
            return Ok(Input {
                target: PlotTarget::New,
                expr: Expr("plot".into(), vec![expr, bounds]),
                binding: None,
                func_binding: None,
                unit_output: None,
                post: super::modifiers::PostProcess::default(),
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
        let (mut binding, body) = assignment(&lowered);
        let mut parsed = parse(body)?;
        if parsed.0 == "__casette_convert" && parsed.1.len() == 1 {
            parsed = parsed.1.remove(0);
        }
        let mut lowered = if binding.is_none() {
            parsed.source()
        } else {
            lowered
        };
        let mut remaining = 512;
        let local_bound_names: Vec<String> =
            local_bindings.iter().map(|(n, _)| n.clone()).collect();
        let mut expr = if let Some(ref name) = binding
            && parsed.has_free(name)
        {
            let bound_name = name.clone();
            binding = None;
            let eq = Expr("==".into(), vec![Expr(bound_name.clone(), vec![]), parsed]);
            lowered = eq.source();
            let mut bound = vec![bound_name];
            bound.extend(local_bound_names.iter().cloned());
            self.resolve_with_bound(eq, &bound, &mut remaining, 0)?
        } else if binding.is_none()
            && parsed.0 == "=="
            && parsed.1.len() == 2
            && parsed.1[0].1.is_empty()
            && is_variable(&parsed.1[0].0)
            && parsed.1[1].has_free(&parsed.1[0].0)
        {
            let bound_name = parsed.1[0].0.clone();
            let mut bound = vec![bound_name];
            bound.extend(local_bound_names.iter().cloned());
            self.resolve_with_bound(parsed, &bound, &mut remaining, 0)?
        } else if !local_bound_names.is_empty() {
            self.resolve_with_bound(parsed, &local_bound_names, &mut remaining, 0)?
        } else {
            self.resolve(parsed, &mut remaining, 0)?
        };
        for (name, val) in local_bindings {
            expr = substitute_var_in_expr(expr, &name, &val);
        }
        expr = super::builtins::lower_builtins(expr)?;
        if where_clause.is_some() {
            lowered = expr.source();
        }
        let mut unit_output = None;
        if let Some((unit_ast, out)) =
            super::units::analyze_and_lower(&expr, unit_target.as_deref(), self)?
        {
            expr = unit_ast;
            lowered = expr.source();
            unit_output = Some(out);
            if binding.is_some() && expr.0 == "solve" {
                binding = None;
            }
        } else if binding.is_none() {
            match classify_top_level_equation(expr) {
                EquationDecision::Keep(e) => expr = e,
                EquationDecision::InferredSolve { expr: solved, var } => {
                    lowered = format!("solve({}, {var})", solved.1[0].source());
                    expr = solved;
                }
                EquationDecision::Ambiguous(vars) => {
                    return Err(format!(
                        "Multiple unknowns ({}): specify \"solve ... for {}\"",
                        vars.join(", "),
                        vars[0]
                    ));
                }
            }
        }
        if modifier == Some(super::modifiers::OutputModifier::Factors) {
            expr = Expr("factorint".into(), vec![expr]);
            lowered = expr.source();
        }
        Ok(Input {
            target: PlotTarget::New,
            expr,
            binding,
            func_binding: None,
            unit_output,
            post: super::modifiers::PostProcess {
                modifier,
                constraints,
            },
            lowered,
        })
    }

    fn compile_plain_expr(&self, input: &str) -> Result<Expr> {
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
                return Err(format!(
                    "{} {}",
                    e.message,
                    e.suggestion.unwrap_or_default()
                ));
            }
        };
        let (binding, body) = assignment(&lowered);
        if binding.is_some() {
            return Err("Function bodies cannot contain chained assignments.".into());
        }
        parse(body)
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
        let expr = build_dsolve_expr(parsed_args)?;
        let lowered = expr.source();
        Ok(Input {
            target: PlotTarget::New,
            expr,
            binding: None,
            func_binding: None,
            unit_output: None,
            post: super::modifiers::PostProcess::default(),
            lowered,
        })
    }

    fn parse_where_clause(
        &self,
        raw: &str,
    ) -> Result<(Vec<(String, Expr)>, Vec<super::modifiers::DomainConstraint>)> {
        let mut bindings: Vec<(String, Expr)> = Vec::new();
        let mut constraints = Vec::new();
        for clause in super::modifiers::split_where_clauses(raw) {
            let desugared =
                insert_implicit_multiplication(&super::units::desugar_spaced_units(clause, self));
            let lowered = lower_primes(&desugared, self)?;
            let normalized_eq = normalize_single_eq(&lowered);
            let parsed = parse(&normalized_eq)
                .map_err(|e| format!("Invalid where clause '{clause}': {e}"))?;
            if parsed.0 == "=="
                && parsed.1.len() == 2
                && parsed.1[0].1.is_empty()
                && is_variable(&parsed.1[0].0)
            {
                let name = parsed.1[0].0.clone();
                let mut val = self.resolve(parsed.1[1].clone(), &mut 256, 0)?;
                for (prev_name, prev_val) in &bindings {
                    val = substitute_var_in_expr(val, prev_name, prev_val);
                }
                bindings.push((name, val));
            } else if let Some(c) = super::modifiers::parse_constraint_expr(&parsed) {
                constraints.push(c);
            } else {
                return Err(format!(
                    "Unsupported where clause '{clause}'. Use var = value or var > value."
                ));
            }
        }
        Ok((bindings, constraints))
    }

    fn split_function_definition<'a>(
        &self,
        input: &'a str,
    ) -> Option<(String, Vec<String>, &'a str)> {
        let lower = input.trim_start().to_ascii_lowercase();
        for cmd in [
            "solve ",
            "plot ",
            "onplot ",
            "limit ",
            "diff ",
            "derivative ",
            "integral ",
            "integrate ",
            "factor ",
            "expand ",
            "simplify ",
            "taylor ",
            "det ",
            "dsolve ",
            "dsolve(",
        ] {
            if lower.starts_with(cmd) {
                return None;
            }
        }
        let bytes = input.as_bytes();
        let mut depth = 0usize;
        let mut eq_pos = None;
        let mut explicit_colon_eq = false;
        let mut i = 0usize;
        while i < bytes.len() {
            match bytes[i] {
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth = depth.saturating_sub(1),
                b':' if depth == 0 && i + 1 < bytes.len() && bytes[i + 1] == b'=' => {
                    eq_pos = Some((i, i + 2));
                    explicit_colon_eq = true;
                    break;
                }
                b'=' if depth == 0 => {
                    let prev = i.checked_sub(1).map(|p| bytes[p]);
                    let next = bytes.get(i + 1).copied();
                    if matches!(prev, Some(b'<' | b'>' | b'!' | b'=')) || next == Some(b'=') {
                        i += 1 + usize::from(next == Some(b'='));
                        continue;
                    }
                    eq_pos = Some((i, i + 1));
                    break;
                }
                _ => {}
            }
            i += 1;
        }
        let (lhs_end, rhs_start) = eq_pos?;
        let lhs = input[..lhs_end].trim();
        let rhs = input[rhs_start..].trim();
        let open = lhs.find('(')?;
        if !lhs.ends_with(')') {
            return None;
        }
        let name = lhs[..open].trim();
        let valid_ident = !name.is_empty()
            && name.as_bytes()[0].is_ascii_alphabetic()
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !valid_ident {
            return None;
        }
        let params_raw = lhs[open + 1..lhs.len() - 1].trim();
        let params: Vec<String> = if params_raw.is_empty() {
            Vec::new()
        } else {
            params_raw.split(',').map(|p| p.trim().to_owned()).collect()
        };
        if !explicit_colon_eq {
            if is_reserved_function_name(name) {
                return None;
            }
            let all_ident_like = !params.is_empty()
                && params.iter().all(|p| {
                    !p.is_empty()
                        && p.as_bytes()[0].is_ascii_alphabetic()
                        && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                });
            if !all_ident_like {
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

    pub(crate) fn resolve_with_bound(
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
        if !args.is_empty()
            && !is_bound
            && let Some(func) = self.funcs.get(&op)
        {
            let resolved_args = args
                .into_iter()
                .map(|arg| self.resolve_with_bound(arg, bound, budget, depth + 1))
                .collect::<Result<Vec<_>>>()?;
            if resolved_args.len() != func.params.len() {
                return Err(format!(
                    "Function '{op}' expects {} argument(s), got {}.",
                    func.params.len(),
                    resolved_args.len()
                ));
            }
            let mapping: HashMap<&str, &Expr> = func
                .params
                .iter()
                .map(String::as_str)
                .zip(resolved_args.iter())
                .collect();
            return subst_params(&func.body, &mapping, budget, depth + 1);
        }

        let with_bound = |var_name: &str| {
            let mut next = bound.to_vec();
            next.push(var_name.to_owned());
            next
        };

        match (op.as_str(), args.as_mut_slice()) {
            ("diff" | "derivative", [_, v, ..]) | ("integral" | "integrate", [_, v])
                if v.1.is_empty() && matches!(v.0.as_str(), "i" | "I" | "e" | "pi") =>
            {
                return Err("Use a variable such as x or t for symbolic calculus.".into());
            }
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
            ("subst", [body, var, val]) if var.1.is_empty() => {
                let inner = with_bound(&var.0);
                self.resolve_slot(val, bound, budget, depth + 1)?;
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

fn fresh_binder_name(old: &str, body: &Expr, mapping: &HashMap<&str, &Expr>) -> String {
    let base = old.trim_end_matches(|c: char| c.is_ascii_digit());
    let base = if base.is_empty() { "v" } else { base };
    for n in 1.. {
        let candidate = format!("{base}{n}");
        if is_variable(&candidate)
            && !body.contains_atom(&candidate)
            && !mapping.values().any(|expr| expr.contains_atom(&candidate))
        {
            return candidate;
        }
    }
    unreachable!("unbounded integer candidates always produce a fresh variable name")
}

fn rename_bound_var(expr: &Expr, old: &str, new: &str) -> Expr {
    if expr.1.is_empty() {
        return if expr.0 == old {
            Expr(new.to_owned(), vec![])
        } else {
            expr.clone()
        };
    }
    if let Some(var) = expr.binder() {
        let inner_name = &var.0;
        let mut args = expr.1.clone();
        if let Some(second) = args.get_mut(1) {
            if expr.0 == "limit" && second.0 == "==" && second.1.len() == 2 {
                second.1[1] = rename_bound_var(&second.1[1], old, new);
            } else if second.0 == "list" && second.1.len() == 3 {
                for slot in &mut second.1[1..] {
                    *slot = rename_bound_var(slot, old, new);
                }
            }
        }
        for extra in args.iter_mut().skip(2) {
            *extra = rename_bound_var(extra, old, new);
        }
        if inner_name != old && !args.is_empty() {
            args[0] = rename_bound_var(&args[0], old, new);
        }
        return Expr(expr.0.clone(), args);
    }
    Expr(
        expr.0.clone(),
        expr.1
            .iter()
            .map(|c| rename_bound_var(c, old, new))
            .collect(),
    )
}

fn subst_params(
    expr: &Expr,
    mapping: &HashMap<&str, &Expr>,
    budget: &mut usize,
    depth: usize,
) -> Result<Expr> {
    if *budget == 0 || depth > 36 {
        return Err("Expression or function expansion is too complex.".into());
    }
    *budget -= 1;
    if expr.1.is_empty() {
        if let Some(replacement) = mapping.get(expr.0.as_str()) {
            return Ok((*replacement).clone());
        }
        return Ok(expr.clone());
    }
    if mapping.is_empty() {
        return Ok(expr.clone());
    }
    if let Some(var) = expr.binder() {
        let mut args = expr.1.clone();
        if let Some(second) = args.get_mut(1) {
            if expr.0 == "limit" && second.0 == "==" && second.1.len() == 2 {
                second.1[1] = subst_params(&second.1[1], mapping, budget, depth + 1)?;
            } else if second.0 == "list" && second.1.len() == 3 {
                for slot in &mut second.1[1..] {
                    *slot = subst_params(slot, mapping, budget, depth + 1)?;
                }
            }
        }
        for extra in args.iter_mut().skip(2) {
            *extra = subst_params(extra, mapping, budget, depth + 1)?;
        }
        let inner_name = var.0.clone();
        let inner_map: HashMap<&str, &Expr> = mapping
            .iter()
            .filter(|&(&k, _)| k != inner_name.as_str())
            .map(|(&k, &v)| (k, v))
            .collect();
        if !inner_map.is_empty() && !args.is_empty() {
            let needs_alpha = inner_map.values().any(|val| val.has_free(&inner_name));
            if needs_alpha {
                let fresh = fresh_binder_name(&inner_name, &args[0], &inner_map);
                let renamed = rename_bound_var(&args[0], &inner_name, &fresh);
                match (expr.0.as_str(), args.get_mut(1)) {
                    ("limit", Some(eq)) if eq.0 == "==" && eq.1.len() == 2 => {
                        eq.1[0] = Expr(fresh, vec![]);
                    }
                    (_, Some(list)) if list.0 == "list" && list.1.len() == 3 => {
                        list.1[0] = Expr(fresh, vec![]);
                    }
                    (_, Some(slot)) => {
                        *slot = Expr(fresh, vec![]);
                    }
                    _ => {}
                }
                args[0] = subst_params(&renamed, &inner_map, budget, depth + 1)?;
            } else {
                args[0] = subst_params(&args[0], &inner_map, budget, depth + 1)?;
            }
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

pub(crate) enum EquationDecision {
    Keep(Expr),
    InferredSolve { expr: Expr, var: String },
    Ambiguous(Vec<String>),
}

fn expr_has_op(expr: &Expr, op: &str) -> bool {
    expr.0 == op || expr.1.iter().any(|c| expr_has_op(c, op))
}

pub(crate) fn classify_top_level_equation(expr: Expr) -> EquationDecision {
    if expr.0 != "==" || expr.1.len() != 2 || expr_has_op(&expr, "prime") {
        return EquationDecision::Keep(expr);
    }
    let mut vars = Vec::new();
    collect_distinct_free_variables(&expr, &mut vars);
    match vars.len() {
        0 => EquationDecision::Keep(expr),
        1 => {
            let var = vars.remove(0);
            EquationDecision::InferredSolve {
                expr: Expr("solve".into(), vec![expr, Expr(var.clone(), vec![])]),
                var,
            }
        }
        _ => EquationDecision::Ambiguous(vars),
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

pub(crate) fn substitute_var_in_expr(expr: Expr, var: &str, replacement: &Expr) -> Expr {
    if expr.1.is_empty() {
        return if expr.0 == var {
            replacement.clone()
        } else {
            expr
        };
    }
    let Expr(op, children) = expr;
    let is_shadowed = match (op.as_str(), children.as_slice()) {
        ("sum" | "product" | "diff" | "derivative" | "solve" | "taylor" | "subst", [_, v, ..])
            if v.1.is_empty() && v.0 == var =>
        {
            true
        }
        ("integrate" | "integral" | "nintegrate", [_, v, ..]) if v.1.is_empty() && v.0 == var => {
            true
        }
        _ => false,
    };
    if is_shadowed {
        let mut out = vec![children[0].clone(), children[1].clone()];
        out.extend(
            children[2..]
                .iter()
                .cloned()
                .map(|c| substitute_var_in_expr(c, var, replacement)),
        );
        return Expr(op, out);
    }
    Expr(
        op,
        children
            .into_iter()
            .map(|c| substitute_var_in_expr(c, var, replacement))
            .collect(),
    )
}

fn find_matching_paren(input: &str, open_idx: usize) -> Result<usize> {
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

fn has_top_level_comma(text: &str) -> bool {
    let mut depth = 0usize;
    for b in text.bytes() {
        match b {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

fn desugar_base_literals(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let prev_ok = i == 0 || (!bytes[i - 1].is_ascii_alphanumeric() && bytes[i - 1] != b'_');
        if prev_ok && bytes[i] == b'0' && i + 2 < bytes.len() {
            let radix = match bytes[i + 1] {
                b'x' | b'X' => Some(16u32),
                b'b' | b'B' => Some(2u32),
                b'o' | b'O' => Some(8u32),
                _ => None,
            };
            if let Some(r) = radix {
                let start = i + 2;
                let mut end = start;
                while end < bytes.len() {
                    let b = bytes[end];
                    let valid = b == b'_'
                        || match r {
                            16 => b.is_ascii_hexdigit(),
                            2 => matches!(b, b'0' | b'1'),
                            8 => matches!(b, b'0'..=b'7'),
                            _ => false,
                        };
                    if valid {
                        end += 1;
                    } else {
                        break;
                    }
                }
                if end > start {
                    let digits: String = input[start..end].replace('_', "");
                    if !digits.is_empty()
                        && let Ok(val) = u128::from_str_radix(&digits, r)
                    {
                        out.push_str(&val.to_string());
                        i = end;
                        continue;
                    }
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Desugar standalone `B%` -> `(B/100)` and relative `A + B%` / `A - B%` -> `(A*(1+(B/100)))` / `(A*(1-(B/100)))`.
/// Handles both plain `%` and LaTeX `\%` safely.
pub(crate) fn desugar_percentages(input: &str) -> String {
    if !input.contains('%') {
        return input.to_owned();
    }
    let src = input.replace(r"\%", "%");
    // Only run top-level / simple numeric percent rewrite; respect parentheses recursively.
    fn rewrite_group(s: &str) -> String {
        let mut out = String::with_capacity(s.len() + 8);
        let bytes = s.as_bytes();
        let mut i = 0usize;
        // Track whether the previous emitted value was already a standalone percent literal.
        let mut prev_start: Option<usize> = None;
        let mut prev_was_percent = false;
        let mut pending_op: Option<(char, usize)> = None;
        while i < bytes.len() {
            let ch = s[i..].chars().next().unwrap();
            if ch == '(' {
                if let Ok(close) = find_matching_paren(s, i) {
                    let inner = rewrite_group(&s[i + 1..close]);
                    let start = out.len();
                    out.push('(');
                    out.push_str(&inner);
                    out.push(')');
                    prev_start = Some(start);
                    prev_was_percent = false;
                    pending_op = None;
                    i = close + 1;
                    continue;
                }
            }
            if ch.is_ascii_digit()
                || (ch == '.' && bytes.get(i + 1).is_some_and(|b| b.is_ascii_digit()))
            {
                let num_start = i;
                while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                    i += 1;
                }
                let num = &s[num_start..i];
                let mut j = i;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if bytes.get(j) == Some(&b'%') {
                    if let Some((op, op_out_len)) = pending_op.take()
                        && let Some(lhs_start) = prev_start
                        && !prev_was_percent
                    {
                        let lhs = out[lhs_start..op_out_len].trim_end().to_owned();
                        out.truncate(lhs_start);
                        out.push_str(&format!("({lhs}*(1{op}({num}/100)))"));
                        prev_start = Some(lhs_start);
                        prev_was_percent = false;
                        i = j + 1;
                        continue;
                    }
                    let start = out.len();
                    out.push_str(&format!("({num}/100)"));
                    prev_start = Some(start);
                    prev_was_percent = true;
                    i = j + 1;
                    continue;
                }
                let start = out.len();
                out.push_str(num);
                prev_start = Some(start);
                prev_was_percent = false;
                pending_op = None;
                continue;
            }
            if matches!(ch, '+' | '-') && prev_start.is_some() {
                let op_pos = out.len();
                out.push(ch);
                pending_op = Some((ch, op_pos));
                i += ch.len_utf8();
                continue;
            }
            if !ch.is_ascii_whitespace() {
                pending_op = None;
                prev_start = None;
                prev_was_percent = false;
            }
            out.push(ch);
            i += ch.len_utf8();
        }
        out
    }
    rewrite_group(&src)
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

fn desugar_plain_literals_percents_bitwise(input: &str) -> String {
    let base = desugar_base_literals(input);
    let pct = desugar_percentages(&base);
    desugar_bitwise_ops(&pct)
}

fn emit_diff_call(inner: &str, var: &str, order: usize) -> String {
    if order <= 1 {
        format!("diff({inner}, {var})")
    } else {
        format!("diff({inner}, {var}, {order})")
    }
}

fn parse_plot_range_spec(
    spec: &str,
    default_var: &str,
    default_lo: &str,
    default_hi: &str,
) -> Result<Expr> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return parse(&format!("[{default_var},{default_lo},{default_hi}]"));
    }
    let (var, range) = match trimmed.split_once('=') {
        Some((v, r)) => (v.trim(), r.trim()),
        None => (default_var, trimmed),
    };
    let (lo, hi) = range
        .split_once("..")
        .ok_or_else(|| format!("Expected range like {var}={default_lo}..{default_hi}."))?;
    let var_expr = Expr(var.to_owned(), vec![]);
    let lo_expr = parse(lo.trim())?;
    let hi_expr = parse(hi.trim())?;
    Ok(Expr("list".into(), vec![var_expr, lo_expr, hi_expr]))
}

fn try_compile_special_plot(input: &str, scope: &Scope) -> Option<Result<Input>> {
    let trimmed = input.trim().replace('θ', "theta");
    let lower = trimmed.to_ascii_lowercase();

    // 1. 3D surface: `plot3d <expr>[, x=a..b, y=c..d]` or `plot z = <expr>[, x=a..b, y=c..d]`
    let plot3d_body = if lower.starts_with("plot3d") && trimmed[6..].starts_with([' ', '\t', '(']) {
        Some(trimmed[6..].trim())
    } else if lower.starts_with("plot ") {
        let rest = trimmed[5..].trim();
        if let Some(after_z) = rest.strip_prefix('z').map(str::trim_start)
            && let Some(rhs) = after_z.strip_prefix('=').filter(|r| !r.starts_with('='))
        {
            Some(rhs.trim())
        } else {
            None
        }
    } else {
        None
    };
    if let Some(body) = plot3d_body {
        let res = (|| -> Result<Input> {
            let parts = split_top_level_args(body)?;
            if parts.is_empty() || parts[0].trim().is_empty() {
                return Err("Use plot3d sin(x)*cos(y) or plot z = x^2 - y^2.".into());
            }
            let z_raw = lower_primes(parts[0].trim(), scope)?;
            let z_expr =
                scope.resolve_with_bound(parse(&z_raw)?, &["x".into(), "y".into()], &mut 512, 0)?;
            let bx = parts.get(1).map_or_else(
                || parse_plot_range_spec("", "x", "-pi", "pi"),
                |s| parse_plot_range_spec(s, "x", "-pi", "pi"),
            )?;
            let by = parts.get(2).map_or_else(
                || parse_plot_range_spec("", "y", "-pi", "pi"),
                |s| parse_plot_range_spec(s, "y", "-pi", "pi"),
            )?;
            let expr = Expr("plot3d".into(), vec![z_expr, bx, by]);
            let lowered = expr.source();
            Ok(Input {
                target: PlotTarget::New,
                expr,
                binding: None,
                func_binding: None,
                unit_output: None,
                post: super::modifiers::PostProcess::default(),
                lowered,
            })
        })();
        return Some(res);
    }

    // 2. Polar plot: `plot polar <expr>[, theta=a..b]` or `plot r = <expr>[, theta=a..b]`
    let polar_body = if lower.starts_with("plot ") {
        let rest = trimmed[5..].trim();
        let rest_lower = rest.to_ascii_lowercase();
        if rest_lower.starts_with("polar ") || rest_lower.starts_with("polar\t") {
            Some(rest[6..].trim())
        } else if let Some(after_r) = rest.strip_prefix('r').map(str::trim_start)
            && let Some(rhs) = after_r.strip_prefix('=').filter(|r| !r.starts_with('='))
        {
            Some(rhs.trim())
        } else {
            None
        }
    } else {
        None
    };
    if let Some(body) = polar_body {
        let res = (|| -> Result<Input> {
            let parts = split_top_level_args(body)?;
            if parts.is_empty() || parts[0].trim().is_empty() {
                return Err("Use plot polar 1 + cos(theta) or plot r = 1 + cos(theta).".into());
            }
            let r_raw = lower_primes(parts[0].trim(), scope)?;
            let parsed = parse(&r_raw)?;
            let default_var = if parsed.has_free("theta") {
                "theta"
            } else if parsed.has_free("t") {
                "t"
            } else {
                "theta"
            };
            let r_expr =
                scope.resolve_with_bound(parsed, &[default_var.to_owned()], &mut 512, 0)?;
            let bounds = match parts.get(1) {
                Some(spec) => parse_plot_range_spec(spec, default_var, "0", "2*pi")?,
                None => parse_plot_range_spec("", default_var, "0", "2*pi")?,
            };
            let expr = Expr("plot_polar".into(), vec![r_expr, bounds]);
            let lowered = expr.source();
            Ok(Input {
                target: PlotTarget::New,
                expr,
                binding: None,
                func_binding: None,
                unit_output: None,
                post: super::modifiers::PostProcess::default(),
                lowered,
            })
        })();
        return Some(res);
    }

    // 3. Parametric plot: `plot (x(t), y(t))[, t=a..b]`
    if lower.starts_with("plot ") {
        let rest = trimmed[5..].trim();
        if rest.starts_with('(')
            && let Ok(close) = find_matching_paren(rest, 0)
            && let Ok(pair) = split_top_level_args(&rest[1..close])
            && pair.len() == 2
        {
            let res = (|| -> Result<Input> {
                let x_raw = lower_primes(pair[0].trim(), scope)?;
                let y_raw = lower_primes(pair[1].trim(), scope)?;
                let tail = rest[close + 1..].trim();
                let tail = tail.strip_prefix(',').unwrap_or(tail).trim();
                let bounds = if tail.is_empty() {
                    parse_plot_range_spec("", "t", "0", "2*pi")?
                } else {
                    parse_plot_range_spec(tail, "t", "0", "2*pi")?
                };
                let var_name = bounds.1[0].0.clone();
                let x_expr =
                    scope.resolve_with_bound(parse(&x_raw)?, &[var_name.clone()], &mut 512, 0)?;
                let y_expr = scope.resolve_with_bound(parse(&y_raw)?, &[var_name], &mut 512, 0)?;
                let expr = Expr("plot_parametric".into(), vec![x_expr, y_expr, bounds]);
                let lowered = expr.source();
                Ok(Input {
                    target: PlotTarget::New,
                    expr,
                    binding: None,
                    func_binding: None,
                    unit_output: None,
                    post: super::modifiers::PostProcess::default(),
                    lowered,
                })
            })();
            return Some(res);
        }
    }

    None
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
            b'[' => depth_bracket += 1,
            b']' => depth_bracket = depth_bracket.saturating_sub(1),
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
        let mut norm_ics = Vec::with_capacity(raw_ics.len());
        for ic in raw_ics {
            if ic.0 != "==" || ic.1.len() != 2 {
                return Err("Initial condition must be an equation like y(0) = 1.".into());
            }
            let mut it = ic.1.into_iter();
            let lhs = normalize_ic_lhs(it.next().unwrap(), &func)?;
            let rhs = it.next().unwrap();
            norm_ics.push(Expr("==".into(), vec![lhs, rhs]));
        }
        children.push(Expr("list".into(), norm_ics));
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
                    if let Some(def) = scope.funcs.get(ident) {
                        if def.params.len() != 1 {
                            return Err(format!(
                                "Prime notation requires a single-variable function, but '{ident}' takes {} parameters.",
                                def.params.len()
                            ));
                        }
                        if has_top_level_comma(&lowered_arg) {
                            return Err(format!("Function '{ident}' expects 1 argument."));
                        }
                        let arg_trimmed = lowered_arg.trim();
                        if is_variable(arg_trimmed) && !scope.vars.contains_key(arg_trimmed) {
                            out.push_str(&emit_diff_call(
                                &format!("{ident}({arg_trimmed})"),
                                arg_trimmed,
                                order,
                            ));
                        } else {
                            let mut p = def.params[0].clone();
                            let arg_expr = scope.compile_plain_expr(arg_trimmed)?;
                            if arg_expr.contains_atom(&p) || scope.vars.contains_key(&p) {
                                p = pick_fresh_diff_var(&arg_expr, &scope.vars);
                            }
                            let d = emit_diff_call(&format!("{ident}({p})"), &p, order);
                            out.push_str(&format!("subst({d}, {p}, ({lowered_arg}))"));
                        }
                    } else {
                        out.push_str(&format!("prime({ident}({lowered_arg}), {order})"));
                    }
                    i = close_idx + 1;
                } else if let Some(def) = scope.funcs.get(ident) {
                    if def.params.len() != 1 {
                        return Err(format!(
                            "Prime notation requires a single-variable function, but '{ident}' takes {} parameters.",
                            def.params.len()
                        ));
                    }
                    let p = &def.params[0];
                    out.push_str(&emit_diff_call(&format!("{ident}({p})"), p, order));
                    i = after_primes;
                } else if is_variable(ident) {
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
        let token = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_');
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

    let first = scope.compile("dsolve(y' + 2y = 0)").unwrap();
    assert_eq!(first.expr.0, "dsolve");
    assert_eq!(first.expr.1[1].0, "y");
    assert_eq!(first.expr.1[2].0, "t");
}

#[test]
fn percentages_base_literals_and_bitwise_desugar_cleanly() {
    let scope = Scope::default();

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
