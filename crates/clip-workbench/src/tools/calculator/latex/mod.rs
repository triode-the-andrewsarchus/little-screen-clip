//! LaTeX math input detection, parsing into `expression::Expr`, and ambiguity diagnostics.
mod environments;
mod highlight;
mod integrals;
mod lexer;
mod parser;
mod symbols;
#[cfg(test)]
mod tests;

use super::expression::{Expr, Input, Scope, is_variable};
use std::collections::HashMap;
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputMode {
    #[default]
    Auto,
    Latex,
    Plain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagnosticKind {
    Ambiguous,
    Incomplete,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub kind: DiagnosticKind,
    pub span: Range<usize>,
    pub message: String,
    pub hint: Option<String>,
}

pub struct Analysis {
    pub raw_tex: String,
    pub display_tex: String,
    pub diagnostics: Vec<Diagnostic>,
    pub compiled: Option<Input>,
}

pub fn looks_like_latex(input: &str) -> bool {
    let s = input.trim();
    if s.is_empty() {
        return false;
    }
    s.contains('\\')
        || s.contains("^{")
        || s.contains("_{")
        || s.contains('$')
        || s.contains(r"\[")
        || s.contains(r"\(")
}

pub fn effective_is_latex(input: &str, mode: InputMode) -> bool {
    match mode {
        InputMode::Auto => looks_like_latex(input),
        InputMode::Latex => true,
        InputMode::Plain => false,
    }
}

pub fn analyze(input: &str, scope: &Scope) -> Analysis {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        let diag = Diagnostic {
            kind: DiagnosticKind::Incomplete,
            span: 0..0,
            message: if trimmed.is_empty() {
                "Enter a LaTeX expression.".into()
            } else {
                "Expression exceeds 2048 bytes.".into()
            },
            hint: None,
        };
        return Analysis {
            raw_tex: trimmed.to_owned(),
            display_tex: trimmed.to_owned(),
            diagnostics: vec![diag],
            compiled: None,
        };
    }

    let unwrapped = unwrap_delimiters(trimmed);
    let mut diagnostics = Vec::new();

    if let Some(body) = super::plot::overlay_command(unwrapped) {
        let (raw_tex, compiled) = match super::plot::overlay_args(body) {
            Ok((_, func_slice)) => {
                let raw_tex = func_slice.to_owned();
                let expr_opt = parse_tex_fragment(&raw_tex, &scope.vars, &mut diagnostics);
                let bounds = expr_opt.as_ref().map(default_plot_bounds);
                let compiled =
                    finish_plot_analysis(scope, expr_opt, bounds, &mut diagnostics, raw_tex.len());
                (raw_tex, compiled)
            }
            Err(err) => {
                let raw_tex = body.to_owned();
                diagnostics.push(Diagnostic {
                    kind: DiagnosticKind::Incomplete,
                    span: 0..raw_tex.len(),
                    message: err.into(),
                    hint: None,
                });
                (raw_tex, None)
            }
        };
        let display_tex = highlight::highlight_latex(&raw_tex, &diagnostics);
        return Analysis {
            raw_tex,
            display_tex,
            diagnostics,
            compiled,
        };
    }

    if let Some(plot_spec) = split_plot_command(unwrapped) {
        let raw_tex = plot_spec.body.to_owned();
        let expr_opt = parse_tex_fragment(&raw_tex, &scope.vars, &mut diagnostics);
        let bounds = match plot_spec.bounds {
            Some((var_src, lo_src, hi_src)) => {
                let mut b_diags = Vec::new();
                let var = parse_var_fragment(var_src, &scope.vars).unwrap_or_else(|| {
                    b_diags.push(Diagnostic {
                        kind: DiagnosticKind::Incomplete,
                        span: 0..raw_tex.len(),
                        message: format!("Invalid plot variable '{var_src}'"),
                        hint: None,
                    });
                    "x".into()
                });
                let lo = parse_tex_fragment(lo_src, &scope.vars, &mut b_diags);
                let hi = parse_tex_fragment(hi_src, &scope.vars, &mut b_diags);
                diagnostics.extend(b_diags);
                lo.zip(hi)
                    .map(|(a, b)| Expr("list".into(), vec![Expr(var, vec![]), a, b]))
            }
            None => Some(expr_opt.as_ref().map_or_else(
                || default_plot_bounds(&Expr("x".into(), vec![])),
                default_plot_bounds,
            )),
        };

        let compiled =
            finish_plot_analysis(scope, expr_opt, bounds, &mut diagnostics, raw_tex.len());

        let display_tex = highlight::highlight_latex(&raw_tex, &diagnostics);
        return Analysis {
            raw_tex,
            display_tex,
            diagnostics,
            compiled,
        };
    }

    if let Some((eq_slice, var_slice)) = split_solve_command(unwrapped) {
        let raw_tex = eq_slice.to_owned();
        let ast_opt = parse_tex_fragment(&raw_tex, &scope.vars, &mut diagnostics);
        let solve_var = var_slice.and_then(|v| parse_var_fragment(v, &scope.vars));
        if let Some(v) = var_slice
            && solve_var.is_none()
        {
            diagnostics.push(Diagnostic {
                kind: DiagnosticKind::Incomplete,
                span: 0..raw_tex.len(),
                message: format!("Invalid solve variable '{v}'"),
                hint: None,
            });
        }
        let compiled = if diagnostics.is_empty()
            && let Some(ast) = ast_opt
        {
            let eq = if ast.0 == "==" {
                ast
            } else {
                Expr("==".into(), vec![ast, Expr("0".into(), vec![])])
            };
            let var = solve_var
                .or_else(|| infer_plot_var(&eq))
                .unwrap_or_else(|| "x".into());
            let wrapped = Expr("solve".into(), vec![eq, Expr(var, vec![])]);
            match scope.resolve(wrapped, &mut 512, 0) {
                Ok(resolved) => {
                    let lowered = resolved.source();
                    Some(Input {
                        expr: resolved,
                        binding: None,
                        lowered,
                    })
                }
                Err(err) => {
                    diagnostics.push(Diagnostic {
                        kind: DiagnosticKind::Unsupported,
                        span: 0..raw_tex.len(),
                        message: err,
                        hint: None,
                    });
                    None
                }
            }
        } else {
            None
        };
        let display_tex = highlight::highlight_latex(&raw_tex, &diagnostics);
        return Analysis {
            raw_tex,
            display_tex,
            diagnostics,
            compiled,
        };
    }

    let raw_tex = unwrapped.to_owned();
    let ast_opt = parse_tex_fragment(&raw_tex, &scope.vars, &mut diagnostics);
    let compiled = if diagnostics.is_empty()
        && let Some(ast) = ast_opt
    {
        let (bind, body) = extract_binding(ast);
        match scope.resolve(body, &mut 512, 0) {
            Ok(resolved) => {
                let lowered = resolved.source();
                Some(Input {
                    expr: resolved,
                    binding: bind,
                    lowered,
                })
            }
            Err(err) => {
                diagnostics.push(Diagnostic {
                    kind: DiagnosticKind::Unsupported,
                    span: 0..raw_tex.len(),
                    message: err,
                    hint: None,
                });
                None
            }
        }
    } else {
        None
    };

    let display_tex = highlight::highlight_latex(&raw_tex, &diagnostics);
    Analysis {
        raw_tex,
        display_tex,
        diagnostics,
        compiled,
    }
}

