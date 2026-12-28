//! Recursive-descent parser lowering spanned LaTeX tokens into `expression::Expr`
//! while collecting ambiguity, completeness, and unsupported-syntax diagnostics.
use super::super::expression::{Expr, is_variable};
use super::lexer::Token;
use super::lexer::TokenKind;
use super::symbols::{
    MathFn, constant_atom, greek_variable, is_function_power_eligible,
    is_trig_or_log_inverse_ambiguous, math_function,
};
use super::{Diagnostic, DiagnosticKind};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

const MAX_DEPTH: usize = 64;
const MAX_NODES: usize = 512;

type ScriptSlice<'a> = Option<(&'a [Token], Range<usize>)>;

pub(super) struct Parser<'a, 'b> {
    source: &'a str,
    tokens: &'a [Token],
    pos: usize,
    known_vars: &'a HashMap<String, String>,
    pub diagnostics: Vec<Diagnostic>,
    depth: usize,
    nodes: &'b mut usize,
}

impl<'a, 'b> Parser<'a, 'b> {
    pub fn new(
        source: &'a str,
        tokens: &'a [Token],
        known_vars: &'a HashMap<String, String>,
        depth: usize,
        nodes: &'b mut usize,
    ) -> Self {
        Self {
            source,
            tokens,
            pos: 0,
            known_vars,
            diagnostics: Vec::new(),
            depth,
            nodes,
        }
    }

