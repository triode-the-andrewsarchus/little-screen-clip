//! LaTeX math input detection, parsing into `expression::Expr`, and ambiguity diagnostics.
mod environments;
mod highlight;
mod integrals;
mod lexer;
mod parser;
mod symbols;
#[cfg(test)]
mod tests;

use super::expression::{
    Expr, Input, PlotTarget, Scope, WhereClause, is_reserved_function_name, is_variable,
};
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

#[cfg(test)]
pub fn analyze(input: &str, scope: &Scope) -> Analysis {
    analyze_with_overlay(input, scope, |_| Ok(None))
}

impl Analysis {
    fn from_parts(source: &str, diagnostics: Vec<Diagnostic>, compiled: Option<Input>) -> Self {
        Self {
            raw_tex: source.to_owned(),
            display_tex: highlight::highlight_latex(source, &diagnostics),
            compiled: compiled.filter(|_| diagnostics.is_empty()),
            diagnostics,
        }
    }
}

pub(super) fn analyze_with_overlay<'a>(
    input: &str,
    scope: &Scope,
    overlay: impl FnOnce(Option<usize>) -> Result<Option<&'a Expr>, String>,
) -> Analysis {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        let message = if trimmed.is_empty() {
            "Enter a LaTeX expression."
        } else {
            "Expression exceeds 2048 bytes."
        };
        return Analysis {
            raw_tex: trimmed.to_owned(),
            display_tex: trimmed.to_owned(),
            diagnostics: vec![Diagnostic {
                kind: DiagnosticKind::Incomplete,
                span: 0..0,
                message: message.into(),
                hint: None,
            }],
            compiled: None,
        };
    }
    let source = split_delimiters(trimmed).0.trim();
    if let Some(body) = super::plot::overlay_command(source) {
        return analyze_overlay(body, scope, overlay);
    }

    let mut diagnostics = Vec::new();
    let (raw, compiled) =
        if let Some(plot) = split_special_plot_latex(source, scope, None, &mut diagnostics) {
            (source, plot)
        } else if let Some(spec) = split_plot_command(source) {
            (
                spec.body,
                cartesian_plot(&spec, scope, None, &mut diagnostics),
            )
        } else if let Some(args) = split_dsolve_command(source) {
            (source, parse_ode(args, scope, &mut diagnostics))
        } else if let Some(function) = try_parse_function_def(source, scope) {
            return function;
        } else {
            return analyze_math(source, scope);
        };
    Analysis::from_parts(raw, diagnostics, compiled)
}

fn analyze_overlay<'a>(
    body: &str,
    scope: &Scope,
    overlay: impl FnOnce(Option<usize>) -> Result<Option<&'a Expr>, String>,
) -> Analysis {
    let (target, raw) = match super::plot::overlay_args(body) {
        Ok(parsed) => parsed,
        Err(message) => {
            let error = Diagnostic {
                kind: DiagnosticKind::Incomplete,
                span: 0..body.len(),
                message,
                hint: None,
            };
            return Analysis::from_parts(body, vec![error], None);
        }
    };
    let inherited = match overlay(target) {
        Ok(bounds) => bounds,
        Err(e) => return Analysis::from_parts(raw, vec![semantic_error(e, raw.len())], None),
    };
    let mut diagnostics = Vec::new();
    let compiled =
        split_special_plot_latex(&format!("plot {raw}"), scope, inherited, &mut diagnostics)
            .unwrap_or_else(|| {
                let spec = PlotSpec {
                    body: raw,
                    bounds: None,
                };
                cartesian_plot(&spec, scope, inherited, &mut diagnostics)
            })
            .map(|mut input| {
                input.target = PlotTarget::Overlay(target);
                input
            });
    Analysis::from_parts(raw, diagnostics, compiled)
}