pub fn compile(input: &str, scope: &Scope) -> Result<Input, Vec<Diagnostic>> {
    let analysis = analyze(input, scope);
    if !analysis.diagnostics.is_empty() {
        return Err(analysis.diagnostics);
    }
    analysis.compiled.ok_or_else(|| {
        vec![Diagnostic {
            kind: DiagnosticKind::Incomplete,
            span: 0..analysis.raw_tex.len(),
            message: "Incomplete LaTeX expression".into(),
            hint: None,
        }]
    })
}

fn parse_tex_fragment(
    src: &str,
    known_vars: &HashMap<String, String>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Expr> {
    let lex = lexer::tokenize(src);
    for (span, message) in lex.errors {
        diagnostics.push(Diagnostic {
            kind: DiagnosticKind::Incomplete,
            span,
            message,
            hint: None,
        });
    }
    let mut nodes = 0usize;
    let mut p = parser::Parser::new(src, &lex.tokens, known_vars, 0, &mut nodes);
    let expr = p.parse_top_level();
    diagnostics.extend(p.diagnostics);
    expr
}

fn parse_var_fragment(src: &str, known_vars: &HashMap<String, String>) -> Option<String> {
    let mut dummy = Vec::new();
    let e = parse_tex_fragment(src.trim(), known_vars, &mut dummy)?;
    if !dummy.is_empty() || !e.1.is_empty() {
        return None;
    }
    if is_variable(&e.0)
        || (e.0.len() == 1 && e.0.as_bytes()[0].is_ascii_alphabetic())
        || known_vars.contains_key(&e.0)
    {
        Some(e.0)
    } else {
        None
    }
}

fn extract_binding(ast: Expr) -> (Option<String>, Expr) {
    if ast.0 == "==" && ast.1.len() == 2 {
        let mut iter = ast.1.into_iter();
        let lhs = iter.next().unwrap();
        let rhs = iter.next().unwrap();
        let valid_lhs = lhs.1.is_empty()
            && !matches!(
                lhs.0.as_str(),
                "pi" | "e" | "i" | "I" | "oo" | "true" | "false"
            )
            && (is_variable(&lhs.0)
                || (lhs.0.len() == 1 && lhs.0.as_bytes()[0].is_ascii_alphabetic()));
        if valid_lhs && rhs.0 != "==" && !contains_var(&rhs, &lhs.0) {
            return (Some(lhs.0), rhs);
        }
        return (None, Expr("==".into(), vec![lhs, rhs]));
    }
    (None, ast)
}

fn contains_var(expr: &Expr, name: &str) -> bool {
    if expr.1.is_empty() {
        return expr.0 == name;
    }
    expr.1.iter().any(|c| contains_var(c, name))
}

fn infer_plot_var(expr: &Expr) -> Option<String> {
    if expr.1.is_empty() {
        if is_variable(&expr.0) {
            return Some(expr.0.clone());
        }
        return None;
    }
    if contains_var(expr, "x") {
        return Some("x".into());
    }
    expr.1.iter().find_map(infer_plot_var)
}

fn default_plot_bounds(expr: &Expr) -> Expr {
    let var = infer_plot_var(expr).unwrap_or_else(|| "x".into());
    Expr(
        "list".into(),
        vec![
            Expr(var, vec![]),
            Expr("neg".into(), vec![Expr("pi".into(), vec![])]),
            Expr("pi".into(), vec![]),
        ],
    )
}

fn finish_plot_analysis(
    scope: &Scope,
    expr_opt: Option<Expr>,
    bounds: Option<Expr>,
    diagnostics: &mut Vec<Diagnostic>,
    raw_len: usize,
) -> Option<Input> {
    if !diagnostics.is_empty() {
        return None;
    }
    let body = expr_opt?;
    let bounds = bounds?;
    match scope.resolve(Expr("plot".into(), vec![body, bounds]), &mut 512, 0) {
        Ok(resolved) => {
            let lowered = resolved.source();
            Some(Input {
                expr: resolved,
                binding: None,
                lowered,
            })
        }
        Err(err) => {
            diagnostics.push(Diagnostic {
                kind: DiagnosticKind::Unsupported,
                span: 0..raw_len,
                message: err,
                hint: None,
            });
            None
        }
    }
}

fn contains_unescaped(inner: &str, close: &str) -> bool {
    let bytes = inner.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = inner[start..].find(close) {
        let pos = start + rel;
        let mut backslashes = 0usize;
        let mut idx = pos;
        while idx > 0 && bytes[idx - 1] == b'\\' {
            backslashes += 1;
            idx -= 1;
        }
        if backslashes % 2 == 0 {
            return true;
        }
        start = pos + close.len();
    }
    false
}

fn unwrap_delimiters(s: &str) -> &str {
    for (open, close) in [("$$", "$$"), ("$", "$"), (r"\[", r"\]"), (r"\(", r"\)")] {
        if let Some(inner) = s.strip_prefix(open).and_then(|r| r.strip_suffix(close))
            && !contains_unescaped(inner, close)
        {
            return inner.trim();
        }
    }
    s
}

struct PlotSpec<'a> {
    body: &'a str,
    bounds: Option<(&'a str, &'a str, &'a str)>,
}

fn closing_paren_at_end(s: &str) -> bool {
    if !s.starts_with('(') || !s.ends_with(')') {
        return false;
    }
    let mut depth = 0usize;
    for (i, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i + 1 == s.len();
                }
            }
            _ => {}
        }
    }
    false
}