    fn with_sub<T>(
        &mut self,
        tokens: &'a [Token],
        f: impl FnOnce(&mut Parser<'a, '_>) -> T,
    ) -> Option<T> {
        if self.depth + 1 > MAX_DEPTH {
            self.diag(
                DiagnosticKind::Unsupported,
                self.span_or_eof(),
                "Expression nesting is too deep",
                None,
            );
            return None;
        }
        let mut sub = Parser::new(
            self.source,
            tokens,
            self.known_vars,
            self.depth + 1,
            self.nodes,
        );
        let out = f(&mut sub);
        self.diagnostics.extend(sub.diagnostics);
        Some(out)
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn peek_at(&self, offset: usize) -> Option<&Token> {
        self.tokens.get(self.pos + offset)
    }

    fn next(&mut self) -> Option<&Token> {
        let tok = self.tokens.get(self.pos)?;
        self.pos += 1;
        Some(tok)
    }

    fn at_eof(&self) -> bool {
        self.pos >= self.tokens.len()
    }

    fn span_or_eof(&self) -> Range<usize> {
        if let Some(tok) = self.peek() {
            tok.span.clone()
        } else {
            let end = self.source.len();
            let start = self.source.char_indices().next_back().map_or(0, |(i, _)| i);
            start..end
        }
    }

    fn diag(
        &mut self,
        kind: DiagnosticKind,
        span: Range<usize>,
        message: impl Into<String>,
        hint: Option<String>,
    ) {
        self.diagnostics.push(Diagnostic {
            kind,
            span,
            message: message.into(),
            hint,
        });
    }

    fn node(&mut self, op: impl Into<String>, children: Vec<Expr>) -> Expr {
        *self.nodes += 1;
        if *self.nodes == MAX_NODES + 1 {
            self.diag(
                DiagnosticKind::Unsupported,
                self.span_or_eof(),
                "Expression exceeds complexity budget",
                None,
            );
        }
        Expr(op.into(), children)
    }

    fn atom(&mut self, name: impl Into<String>) -> Expr {
        self.node(name, Vec::new())
    }

    fn enter(&mut self) -> bool {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            self.diag(
                DiagnosticKind::Unsupported,
                self.span_or_eof(),
                "Expression nesting is too deep",
                None,
            );
            return false;
        }
        *self.nodes <= MAX_NODES
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    pub fn parse_top_level(&mut self) -> Option<Expr> {
        if self.at_eof() {
            return None;
        }
        let expr = self.parse_equation()?;
        if !self.at_eof() {
            let rest_start = self.peek().unwrap().span.start;
            let rest_end = self.tokens.last().unwrap().span.end;
            self.diag(
                DiagnosticKind::Incomplete,
                rest_start..rest_end,
                "Unexpected trailing tokens",
                None,
            );
        }
        Some(expr)
    }

    pub fn parse_equation(&mut self) -> Option<Expr> {
        let lhs = self.parse_additive()?;
        if let Some(tok) = self.peek()
            && tok.kind == TokenKind::Eq
        {
            self.next();
            let Some(rhs) = self.parse_additive() else {
                self.diag(
                    DiagnosticKind::Incomplete,
                    self.span_or_eof(),
                    "Expected expression after '='",
                    None,
                );
                return None;
            };
            if self.peek().is_some_and(|t| t.kind == TokenKind::Eq) {
                let sp = self.peek().unwrap().span.clone();
                self.diag(
                    DiagnosticKind::Unsupported,
                    sp,
                    "Multiple '=' operators in a single expression",
                    None,
                );
            }
            return Some(self.node("==", vec![lhs, rhs]));
        }
        Some(lhs)
    }

    fn parse_additive(&mut self) -> Option<Expr> {
        if !self.enter() {
            self.leave();
            return None;
        }
        let res = (|| {
            let mut acc = self.parse_set_op()?;
            while let Some(tok) = self.peek() {
                let op = match &tok.kind {
                    TokenKind::Plus => "+",
                    TokenKind::Minus => "-",
                    _ => break,
                };
                self.next();
                let Some(rhs) = self.parse_set_op() else {
                    self.diag(
                        DiagnosticKind::Incomplete,
                        self.span_or_eof(),
                        format!("Expected expression after '{op}'"),
                        None,
                    );
                    return Some(acc);
                };
                acc = self.node(op, vec![acc, rhs]);
            }
            Some(acc)
        })();
        self.leave();
        res
    }

    fn parse_set_op(&mut self) -> Option<Expr> {
        let mut acc = self.parse_multiplicative()?;
        while let Some(tok) = self.peek() {
            let op_span = tok.span.clone();
            let op = match &tok.kind {
                TokenKind::Command(c) if c == "cup" => "union",
                TokenKind::Command(c) if c == "cap" => "intersect",
                TokenKind::Command(c) if c == "setminus" => "set_diff",
                TokenKind::Command(c) if c == "oplus" => "direct_sum",
                TokenKind::Command(c) if c == "otimes" => "tensor_product",
                _ => break,
            };
            self.next();
            let Some(rhs) = self.parse_multiplicative() else {
                self.diag(
                    DiagnosticKind::Incomplete,
                    op_span,
                    format!("Expected right-hand operand after '\\{}'", op),
                    None,
                );
                return Some(acc);
            };
            if op == "direct_sum" && is_plain_scalar_ast(&acc) && is_plain_scalar_ast(&rhs) {
                self.diag(
                    DiagnosticKind::Ambiguous,
                    op_span,
                    "Ambiguous scalar direct sum '\\oplus'",
                    Some("Direct sum \\oplus expects matrices or vectors".into()),
                );
            }
            if matches!(op, "union" | "intersect" | "direct_sum" | "tensor_product") && acc.0 == op
            {
                acc.1.push(rhs);
            } else {
                acc = self.node(op, vec![acc, rhs]);
            }
        }
        Some(acc)
    }

    fn parse_multiplicative(&mut self) -> Option<Expr> {
        let mut acc = self.parse_unary()?;
        loop {
            if let Some(tok) = self.peek().cloned() {
                match &tok.kind {
                    TokenKind::Star => {
                        self.next();
                        let Some(rhs) = self.parse_unary() else {
                            self.diag(
                                DiagnosticKind::Incomplete,
                                self.span_or_eof(),
                                "Expected expression after multiplication",
                                None,
                            );
                            return Some(acc);
                        };
                        acc = self.node("*", vec![acc, rhs]);
                        continue;
                    }
                    TokenKind::Slash => {
                        self.next();
                        let Some(rhs) = self.parse_unary() else {
                            self.diag(
                                DiagnosticKind::Incomplete,
                                self.span_or_eof(),
                                "Expected expression after '/'",
                                None,
                            );
                            return Some(acc);
                        };
                        acc = self.node("/", vec![acc, rhs]);
                        continue;
                    }
                    TokenKind::Command(c) if matches!(c.as_str(), "cdot" | "times" | "ast") => {
                        self.next();
                        let Some(rhs) = self.parse_unary() else {
                            self.diag(
                                DiagnosticKind::Incomplete,
                                self.span_or_eof(),
                                format!("Expected expression after '\\{c}'"),
                                None,
                            );
                            return Some(acc);
                        };
                        acc = self.node("*", vec![acc, rhs]);
                        continue;
                    }
                    TokenKind::Command(c) if c == "div" => {
                        self.next();
                        let Some(rhs) = self.parse_unary() else {
                            self.diag(
                                DiagnosticKind::Incomplete,
                                self.span_or_eof(),
                                "Expected expression after '\\div'",
                                None,
                            );
                            return Some(acc);
                        };
                        acc = self.node("/", vec![acc, rhs]);
                        continue;
                    }
                    _ => {}
                }
            }
            if self.starts_implicit_factor()
                && let Some(rhs) = self.parse_unary()
            {
                acc = self.node("*", vec![acc, rhs]);
                continue;
            }
            break;
        }
        Some(acc)
    }

    fn starts_implicit_factor(&self) -> bool {
        let Some(tok) = self.peek() else {
            return false;
        };
        match &tok.kind {
            TokenKind::Number(_)
            | TokenKind::Ident(_)
            | TokenKind::HashRef(_)
            | TokenKind::LParen
            | TokenKind::LBracket
            | TokenKind::LBrace
            | TokenKind::SetLBrace => true,
            TokenKind::Text { macro_name, body } => {
                !(macro_name == "text"
                    && matches!(
                        body.trim().to_ascii_lowercase().as_str(),
                        "if" | "for" | "when" | "where" | "and" | "or" | "otherwise" | "else"
                    ))
            }
            TokenKind::Command(c) => {
                matches!(
                    c.as_str(),
                    "frac"
                        | "dfrac"
                        | "tfrac"
                        | "cfrac"
                        | "sqrt"
                        | "binom"
                        | "dbinom"
                        | "tbinom"
                        | "left"
                        | "bigl"
                        | "Bigl"
                        | "biggl"
                        | "Biggl"
                        | "lfloor"
                        | "lceil"
                        | "begin"
                        | "sum"
                        | "prod"
                        | "int"
                        | "iint"
                        | "iiint"
                        | "oint"
                        | "lim"
                        | "bigcup"
                        | "bigcap"
                        | "bigoplus"
                        | "bigotimes"
                        | "emptyset"
                        | "varnothing"
                ) || constant_atom(c).is_some()
                    || greek_variable(c).is_some()
                    || math_function(c).is_some()
            }
            _ => false,
        }
    }

    fn parse_unary(&mut self) -> Option<Expr> {
        if !self.enter() {
            self.leave();
            return None;
        }
        let res = (|| {
            let mut neg = false;
            while let Some(tok) = self.peek() {
                match &tok.kind {
                    TokenKind::Plus => {
                        self.next();
                    }
                    TokenKind::Minus => {
                        neg = !neg;
                        self.next();
                    }
                    _ => break,
                }
            }
            let inner = self.parse_power()?;
            Some(if neg {
                self.node("neg", vec![inner])
            } else {
                inner
            })
        })();
        self.leave();
        res
    }

    fn parse_power(&mut self) -> Option<Expr> {
        if !self.enter() {
            self.leave();
            return None;
        }
        let res = (|| {
            let mut base = self.parse_postfix()?;
            if let Some(tok) = self.peek()
                && tok.kind == TokenKind::Caret
            {
                self.next();
                if self.is_degree_script() {
                    self.consume_degree_script();
                    let pi = self.atom("pi");
                    let num = self.node("*", vec![base, pi]);
                    let deg = self.atom("180");
                    return Some(self.node("/", vec![num, deg]));
                }
                if self.is_transpose_script() {
                    self.consume_transpose_script();
                    return Some(self.node("transpose", vec![base]));
                }
                let is_matrix = is_matrix_ast(&base);
                let exp = self.parse_script_expr("Expected exponent after '^'")?;
                if is_matrix && is_minus_one(&exp) {
                    return Some(self.node("inverse", vec![base]));
                }
                base = self.node("^", vec![base, exp]);
            }
            Some(base)
        })();
        self.leave();
        res
    }

    fn parse_postfix(&mut self) -> Option<Expr> {
        let mut expr = self.parse_primary()?;
        while let Some(tok) = self.peek()
            && matches!(tok.kind, TokenKind::Bang | TokenKind::Degree)
        {
            let kind = tok.kind.clone();
            self.next();
            expr = match kind {
                TokenKind::Bang => self.node("factorial", vec![expr]),
                TokenKind::Degree => {
                    let pi = self.atom("pi");
                    let num = self.node("*", vec![expr, pi]);
                    let deg = self.atom("180");
                    self.node("/", vec![num, deg])
                }
                _ => unreachable!(),
            };
        }
        Some(expr)
    }

    fn is_degree_script(&self) -> bool {
        match self.peek().map(|t| &t.kind) {
            Some(TokenKind::Command(c)) if c == "circ" => true,
            Some(TokenKind::Degree) => true,
            Some(TokenKind::LBrace) => {
                matches!(
                    self.peek_at(1).map(|t| &t.kind),
                    Some(TokenKind::Command(c)) if c == "circ"
                ) && matches!(self.peek_at(2).map(|t| &t.kind), Some(TokenKind::RBrace))
            }
            _ => false,
        }
    }

    fn consume_degree_script(&mut self) {
        if self.peek().is_some_and(|t| t.kind == TokenKind::LBrace) {
            self.next();
            self.next();
            self.next();
        } else {
            self.next();
        }
    }

    fn is_transpose_script(&self) -> bool {
        match self.peek().map(|t| &t.kind) {
            Some(TokenKind::Ident(s)) if s == "T" => true,
            Some(TokenKind::Command(c)) if c == "top" => true,
            Some(TokenKind::Text { body, .. }) if body.trim() == "T" => true,
            Some(TokenKind::LBrace) => {
                let is_t = match self.peek_at(1).map(|t| &t.kind) {
                    Some(TokenKind::Ident(s)) if s == "T" => true,
                    Some(TokenKind::Command(c)) if c == "top" => true,
                    Some(TokenKind::Text { body, .. }) if body.trim() == "T" => true,
                    _ => false,
                };
                is_t && matches!(self.peek_at(2).map(|t| &t.kind), Some(TokenKind::RBrace))
            }
            _ => false,
        }
    }

    fn consume_transpose_script(&mut self) {
        if self.peek().is_some_and(|t| t.kind == TokenKind::LBrace) {
            self.next();
            self.next();
            self.next();
        } else {
            self.next();
        }
    }

    fn parse_script_expr(&mut self, missing_msg: &str) -> Option<Expr> {
        let Some(tok) = self.peek() else {
            self.diag(
                DiagnosticKind::Incomplete,
                self.span_or_eof(),
                missing_msg,
                None,
            );
            return None;
        };
        match &tok.kind {
            TokenKind::LBrace => self.parse_braced_expr(),
            TokenKind::Minus => {
                self.next();
                let inner = self.parse_script_atom(missing_msg)?;
                Some(self.node("neg", vec![inner]))
            }
            TokenKind::Plus => {
                self.next();
                self.parse_script_atom(missing_msg)
            }
            _ => self.parse_script_atom(missing_msg),
        }
    }

    fn parse_script_atom(&mut self, missing_msg: &str) -> Option<Expr> {
        let Some(tok) = self.peek() else {
            self.diag(
                DiagnosticKind::Incomplete,
                self.span_or_eof(),
                missing_msg,
                None,
            );
            return None;
        };
        match &tok.kind {
            TokenKind::Number(_)
            | TokenKind::Ident(_)
            | TokenKind::HashRef(_)
            | TokenKind::LParen => self.parse_primary(),
            TokenKind::Command(c) if constant_atom(c).is_some() || greek_variable(c).is_some() => {
                self.parse_primary()
            }
            _ => {
                let sp = tok.span.clone();
                self.diag(DiagnosticKind::Incomplete, sp, missing_msg, None);
                self.next();
                None
            }
        }
    }

    fn parse_braced_expr(&mut self) -> Option<Expr> {
        if !self.enter() {
            self.leave();
            return None;
        }
        let res = (|| {
            let open = self.peek()?;
            if open.kind != TokenKind::LBrace {
                return None;
            }
            let open_span = open.span.clone();
            self.next();
            if self.peek().is_some_and(|t| t.kind == TokenKind::RBrace) {
                let sp = open_span.start..self.peek().unwrap().span.end;
                self.next();
                self.diag(DiagnosticKind::Incomplete, sp, "Empty braces '{}'", None);
                return None;
            }
            // Check for {n \choose k}
            if let Some((n, k)) = self.try_parse_choose(open_span.clone()) {
                return Some(self.node("binomial", vec![n, k]));
            }
            let inner = self.parse_equation();
            if self.peek().is_some_and(|t| t.kind == TokenKind::RBrace) {
                self.next();
            } else {
                self.diag(
                    DiagnosticKind::Incomplete,
                    open_span,
                    "Unclosed '{'",
                    Some("Add a matching '}'".into()),
                );
            }
            inner
        })();
        self.leave();
        res
    }

    fn try_parse_choose(&mut self, open_span: Range<usize>) -> Option<(Expr, Expr)> {
        let saved = self.pos;
        let saved_diags = self.diagnostics.len();
        let saved_nodes = *self.nodes;
        // Look ahead for top-level \choose before matching }
        let mut depth = 0usize;
        let mut choose_pos = None;
        let mut end_pos = None;
        let mut idx = self.pos;
        while idx < self.tokens.len() {
            match &self.tokens[idx].kind {
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace => {
                    if depth == 0 {
                        end_pos = Some(idx);
                        break;
                    }
                    depth -= 1;
                }
                TokenKind::Command(c) if depth == 0 && c == "choose" => {
                    choose_pos = Some(idx);
                    break;
                }
                _ => {}
            }
            idx += 1;
        }
        let _ = end_pos;
        let choose_idx = choose_pos?;
        // Parse tokens[saved..choose_idx] using a sub-parser
        let n = self
            .with_sub(&self.tokens[saved..choose_idx], |p| p.parse_additive())
            .flatten();
        self.pos = choose_idx + 1;
        let k = self.parse_additive();
        if self.peek().is_some_and(|t| t.kind == TokenKind::RBrace) {
            self.next();
        } else {
            self.diag(DiagnosticKind::Incomplete, open_span, "Unclosed '{'", None);
        }
        if let (Some(n), Some(k)) = (n, k) {
            return Some((n, k));
        }
        self.pos = saved;
        self.diagnostics.truncate(saved_diags);
        *self.nodes = saved_nodes;
        None
    }

    fn parse_primary(&mut self) -> Option<Expr> {
        if !self.enter() {
            self.leave();
            return None;
        }
        let res = self.parse_primary_inner();
        self.leave();
        res
    }

    fn parse_primary_inner(&mut self) -> Option<Expr> {
        let tok = self.peek()?.clone();
        match &tok.kind {
            TokenKind::Number(n) => {
                self.next();
                Some(self.atom(n.clone()))
            }
            TokenKind::HashRef(r) => {
                self.next();
                let id = r.trim_start_matches('#');
                Some(self.atom(format!("__casette_tape_refs[{id}]")))
            }
            TokenKind::Text { macro_name, body } => {
                let text = body.trim();
                let span = tok.span.clone();
                if matches!(macro_name.as_str(), "operatorname") {
                    self.next();
                    return self.parse_named_function_call(text, span);
                }
                if matches!(
                    macro_name.as_str(),
                    "mathrm" | "mathit" | "mathsf" | "mathbf"
                ) {
                    match text {
                        "e" | "i" => {
                            self.next();
                            return Some(self.atom(text));
                        }
                        "d" => {
                            self.next();
                            self.diag(
                                DiagnosticKind::Ambiguous,
                                span,
                                "Unexpected differential 'd'",
                                Some("Use '\\mathrm{d}x' only as an integral differential or write '\\frac{d}{dx}'".into()),
                            );
                            return Some(self.atom("d"));
                        }
                        _ if math_function(text).is_some() => {
                            self.next();
                            return self.parse_named_function_call(text, span);
                        }
                        _ => {}
                    }
                }
                self.next();
                if text.eq_ignore_ascii_case("ans") {
                    return Some(self.atom("ans"));
                }
                if self.known_vars.contains_key(text) || is_variable(text) {
                    return self.maybe_subscripted_var(text.to_owned(), span);
                }
                self.diag(
                    DiagnosticKind::Unsupported,
                    span,
                    format!("Text block '{text}' cannot be evaluated numerically"),
                    None,
                );
                Some(self.atom("x"))
            }
            TokenKind::Ident(ident) => {
                let ident = ident.clone();
                let span = tok.span.clone();
                self.next();
                if ident == "e" || ident == "i" {
                    if self.peek().is_some_and(|t| t.kind == TokenKind::Underscore) {
                        return self.maybe_subscripted_var(ident, span);
                    }
                    return Some(self.atom(ident));
                }
                if ident.eq_ignore_ascii_case("ans") {
                    return Some(self.atom("ans"));
                }
                if self.known_vars.contains_key(&ident) {
                    return self.maybe_subscripted_var(ident, span);
                }
                if ident.len() == 1 {
                    let var = self.maybe_subscripted_var(ident.clone(), span.clone())?;
                    if self.peek().is_some_and(|t| t.kind == TokenKind::LParen)
                        && matches!(var.0.as_str(), "f" | "g" | "h" | "u" | "v")
                        && !self.known_vars.contains_key(&var.0)
                        && let Some(call_end) = self.looks_like_undefined_call()
                    {
                        self.diag(
                            DiagnosticKind::Ambiguous,
                            span.start..call_end,
                            format!("Undefined function '{}(...)'", var.0),
                            Some(format!(
                                "Undefined function {} — write {} \\cdot (...) if multiplying",
                                var.0, var.0
                            )),
                        );
                    }
                    return Some(var);
                }
                // Known math function written without backslash and followed by '('
                if math_function(&ident).is_some()
                    && self
                        .peek()
                        .is_some_and(|t| matches!(t.kind, TokenKind::LParen | TokenKind::LBracket))
                {
                    return self.parse_named_function_call(&ident, span);
                }
                // Multi-letter bare Latin identifier: ambiguous (e.g. xy, sinx)
                let pair_hint = if ident.len() == 2 {
                    let mut chars = ident.chars();
                    let a = chars.next().unwrap();
                    let b = chars.next().unwrap();
                    format!("Write {a} \\cdot {b} or {a} \\, {b}")
                } else {
                    "Separate multiplied variables with \\cdot or \\, and prefix functions with '\\'"
                        .into()
                };
                self.diag(
                    DiagnosticKind::Ambiguous,
                    span,
                    format!("Ambiguous adjacent letters '{ident}'"),
                    Some(pair_hint),
                );
                Some(self.atom(ident))
            }
            TokenKind::LParen => {
                self.next();
                let inner = self.parse_equation();
                if self.peek().is_some_and(|t| t.kind == TokenKind::RParen) {
                    self.next();
                } else {
                    self.diag(
                        DiagnosticKind::Incomplete,
                        tok.span.clone(),
                        "Unclosed '('",
                        Some("Add a matching ')'".into()),
                    );
                }
                inner
            }
            TokenKind::LBracket => {
                self.next();
                self.parse_bracket_vector()
            }
            TokenKind::LBrace => self.parse_braced_expr(),
            TokenKind::SetLBrace => {
                self.next();
                self.parse_set_literal(tok.span.clone())
            }
            TokenKind::Pipe => {
                self.next();
                self.parse_pipe_abs(tok.span.clone())
            }
            TokenKind::Command(cmd) => {
                let cmd = cmd.clone();
                let span = tok.span.clone();
                self.next();
                self.parse_command(cmd, span)
            }
            _ => {
                self.next();
                self.diag(
                    DiagnosticKind::Incomplete,
                    tok.span.clone(),
                    format!("Unexpected token '{}'", &self.source[tok.span.clone()]),
                    None,
                );
                None
            }
        }
    }

    fn looks_like_undefined_call(&self) -> Option<usize> {
        let open = self.peek()?;
        if open.kind != TokenKind::LParen {
            return None;
        }
        let mut depth = 0usize;
        let mut i = self.pos;
        let mut inner_tokens = 0usize;
        let mut has_comma = false;
        let mut has_binary_op = false;
        while i < self.tokens.len() {
            match &self.tokens[i].kind {
                TokenKind::LParen => depth += 1,
                TokenKind::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        let end = self.tokens[i].span.end;
                        if inner_tokens > 0 && (!has_binary_op || has_comma) {
                            return Some(end);
                        }
                        return None;
                    }
                }
                TokenKind::Comma if depth == 1 => has_comma = true,
                TokenKind::Plus | TokenKind::Minus | TokenKind::Star | TokenKind::Slash
                    if depth == 1 =>
                {
                    has_binary_op = true
                }
                _ => inner_tokens += 1,
            }
            i += 1;
        }
        None
    }

    fn maybe_subscripted_var(&mut self, base: String, base_span: Range<usize>) -> Option<Expr> {
        let _ = base_span;
        if !self.peek().is_some_and(|t| t.kind == TokenKind::Underscore) {
            return Some(self.atom(base));
        }
        let us_span = self.peek().unwrap().span.clone();
        self.next();
        let Some(next_tok) = self.peek().cloned() else {
            self.diag(
                DiagnosticKind::Incomplete,
                us_span,
                "Expected subscript after '_'",
                None,
            );
            return Some(self.atom(base));
        };
        let (digits, end_span) = match &next_tok.kind {
            TokenKind::Number(n) if n.bytes().all(|b| b.is_ascii_digit()) => {
                self.next();
                (n.clone(), next_tok.span.clone())
            }
            TokenKind::LBrace => {
                self.next();
                let mut acc = String::new();
                let mut valid = true;
                while let Some(t) = self.peek() {
                    if t.kind == TokenKind::RBrace {
                        break;
                    }
                    match &t.kind {
                        TokenKind::Number(n) if n.bytes().all(|b| b.is_ascii_digit()) => {
                            acc.push_str(n);
                        }
                        _ => valid = false,
                    }
                    self.next();
                }
                let close_span = if self.peek().is_some_and(|t| t.kind == TokenKind::RBrace) {
                    let s = self.peek().unwrap().span.clone();
                    self.next();
                    s
                } else {
                    self.diag(
                        DiagnosticKind::Incomplete,
                        next_tok.span.clone(),
                        "Unclosed subscript '{'",
                        None,
                    );
                    next_tok.span.clone()
                };
                if !valid || acc.is_empty() {
                    self.diag(
                        DiagnosticKind::Unsupported,
                        us_span.start..close_span.end,
                        "Symbolic variable subscripts are not supported",
                        Some("Use numeric subscripts like x_0, x_1, or \\alpha_1".into()),
                    );
                    return Some(self.atom(base));
                }
                (acc, close_span)
            }
            _ => {
                let sp = us_span.start..next_tok.span.end;
                self.next();
                self.diag(
                    DiagnosticKind::Unsupported,
                    sp,
                    "Symbolic variable subscripts are not supported",
                    Some("Use numeric subscripts like x_0, x_1, or \\alpha_1".into()),
                );
                return Some(self.atom(base));
            }
        };
        let combined = format!("{base}{digits}");
        if !is_variable(&combined) && !self.known_vars.contains_key(&combined) {
            self.diag(
                DiagnosticKind::Unsupported,
                base_span.start..end_span.end,
                format!("Subscripted variable '{combined}' exceeds variable limits"),
                None,
            );
        }
        Some(self.atom(combined))
    }

    fn parse_bracket_vector(&mut self) -> Option<Expr> {
        let open_span = self.tokens[self.pos - 1].span.clone();
        let mut items = Vec::new();
        if !self.peek().is_some_and(|t| t.kind == TokenKind::RBracket) {
            loop {
                items.push(self.parse_equation()?);
                if self.peek().is_some_and(|t| t.kind == TokenKind::Comma) {
                    self.next();
                } else {
                    break;
                }
            }
        }
        if self.peek().is_some_and(|t| t.kind == TokenKind::RBracket) {
            self.next();
        } else {
            self.diag(DiagnosticKind::Incomplete, open_span, "Unclosed '['", None);
        }
        Some(self.node("list", items))
    }

    fn parse_set_literal(&mut self, open_span: Range<usize>) -> Option<Expr> {
        let mut items = Vec::new();
        if !self.peek().is_some_and(|t| t.kind == TokenKind::SetRBrace) {
            loop {
                items.push(self.parse_equation()?);
                if self.peek().is_some_and(|t| t.kind == TokenKind::Comma) {
                    self.next();
                    if self.peek().is_some_and(|t| t.kind == TokenKind::SetRBrace) {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        if self.peek().is_some_and(|t| t.kind == TokenKind::SetRBrace) {
            self.next();
        } else {
            self.diag(
                DiagnosticKind::Incomplete,
                open_span,
                "Unclosed set brace '\\{'",
                Some("Add matching '\\}'".into()),
            );
        }
        Some(self.node("set", items))
    }

    fn parse_pipe_abs(&mut self, open_span: Range<usize>) -> Option<Expr> {
        // Detect ambiguous nested bare bars like |a|b|c| (another bare '|' inside)
        let inner = self.parse_additive();
        if self.peek().is_some_and(|t| t.kind == TokenKind::Pipe) {
            let close_span = self.peek().unwrap().span.clone();
            self.next();
            if self.peek().is_some_and(|t| t.kind == TokenKind::Pipe) {
                self.diag(
                    DiagnosticKind::Ambiguous,
                    open_span.start..close_span.end,
                    "Ambiguous nested '|' absolute value delimiters",
                    Some("Use \\left|...\\right| for nested absolute values".into()),
                );
            }
            return inner.map(|e| self.node("abs", vec![e]));
        }
        self.diag(
            DiagnosticKind::Incomplete,
            open_span,
            "Unclosed '|'",
            Some("Use \\left|...\\right| or closing '|'".into()),
        );
        inner.map(|e| self.node("abs", vec![e]))
    }

    fn parse_command(&mut self, cmd: String, span: Range<usize>) -> Option<Expr> {
        if let Some(c) = constant_atom(&cmd) {
            return Some(self.atom(c));
        }
        if cmd == "emptyset" || cmd == "varnothing" {
            return Some(self.node("set", Vec::new()));
        }
        if let Some(g) = greek_variable(&cmd) {
            return self.maybe_subscripted_var(g.to_owned(), span);
        }
        if cmd == "Gamma" {
            let has_call_arg = self.peek().is_some_and(|t| {
                matches!(t.kind, TokenKind::LParen | TokenKind::LBrace)
                    || matches!(&t.kind, TokenKind::Command(c) if matches!(c.as_str(), "left" | "bigl" | "Bigl" | "biggl" | "Biggl"))
            });
            if has_call_arg {
                return self.parse_named_function_call("Gamma", span);
            }
            self.diag(
                DiagnosticKind::Ambiguous,
                span,
                "Ambiguous '\\Gamma'",
                Some("Use \\Gamma(x) for the Gamma function or \\gamma for a variable".into()),
            );
            return Some(self.atom("gamma"));
        }
        match cmd.as_str() {
            "frac" | "dfrac" | "tfrac" | "cfrac" => self.parse_frac(span),
            "sqrt" => self.parse_sqrt(span),
            "binom" | "dbinom" | "tbinom" => self.parse_binom(span),
            "left" | "bigl" | "Bigl" | "biggl" | "Biggl" => self.parse_sized_delimiter(span),
            "lfloor" => self.parse_bracket_pair("floor", "rfloor", span),
            "lceil" => self.parse_bracket_pair("ceil", "rceil", span),
            "begin" => self.parse_environment(span),
            "sum" => self.parse_big_op("sum", span),
            "prod" => self.parse_big_op("product", span),
            "bigcup" => self.parse_big_op("indexed_union", span),
            "bigcap" => self.parse_big_op("indexed_intersect", span),
            "bigoplus" => self.parse_big_op("indexed_direct_sum", span),
            "bigotimes" => self.parse_big_op("indexed_tensor_product", span),
            "lim" => self.parse_limit(span),
            "int" => self.parse_integral(1, false, span),
            "iint" => self.parse_integral(2, false, span),
            "iiint" => self.parse_integral(3, false, span),
            "oint" => self.parse_integral(1, true, span),
            _ if math_function(&cmd).is_some() => self.parse_named_function_call(&cmd, span),
            _ => {
                self.diag(
                    DiagnosticKind::Unsupported,
                    span,
                    format!("Unsupported LaTeX command '\\{cmd}'"),
                    None,
                );
                None
            }
        }
    }

    fn parse_frac(&mut self, span: Range<usize>) -> Option<Expr> {
        let num_tokens =
            self.read_braced_token_slice(span.clone(), "Expected numerator '{...}' for \\frac")?;
        let den_tokens =
            self.read_braced_token_slice(span.clone(), "Expected denominator '{...}' for \\frac")?;

        // Detect \frac{d}{dx}, \frac{d^n}{dx^n}, \frac{\partial}{\partial x}, \frac{\partial^n}{\partial x^n}
        if let Some((var, order)) = self.try_derivative_operator(num_tokens, den_tokens) {
            let target = self.parse_big_op_body();
            let Some(target) = target else {
                self.diag(
                    DiagnosticKind::Incomplete,
                    span,
                    "Expected expression to differentiate",
                    None,
                );
                return None;
            };
            let var_expr = self.atom(var);
            return Some(if let Some(n) = order {
                self.node("diff", vec![target, var_expr, n])
            } else {
                self.node("diff", vec![target, var_expr])
            });
        }

        // Parse numerator and denominator
        let num = self.with_sub(num_tokens, |p| p.parse_equation())?;
        let den = self.with_sub(den_tokens, |p| p.parse_equation())?;

        Some(self.node("/", vec![num?, den?]))
    }

    fn try_derivative_operator(
        &mut self,
        num: &'a [Token],
        den: &'a [Token],
    ) -> Option<(String, Option<Expr>)> {
        let (num_is_partial, order) = match num {
            [t] if is_diff_symbol(&t.kind, false) => (false, None),
            [t] if is_diff_symbol(&t.kind, true) => (true, None),
            [t, c, exp @ ..]
                if (is_diff_symbol(&t.kind, false) || is_diff_symbol(&t.kind, true))
                    && c.kind == TokenKind::Caret =>
            {
                let partial = is_diff_symbol(&t.kind, true);
                let inner = strip_outer_braces(exp);
                let saved_diags = self.diagnostics.len();
                let ord = self.with_sub(inner, |p| {
                    let ord = p.parse_equation()?;
                    (p.diagnostics.is_empty() && p.at_eof()).then_some(ord)
                })?;
                if ord.is_none() {
                    self.diagnostics.truncate(saved_diags);
                    return None;
                }
                (partial, ord)
            }
            _ => return None,
        };
        // Match den: d x, \mathrm{d} x, dx, \partial x, d x ^ n
        let (den_head, rest) = match den {
            [t, rest @ ..] if is_diff_symbol(&t.kind, num_is_partial) => (None, rest),
            [t, rest @ ..] if !num_is_partial => {
                if let TokenKind::Ident(s) = &t.kind
                    && let Some(var) = s.strip_prefix('d')
                    && var.len() == 1
                    && rest.is_empty()
                {
                    if order.is_some() {
                        return None;
                    }
                    return Some((var.to_owned(), None));
                }
                if let TokenKind::Ident(s) = &t.kind
                    && let Some(var) = s.strip_prefix('d')
                    && var.len() == 1
                {
                    (Some(var.to_owned()), rest)
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        let (var, exp_slice) = if let Some(v) = den_head {
            (v, rest)
        } else {
            let (var_name, consumed) =
                self.with_sub(rest, |p| (p.try_consume_var_name(), p.pos))?;
            (var_name?, &rest[consumed..])
        };
        if order.is_none() && exp_slice.is_empty() {
            return Some((var, None));
        }
        if let (Some(ord), [c, exp @ ..]) = (&order, exp_slice)
            && c.kind == TokenKind::Caret
        {
            let inner = strip_outer_braces(exp);
            let saved_diags = self.diagnostics.len();
            let den_ord = self.with_sub(inner, |p| {
                let d = p.parse_equation()?;
                (p.diagnostics.is_empty() && p.at_eof()).then_some(d)
            })?;
            if let Some(den_ord) = den_ord
                && ord.source() == den_ord.source()
            {
                return Some((var, order));
            }
            self.diagnostics.truncate(saved_diags);
        }
        None
    }

    fn read_braced_token_slice(
        &mut self,
        cmd_span: Range<usize>,
        missing_msg: &str,
    ) -> Option<&'a [Token]> {
        let Some(tok) = self.peek() else {
            self.diag(DiagnosticKind::Incomplete, cmd_span, missing_msg, None);
            return None;
        };
        if tok.kind != TokenKind::LBrace {
            let idx = self.pos;
            self.next();
            return Some(&self.tokens[idx..idx + 1]);
        }
        let open_span = tok.span.clone();
        self.next();
        let start = self.pos;
        let mut depth = 1usize;
        while let Some(t) = self.peek() {
            match t.kind {
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        let end = self.pos;
                        self.next();
                        return Some(&self.tokens[start..end]);
                    }
                }
                _ => {}
            }
            self.next();
        }
        self.diag(DiagnosticKind::Incomplete, open_span, "Unclosed '{'", None);
        None
    }

    fn read_bracket_token_slice(&mut self) -> Option<&'a [Token]> {
        if !self.peek().is_some_and(|t| t.kind == TokenKind::LBracket) {
            return None;
        }
        let open_span = self.peek().unwrap().span.clone();
        self.next();
        let start = self.pos;
        let mut depth = 1usize;
        while let Some(t) = self.peek() {
            match t.kind {
                TokenKind::LBracket => depth += 1,
                TokenKind::RBracket => {
                    depth -= 1;
                    if depth == 0 {
                        let end = self.pos;
                        self.next();
                        return Some(&self.tokens[start..end]);
                    }
                }
                _ => {}
            }
            self.next();
        }
        self.diag(DiagnosticKind::Incomplete, open_span, "Unclosed '['", None);
        None
    }

    fn parse_slice(
        &mut self,
        slice: &'a [Token],
        empty_span: Range<usize>,
        empty_msg: &str,
    ) -> Option<Expr> {
        if slice.is_empty() {
            self.diag(DiagnosticKind::Incomplete, empty_span, empty_msg, None);
            return None;
        }
        self.with_sub(slice, |p| p.parse_equation())?
    }

    fn parse_sqrt(&mut self, span: Range<usize>) -> Option<Expr> {
        let index_slice = self.read_bracket_token_slice();
        let rad_slice =
            self.read_braced_token_slice(span.clone(), "Expected radicand for \\sqrt")?;
        let rad = self.parse_slice(rad_slice, span.clone(), "Empty \\sqrt{}")?;
        if let Some(idx_slice) = index_slice {
            let n = self.parse_slice(idx_slice, span, "Empty root index in \\sqrt[]")?;
            let one = self.atom("1");
            let inv = self.node("/", vec![one, n]);
            Some(self.node("^", vec![rad, inv]))
        } else {
            Some(self.node("sqrt", vec![rad]))
        }
    }

    fn parse_binom(&mut self, span: Range<usize>) -> Option<Expr> {
        let n_slice =
            self.read_braced_token_slice(span.clone(), "Expected upper argument for \\binom")?;
        let k_slice =
            self.read_braced_token_slice(span.clone(), "Expected lower argument for \\binom")?;
        let n = self.parse_slice(n_slice, span.clone(), "Empty upper argument in \\binom")?;
        let k = self.parse_slice(k_slice, span, "Empty lower argument in \\binom")?;
        Some(self.node("binomial", vec![n, k]))
    }

    fn parse_sized_delimiter(&mut self, span: Range<usize>) -> Option<Expr> {
        let Some(delim) = self.peek().cloned() else {
            self.diag(
                DiagnosticKind::Incomplete,
                span,
                "Expected delimiter after \\left",
                None,
            );
            return None;
        };
        self.next();
        enum CloseKind {
            Pipe,
            DoublePipe,
            Floor,
            Ceil,
            SetBrace,
            ParenOrBracket,
        }
        let close_kind = match &delim.kind {
            TokenKind::Pipe => CloseKind::Pipe,
            TokenKind::DoublePipe => CloseKind::DoublePipe,
            TokenKind::Command(c) if c == "lfloor" => CloseKind::Floor,
            TokenKind::Command(c) if c == "lceil" => CloseKind::Ceil,
            TokenKind::SetLBrace => CloseKind::SetBrace,
            TokenKind::LParen | TokenKind::LBracket => CloseKind::ParenOrBracket,
            TokenKind::Other('.') => CloseKind::ParenOrBracket,
            _ => {
                self.diag(
                    DiagnosticKind::Unsupported,
                    delim.span,
                    "Unsupported \\left delimiter",
                    None,
                );
                CloseKind::ParenOrBracket
            }
        };
        if matches!(close_kind, CloseKind::SetBrace) {
            let mut items = Vec::new();
            while let Some(_t) = self.peek() {
                if self.at_right_delimiter() {
                    break;
                }
                items.push(self.parse_equation()?);
                if self.peek().is_some_and(|t| t.kind == TokenKind::Comma) {
                    self.next();
                } else {
                    break;
                }
            }
            self.consume_right_delimiter(span);
            return Some(self.node("set", items));
        }
        let inner = self.parse_equation();
        self.consume_right_delimiter(span);
        match close_kind {
            CloseKind::Pipe | CloseKind::DoublePipe => inner.map(|e| self.node("abs", vec![e])),
            CloseKind::Floor => inner.map(|e| self.node("floor", vec![e])),
            CloseKind::Ceil => inner.map(|e| self.node("ceil", vec![e])),
            CloseKind::ParenOrBracket | CloseKind::SetBrace => inner,
        }
    }

    fn at_right_delimiter(&self) -> bool {
        self.peek().is_some_and(|t| {
            matches!(
                &t.kind,
                TokenKind::Command(c)
                    if matches!(c.as_str(), "right" | "bigr" | "Bigr" | "biggr" | "Biggr")
            )
        })
    }

    fn consume_right_delimiter(&mut self, open_span: Range<usize>) {
        if self.at_right_delimiter() {
            self.next();
            if self.peek().is_some() {
                self.next();
            } else {
                self.diag(
                    DiagnosticKind::Incomplete,
                    open_span,
                    "Missing delimiter after \\right",
                    None,
                );
            }
        } else {
            self.diag(
                DiagnosticKind::Incomplete,
                open_span,
                "Expected matching \\right delimiter",
                None,
            );
        }
    }

    fn parse_bracket_pair(
        &mut self,
        op: &str,
        closing: &str,
        open_span: Range<usize>,
    ) -> Option<Expr> {
        let inner = self.parse_equation();
        if self
            .peek()
            .is_some_and(|t| matches!(&t.kind, TokenKind::Command(c) if c == closing))
        {
            self.next();
        } else {
            self.diag(
                DiagnosticKind::Incomplete,
                open_span,
                format!("Expected matching '\\{closing}'"),
                None,
            );
        }
        inner.map(|e| self.node(op, vec![e]))
    }

    fn parse_named_function_call(&mut self, name: &str, fn_span: Range<usize>) -> Option<Expr> {
        let Some(mf) = math_function(name) else {
            self.diag(
                DiagnosticKind::Unsupported,
                fn_span,
                format!("Unsupported function '{name}'"),
                None,
            );
            return None;
        };

        // Optional _base for \log_b
        let mut log_base = None;
        if name == "log" && self.peek().is_some_and(|t| t.kind == TokenKind::Underscore) {
            self.next();
            log_base = self.parse_script_expr("Expected logarithm base after '\\log_'");
        }

        // Optional ^power (detect \sin^{-1} ambiguity!)
        let mut post_power: Option<Expr> = None;
        let mut inverse_ambig = false;
        if self.peek().is_some_and(|t| t.kind == TokenKind::Caret) {
            self.next();
            if let Some(exp) = self.parse_script_expr("Expected exponent after function '^'") {
                let exp_end = self
                    .tokens
                    .get(self.pos.saturating_sub(1))
                    .map_or(fn_span.end, |t| t.span.end);
                if is_minus_one(&exp) && is_trig_or_log_inverse_ambiguous(name) {
                    inverse_ambig = true;
                    let alt = if matches!(name, "sin" | "cos" | "tan" | "sinh" | "cosh" | "tanh") {
                        format!("Use \\arc{name}(x) or (\\{name}(x))^{{-1}}")
                    } else {
                        format!("Write (\\{name}(x))^{{-1}}")
                    };
                    self.diag(
                        DiagnosticKind::Ambiguous,
                        fn_span.start..exp_end,
                        format!("Ambiguous inverse/reciprocal notation '\\{name}^{{-1}}'"),
                        Some(alt),
                    );
                } else if is_function_power_eligible(name) {
                    post_power = Some(exp);
                } else {
                    self.diag(
                        DiagnosticKind::Unsupported,
                        fn_span.start..exp_end,
                        format!("Exponent on '\\{name}' is ambiguous"),
                        Some("Wrap the function call in parentheses before applying '^'".into()),
                    );
                }
            }
        }

        let mut args = if self.peek().is_some_and(|t| {
            matches!(t.kind, TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace)
                || matches!(&t.kind, TokenKind::Command(c) if matches!(c.as_str(), "left" | "bigl" | "Bigl" | "biggl" | "Biggl"))
        }) {
            self.parse_parenthesized_args()?
        } else {
            let arg = self.parse_bare_function_arg(name, fn_span.start)?;
            vec![arg]
        };

        if let Some(base) = log_base
            && args.len() == 1
        {
            args.push(base);
        }
        let mut call = match mf {
            MathFn::Direct(op) => self.node(op, args),
            MathFn::Reciprocal(op) => {
                let inner = self.node(op, args);
                let one = self.atom("1");
                self.node("/", vec![one, inner])
            }
        };
        if let Some(exp) = post_power {
            call = self.node("^", vec![call, exp]);
        }
        let _ = inverse_ambig;
        Some(call)
    }

    fn parse_parenthesized_args(&mut self) -> Option<Vec<Expr>> {
        let tok = self.peek()?.clone();
        match &tok.kind {
            TokenKind::LParen => {
                self.next();
                let mut args = Vec::new();
                if !self.peek().is_some_and(|t| t.kind == TokenKind::RParen) {
                    loop {
                        args.push(self.parse_equation()?);
                        if self.peek().is_some_and(|t| t.kind == TokenKind::Comma) {
                            self.next();
                        } else {
                            break;
                        }
                    }
                }
                if self.peek().is_some_and(|t| t.kind == TokenKind::RParen) {
                    self.next();
                } else {
                    self.diag(DiagnosticKind::Incomplete, tok.span, "Unclosed '('", None);
                }
                Some(args)
            }
            TokenKind::Command(c)
                if matches!(c.as_str(), "left" | "bigl" | "Bigl" | "biggl" | "Biggl") =>
            {
                self.next();
                let expr = self.parse_sized_delimiter(tok.span)?;
                Some(vec![expr])
            }
            TokenKind::LBrace => Some(vec![self.parse_braced_expr()?]),
            TokenKind::LBracket => {
                self.next();
                let list = self.parse_bracket_vector()?;
                Some(vec![list])
            }
            _ => None,
        }
    }

    fn parse_bare_function_arg(&mut self, fn_name: &str, fn_start: usize) -> Option<Expr> {
        // Parse tight bare argument: optional sign, optional numeric factor + single factor (like 2x or \frac{\pi}{2} or \theta^2)
        let mut neg = false;
        if self.peek().is_some_and(|t| t.kind == TokenKind::Minus) {
            self.next();
            neg = true;
        }
        let mut arg = if self
            .peek()
            .is_some_and(|t| matches!(t.kind, TokenKind::Number(_)))
        {
            let num = self.parse_power()?;
            if self.starts_bare_var_or_const() {
                let rhs = self.parse_power()?;
                self.node("*", vec![num, rhs])
            } else {
                num
            }
        } else {
            self.parse_power()?
        };
        if neg {
            arg = self.node("neg", vec![arg]);
        }

        // Check for ambiguous scope like \sin a/b or \sin x y
        if let Some(next_tok) = self.peek().cloned() {
            if next_tok.kind == TokenKind::Slash {
                self.next();
                let rhs_opt = self.parse_power();
                let end = rhs_opt
                    .as_ref()
                    .and_then(|_| self.tokens.get(self.pos.saturating_sub(1)))
                    .map_or(next_tok.span.end, |t| t.span.end);
                self.diag(
                    DiagnosticKind::Ambiguous,
                    fn_start..end,
                    format!("Ambiguous scope in '\\{fn_name} ... / ...'"),
                    Some(format!(
                        "Add parentheses: \\{fn_name}(...)/... or \\{fn_name}(.../...)"
                    )),
                );
                if let Some(rhs) = rhs_opt {
                    arg = self.node("/", vec![arg, rhs]);
                }
            } else if self.starts_bare_var_or_const() {
                let rhs = self.parse_power()?;
                let end = self
                    .tokens
                    .get(self.pos.saturating_sub(1))
                    .map_or(next_tok.span.end, |t| t.span.end);
                self.diag(
                    DiagnosticKind::Ambiguous,
                    fn_start..end,
                    format!("Ambiguous scope in '\\{fn_name} a b'"),
                    Some(format!(
                        "Add parentheses: \\{fn_name}(a) b or \\{fn_name}(a b)"
                    )),
                );
                arg = self.node("*", vec![arg, rhs]);
            }
        }
        Some(arg)
    }

    fn starts_bare_var_or_const(&self) -> bool {
        let Some(tok) = self.peek() else {
            return false;
        };
        match &tok.kind {
            TokenKind::Ident(_) => true,
            TokenKind::Command(c) => constant_atom(c).is_some() || greek_variable(c).is_some(),
            _ => false,
        }
    }

    fn parse_big_op_body(&mut self) -> Option<Expr> {
        self.parse_multiplicative()
    }

    fn parse_sub_and_sup(&mut self) -> (ScriptSlice<'a>, ScriptSlice<'a>) {
        let mut sub = None;
        let mut sup = None;
        for _ in 0..2 {
            let Some(tok) = self.peek().cloned() else {
                break;
            };
            match tok.kind {
                TokenKind::Underscore if sub.is_none() => {
                    self.next();
                    let start = self.pos;
                    if let Some(slice) = self.read_script_slice(tok.span.clone()) {
                        let span = script_slice_span(slice, &tok.span);
                        sub = Some((slice, span));
                    } else {
                        self.pos = start;
                    }
                }
                TokenKind::Caret if sup.is_none() => {
                    self.next();
                    let start = self.pos;
                    if let Some(slice) = self.read_script_slice(tok.span.clone()) {
                        let span = script_slice_span(slice, &tok.span);
                        sup = Some((slice, span));
                    } else {
                        self.pos = start;
                    }
                }
                _ => break,
            }
        }
        (sub, sup)
    }

    fn read_script_slice(&mut self, op_span: Range<usize>) -> Option<&'a [Token]> {
        let Some(tok) = self.peek() else {
            self.diag(
                DiagnosticKind::Incomplete,
                op_span,
                "Expected subscript or superscript",
                None,
            );
            return None;
        };
        if tok.kind == TokenKind::LBrace {
            self.read_braced_token_slice(op_span, "Expected braced script")
        } else {
            let start = self.pos;
            self.next();
            if matches!(self.tokens[start].kind, TokenKind::Minus | TokenKind::Plus)
                && self.peek().is_some()
            {
                self.next();
            }
            Some(&self.tokens[start..self.pos])
        }
    }

    fn try_consume_var_name(&mut self) -> Option<String> {
        let tok = self.peek()?.clone();
        match &tok.kind {
            TokenKind::Ident(s) if s.len() == 1 || self.known_vars.contains_key(s) => {
                self.next();
                let mut name = s.clone();
                if self.peek().is_some_and(|t| t.kind == TokenKind::Underscore)
                    && let Some(e) = self.maybe_subscripted_var(name.clone(), tok.span)
                {
                    name = e.0;
                }
                Some(name)
            }
            TokenKind::Command(c) if greek_variable(c).is_some() => {
                let g = greek_variable(c).unwrap().to_owned();
                self.next();
                if self.peek().is_some_and(|t| t.kind == TokenKind::Underscore)
                    && let Some(e) = self.maybe_subscripted_var(g.clone(), tok.span)
                {
                    return Some(e.0);
                }
                Some(g)
            }
            _ => None,
        }
    }

    fn parse_big_op(&mut self, op: &str, op_span: Range<usize>) -> Option<Expr> {
        let (sub, sup) = self.parse_sub_and_sup();
        let Some((sub_tokens, sub_span)) = sub else {
            self.diag(
                DiagnosticKind::Incomplete,
                op_span,
                format!("Expected bounds subscript on '{op}'"),
                Some("Example: \\sum_{i=1}^{n} i^2".into()),
            );
            return None;
        };

        // Check <var> \in \{ v1, v2, ... \} when no upper bound is present
        if sup.is_none()
            && let Some(in_idx) = sub_tokens
                .iter()
                .position(|t| matches!(&t.kind, TokenKind::Command(c) if c == "in"))
        {
            let (var_name, at_eof) = self.with_sub(&sub_tokens[..in_idx], |var_p| {
                let v = var_p.try_consume_var_name();
                (v, var_p.at_eof())
            })?;
            if at_eof && let Some(var_name) = var_name {
                let items =
                    self.parse_finite_set_elements(&sub_tokens[in_idx + 1..], sub_span.clone())?;
                let body = self.parse_big_op_body()?;
                let mut budget = MAX_NODES.saturating_sub(*self.nodes);
                let mut mapped = Vec::with_capacity(items.len());
                for val in items {
                    let Some(subbed) = subst_ast(&body, &var_name, &val, &mut budget) else {
                        self.diag(
                            DiagnosticKind::Unsupported,
                            op_span,
                            "Expression exceeds complexity budget",
                            None,
                        );
                        return None;
                    };
                    mapped.push(subbed);
                }
                *self.nodes = MAX_NODES.saturating_sub(budget);
                let fold_op = match op {
                    "sum" => "+",
                    "product" => "*",
                    "indexed_union" => "union",
                    "indexed_intersect" => "intersect",
                    "indexed_direct_sum" => "direct_sum",
                    _ => "tensor_product",
                };
                return fold_nary(fold_op, mapped);
            }
        }

        // Standard: <var> = <lo> and ^<hi>
        let eq_idx = sub_tokens.iter().position(|t| t.kind == TokenKind::Eq);
        let (var_name, lo) = if let Some(idx) = eq_idx {
            let (var_name, at_eof) = self.with_sub(&sub_tokens[..idx], |vp| {
                let v = vp.try_consume_var_name();
                (v, vp.at_eof())
            })?;
            if !at_eof || var_name.is_none() {
                self.diag(
                    DiagnosticKind::Incomplete,
                    sub_span,
                    "Expected a loop variable before '='",
                    None,
                );
                return None;
            }
            let lo = self.parse_slice(
                &sub_tokens[idx + 1..],
                sub_span.clone(),
                "Expected lower bound after '='",
            )?;
            (var_name.unwrap(), lo)
        } else {
            self.diag(
                DiagnosticKind::Incomplete,
                sub_span,
                "Expected 'i=a' or 'i \\in \\{...\\}' in subscript",
                None,
            );
            return None;
        };

        let Some((sup_tokens, sup_span)) = sup else {
            self.diag(
                DiagnosticKind::Incomplete,
                op_span,
                "Expected upper bound '^{...}'",
                None,
            );
            return None;
        };
        let hi = self.parse_slice(sup_tokens, sup_span, "Empty upper bound")?;
        let Some(body) = self.parse_big_op_body() else {
            self.diag(
                DiagnosticKind::Incomplete,
                op_span,
                "Expected expression body after bounds",
                None,
            );
            return None;
        };
        let var_expr = self.atom(var_name);
        Some(self.node(op, vec![body, var_expr, lo, hi]))
    }

    fn parse_finite_set_elements(
        &mut self,
        tokens: &'a [Token],
        span: Range<usize>,
    ) -> Option<Vec<Expr>> {
        let expr = self.with_sub(tokens, |p| p.parse_equation())?;
        let Some(expr) = expr else {
            self.diag(
                DiagnosticKind::Incomplete,
                span,
                "Expected set literal after '\\in'",
                None,
            );
            return None;
        };
        if !matches!(expr.0.as_str(), "set" | "list") || expr.1.is_empty() {
            self.diag(
                DiagnosticKind::Unsupported,
                span,
                "Indexed membership requires a finite non-empty set \\{...\\}",
                None,
            );
            return None;
        }
        Some(expr.1)
    }

    fn parse_limit(&mut self, op_span: Range<usize>) -> Option<Expr> {
        let (sub, sup) = self.parse_sub_and_sup();
        if let Some((_, sup_span)) = sup {
            self.diag(
                DiagnosticKind::Unsupported,
                sup_span,
                "Unexpected superscript on '\\lim'",
                None,
            );
        }
        let Some((sub_tokens, sub_span)) = sub else {
            self.diag(
                DiagnosticKind::Incomplete,
                op_span,
                "Expected '\\lim_{x \\to a}'",
                None,
            );
            return None;
        };
        let Some(arrow_idx) = sub_tokens.iter().position(|t| {
            matches!(&t.kind, TokenKind::Command(c) if matches!(c.as_str(), "to" | "rightarrow" | "longrightarrow"))
        }) else {
            self.diag(
                DiagnosticKind::Incomplete,
                sub_span,
                "Expected '\\to' inside limit subscript",
                Some("Example: \\lim_{x \\to 0} \\frac{\\sin x}{x}".into()),
            );
            return None;
        };
        let (var_name, at_eof) = self.with_sub(&sub_tokens[..arrow_idx], |vp| {
            let v = vp.try_consume_var_name();
            (v, vp.at_eof())
        })?;
        let Some(var_name) = var_name.filter(|_| at_eof) else {
            self.diag(
                DiagnosticKind::Incomplete,
                sub_span,
                "Expected limit variable before '\\to'",
                None,
            );
            return None;
        };

        let mut target_tokens = &sub_tokens[arrow_idx + 1..];
        let mut dir: Option<&'static str> = None;
        if target_tokens.len() >= 2
            && target_tokens[target_tokens.len() - 2].kind == TokenKind::Caret
        {
            match &target_tokens[target_tokens.len() - 1].kind {
                TokenKind::Plus => {
                    dir = Some("+");
                    target_tokens = &target_tokens[..target_tokens.len() - 2];
                }
                TokenKind::Minus => {
                    dir = Some("-");
                    target_tokens = &target_tokens[..target_tokens.len() - 2];
                }
                _ => {}
            }
        } else if target_tokens.len() >= 4
            && target_tokens[target_tokens.len() - 4].kind == TokenKind::Caret
            && target_tokens[target_tokens.len() - 3].kind == TokenKind::LBrace
            && target_tokens[target_tokens.len() - 1].kind == TokenKind::RBrace
        {
            match &target_tokens[target_tokens.len() - 2].kind {
                TokenKind::Plus => {
                    dir = Some("+");
                    target_tokens = &target_tokens[..target_tokens.len() - 4];
                }
                TokenKind::Minus => {
                    dir = Some("-");
                    target_tokens = &target_tokens[..target_tokens.len() - 4];
                }
                _ => {}
            }
        }
        let point = self.parse_slice(
            target_tokens,
            sub_span,
            "Expected limit target after '\\to'",
        )?;
        let Some(body) = self.parse_big_op_body() else {
            self.diag(
                DiagnosticKind::Incomplete,
                op_span,
                "Expected expression for '\\lim'",
                None,
            );
            return None;
        };
        let var_expr = self.atom(var_name);
        let eq = self.node("==", vec![var_expr, point]);
        let mut args = vec![body, eq];
        if let Some(d) = dir {
            args.push(self.atom(d));
        }
        Some(self.node("limit", args))
    }

    fn parse_integral(
        &mut self,
        dims: usize,
        is_contour: bool,
        op_span: Range<usize>,
    ) -> Option<Expr> {
        let (sub, sup) = self.parse_sub_and_sup();

        enum Bounds {
            None,
            Interval(Expr, Expr),
            Box(Vec<(Expr, Expr)>),
            Circle {
                var: String,
                center: Expr,
                radius: Expr,
            },
        }

        let bounds = if is_contour {
            match (sub, sup) {
                (Some((sub_t, sub_sp)), None) => {
                    if let Some((var, center, radius)) = self.try_parse_circle_contour(sub_t) {
                        Bounds::Circle {
                            var,
                            center,
                            radius,
                        }
                    } else {
                        self.diag(
                            DiagnosticKind::Ambiguous,
                            sub_sp,
                            "Under-specified contour for '\\oint'",
                            Some("Specify a circle like \\oint_{|z|=1} ... dz or explicit bounds \\oint_0^{2\\pi} ... dt".into()),
                        );
                        Bounds::None
                    }
                }
                (Some((lo_t, lo_sp)), Some((hi_t, hi_sp))) => {
                    let lo = self.parse_slice(lo_t, lo_sp, "Empty lower bound")?;
                    let hi = self.parse_slice(hi_t, hi_sp, "Empty upper bound")?;
                    Bounds::Interval(lo, hi)
                }
                _ => {
                    self.diag(
                        DiagnosticKind::Ambiguous,
                        op_span.clone(),
                        "Under-specified contour for '\\oint'",
                        Some("Specify a circle like \\oint_{|z|=1} ... dz or explicit bounds \\oint_0^{2\\pi} ... dt".into()),
                    );
                    Bounds::None
                }
            }
        } else if dims == 1 {
            match (sub, sup) {
                (None, None) => Bounds::None,
                (Some((lo_t, lo_sp)), Some((hi_t, hi_sp))) => {
                    let lo = self.parse_slice(lo_t, lo_sp, "Empty lower bound")?;
                    let hi = self.parse_slice(hi_t, hi_sp, "Empty upper bound")?;
                    Bounds::Interval(lo, hi)
                }
                _ => {
                    self.diag(
                        DiagnosticKind::Incomplete,
                        op_span.clone(),
                        "Integral has only one bound",
                        Some("Provide both lower and upper bounds, e.g. \\int_0^1".into()),
                    );
                    Bounds::None
                }
            }
        } else {
            // dims == 2 (\iint) or 3 (\iiint)
            match (sub, sup) {
                (None, None) => Bounds::None,
                (Some((sub_t, sub_sp)), None) => {
                    if let Some(intervals) = self.try_parse_product_box(sub_t, dims) {
                        Bounds::Box(intervals)
                    } else {
                        self.diag(
                            DiagnosticKind::Ambiguous,
                            sub_sp,
                            format!("Under-specified region for '\\{}'", if dims == 2 { "iint" } else { "iiint" }),
                            Some("Specify box bounds like \\iint_{[a,b]\\times[c,d]} ... dx\\,dy or iterated \\int_a^b \\int_c^d ... dy\\,dx".into()),
                        );
                        Bounds::None
                    }
                }
                _ => {
                    self.diag(
                        DiagnosticKind::Ambiguous,
                        op_span.clone(),
                        "Use box bounds _{[a,b]\\times[c,d]} or iterated \\int_a^b \\int_c^d",
                        None,
                    );
                    Bounds::None
                }
            }
        };

        let (integrand, vars) = self.parse_integral_body(dims, op_span.clone())?;
        if let Bounds::Circle {
            var,
            center,
            radius,
        } = bounds
        {
            if let Some(dv) = vars.first()
                && dv != &var
            {
                self.diag(
                    DiagnosticKind::Ambiguous,
                    op_span.clone(),
                    format!("Contour variable '{var}' does not match differential 'd{dv}'"),
                    Some(format!("Use \\oint_{{|{dv}|=r}} ... d{dv} or match d{var}")),
                );
            }
            let param = pick_fresh_param(&integrand, &center, &radius);
            let t = self.atom(param.clone());
            let i_atom = self.atom("i");
            let it = self.node("*", vec![i_atom.clone(), t.clone()]);
            let exp_it = self.node("exp", vec![it]);
            let r_exp = self.node("*", vec![radius, exp_it]);
            let z_t = self.node("+", vec![center, r_exp.clone()]);
            let dz_dt = self.node("*", vec![i_atom, r_exp]);
            let mut budget = MAX_NODES.saturating_sub(*self.nodes);
            let Some(sub_body) = subst_ast(&integrand, &var, &z_t, &mut budget) else {
                self.diag(
                    DiagnosticKind::Unsupported,
                    op_span,
                    "Expression exceeds complexity budget",
                    None,
                );
                return None;
            };
            *self.nodes = MAX_NODES.saturating_sub(budget);
            let full_integrand = self.node("*", vec![sub_body, dz_dt]);
            let zero = self.atom("0");
            let two = self.atom("2");
            let pi = self.atom("pi");
            let two_pi = self.node("*", vec![two, pi]);
            return Some(self.node("integrate", vec![full_integrand, t, zero, two_pi]));
        }

        let mut acc = integrand;
        match bounds {
            Bounds::None => {
                for v in vars {
                    let v_expr = self.atom(v);
                    acc = self.node("integrate", vec![acc, v_expr]);
                }
            }
            Bounds::Interval(lo, hi) => {
                let v = vars.into_iter().next().unwrap_or_else(|| "x".into());
                let v_expr = self.atom(v);
                acc = self.node("integrate", vec![acc, v_expr, lo, hi]);
            }
            Bounds::Box(intervals) => {
                for (v, (lo, hi)) in vars.into_iter().zip(intervals) {
                    let v_expr = self.atom(v);
                    acc = self.node("integrate", vec![acc, v_expr, lo, hi]);
                }
            }
            Bounds::Circle { .. } => unreachable!(),
        }
        Some(acc)
    }

    fn try_parse_circle_contour(&mut self, tokens: &'a [Token]) -> Option<(String, Expr, Expr)> {
        // Expect: | ... | = r  or  \left| ... \right| = r
        let eq_pos = tokens.iter().position(|t| t.kind == TokenKind::Eq)?;
        let lhs = &tokens[..eq_pos];
        let rhs = &tokens[eq_pos + 1..];
        let inner = strip_abs_delimiters(lhs)?;
        let saved_diags = self.diagnostics.len();
        let lhs_expr = self.with_sub(inner, |p| {
            let e = p.parse_equation()?;
            (p.diagnostics.is_empty() && p.at_eof()).then_some(e)
        })?;
        let Some(lhs_expr) = lhs_expr else {
            self.diagnostics.truncate(saved_diags);
            return None;
        };
        let (var, center) = extract_circle_center(&lhs_expr)?;
        let saved_diags = self.diagnostics.len();
        let radius = self.with_sub(rhs, |p| {
            let r = p.parse_equation()?;
            (p.diagnostics.is_empty() && p.at_eof()).then_some(r)
        })?;
        let Some(radius) = radius else {
            self.diagnostics.truncate(saved_diags);
            return None;
        };
        Some((var, center, radius))
    }

    fn try_parse_product_box(
        &mut self,
        tokens: &'a [Token],
        dims: usize,
    ) -> Option<Vec<(Expr, Expr)>> {
        // Split top-level tokens by \times
        let mut parts: Vec<&[Token]> = Vec::new();
        let mut depth = 0usize;
        let mut start = 0usize;
        for (i, tok) in tokens.iter().enumerate() {
            match &tok.kind {
                TokenKind::LBracket | TokenKind::LParen | TokenKind::LBrace => depth += 1,
                TokenKind::RBracket | TokenKind::RParen | TokenKind::RBrace => {
                    depth = depth.saturating_sub(1);
                }
                TokenKind::Command(c) if depth == 0 && c == "times" => {
                    parts.push(&tokens[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
        parts.push(&tokens[start..]);
        if parts.len() != dims {
            return None;
        }
        let mut intervals = Vec::with_capacity(dims);
        for part in parts {
            let saved_diags = self.diagnostics.len();
            let expr = self.with_sub(part, |p| {
                let e = p.parse_equation()?;
                (p.diagnostics.is_empty() && p.at_eof()).then_some(e)
            })?;
            let Some(expr) = expr else {
                self.diagnostics.truncate(saved_diags);
                return None;
            };
            if expr.0 != "list" || expr.1.len() != 2 {
                return None;
            }
            let mut args = expr.1.into_iter();
            intervals.push((args.next().unwrap(), args.next().unwrap()));
        }
        Some(intervals)
    }

    fn parse_integral_body(
        &mut self,
        dims: usize,
        op_span: Range<usize>,
    ) -> Option<(Expr, Vec<String>)> {
        let mut terms: Vec<(&'static str, Expr)> = Vec::new();
        let mut vars: Vec<String> = Vec::new();

        loop {
            let sign = if terms.is_empty() {
                "+"
            } else if let Some(tok) = self.peek() {
                match tok.kind {
                    TokenKind::Plus => {
                        self.next();
                        "+"
                    }
                    TokenKind::Minus => {
                        self.next();
                        "-"
                    }
                    _ => break,
                }
            } else {
                break;
            };

            let (term_expr, term_vars) = self.parse_integral_term(dims - vars.len())?;
            terms.push((sign, term_expr));
            vars.extend(term_vars);
            if vars.len() >= dims {
                break;
            }
        }

        let mut acc = terms.first()?.1.clone();
        for (sign, term) in terms.into_iter().skip(1) {
            acc = self.node(sign, vec![acc, term]);
        }
        while vars.len() < dims && self.peek().is_some() {
            if let Some(v) = self.try_consume_differential() {
                vars.push(v);
            } else {
                break;
            }
        }
        if vars.len() < dims {
            self.diag(
                DiagnosticKind::Ambiguous,
                op_span.clone(),
                "Integral is missing a differential",
                Some(if dims == 1 {
                    "Add a differential such as \\,dx".into()
                } else {
                    format!("Add {dims} differentials such as \\,dx\\,dy")
                }),
            );
            return None;
        }
        Some((acc, vars))
    }

    fn parse_integral_term(&mut self, needed_diffs: usize) -> Option<(Expr, Vec<String>)> {
        let mut factors: Vec<Expr> = Vec::new();
        let mut diffs: Vec<String> = Vec::new();
        let mut pending_op: Option<&'static str> = None;

        loop {
            if diffs.len() < needed_diffs {
                if let Some(v) = self.try_consume_differential() {
                    diffs.push(v);
                    while diffs.len() < needed_diffs {
                        if let Some(v2) = self.try_consume_differential() {
                            diffs.push(v2);
                        } else {
                            break;
                        }
                    }
                    break;
                }
                if pending_op.is_none()
                    && let Some(frac_tok) = self.peek().cloned()
                    && matches!(&frac_tok.kind, TokenKind::Command(c) if matches!(c.as_str(), "frac" | "dfrac" | "tfrac"))
                    && let Some((frac_expr, frac_var)) =
                        self.try_parse_differential_frac(frac_tok.span)
                {
                    factors.push(frac_expr);
                    diffs.push(frac_var);
                    while diffs.len() < needed_diffs {
                        if let Some(v2) = self.try_consume_differential() {
                            diffs.push(v2);
                        } else {
                            break;
                        }
                    }
                    break;
                }
            }

            let factor = self.parse_unary()?;
            if let Some(op) = pending_op.take() {
                let prev = factors.pop().unwrap();
                factors.push(self.node(op, vec![prev, factor]));
            } else {
                factors.push(factor);
            }

            // Consume trailing differentials immediately after a factor (like x^2 dx)
            if diffs.len() < needed_diffs
                && let Some(v) = self.try_consume_differential()
            {
                diffs.push(v);
                while diffs.len() < needed_diffs {
                    if let Some(v2) = self.try_consume_differential() {
                        diffs.push(v2);
                    } else {
                        break;
                    }
                }
                break;
            }

            match self.peek().map(|t| &t.kind) {
                Some(TokenKind::Star) => {
                    self.next();
                    pending_op = Some("*");
                }
                Some(TokenKind::Slash) => {
                    self.next();
                    pending_op = Some("/");
                }
                Some(TokenKind::Command(c)) if matches!(c.as_str(), "cdot" | "times" | "ast") => {
                    self.next();
                    pending_op = Some("*");
                }
                Some(TokenKind::Command(c)) if c == "div" => {
                    self.next();
                    pending_op = Some("/");
                }
                _ if self.starts_implicit_factor() => {
                    pending_op = Some("*");
                }
                _ => break,
            }
        }

        let expr = if factors.is_empty() {
            self.atom("1")
        } else {
            let mut it = factors.into_iter();
            let first = it.next().unwrap();
            it.fold(first, |a, b| self.node("*", vec![a, b]))
        };
        Some((expr, diffs))
    }

    fn try_consume_differential(&mut self) -> Option<String> {
        let saved = self.pos;
        let tok = self.peek()?.clone();
        match &tok.kind {
            TokenKind::Ident(s) => {
                if let Some(rest) = s.strip_prefix('d') {
                    if rest.is_empty() {
                        self.next();
                        if let Some(v) = self.try_consume_var_name() {
                            return Some(v);
                        }
                        self.pos = saved;
                        return None;
                    }
                    if rest.len() == 1 {
                        self.next();
                        let mut name = rest.to_owned();
                        if self.peek().is_some_and(|t| t.kind == TokenKind::Underscore)
                            && let Some(e) = self.maybe_subscripted_var(name.clone(), tok.span)
                        {
                            name = e.0;
                        }
                        return Some(name);
                    }
                }
                None
            }
            TokenKind::Text { macro_name, body }
                if matches!(macro_name.as_str(), "mathrm" | "operatorname")
                    && body.trim() == "d" =>
            {
                self.next();
                if let Some(v) = self.try_consume_var_name() {
                    return Some(v);
                }
                self.pos = saved;
                None
            }
            _ => None,
        }
    }

    fn try_parse_differential_frac(&mut self, span: Range<usize>) -> Option<(Expr, String)> {
        let saved = self.pos;
        let saved_diags = self.diagnostics.len();
        let saved_nodes = *self.nodes;
        self.next(); // consume \frac
        let Some(num_tokens) = self.read_braced_token_slice(span.clone(), "") else {
            self.pos = saved;
            self.diagnostics.truncate(saved_diags);
            *self.nodes = saved_nodes;
            return None;
        };
        let Some(den_tokens) = self.read_braced_token_slice(span, "") else {
            self.pos = saved;
            self.diagnostics.truncate(saved_diags);
            *self.nodes = saved_nodes;
            return None;
        };

        let num_res = self.with_sub(num_tokens, |p| {
            let pair = p.parse_integral_term(1)?;
            p.at_eof().then_some(pair)
        });
        let Some(Some((num_expr, vars))) = num_res else {
            self.pos = saved;
            self.diagnostics.truncate(saved_diags);
            *self.nodes = saved_nodes;
            return None;
        };
        if vars.len() != 1 {
            self.pos = saved;
            self.diagnostics.truncate(saved_diags);
            *self.nodes = saved_nodes;
            return None;
        }
        let den_res = self.with_sub(den_tokens, |p| p.parse_equation());
        let Some(Some(den_expr)) = den_res else {
            self.pos = saved;
            self.diagnostics.truncate(saved_diags);
            *self.nodes = saved_nodes;
            return None;
        };
        let frac = self.node("/", vec![num_expr, den_expr]);
        Some((frac, vars.into_iter().next().unwrap()))
    }

    fn parse_environment(&mut self, begin_span: Range<usize>) -> Option<Expr> {
        let name_slice = self.read_braced_token_slice(
            begin_span.clone(),
            "Expected environment name after \\begin",
        )?;
        let env_name = match name_slice {
            [tok] => match &tok.kind {
                TokenKind::Ident(s) => s.clone(),
                _ => {
                    self.diag(
                        DiagnosticKind::Unsupported,
                        tok.span.clone(),
                        "Invalid environment name",
                        None,
                    );
                    return None;
                }
            },
            _ => {
                self.diag(
                    DiagnosticKind::Unsupported,
                    begin_span,
                    "Invalid environment name",
                    None,
                );
                return None;
            }
        };

        // Collect tokens until matching \end{env_name}
        let body_start = self.pos;
        let mut depth = 1usize;
        let mut body_end = None;
        while self.pos < self.tokens.len() {
            if matches!(&self.tokens[self.pos].kind, TokenKind::Command(c) if c == "begin") {
                depth += 1;
            } else if matches!(&self.tokens[self.pos].kind, TokenKind::Command(c) if c == "end") {
                depth -= 1;
                if depth == 0 {
                    body_end = Some(self.pos);
                    self.next(); // consume \end
                    if let Some(end_name_slice) = self.read_braced_token_slice(
                        begin_span.clone(),
                        "Expected environment name after \\end",
                    ) {
                        let end_name = match end_name_slice {
                            [t] => match &t.kind {
                                TokenKind::Ident(s) => s.as_str(),
                                _ => "",
                            },
                            _ => "",
                        };
                        if end_name != env_name {
                            self.diag(
                                DiagnosticKind::Incomplete,
                                begin_span.clone(),
                                format!(
                                    "Mismatched '\\end{{{end_name}}}' for '\\begin{{{env_name}}}'"
                                ),
                                None,
                            );
                        }
                    }
                    break;
                }
            }
            self.next();
        }
        let Some(body_end) = body_end else {
            self.diag(
                DiagnosticKind::Incomplete,
                begin_span,
                format!("Unclosed '\\begin{{{env_name}}}'"),
                Some(format!("Add '\\end{{{env_name}}}'")),
            );
            return None;
        };
        let body = &self.tokens[body_start..body_end];
        match env_name.as_str() {
            "cases" | "dcases" | "rcases" => self.parse_cases(body, begin_span),
            "pmatrix" | "bmatrix" | "Bmatrix" | "matrix" | "smallmatrix" => {
                self.parse_matrix(body, begin_span)
            }
            "vmatrix" => {
                let mat = self.parse_matrix(body, begin_span)?;
                Some(self.node("det", vec![mat]))
            }
            _ => {
                self.diag(
                    DiagnosticKind::Unsupported,
                    begin_span,
                    format!("Unsupported environment '{env_name}'"),
                    Some("Supported environments: cases, pmatrix, bmatrix, vmatrix".into()),
                );
                None
            }
        }
    }

    fn parse_cases(&mut self, body: &'a [Token], span: Range<usize>) -> Option<Expr> {
        let rows = split_env_rows(body);
        if rows.is_empty() {
            self.diag(
                DiagnosticKind::Incomplete,
                span,
                "Empty cases environment",
                None,
            );
            return None;
        }
        let mut branches = Vec::new();
        for row in rows {
            let cols = split_env_cols(row);
            if cols.len() != 2 {
                let sp = row
                    .first()
                    .zip(row.last())
                    .map_or_else(|| span.clone(), |(a, b)| a.span.start..b.span.end);
                self.diag(
                    DiagnosticKind::Incomplete,
                    sp,
                    "Each piecewise row requires 'value & condition'",
                    Some("Example: x^2 & x \\ge 0 \\\\ -x & \\text{otherwise}".into()),
                );
                return None;
            }
            let val = self.parse_slice(cols[0], span.clone(), "Expected value in piecewise row")?;
            let cond = self.parse_condition_slice(cols[1], span.clone())?;
            branches.push(self.node("branch", vec![val, cond]));
        }
        Some(self.node("piecewise", branches))
    }

    fn parse_condition_slice(
        &mut self,
        tokens: &'a [Token],
        fallback: Range<usize>,
    ) -> Option<Expr> {
        let mut tokens = tokens;
        while let Some(first) = tokens.first() {
            match &first.kind {
                TokenKind::Comma => tokens = &tokens[1..],
                TokenKind::Text { macro_name, body } if macro_name == "text" => {
                    let b = body.trim().to_ascii_lowercase();
                    if matches!(b.as_str(), "if" | "for" | "when" | "where") {
                        tokens = &tokens[1..];
                    } else {
                        break;
                    }
                }
                _ => break,
            }
        }
        if tokens.is_empty() {
            self.diag(
                DiagnosticKind::Incomplete,
                fallback,
                "Missing condition in piecewise row",
                None,
            );
            return None;
        }
        if tokens.len() == 1 {
            let is_otherwise = match &tokens[0].kind {
                TokenKind::Text { body, .. } => {
                    matches!(
                        body.trim().to_ascii_lowercase().as_str(),
                        "otherwise" | "else" | "default"
                    )
                }
                TokenKind::Ident(s) => {
                    matches!(
                        s.to_ascii_lowercase().as_str(),
                        "otherwise" | "else" | "default"
                    )
                }
                _ => false,
            };
            if is_otherwise {
                return Some(self.atom("otherwise"));
            }
        }
        let (cond, at_eof, next_pos) =
            self.with_sub(tokens, |p| (p.parse_bool_or(), p.at_eof(), p.pos))?;
        if !at_eof {
            let sp = tokens[next_pos].span.clone();
            self.diag(
                DiagnosticKind::Incomplete,
                sp,
                "Unexpected tokens in piecewise condition",
                None,
            );
        }
        cond
    }

    fn parse_bool_or(&mut self) -> Option<Expr> {
        let mut acc = self.parse_bool_and()?;
        while self.peek().is_some_and(|t| {
            matches!(&t.kind, TokenKind::Command(c) if c == "lor" || c == "vee")
                || matches!(&t.kind, TokenKind::Text { body, .. } if body.trim().eq_ignore_ascii_case("or"))
        }) {
            self.next();
            let rhs = self.parse_bool_and()?;
            acc = self.node("or", vec![acc, rhs]);
        }
        Some(acc)
    }

    fn parse_bool_and(&mut self) -> Option<Expr> {
        let mut acc = self.parse_bool_not()?;
        while self.peek().is_some_and(|t| {
            matches!(&t.kind, TokenKind::Command(c) if c == "land" || c == "wedge")
                || matches!(&t.kind, TokenKind::Text { body, .. } if body.trim().eq_ignore_ascii_case("and"))
                || t.kind == TokenKind::Comma
        }) {
            self.next();
            let rhs = self.parse_bool_not()?;
            acc = self.node("and", vec![acc, rhs]);
        }
        Some(acc)
    }

    fn parse_bool_not(&mut self) -> Option<Expr> {
        if !self.enter() {
            self.leave();
            return None;
        }
        let res = (|| {
            if self.peek().is_some_and(
                |t| matches!(&t.kind, TokenKind::Command(c) if c == "neg" || c == "lnot"),
            ) {
                self.next();
                let inner = self.parse_bool_not()?;
                return Some(self.node("not", vec![inner]));
            }
            self.parse_chained_comparison()
        })();
        self.leave();
        res
    }

    fn parse_chained_comparison(&mut self) -> Option<Expr> {
        let first = self.parse_additive()?;
        let Some(mut op) = self.peek_rel_op() else {
            return Some(first);
        };
        let mut prev = first;
        let mut parts = Vec::new();
        loop {
            self.next();
            let rhs = self.parse_additive()?;
            parts.push(self.node(op, vec![prev, rhs.clone()]));
            prev = rhs;
            if let Some(next_op) = self.peek_rel_op() {
                op = next_op;
            } else {
                break;
            }
        }
        fold_nary("and", parts)
    }

    fn peek_rel_op(&self) -> Option<&'static str> {
        match &self.peek()?.kind {
            TokenKind::Lt => Some("<"),
            TokenKind::Gt => Some(">"),
            TokenKind::Eq => Some("=="),
            TokenKind::Command(c) => match c.as_str() {
                "le" | "leq" | "leqslant" => Some("<="),
                "ge" | "geq" | "geqslant" => Some(">="),
                "ne" | "neq" => Some("!="),
                _ => None,
            },
            _ => None,
        }
    }

    fn parse_matrix(&mut self, body: &'a [Token], span: Range<usize>) -> Option<Expr> {
        let rows = split_env_rows(body);
        if rows.is_empty() {
            self.diag(DiagnosticKind::Incomplete, span, "Empty matrix", None);
            return None;
        }
        let mut row_exprs = Vec::new();
        let mut expected_cols = None;
        for row in rows {
            let cols = split_env_cols(row);
            if let Some(w) = expected_cols
                && cols.len() != w
            {
                self.diag(
                    DiagnosticKind::Incomplete,
                    span.clone(),
                    "Matrix rows must all have the same number of columns",
                    None,
                );
                return None;
            }
            expected_cols = Some(cols.len());
            let mut entries = Vec::with_capacity(cols.len());
            for col in cols {
                entries.push(self.parse_slice(col, span.clone(), "Empty matrix cell")?);
            }
            row_exprs.push(self.node("list", entries));
        }
        let list = self.node("list", row_exprs);
        Some(self.node("matrix", vec![list]))
    }
}

fn split_env_rows(tokens: &[Token]) -> Vec<&[Token]> {
    let mut rows = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (i, tok) in tokens.iter().enumerate() {
        match &tok.kind {
            TokenKind::Command(c) if c == "begin" => depth += 1,
            TokenKind::Command(c) if c == "end" => depth = depth.saturating_sub(1),
            TokenKind::RowSep if depth == 0 => {
                rows.push(&tokens[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < tokens.len() {
        rows.push(&tokens[start..]);
    }
    rows
}

fn split_env_cols(tokens: &[Token]) -> Vec<&[Token]> {
    let mut cols = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (i, tok) in tokens.iter().enumerate() {
        match &tok.kind {
            TokenKind::Command(c) if c == "begin" => depth += 1,
            TokenKind::Command(c) if c == "end" => depth = depth.saturating_sub(1),
            TokenKind::Amp if depth == 0 => {
                cols.push(&tokens[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    cols.push(&tokens[start..]);
    cols
}

fn is_diff_symbol(kind: &TokenKind, partial: bool) -> bool {
    if partial {
        matches!(kind, TokenKind::Command(c) if c == "partial")
    } else {
        matches!(kind, TokenKind::Ident(s) if s == "d")
            || matches!(kind, TokenKind::Text { macro_name, body } if matches!(macro_name.as_str(), "mathrm" | "operatorname") && body.trim() == "d")
    }
}

fn strip_outer_braces(tokens: &[Token]) -> &[Token] {
    if tokens.len() >= 2
        && tokens.first().unwrap().kind == TokenKind::LBrace
        && tokens.last().unwrap().kind == TokenKind::RBrace
    {
        &tokens[1..tokens.len() - 1]
    } else {
        tokens
    }
}

fn strip_abs_delimiters(tokens: &[Token]) -> Option<&[Token]> {
    if tokens.len() >= 2
        && tokens.first().unwrap().kind == TokenKind::Pipe
        && tokens.last().unwrap().kind == TokenKind::Pipe
    {
        return Some(&tokens[1..tokens.len() - 1]);
    }
    if tokens.len() >= 4
        && matches!(&tokens[0].kind, TokenKind::Command(c) if c == "left")
        && tokens[1].kind == TokenKind::Pipe
        && matches!(&tokens[tokens.len() - 2].kind, TokenKind::Command(c) if c == "right")
        && tokens[tokens.len() - 1].kind == TokenKind::Pipe
    {
        return Some(&tokens[2..tokens.len() - 2]);
    }
    None
}

fn extract_circle_center(expr: &Expr) -> Option<(String, Expr)> {
    match (expr.0.as_str(), expr.1.as_slice()) {
        (v, []) if is_variable(v) => Some((v.to_owned(), Expr("0".into(), vec![]))),
        ("-", [a, b]) if a.1.is_empty() && is_variable(&a.0) => Some((a.0.clone(), b.clone())),
        ("+", [a, b]) if a.1.is_empty() && is_variable(&a.0) => {
            Some((a.0.clone(), Expr("neg".into(), vec![b.clone()])))
        }
        _ => None,
    }
}

fn pick_fresh_param(a: &Expr, b: &Expr, c: &Expr) -> String {
    let mut used = HashSet::new();
    collect_vars_in_expr(a, &mut used);
    collect_vars_in_expr(b, &mut used);
    collect_vars_in_expr(c, &mut used);
    for candidate in ["t", "u", "s", "w", "theta"] {
        if !used.contains(candidate) {
            return candidate.into();
        }
    }
    "t0".into()
}

fn collect_vars_in_expr(expr: &Expr, out: &mut HashSet<String>) {
    if expr.1.is_empty() {
        out.insert(expr.0.clone());
        return;
    }
    for child in &expr.1 {
        collect_vars_in_expr(child, out);
    }
}

fn script_slice_span(slice: &[Token], fallback: &Range<usize>) -> Range<usize> {
    slice
        .first()
        .zip(slice.last())
        .map_or_else(|| fallback.clone(), |(a, b)| a.span.start..b.span.end)
}

fn fold_nary(op: &str, items: Vec<Expr>) -> Option<Expr> {
    let mut iter = items.into_iter();
    let first = iter.next()?;
    Some(iter.fold(first, |acc, item| Expr(op.into(), vec![acc, item])))
}

fn is_minus_one(e: &Expr) -> bool {
    e.0 == "neg" && e.1.len() == 1 && e.1[0].0 == "1" && e.1[0].1.is_empty()
}

fn is_matrix_ast(e: &Expr) -> bool {
    matches!(
        e.0.as_str(),
        "matrix" | "transpose" | "inverse" | "direct_sum" | "tensor_product"
    )
}

fn is_plain_scalar_ast(e: &Expr) -> bool {
    if !e.1.is_empty() {
        return e.0 == "neg" && e.1.len() == 1 && is_plain_scalar_ast(&e.1[0]);
    }
    e.0.parse::<f64>().is_ok() || matches!(e.0.as_str(), "pi" | "e" | "i" | "oo")
}

pub(super) fn subst_ast(expr: &Expr, var: &str, val: &Expr, budget: &mut usize) -> Option<Expr> {
    if *budget == 0 {
        return None;
    }
    *budget -= 1;
    if expr.1.is_empty() && expr.0 == var {
        return clone_within_budget(val, budget);
    }
    let mut children = Vec::with_capacity(expr.1.len());
    for c in &expr.1 {
        children.push(subst_ast(c, var, val, budget)?);
    }
    Some(Expr(expr.0.clone(), children))
}

fn clone_within_budget(expr: &Expr, budget: &mut usize) -> Option<Expr> {
    if *budget == 0 {
        return None;
    }
    *budget -= 1;
    let mut children = Vec::with_capacity(expr.1.len());
    for c in &expr.1 {
        children.push(clone_within_budget(c, budget)?);
    }
    Some(Expr(expr.0.clone(), children))
}