fn cartesian_plot(
    spec: &PlotSpec<'_>,
    scope: &Scope,
    inherited: Option<&Expr>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Input> {
    let body = parse_tex_fragment(spec.body, scope, diagnostics)?;
    let (_, body) = extract_binding(body);
    let bounds = if let Some(range) = inherited {
        range.clone()
    } else if let Some((var, lo, hi)) = spec.bounds {
        let Some(variable) = parse_var_fragment(var, scope) else {
            diagnostics.push(semantic_error(
                format!("Invalid plot variable '{var}'"),
                spec.body.len(),
            ));
            return None;
        };
        let lo = parse_tex_fragment(lo, scope, diagnostics)?;
        let hi = parse_tex_fragment(hi, scope, diagnostics)?;
        Expr("list".into(), vec![Expr(variable, vec![]), lo, hi])
    } else {
        default_plot_bounds(&body)
    };
    let plot = Expr("plot".into(), vec![body, bounds]);
    scope
        .finish_input(plot, None, &WhereClause::default(), None)
        .map_err(|e| diagnostics.push(semantic_error(e, spec.body.len())))
        .ok()
}

fn parse_ode(body: &str, scope: &Scope, diagnostics: &mut Vec<Diagnostic>) -> Option<Input> {
    let mut args = Vec::new();
    for part in split_top_level_commas_tex(body) {
        if part.trim().is_empty() {
            diagnostics.push(Diagnostic {
                kind: DiagnosticKind::Incomplete,
                span: 0..body.len(),
                message: "Empty argument in dsolve(...)".into(),
                hint: None,
            });
        } else if let Some(expr) = parse_tex_fragment(part.trim(), scope, diagnostics) {
            args.push(expr);
        }
    }
    if !diagnostics.is_empty() {
        return None;
    }
    super::expression::build_dsolve_expr(args)
        .map(Input::new)
        .map_err(|msg| diagnostics.push(semantic_error(msg, body.len())))
        .ok()
}

fn analyze_math(source: &str, scope: &Scope) -> Analysis {
    let (math, clauses, to) = super::modifiers::split_clauses(source);
    let mut locals = WhereClause::default();
    let mut diagnostics = Vec::new();
    for clause in clauses
        .into_iter()
        .flat_map(super::modifiers::split_where_clauses)
    {
        let mut parse = |s| parse_tex_fragment(s, scope, &mut diagnostics);
        let ast = match split_top_level_rel_tex(clause) {
            Some((lhs, op, rhs)) => parse(lhs)
                .zip(parse(rhs))
                .map(|(l, r)| Expr(op.into(), vec![l, r])),
            None => parse(clause),
        };
        if let Some(ast) = ast
            && let Err(err) = locals.push(scope, ast)
        {
            diagnostics.push(semantic_error(err, source.len()));
        }
    }
    let solve = split_solve_command(math);
    let raw = solve.map_or(math, |(equation, _)| equation);
    let ast = parse_tex_fragment(raw, scope, &mut diagnostics);
    let compiled = ast.filter(|_| diagnostics.is_empty()).and_then(|expr| {
        let (binding, body) = match solve {
            Some((_, variable)) => (
                None,
                explicit_solve(expr, variable, scope, &mut diagnostics, raw.len())?,
            ),
            None => extract_binding(expr),
        };
        scope
            .finish_input(body, binding, &locals, to)
            .map_err(|e| diagnostics.push(semantic_error(e, source.len())))
            .ok()
    });
    let display = if clauses.is_some() || to.is_some() {
        source
    } else {
        raw
    };
    Analysis::from_parts(display, diagnostics, compiled)
}

fn explicit_solve(
    expr: Expr,
    variable: Option<&str>,
    scope: &Scope,
    diagnostics: &mut Vec<Diagnostic>,
    len: usize,
) -> Option<Expr> {
    let equation = if expr.0 == "==" {
        expr
    } else {
        Expr("==".into(), vec![expr, Expr("0".into(), vec![])])
    };
    let var = match variable {
        None => equation.free_variable().unwrap_or("x").to_owned(),
        Some(v) => parse_var_fragment(v, scope).or_else(|| {
            diagnostics.push(Diagnostic {
                kind: DiagnosticKind::Incomplete,
                span: 0..len,
                message: format!("Invalid solve variable '{v}'"),
                hint: None,
            });
            None
        })?,
    };
    Some(Expr("solve".into(), vec![equation, Expr(var, vec![])]))
}

#[cfg(test)]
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

fn parse_tex_fragment(src: &str, scope: &Scope, diagnostics: &mut Vec<Diagnostic>) -> Option<Expr> {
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
    let mut p = parser::Parser::new(src, &lex.tokens, &scope.vars, &scope.funcs, 0, &mut nodes);
    let mut expr = p.parse_top_level();
    diagnostics.extend(p.diagnostics);
    if src.contains(r"\%")
        && let Some(e) = &mut expr
    {
        e.lower_percentages();
    }
    expr
}

fn parse_var_fragment(src: &str, scope: &Scope) -> Option<String> {
    let mut dummy = Vec::new();
    let e = parse_tex_fragment(src.trim(), scope, &mut dummy)?;
    if !dummy.is_empty() || !e.1.is_empty() {
        return None;
    }
    if is_variable(&e.0)
        || (e.0.len() == 1 && e.0.as_bytes()[0].is_ascii_alphabetic())
        || scope.vars.contains_key(&e.0)
    {
        Some(e.0)
    } else {
        None
    }
}

fn consume_subscript_digits(tokens: &[lexer::Token], pos: &mut usize) -> Option<String> {
    use lexer::TokenKind;
    if !tokens
        .get(*pos)
        .is_some_and(|t| t.kind == TokenKind::Underscore)
    {
        return None;
    }
    let mut i = *pos + 1;
    let digits = match &tokens.get(i)?.kind {
        TokenKind::Number(n) if n.bytes().all(|b| b.is_ascii_digit()) => {
            i += 1;
            n.clone()
        }
        TokenKind::LBrace => {
            i += 1;
            let mut acc = String::new();
            while let Some(tok) = tokens.get(i) {
                if tok.kind == TokenKind::RBrace {
                    i += 1;
                    break;
                }
                match &tok.kind {
                    TokenKind::Number(n) if n.bytes().all(|b| b.is_ascii_digit()) => {
                        acc.push_str(n);
                    }
                    _ => return None,
                }
                i += 1;
            }
            if acc.is_empty() {
                return None;
            }
            acc
        }
        _ => return None,
    };
    *pos = i;
    Some(digits)
}

fn parse_latex_var_token(tokens: &[lexer::Token]) -> Option<String> {
    use lexer::TokenKind;
    let mut i = 0usize;
    let base = match &tokens.get(i)?.kind {
        TokenKind::Ident(s) => {
            i += 1;
            s.as_str()
        }
        TokenKind::Command(c) => {
            i += 1;
            symbols::greek_variable(c)?
        }
        _ => return None,
    };
    let name = if let Some(digits) = consume_subscript_digits(tokens, &mut i) {
        format!("{base}{digits}")
    } else {
        base.to_owned()
    };
    (i == tokens.len()).then_some(name)
}

fn rhs_uses_any_param(tokens: &[lexer::Token], params: &[String]) -> bool {
    use lexer::TokenKind;
    let mut i = 0usize;
    while i < tokens.len() {
        match &tokens[i].kind {
            TokenKind::Ident(s) => {
                let mut j = i + 1;
                let name = if let Some(d) = consume_subscript_digits(tokens, &mut j) {
                    format!("{s}{d}")
                } else {
                    s.clone()
                };
                if params.contains(&name) {
                    return true;
                }
                i = j;
            }
            TokenKind::Command(c) if symbols::greek_variable(c).is_some() => {
                let base = symbols::greek_variable(c).unwrap();
                let mut j = i + 1;
                let name = if let Some(d) = consume_subscript_digits(tokens, &mut j) {
                    format!("{base}{d}")
                } else {
                    base.to_owned()
                };
                if params.contains(&name) {
                    return true;
                }
                i = j;
            }
            _ => i += 1,
        }
    }
    false
}

fn try_parse_function_def(src: &str, scope: &Scope) -> Option<Analysis> {
    use lexer::TokenKind;
    let lex = lexer::tokenize(src);
    let tokens = &lex.tokens;
    let mut pos = 0usize;
    let TokenKind::Ident(base_name) = &tokens.get(pos)?.kind else {
        return None;
    };
    let name_start = tokens[pos].span.start;
    pos += 1;
    let mut name = base_name.clone();
    if let Some(digits) = consume_subscript_digits(tokens, &mut pos) {
        name.push_str(&digits);
    }
    let name_end = tokens[pos - 1].span.end;
    if tokens.get(pos).is_none_or(|t| t.kind != TokenKind::LParen) {
        return None;
    }
    pos += 1;
    let params_start = pos;
    let mut depth = 1usize;
    while pos < tokens.len() && depth > 0 {
        match tokens[pos].kind {
            TokenKind::LParen => depth += 1,
            TokenKind::RParen => depth -= 1,
            _ => {}
        }
        pos += 1;
    }
    if depth != 0 {
        return None;
    }
    let rparen_idx = pos - 1;
    let assign_tok = tokens.get(pos)?;
    let explicit_colon_eq = match assign_tok.kind {
        TokenKind::ColonEq => true,
        TokenKind::Eq => false,
        _ => return None,
    };
    let assign_span = assign_tok.span.clone();
    let rhs_start = pos + 1;

    let mut params = Vec::new();
    let mut params_valid = rparen_idx > params_start;
    if params_valid {
        let mut item_start = params_start;
        for idx in params_start..=rparen_idx {
            if idx == rparen_idx || tokens[idx].kind == TokenKind::Comma {
                if let Some(p) = parse_latex_var_token(&tokens[item_start..idx]) {
                    params.push(p);
                } else {
                    params_valid = false;
                    break;
                }
                item_start = idx + 1;
            }
        }
    }

    if !explicit_colon_eq {
        if is_reserved_function_name(&name) || !params_valid {
            return None;
        }
        if scope.funcs.contains_key(&name) && !rhs_uses_any_param(&tokens[rhs_start..], &params) {
            return None;
        }
    }

    let mut diagnostics = Vec::new();
    if is_reserved_function_name(&name) {
        diagnostics.push(Diagnostic {
            kind: DiagnosticKind::Unsupported,
            span: name_start..name_end,
            message: format!("Cannot redefine built-in '{name}'"),
            hint: None,
        });
    } else if !params_valid || params.is_empty() {
        diagnostics.push(Diagnostic {
            kind: DiagnosticKind::Incomplete,
            span: name_start..tokens[rparen_idx].span.end,
            message: "Function definition expects variable parameters".into(),
            hint: None,
        });
    }

    let rhs_tokens = &tokens[rhs_start..];
    for (span, message) in &lex.errors {
        if rhs_tokens
            .first()
            .is_some_and(|first| span.start >= first.span.start)
            || rhs_tokens.is_empty()
        {
            diagnostics.push(Diagnostic {
                kind: DiagnosticKind::Incomplete,
                span: span.clone(),
                message: message.clone(),
                hint: None,
            });
        }
    }

    let body_opt = if rhs_tokens.is_empty() {
        diagnostics.push(Diagnostic {
            kind: DiagnosticKind::Incomplete,
            span: assign_span,
            message: "Expected function body after '='".into(),
            hint: None,
        });
        None
    } else {
        let mut nodes = 0usize;
        let mut p = parser::Parser::new(src, rhs_tokens, &scope.vars, &scope.funcs, 0, &mut nodes);
        let parsed = p.parse_top_level();
        diagnostics.extend(p.diagnostics);
        parsed
    };

    let compiled = body_opt
        .filter(|_| diagnostics.is_empty())
        .and_then(|mut body| {
            body.lower_percentages();
            scope
                .bind_function(name, params, body)
                .map_err(|err| diagnostics.push(semantic_error(err, src.len())))
                .ok()
        });
    Some(Analysis::from_parts(src, diagnostics, compiled))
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
        if valid_lhs && rhs.0 != "==" && !rhs.has_free(&lhs.0) {
            return (Some(lhs.0), rhs);
        }
        return (None, Expr("==".into(), vec![lhs, rhs]));
    }
    (None, ast)
}