fn split_plot_command(s: &str) -> Option<PlotSpec<'_>> {
    if !s.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("plot")) {
        return None;
    }
    let after = &s[4..];
    let trimmed_after = after.trim_start();
    let rest = if let Some(inner) = trimmed_after
        .strip_prefix('(')
        .and_then(|t| t.strip_suffix(')'))
        .filter(|_| closing_paren_at_end(trimmed_after))
    {
        inner.trim()
    } else if after.starts_with([' ', '\t']) {
        after.trim()
    } else {
        return None;
    };
    if let Some(dot_idx) = find_top_level_pattern(rest, "..") {
        let hi = rest[dot_idx + 2..].trim();
        let before = &rest[..dot_idx];
        if let Some(eq_idx) = find_last_top_level_char(before, '=') {
            let lo = before[eq_idx + 1..].trim();
            let prefix = before[..eq_idx].trim_end();
            // Split optional ", var" or " var" before '='
            let split_at = find_last_top_level_char(prefix, ',')
                .map(|comma| (comma, comma + 1))
                .or_else(|| {
                    prefix
                        .char_indices()
                        .rfind(|(_, c)| c.is_whitespace())
                        .map(|(ws, c)| (ws, ws + c.len_utf8()))
                });
            if let Some((body_end, var_start)) = split_at {
                let body = prefix[..body_end].trim();
                let var = prefix[var_start..].trim();
                if !body.is_empty() && !var.is_empty() && !lo.is_empty() && !hi.is_empty() {
                    return Some(PlotSpec {
                        body,
                        bounds: Some((var, lo, hi)),
                    });
                }
            }
        }
    }
    Some(PlotSpec {
        body: rest,
        bounds: None,
    })
}

