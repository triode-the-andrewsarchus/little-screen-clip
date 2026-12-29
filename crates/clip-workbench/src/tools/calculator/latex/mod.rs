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
    EquationDecision, Expr, FunctionDef, Input, PlotTarget, Scope, classify_top_level_equation,
    is_reserved_function_name, is_variable, validate_function_def,
};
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

    let unwrapped = split_delimiters(trimmed).0.trim();
    let mut diagnostics = Vec::new();

    if let Some(body) = super::plot::overlay_command(unwrapped) {
        let (raw_tex, compiled) = match super::plot::overlay_args(body) {
            Ok((target, func_slice)) => {
                let raw_tex = func_slice.to_owned();
                let expr_opt =
                    parse_tex_fragment(&raw_tex, &scope.vars, &scope.funcs, &mut diagnostics);
                let bounds = expr_opt.as_ref().map(default_plot_bounds);
                let compiled = finish_plot_analysis(
                    scope,
                    expr_opt,
                    bounds,
                    PlotTarget::Overlay(target),
                    &mut diagnostics,
                    raw_tex.len(),
                );
                (raw_tex, compiled)
            }
            Err(err) => {
                let raw_tex = body.to_owned();
                diagnostics.push(Diagnostic {
                    kind: DiagnosticKind::Incomplete,
                    span: 0..raw_tex.len(),
                    message: err,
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

    if let Some(plot_spec) = split_special_plot_latex(unwrapped, scope, &mut diagnostics) {
        let raw_tex = unwrapped.to_owned();
        let display_tex = highlight::highlight_latex(&raw_tex, &diagnostics);
        return Analysis {
            raw_tex,
            display_tex,
            diagnostics,
            compiled: plot_spec,
        };
    }

    if let Some(plot_spec) = split_plot_command(unwrapped) {
        let raw_tex = plot_spec.body.to_owned();
        let mut expr_opt =
            parse_tex_fragment(&raw_tex, &scope.vars, &scope.funcs, &mut diagnostics);
        if let Some(Expr(op, args)) = expr_opt.take() {
            if op == "==" && args.len() == 2 {
                let mut iter = args.into_iter();
                let lhs = iter.next().unwrap();
                let rhs = iter.next().unwrap();
                let valid_dep = lhs.1.is_empty()
                    && (is_variable(&lhs.0)
                        || (lhs.0.len() == 1 && lhs.0.as_bytes()[0].is_ascii_alphabetic()));
                if valid_dep && !rhs.has_free(&lhs.0) {
                    expr_opt = Some(rhs);
                } else {
                    expr_opt = Some(Expr(op, vec![lhs, rhs]));
                }
            } else {
                expr_opt = Some(Expr(op, args));
            }
        }
        let bounds = match plot_spec.bounds {
            Some((var_src, lo_src, hi_src)) => {
                let mut b_diags = Vec::new();
                let var =
                    parse_var_fragment(var_src, &scope.vars, &scope.funcs).unwrap_or_else(|| {
                        b_diags.push(Diagnostic {
                            kind: DiagnosticKind::Incomplete,
                            span: 0..raw_tex.len(),
                            message: format!("Invalid plot variable '{var_src}'"),
                            hint: None,
                        });
                        "x".into()
                    });
                let lo = parse_tex_fragment(lo_src, &scope.vars, &scope.funcs, &mut b_diags);
                let hi = parse_tex_fragment(hi_src, &scope.vars, &scope.funcs, &mut b_diags);
                diagnostics.extend(b_diags);
                lo.zip(hi)
                    .map(|(a, b)| Expr("list".into(), vec![Expr(var, vec![]), a, b]))
            }
            None => Some(expr_opt.as_ref().map_or_else(
                || default_plot_bounds(&Expr("x".into(), vec![])),
                default_plot_bounds,
            )),
        };

        let compiled = finish_plot_analysis(
            scope,
            expr_opt,
            bounds,
            PlotTarget::New,
            &mut diagnostics,
            raw_tex.len(),
        );

        let display_tex = highlight::highlight_latex(&raw_tex, &diagnostics);
        return Analysis {
            raw_tex,
            display_tex,
            diagnostics,
            compiled,
        };
    }

    if let Some(dsolve_body) = split_dsolve_command(unwrapped) {
        let raw_tex = unwrapped.to_owned();
        let parts = split_top_level_commas_tex(dsolve_body);
        let mut parsed_args = Vec::with_capacity(parts.len());
        for part in parts {
            let frag = part.trim();
            if frag.is_empty() {
                diagnostics.push(Diagnostic {
                    kind: DiagnosticKind::Incomplete,
                    span: 0..raw_tex.len(),
                    message: "Empty argument in dsolve(...)".into(),
                    hint: None,
                });
                continue;
            }
            if let Some(expr) =
                parse_tex_fragment(frag, &scope.vars, &scope.funcs, &mut diagnostics)
            {
                parsed_args.push(expr);
            }
        }
        let compiled = if diagnostics.is_empty() {
            match super::expression::build_dsolve_expr(parsed_args) {
                Ok(expr) => {
                    let lowered = expr.source();
                    Some(Input {
                        target: PlotTarget::New,
                        expr,
                        binding: None,
                        func_binding: None,
                        unit_output: None,
                        post: super::modifiers::PostProcess::default(),
                        lowered,
                    })
                }
                Err(msg) => {
                    diagnostics.push(Diagnostic {
                        kind: DiagnosticKind::Unsupported,
                        span: 0..raw_tex.len(),
                        message: msg,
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

    if let Some((eq_slice, var_slice)) = split_solve_command(unwrapped) {
        let raw_tex = eq_slice.to_owned();
        let ast_opt = parse_tex_fragment(&raw_tex, &scope.vars, &scope.funcs, &mut diagnostics);
        let solve_var = var_slice.and_then(|v| parse_var_fragment(v, &scope.vars, &scope.funcs));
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
                .or_else(|| eq.free_variable().map(str::to_owned))
                .unwrap_or_else(|| "x".into());
            let wrapped = Expr("solve".into(), vec![eq, Expr(var, vec![])]);
            resolve_input(
                scope,
                wrapped,
                None,
                PlotTarget::New,
                &mut diagnostics,
                raw_tex.len(),
            )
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

    if let Some(analysis) = try_parse_function_def(unwrapped, scope) {
        return analysis;
    }

    let raw_tex = unwrapped.to_owned();
    let (before_to, to_clause) = match super::modifiers::split_global_to(unwrapped) {
        Some((lhs, rhs)) => (lhs, Some(rhs.to_owned())),
        None => (unwrapped, None),
    };
    let modifier = to_clause
        .as_deref()
        .and_then(super::modifiers::parse_output_modifier);
    let unit_target = if modifier.is_none() {
        to_clause.clone()
    } else {
        None
    };
    let (parse_tex, where_clause) = match super::modifiers::split_global_where(before_to) {
        Some((lhs, rhs)) => (lhs.to_owned(), Some(rhs.to_owned())),
        None => (before_to.to_owned(), None),
    };
    let mut local_bindings: Vec<(String, Expr)> = Vec::new();
    let mut constraints = Vec::new();
    if let Some(ref w_raw) = where_clause {
        for clause in super::modifiers::split_where_clauses(w_raw) {
            if let Some((lhs_s, op_s, rhs_s)) = split_top_level_rel_tex(clause) {
                let mut w_diags = Vec::new();
                let l_ast = parse_tex_fragment(lhs_s, &scope.vars, &scope.funcs, &mut w_diags);
                let r_ast = parse_tex_fragment(rhs_s, &scope.vars, &scope.funcs, &mut w_diags);
                diagnostics.extend(w_diags);
                if let (Some(l), Some(r)) = (l_ast, r_ast) {
                    let rel = Expr(op_s.into(), vec![l, r]);
                    if let Some(c) = super::modifiers::parse_constraint_expr(&rel) {
                        constraints.push(c);
                        continue;
                    }
                }
                diagnostics.push(Diagnostic {
                    kind: DiagnosticKind::Unsupported,
                    span: 0..raw_tex.len(),
                    message: format!("Unsupported where clause '{clause}'"),
                    hint: Some("Use var = value or var > value".into()),
                });
                continue;
            }
            let mut w_diags = Vec::new();
            let Some(c_ast) = parse_tex_fragment(clause, &scope.vars, &scope.funcs, &mut w_diags)
            else {
                diagnostics.extend(w_diags);
                continue;
            };
            diagnostics.extend(w_diags);
            if c_ast.0 == "=="
                && c_ast.1.len() == 2
                && c_ast.1[0].1.is_empty()
                && is_variable(&c_ast.1[0].0)
            {
                let name = c_ast.1[0].0.clone();
                let mut val = c_ast.1[1].clone();
                for (prev_n, prev_v) in &local_bindings {
                    val = super::expression::substitute_var_in_expr(val, prev_n, prev_v);
                }
                local_bindings.push((name, val));
            } else if let Some(c) = super::modifiers::parse_constraint_expr(&c_ast) {
                constraints.push(c);
            } else {
                diagnostics.push(Diagnostic {
                    kind: DiagnosticKind::Unsupported,
                    span: 0..raw_tex.len(),
                    message: format!("Unsupported where clause '{clause}'"),
                    hint: Some("Use var = value or var > value".into()),
                });
            }
        }
    }
    let parse_tex_pct = if parse_tex.contains(r"\%") {
        super::expression::desugar_percentages(&parse_tex)
    } else {
        parse_tex.clone()
    };
    let ast_opt = parse_tex_fragment(&parse_tex_pct, &scope.vars, &scope.funcs, &mut diagnostics);
    let mut compiled = if diagnostics.is_empty()
        && let Some(ast) = ast_opt
    {
        let (bind, mut body) = extract_binding(ast);
        for (name, val) in &local_bindings {
            body = super::expression::substitute_var_in_expr(body, name, val);
        }
        resolve_input_with_units(
            scope,
            body,
            bind,
            PlotTarget::New,
            unit_target.as_deref(),
            &mut diagnostics,
            raw_tex.len(),
        )
    } else {
        None
    };

    if diagnostics.is_empty()
        && let Some(ref mut input) = compiled
    {
        if input.binding.is_none() && input.unit_output.is_none() {
            let expr = std::mem::replace(&mut input.expr, Expr(String::new(), Vec::new()));
            match classify_top_level_equation(expr) {
                EquationDecision::Keep(e) => input.expr = e,
                EquationDecision::InferredSolve { expr: solved, var } => {
                    input.lowered = format!("solve({}, {var})", solved.1[0].source());
                    input.expr = solved;
                }
                EquationDecision::Ambiguous(vars) => {
                    diagnostics.push(Diagnostic {
                        kind: DiagnosticKind::Ambiguous,
                        span: 0..raw_tex.len(),
                        message: format!("Multiple unknowns ({}) in equation", vars.join(", ")),
                        hint: Some(format!("Specify \"solve ... for {}\"", vars[0])),
                    });
                    compiled = None;
                }
            }
        }
        if let Some(ref mut inp) = compiled {
            if modifier == Some(super::modifiers::OutputModifier::Factors) {
                inp.expr = Expr("factorint".into(), vec![inp.expr.clone()]);
                inp.lowered = inp.expr.source();
            }
            inp.post = super::modifiers::PostProcess {
                modifier,
                constraints,
            };
        }
    }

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
    known_funcs: &HashMap<String, FunctionDef>,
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
    let mut p = parser::Parser::new(src, &lex.tokens, known_vars, known_funcs, 0, &mut nodes);
    let expr = p.parse_top_level();
    diagnostics.extend(p.diagnostics);
    expr
}

fn parse_var_fragment(
    src: &str,
    known_vars: &HashMap<String, String>,
    known_funcs: &HashMap<String, FunctionDef>,
) -> Option<String> {
    let mut dummy = Vec::new();
    let e = parse_tex_fragment(src.trim(), known_vars, known_funcs, &mut dummy)?;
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

    let compiled = if diagnostics.is_empty()
        && let Some(body) = body_opt
    {
        match scope.resolve_with_bound(body, &params, &mut 512, 0) {
            Ok(resolved) => match validate_function_def(&name, &params, &resolved) {
                Ok(()) => {
                    let def = FunctionDef {
                        params: params.clone(),
                        body: resolved.clone(),
                    };
                    let lowered = format!("{name}({}) = {}", params.join(", "), resolved.source());
                    Some(Input {
                        target: PlotTarget::New,
                        expr: resolved,
                        binding: None,
                        func_binding: Some((name, def)),
                        unit_output: None,
                        post: super::modifiers::PostProcess::default(),
                        lowered,
                    })
                }
                Err(err) => {
                    diagnostics.push(Diagnostic {
                        kind: DiagnosticKind::Unsupported,
                        span: name_start..src.len(),
                        message: err,
                        hint: None,
                    });
                    None
                }
            },
            Err(err) => {
                diagnostics.push(Diagnostic {
                    kind: DiagnosticKind::Unsupported,
                    span: 0..src.len(),
                    message: err,
                    hint: None,
                });
                None
            }
        }
    } else {
        None
    };

    let display_tex = highlight::highlight_latex(src, &diagnostics);
    Some(Analysis {
        raw_tex: src.to_owned(),
        display_tex,
        diagnostics,
        compiled,
    })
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

fn finish_plot_analysis(
    scope: &Scope,
    expr_opt: Option<Expr>,
    bounds: Option<Expr>,
    target: PlotTarget,
    diagnostics: &mut Vec<Diagnostic>,
    raw_len: usize,
) -> Option<Input> {
    if !diagnostics.is_empty() {
        return None;
    }
    let body = expr_opt?;
    let bounds = bounds?;
    resolve_input(
        scope,
        Expr("plot".into(), vec![body, bounds]),
        None,
        target,
        diagnostics,
        raw_len,
    )
}

fn resolve_input(
    scope: &Scope,
    body: Expr,
    binding: Option<String>,
    target: PlotTarget,
    diagnostics: &mut Vec<Diagnostic>,
    raw_len: usize,
) -> Option<Input> {
    resolve_input_with_units(scope, body, binding, target, None, diagnostics, raw_len)
}

fn resolve_input_with_units(
    scope: &Scope,
    body: Expr,
    mut binding: Option<String>,
    target: PlotTarget,
    unit_target: Option<&str>,
    diagnostics: &mut Vec<Diagnostic>,
    raw_len: usize,
) -> Option<Input> {
    let resolved = if binding.is_none()
        && body.0 == "=="
        && body.1.len() == 2
        && body.1[0].1.is_empty()
        && is_variable(&body.1[0].0)
        && body.1[1].has_free(&body.1[0].0)
    {
        let bound_name = body.1[0].0.clone();
        scope.resolve_with_bound(body, &[bound_name], &mut 512, 0)
    } else {
        scope.resolve(body, &mut 512, 0)
    };
    match resolved {
        Ok(mut resolved) => {
            let mut unit_output = None;
            let mut lowered = resolved.source();
            match super::units::analyze_and_lower(&resolved, unit_target, scope) {
                Ok(Some((unit_ast, out))) => {
                    resolved = unit_ast;
                    lowered = resolved.source();
                    if binding.is_some() && resolved.0 == "solve" {
                        binding = None;
                    }
                    unit_output = Some(out);
                }
                Ok(None) => {}
                Err(err) => {
                    let kind = if err.starts_with("Multiple unknowns") {
                        DiagnosticKind::Ambiguous
                    } else {
                        DiagnosticKind::Unsupported
                    };
                    diagnostics.push(Diagnostic {
                        kind,
                        span: 0..raw_len,
                        message: err,
                        hint: None,
                    });
                    return None;
                }
            }
            Some(Input {
                target,
                expr: resolved,
                binding,
                func_binding: None,
                unit_output,
                post: super::modifiers::PostProcess::default(),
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
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Option<Input>> {
    let trimmed = s.trim();
    let lower = trimmed.to_ascii_lowercase();
    // Parametric: `plot (x(t), y(t))[, t=a..b]`
    if lower.starts_with("plot ") {
        let rest = trimmed[5..].trim();
        let inner_opt = if let Some(after) = rest.strip_prefix(r"\left(") {
            after
                .find(r"\right)")
                .map(|idx| (&after[..idx], after[idx + 7..].trim()))
        } else if rest.starts_with('(') {
            let mut depth = 0usize;
            let mut close = None;
            for (i, ch) in rest.char_indices() {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            close.map(|c| (&rest[1..c], rest[c + 1..].trim()))
        } else {
            None
        };
        if let Some((inner, tail)) = inner_opt {
            let pair = split_top_level_commas_tex(inner);
            if pair.len() == 2 {
                let x_opt =
                    parse_tex_fragment(pair[0].trim(), &scope.vars, &scope.funcs, diagnostics);
                let y_opt =
                    parse_tex_fragment(pair[1].trim(), &scope.vars, &scope.funcs, diagnostics);
                let tail = tail.strip_prefix(',').unwrap_or(tail).trim();
                let bounds = if let Some((v, rng)) = tail.split_once('=')
                    && let Some((lo_s, hi_s)) = rng.split_once("..")
                {
                    let lo =
                        parse_tex_fragment(lo_s.trim(), &scope.vars, &scope.funcs, diagnostics);
                    let hi =
                        parse_tex_fragment(hi_s.trim(), &scope.vars, &scope.funcs, diagnostics);
                    lo.zip(hi).map(|(a, b)| {
                        Expr("list".into(), vec![Expr(v.trim().into(), vec![]), a, b])
                    })
                } else {
                    let two_pi = Expr(
                        "*".into(),
                        vec![Expr("2".into(), vec![]), Expr("pi".into(), vec![])],
                    );
                    Some(Expr(
                        "list".into(),
                        vec![Expr("t".into(), vec![]), Expr("0".into(), vec![]), two_pi],
                    ))
                };
                if diagnostics.is_empty()
                    && let (Some(xe), Some(ye), Some(b)) = (x_opt, y_opt, bounds)
                {
                    let expr = Expr("plot_parametric".into(), vec![xe, ye, b]);
                    let lowered = expr.source();
                    return Some(Some(Input {
                        target: PlotTarget::New,
                        expr,
                        binding: None,
                        func_binding: None,
                        unit_output: None,
                        post: super::modifiers::PostProcess::default(),
                        lowered,
                    }));
                }
                return Some(None);
            }
        }
    }
    None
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