fn default_plot_bounds(expr: &Expr) -> Expr {
    let var = expr.free_variable().unwrap_or("x").to_owned();
    Expr(
        "list".into(),
        vec![
            Expr(var, vec![]),
            Expr("neg".into(), vec![Expr("pi".into(), vec![])]),
            Expr("pi".into(), vec![]),
        ],
    )
}

fn semantic_error(message: String, raw_len: usize) -> Diagnostic {
    Diagnostic {
        kind: if message.starts_with("Multiple unknowns") {
            DiagnosticKind::Ambiguous
        } else {
            DiagnosticKind::Unsupported
        },
        span: 0..raw_len,
        message,
        hint: None,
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
        if backslashes.is_multiple_of(2) {
            return true;
        }
        start = pos + close.len();
    }
    false
}

pub(super) fn split_delimiters(s: &str) -> (&str, &'static str) {
    for (open, close) in [("$$", "$$"), ("$", "$"), (r"\[", r"\]"), (r"\(", r"\)")] {
        if let Some(inner) = s.strip_prefix(open).and_then(|r| r.strip_suffix(close))
            && !contains_unescaped(inner, close)
        {
            return (inner, close);
        }
    }
    (s, "")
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

fn split_top_level_rel_tex(s: &str) -> Option<(&str, &'static str, &str)> {
    let mut brace = 0usize;
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut i = 0usize;
    let bytes = s.as_bytes();
    while i < bytes.len() {
        let ch = s[i..].chars().next()?;
        match ch {
            '{' => brace += 1,
            '}' => brace = brace.saturating_sub(1),
            '(' => paren += 1,
            ')' => paren = paren.saturating_sub(1),
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            _ if brace == 0 && paren == 0 && bracket == 0 => {
                for (tok, op) in [
                    (r"\leq", "<="),
                    (r"\le", "<="),
                    (r"\geq", ">="),
                    (r"\ge", ">="),
                    (r"\neq", "!="),
                    (r"\ne", "!="),
                    ("<=", "<="),
                    (">=", ">="),
                    ("!=", "!="),
                    ("<", "<"),
                    (">", ">"),
                ] {
                    if s[i..].starts_with(tok) {
                        let lhs = s[..i].trim();
                        let rhs = s[i + tok.len()..].trim();
                        if !lhs.is_empty() && !rhs.is_empty() {
                            return Some((lhs, op, rhs));
                        }
                    }
                }
            }
            _ => {}
        }
        i += ch.len_utf8();
    }
    None
}

fn split_special_plot_latex(
    s: &str,
    scope: &Scope,
    inherited: Option<&Expr>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Option<Input>> {
    let result = super::expression::special_plot(s, scope, inherited, &mut |fragment, _| {
        parse_tex_fragment(fragment, scope, diagnostics)
            .ok_or_else(|| "Incomplete plot expression.".to_owned())
    })?;
    if !diagnostics.is_empty() {
        return Some(None);
    }
    Some(
        result
            .map_err(|err| diagnostics.push(semantic_error(err, s.len())))
            .ok(),
    )
}

fn split_dsolve_command(s: &str) -> Option<&str> {
    let trimmed = s.trim();
    let rest = if let Some(after) = trimmed.strip_prefix(r"\operatorname{dsolve}") {
        after
    } else if let Some(after) = trimmed.strip_prefix(r"\mathrm{dsolve}") {
        after
    } else if trimmed
        .get(..6)
        .is_some_and(|p| p.eq_ignore_ascii_case("dsolve"))
    {
        &trimmed[6..]
    } else {
        return None;
    };
    let rest = rest.trim_start();
    if let Some(inner) = rest
        .strip_prefix(r"\left(")
        .and_then(|r| r.strip_suffix(r"\right)"))
    {
        return Some(inner);
    }
    rest.strip_prefix('(').and_then(|r| r.strip_suffix(')'))
}

fn split_top_level_commas_tex(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut brace = 0usize;
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut start = 0usize;
    for (i, ch) in s.char_indices() {
        match ch {
            '{' => brace += 1,
            '}' => brace = brace.saturating_sub(1),
            '(' => paren += 1,
            ')' => paren = paren.saturating_sub(1),
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            ',' if brace == 0 && paren == 0 && bracket == 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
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