fn split_solve_command(s: &str) -> Option<(&str, Option<&str>)> {
    if !s.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("solve")) {
        return None;
    }
    let after = &s[5..];
    if !after.starts_with([' ', '\t']) {
        return None;
    }
    let rest = after.trim();
    if let Some(for_idx) = find_last_top_level_pattern_ascii_ci(rest, " for ") {
        let eq = rest[..for_idx].trim();
        let var = rest[for_idx + 5..].trim();
        if !eq.is_empty() && !var.is_empty() {
            return Some((eq, Some(var)));
        }
    }
    Some((rest, None))
}

fn find_top_level_pattern(s: &str, pat: &str) -> Option<usize> {
    let mut brace = 0usize;
    let mut paren = 0usize;
    let mut bracket = 0usize;
    for (i, ch) in s.char_indices() {
        match ch {
            '{' => brace += 1,
            '}' => brace = brace.saturating_sub(1),
            '(' => paren += 1,
            ')' => paren = paren.saturating_sub(1),
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            _ if brace == 0 && paren == 0 && bracket == 0 && s[i..].starts_with(pat) => {
                return Some(i);
            }
            _ => {}
        }
    }
    None
}

fn find_last_top_level_pattern_ascii_ci(s: &str, pat: &str) -> Option<usize> {
    let mut brace = 0usize;
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut found = None;
    for (i, ch) in s.char_indices() {
        match ch {
            '{' => brace += 1,
            '}' => brace = brace.saturating_sub(1),
            '(' => paren += 1,
            ')' => paren = paren.saturating_sub(1),
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            _ if brace == 0
                && paren == 0
                && bracket == 0
                && s[i..]
                    .get(..pat.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(pat)) =>
            {
                found = Some(i);
            }
            _ => {}
        }
    }
    found
}

fn find_last_top_level_char(s: &str, target: char) -> Option<usize> {
    let mut brace = 0usize;
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut found = None;
    for (i, ch) in s.char_indices() {
        match ch {
            '{' => brace += 1,
            '}' => brace = brace.saturating_sub(1),
            '(' => paren += 1,
            ')' => paren = paren.saturating_sub(1),
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            _ if ch == target && brace == 0 && paren == 0 && bracket == 0 => {
                found = Some(i);
            }
            _ => {}
        }
    }
    found
}
