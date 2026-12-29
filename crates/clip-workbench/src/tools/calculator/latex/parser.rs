//! Recursive-descent parser lowering spanned LaTeX tokens into `expression::Expr`
//! while collecting ambiguity, completeness, and unsupported-syntax diagnostics.
use super::super::expression::{Expr, FunctionDef, Scope, is_variable};
use super::lexer::Token;
use super::lexer::TokenKind;
use super::symbols::{
    MathFn, constant_atom, greek_variable, inverse_function_hint, is_function_power_eligible,
    is_trig_or_log_inverse_ambiguous, math_function,
};
use super::{Diagnostic, DiagnosticKind};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

const MAX_DEPTH: usize = 64;
pub(super) const MAX_NODES: usize = 512;

type ScriptSlice<'a> = Option<(&'a [Token], Range<usize>)>;

pub(super) struct Parser<'a, 'b> {
    source: &'a str,
    pub(super) tokens: &'a [Token],
    pub(super) pos: usize,
    known_vars: &'a HashMap<String, String>,
    known_funcs: &'a HashMap<String, FunctionDef>,
    pub diagnostics: Vec<Diagnostic>,
    depth: usize,
    in_pipe_abs: bool,
    pub(super) in_integral: bool,
    pub(super) nodes: &'b mut usize,
}

impl<'a, 'b> Parser<'a, 'b> {
    pub fn new(
        source: &'a str,
        tokens: &'a [Token],
        known_vars: &'a HashMap<String, String>,
        known_funcs: &'a HashMap<String, FunctionDef>,
        depth: usize,
        nodes: &'b mut usize,
    ) -> Self {
        Self {
            source,
            tokens,
            pos: 0,
            known_vars,
            known_funcs,
            diagnostics: Vec::new(),
            depth,
            in_pipe_abs: false,
            in_integral: false,
            nodes,
        }
    }

    pub(super) fn with_sub<T>(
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
            self.known_funcs,
            self.depth + 1,
            self.nodes,
        );
        let out = f(&mut sub);
        self.diagnostics.extend(sub.diagnostics);
        Some(out)
    }

    pub(super) fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn peek_at(&self, offset: usize) -> Option<&Token> {
        self.tokens.get(self.pos + offset)
    }

    pub(super) fn next(&mut self) -> Option<&Token> {
        let tok = self.tokens.get(self.pos)?;
        self.pos += 1;
        Some(tok)
    }

    pub(super) fn at_eof(&self) -> bool {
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

    pub(super) fn diag(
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

    pub(super) fn node(&mut self, op: impl Into<String>, children: Vec<Expr>) -> Expr {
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

    pub(super) fn atom(&mut self, name: impl Into<String>) -> Expr {
        self.node(name, Vec::new())
    }

    pub(super) fn enter(&mut self) -> bool {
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

    pub(super) fn leave(&mut self) {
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

    pub(super) fn parse_additive(&mut self) -> Option<Expr> {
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
            let (cmd, op) = match &tok.kind {
                TokenKind::Command(c) if c == "cup" => ("cup", "union"),
                TokenKind::Command(c) if c == "cap" => ("cap", "intersect"),
                TokenKind::Command(c) if c == "setminus" => ("setminus", "set_diff"),
                TokenKind::Command(c) if c == "oplus" => ("oplus", "direct_sum"),
                TokenKind::Command(c) if c == "otimes" => ("otimes", "tensor_product"),
                _ => break,
            };
            self.next();
            let Some(rhs) = self.parse_multiplicative() else {
                self.diag(
                    DiagnosticKind::Incomplete,
                    op_span,
                    format!("Expected right-hand operand after '\\{cmd}'"),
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
            if !self.starts_implicit_factor() {
                break;
            }
            let span = self.span_or_eof();
            let before = self.diagnostics.len();
            let Some(rhs) = self.parse_unary() else {
                if self.diagnostics.len() == before {
                    self.diag(
                        DiagnosticKind::Incomplete,
                        span,
                        "Incomplete factor in product",
                        None,
                    );
                }
                return None;
            };
            acc = self.node("*", vec![acc, rhs]);
        }
        Some(acc)
    }

    pub(super) fn starts_implicit_factor(&self) -> bool {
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
            TokenKind::Pipe if !self.in_pipe_abs => true,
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

    pub(super) fn parse_unary(&mut self) -> Option<Expr> {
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
                && tok.kind == TokenKind::DoubleStar
            {
                self.next();
                let is_matrix = self.is_matrix_like(&base);
                let exp = self.parse_unary()?;
                if is_matrix && is_minus_one(&exp) {
                    return Some(self.node("inverse", vec![base]));
                }
                return Some(self.node("^", vec![base, exp]));
            }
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
                if self.is_top_transpose_script()
                    || (self.is_t_transpose_script()
                        && (self.is_matrix_like(&base)
                            || base.0 == "list"
                            || (!is_plain_scalar_ast(&base) && !self.known_vars.contains_key("T"))))
                {
                    self.consume_transpose_script();
                    return Some(self.node("transpose", vec![base]));
                }
                let is_matrix = self.is_matrix_like(&base);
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
        loop {
            if let Some(tok) = self.peek()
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
                continue;
            }
            let allow_paren_order = !(expr.1.is_empty() && expr.0.parse::<f64>().is_ok());
            if let Some((order, span)) = self.consume_prime_order(allow_paren_order) {
                expr = self.apply_prime_to_expr(expr, order, span);
                continue;
            }
            break;
        }
        Some(expr)
    }

    fn consume_prime_order(&mut self, allow_paren_order: bool) -> Option<(usize, Range<usize>)> {
        if let Some(tok) = self.peek()
            && matches!(tok.kind, TokenKind::Prime(_))
        {
            let start = tok.span.start;
            let mut end = tok.span.end;
            let mut order = 0usize;
            while let Some(t) = self.peek()
                && let TokenKind::Prime(k) = t.kind
            {
                order = order.saturating_add(k);
                end = t.span.end;
                self.next();
            }
            if order > 8 {
                self.diag(
                    DiagnosticKind::Unsupported,
                    start..end,
                    "Derivative order is limited to 8",
                    None,
                );
                order = 8;
            }
            return Some((order, start..end));
        }

        if !self.peek().is_some_and(|t| t.kind == TokenKind::Caret) {
            return None;
        }
        let start = self.peek()?.span.start;
        match self.peek_at(1).map(|t| &t.kind) {
            Some(TokenKind::Command(c)) if c == "prime" => {
                let end = self.peek_at(1)?.span.end;
                self.next();
                self.next();
                Some((1, start..end))
            }
            Some(TokenKind::LBrace) => {
                // `^{\prime\prime}` or `^{(n)}`
                let mut idx = self.pos + 2;
                let mut prime_count = 0usize;
                let mut only_primes = true;
                while let Some(t) = self.tokens.get(idx) {
                    if t.kind == TokenKind::RBrace {
                        break;
                    }
                    match &t.kind {
                        TokenKind::Prime(k) => prime_count = prime_count.saturating_add(*k),
                        TokenKind::Command(c) if c == "prime" => {
                            prime_count = prime_count.saturating_add(1);
                        }
                        _ => {
                            only_primes = false;
                            break;
                        }
                    }
                    idx += 1;
                }
                if only_primes
                    && prime_count > 0
                    && self
                        .tokens
                        .get(idx)
                        .is_some_and(|t| t.kind == TokenKind::RBrace)
                {
                    let end = self.tokens[idx].span.end;
                    self.pos = idx + 1;
                    if prime_count > 8 {
                        self.diag(
                            DiagnosticKind::Unsupported,
                            start..end,
                            "Derivative order is limited to 8",
                            None,
                        );
                        prime_count = 8;
                    }
                    return Some((prime_count, start..end));
                }

                if allow_paren_order
                    && matches!(self.peek_at(2).map(|t| &t.kind), Some(TokenKind::LParen))
                    && let Some(TokenKind::Number(num)) = self.peek_at(3).map(|t| &t.kind)
                    && num.bytes().all(|b| b.is_ascii_digit())
                    && matches!(self.peek_at(4).map(|t| &t.kind), Some(TokenKind::RParen))
                    && matches!(self.peek_at(5).map(|t| &t.kind), Some(TokenKind::RBrace))
                {
                    let order = num.parse::<usize>().ok()?;
                    let end = self.peek_at(5)?.span.end;
                    self.pos += 6;
                    if !(1..=8).contains(&order) {
                        self.diag(
                            DiagnosticKind::Unsupported,
                            start..end,
                            "Derivative order in '^{(n)}' must be between 1 and 8",
                            None,
                        );
                    }
                    return Some((order.clamp(1, 8), start..end));
                }
                None
            }
            _ => None,
        }
    }

    fn collect_resolved_free_vars(&self, expr: &Expr) -> Vec<String> {
        let scope = Scope {
            vars: self.known_vars.clone(),
            funcs: self.known_funcs.clone(),
            ..Scope::default()
        };
        let resolved = scope
            .resolve(expr.clone(), &mut 256, 0)
            .unwrap_or_else(|_| expr.clone());
        let mut out = Vec::new();
        super::super::expression::collect_distinct_free_variables(&resolved, &mut out);
        out
    }

    fn apply_prime_to_expr(&mut self, expr: Expr, order: usize, span: Range<usize>) -> Expr {
        if expr.1.is_empty() && is_variable(&expr.0) && !self.known_funcs.contains_key(&expr.0) {
            let ord = self.atom(order.to_string());
            return self.node("prime", vec![expr, ord]);
        }
        let vars = self.collect_resolved_free_vars(&expr);
        let diff_var = match vars.len() {
            0 => "x".to_owned(),
            1 => vars[0].clone(),
            _ => {
                self.diag(
                    DiagnosticKind::Ambiguous,
                    span,
                    format!(
                        "Ambiguous prime derivative: multiple variables ({})",
                        vars.join(", ")
                    ),
                    Some("Specify differentiation variable with \\frac{d}{dx}".into()),
                );
                vars[0].clone()
            }
        };
        let var_expr = self.atom(diff_var);
        if order <= 1 {
            self.node("diff", vec![expr, var_expr])
        } else {
            let ord = self.atom(order.to_string());
            self.node("diff", vec![expr, var_expr, ord])
        }
    }

    fn build_primed_function_call(
        &mut self,
        fn_name: String,
        def: FunctionDef,
        order: usize,
        call_span: Range<usize>,
        arg_opt: Option<Expr>,
    ) -> Option<Expr> {
        if def.params.len() != 1 {
            self.diag(
                DiagnosticKind::Unsupported,
                call_span,
                format!(
                    "Prime notation requires a single-variable function, but '{}' takes {}",
                    fn_name,
                    def.params.len()
                ),
                None,
            );
            return Some(self.atom(fn_name));
        }
        let Some(arg) = arg_opt else {
            let p = def.params[0].clone();
            let p_arg = self.atom(p.clone());
            let call = self.node(fn_name, vec![p_arg]);
            let p_expr = self.atom(p);
            return Some(if order <= 1 {
                self.node("diff", vec![call, p_expr])
            } else {
                let ord = self.atom(order.to_string());
                self.node("diff", vec![call, p_expr, ord])
            });
        };
        if arg.1.is_empty() && is_variable(&arg.0) && !self.known_vars.contains_key(&arg.0) {
            let v = arg.0.clone();
            let call = self.node(fn_name, vec![arg]);
            let v_expr = self.atom(v);
            return Some(if order <= 1 {
                self.node("diff", vec![call, v_expr])
            } else {
                let ord = self.atom(order.to_string());
                self.node("diff", vec![call, v_expr, ord])
            });
        }
        let mut p = def.params[0].clone();
        if arg.contains_atom(&p) || self.known_vars.contains_key(&p) {
            p = super::super::expression::pick_fresh_diff_var(&arg, self.known_vars);
        }
        let p_arg = self.atom(p.clone());
        let call = self.node(fn_name, vec![p_arg]);
        let p_expr = self.atom(p.clone());
        let diff_node = if order <= 1 {
            self.node("diff", vec![call, p_expr])
        } else {
            let ord = self.atom(order.to_string());
            self.node("diff", vec![call, p_expr, ord])
        };
        let subst_var = self.atom(p);
        Some(self.node("subst", vec![diff_node, subst_var, arg]))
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

    fn is_known_matrix_var(&self, name: &str) -> bool {
        let Some(src) = self.known_vars.get(name) else {
            return false;
        };
        let t = src.trim_start();
        [
            "matrix(",
            "transpose(",
            "inverse(",
            "direct_sum(",
            "tensor_product(",
            "indexed_direct_sum(",
            "indexed_tensor_product(",
            "[",
        ]
        .iter()
        .any(|prefix| t.starts_with(prefix))
    }

    pub(super) fn is_matrix_like(&self, e: &Expr) -> bool {
        is_matrix_ast(e) || (e.1.is_empty() && self.is_known_matrix_var(&e.0))
    }

    fn is_top_transpose_script(&self) -> bool {
        match self.peek().map(|t| &t.kind) {
            Some(TokenKind::Command(c)) if c == "top" => true,
            Some(TokenKind::LBrace) => {
                matches!(
                    self.peek_at(1).map(|t| &t.kind),
                    Some(TokenKind::Command(c)) if c == "top"
                ) && matches!(self.peek_at(2).map(|t| &t.kind), Some(TokenKind::RBrace))
            }
            _ => false,
        }
    }

    fn is_t_transpose_script(&self) -> bool {
        let is_t = |kind: &TokenKind| match kind {
            TokenKind::Ident(s) => s == "T",
            TokenKind::Text { body, .. } => body.trim() == "T",
            _ => false,
        };
        match self.peek().map(|t| &t.kind) {
            Some(k) if is_t(k) => true,
            Some(TokenKind::LBrace) => {
                self.peek_at(1).is_some_and(|t| is_t(&t.kind))
                    && matches!(self.peek_at(2).map(|t| &t.kind), Some(TokenKind::RBrace))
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
            if let Some(choose_res) = self.try_parse_choose(open_span.clone()) {
                return choose_res.map(|(n, k)| self.node("binomial", vec![n, k]));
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

    fn try_parse_choose(&mut self, open_span: Range<usize>) -> Option<Option<(Expr, Expr)>> {
        let saved = self.pos;
        // Look ahead for top-level \choose and matching }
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
                TokenKind::Command(c) if depth == 0 && c == "choose" && choose_pos.is_none() => {
                    choose_pos = Some(idx);
                }
                _ => {}
            }
            idx += 1;
        }
        let choose_idx = choose_pos?;
        let n = self.parse_slice(
            &self.tokens[saved..choose_idx],
            open_span.clone(),
            "Expected upper argument before \\choose",
        );
        let Some(end_idx) = end_pos else {
            self.pos = self.tokens.len();
            self.diag(DiagnosticKind::Incomplete, open_span, "Unclosed '{'", None);
            return Some(None);
        };
        let k = self.parse_slice(
            &self.tokens[choose_idx + 1..end_idx],
            open_span,
            "Expected lower argument after \\choose",
        );
        self.pos = end_idx + 1;
        Some(n.zip(k))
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
                if !self.known_vars.contains_key(text) {
                    let norm = super::super::units::normalize_unit_text(text);
                    if super::super::units::lookup_unit(&norm, true).is_some() {
                        return Some(self.atom(format!(
                            "unit__{}",
                            super::super::units::encode_unit_marker(&norm)
                        )));
                    }
                    if (norm.contains('/') || norm.contains('*') || norm.contains('^'))
                        && super::super::units::parse_unit_formula(&norm, &Default::default())
                            .is_ok()
                        && let Ok(parsed) = super::super::expression::parse(&norm)
                    {
                        fn tag_units(e: Expr) -> Expr {
                            if e.1.is_empty() {
                                if super::super::units::lookup_unit(&e.0, true).is_some() {
                                    return Expr(
                                        format!(
                                            "unit__{}",
                                            super::super::units::encode_unit_marker(&e.0)
                                        ),
                                        Vec::new(),
                                    );
                                }
                                return e;
                            }
                            Expr(e.0, e.1.into_iter().map(tag_units).collect())
                        }
                        return Some(tag_units(parsed));
                    }
                }
                if self.known_vars.contains_key(text) || is_variable(text) {
                    return self.maybe_subscripted_var(text.to_owned(), span);
                }
                if super::super::units::lookup_unit(text, true).is_some() {
                    return Some(self.atom(text));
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
                if ident == "oo" {
                    return Some(self.atom("oo"));
                }
                if ident.eq_ignore_ascii_case("ans") {
                    return Some(self.atom("ans"));
                }
                let starts_subscript_known_func =
                    self.peek().is_some_and(|t| t.kind == TokenKind::Underscore)
                        && self
                            .known_funcs
                            .keys()
                            .any(|k| k.starts_with(&ident) && k.len() > ident.len());
                if ident.len() == 1
                    || self.known_vars.contains_key(&ident)
                    || self.known_funcs.contains_key(&ident)
                    || starts_subscript_known_func
                {
                    let var = self.maybe_subscripted_var(ident, span.clone())?;
                    if let Some((order, p_span)) = self.consume_prime_order(true) {
                        let starts_call = self.peek().is_some_and(|t| {
                            matches!(t.kind, TokenKind::LParen)
                                || matches!(&t.kind, TokenKind::Command(c) if matches!(c.as_str(), "left" | "bigl" | "Bigl" | "biggl" | "Biggl"))
                        });
                        if let Some(def) = self.known_funcs.get(&var.0).cloned() {
                            let arg = if starts_call {
                                let args = self.parse_parenthesized_args()?;
                                let call_end = self
                                    .tokens
                                    .get(self.pos.saturating_sub(1))
                                    .map_or(p_span.end, |t| t.span.end);
                                if args.len() != 1 {
                                    self.diag(
                                        DiagnosticKind::Incomplete,
                                        span.start..call_end,
                                        format!(
                                            "Function '{}' expects 1 argument, got {}",
                                            var.0,
                                            args.len()
                                        ),
                                        None,
                                    );
                                    return Some(var);
                                }
                                Some(args.into_iter().next().unwrap())
                            } else {
                                None
                            };
                            return self.build_primed_function_call(
                                var.0,
                                def,
                                order,
                                span.start..p_span.end,
                                arg,
                            );
                        }
                        if starts_call {
                            let args = self.parse_parenthesized_args()?;
                            let call = self.node(var.0, args);
                            let ord = self.atom(order.to_string());
                            return Some(self.node("prime", vec![call, ord]));
                        }
                        let ord = self.atom(order.to_string());
                        return Some(self.node("prime", vec![var, ord]));
                    }
                    let starts_call = self.peek().is_some_and(|t| {
                        matches!(t.kind, TokenKind::LParen)
                            || matches!(&t.kind, TokenKind::Command(c) if matches!(c.as_str(), "left" | "bigl" | "Bigl" | "biggl" | "Biggl"))
                    });
                    if starts_call && let Some(def) = self.known_funcs.get(&var.0).cloned() {
                        let args = self.parse_parenthesized_args()?;
                        let call_end = self
                            .tokens
                            .get(self.pos.saturating_sub(1))
                            .map_or(span.end, |t| t.span.end);
                        if args.len() != def.params.len() {
                            self.diag(
                                DiagnosticKind::Incomplete,
                                span.start..call_end,
                                format!(
                                    "Function '{}' expects {} argument(s), got {}",
                                    var.0,
                                    def.params.len(),
                                    args.len()
                                ),
                                None,
                            );
                        }
                        return Some(self.node(var.0, args));
                    }
                    if var.0.len() == 1
                        && self.peek().is_some_and(|t| t.kind == TokenKind::LParen)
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
                // Known math function written without backslash and followed by grouped args
                if math_function(&ident).is_some()
                    && self.peek().is_some_and(|t| {
                        matches!(t.kind, TokenKind::LParen | TokenKind::LBracket)
                            || matches!(&t.kind, TokenKind::Command(c) if matches!(c.as_str(), "left" | "bigl" | "Bigl" | "biggl" | "Biggl"))
                    })
                {
                    return self.parse_named_function_call(&ident, span);
                }
                if !self.known_vars.contains_key(&ident)
                    && !self.known_funcs.contains_key(&ident)
                    && super::super::units::lookup_unit(&ident, false).is_some()
                {
                    return Some(self.atom(ident));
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

    pub(super) fn maybe_subscripted_var(
        &mut self,
        base: String,
        base_span: Range<usize>,
    ) -> Option<Expr> {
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
        if !is_variable(&combined)
            && !self.known_vars.contains_key(&combined)
            && !self.known_funcs.contains_key(&combined)
        {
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
        let prev_in_pipe_abs = self.in_pipe_abs;
        if prev_in_pipe_abs {
            self.diag(
                DiagnosticKind::Ambiguous,
                open_span.clone(),
                "Ambiguous nested '|' absolute value delimiters",
                Some("Use \\left|...\\right| for nested absolute values".into()),
            );
        }
        self.in_pipe_abs = true;
        let inner = self.parse_additive();
        self.in_pipe_abs = prev_in_pipe_abs;
        if self.peek().is_some_and(|t| t.kind == TokenKind::Pipe) {
            self.next();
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
            let var = self.maybe_subscripted_var(g.to_owned(), span)?;
            if let Some((order, _)) = self.consume_prime_order(true) {
                let ord = self.atom(order.to_string());
                return Some(self.node("prime", vec![var, ord]));
            }
            return Some(var);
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
            if !is_variable(&var) {
                self.diag(
                    DiagnosticKind::Unsupported,
                    span,
                    "Differentiation requires a variable",
                    Some("Use x or t".into()),
                );
                return None;
            }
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
        let num = self.parse_slice(num_tokens, span.clone(), "Empty numerator in \\frac")?;
        let den = self.parse_slice(den_tokens, span, "Empty denominator in \\frac")?;

        Some(self.node("/", vec![num, den]))
    }

    pub(super) fn read_braced_token_slice(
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

    pub(super) fn parse_slice(
        &mut self,
        slice: &'a [Token],
        empty_span: Range<usize>,
        empty_msg: &str,
    ) -> Option<Expr> {
        if slice.is_empty() {
            self.diag(DiagnosticKind::Incomplete, empty_span, empty_msg, None);
            return None;
        }
        let (expr, at_eof, next_pos) =
            self.with_sub(slice, |p| (p.parse_equation(), p.at_eof(), p.pos))?;
        if !at_eof {
            let sp = slice.get(next_pos).map_or(empty_span, |t| t.span.clone());
            self.diag(
                DiagnosticKind::Incomplete,
                sp,
                "Unexpected trailing tokens",
                None,
            );
            return None;
        }
        expr
    }

    fn parse_sqrt(&mut self, span: Range<usize>) -> Option<Expr> {
        let index_slice = self.read_bracket_token_slice();
        let rad_slice =
            self.read_braced_token_slice(span.clone(), "Expected radicand for \\sqrt")?;
        let rad = self.parse_slice(rad_slice, span.clone(), "Empty \\sqrt{}")?;
        if let Some(idx_slice) = index_slice {
            let n = self.parse_slice(idx_slice, span, "Empty root index in \\sqrt[]")?;
            // Even roots have no negative real branch. Keep the principal
            // complex value, including agreement between square-root spellings.
            match n.0.parse::<u64>() {
                Ok(2) => Some(self.node("sqrt", vec![rad])),
                Ok(index) if index > 0 && index.is_multiple_of(2) => {
                    let one = self.atom("1");
                    let inv = self.node("/", vec![one, n]);
                    Some(self.node("^", vec![rad, inv]))
                }
                _ => Some(self.node("nthroot", vec![rad, n])),
            }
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
        let (close_kind, close_start) = self.consume_left_delimiter(&span)?;
        if matches!(close_kind, SizedDelimKind::SetBrace) {
            let items = self.parse_sized_comma_items()?;
            self.consume_right_delimiter(span, close_kind);
            return Some(self.node("set", items));
        }
        if matches!(close_kind, SizedDelimKind::Bracket) {
            let items = self.parse_sized_comma_items()?;
            self.consume_right_delimiter(span, close_kind);
            return Some(self.node("list", items));
        }
        let inner = self.parse_equation();
        let end = self.peek().map_or(close_start, |t| t.span.end);
        self.consume_right_delimiter(span.clone(), close_kind);
        match close_kind {
            SizedDelimKind::Pipe => inner.map(|e| self.node("abs", vec![e])),
            SizedDelimKind::DoublePipe => {
                let expr = inner?;
                if self.is_matrix_like(&expr) || expr.0 == "list" {
                    self.diag(
                        DiagnosticKind::Unsupported,
                        span.start..end,
                        "Vector and matrix norms '\\|...\\|' are not supported",
                        None,
                    );
                    return None;
                }
                Some(self.node("abs", vec![expr]))
            }
            SizedDelimKind::Floor => inner.map(|e| self.node("floor", vec![e])),
            SizedDelimKind::Ceil => inner.map(|e| self.node("ceil", vec![e])),
            SizedDelimKind::Paren
            | SizedDelimKind::Bracket
            | SizedDelimKind::SetBrace
            | SizedDelimKind::Invisible
            | SizedDelimKind::Unknown => inner,
        }
    }

    fn consume_left_delimiter(&mut self, span: &Range<usize>) -> Option<(SizedDelimKind, usize)> {
        let Some(delim) = self.peek().cloned() else {
            self.diag(
                DiagnosticKind::Incomplete,
                span.clone(),
                "Expected delimiter after \\left",
                None,
            );
            return None;
        };
        let end = delim.span.end;
        self.next();
        let kind = match &delim.kind {
            TokenKind::Pipe => SizedDelimKind::Pipe,
            TokenKind::DoublePipe => SizedDelimKind::DoublePipe,
            TokenKind::Command(c) if c == "lfloor" => SizedDelimKind::Floor,
            TokenKind::Command(c) if c == "lceil" => SizedDelimKind::Ceil,
            TokenKind::SetLBrace => SizedDelimKind::SetBrace,
            TokenKind::LParen => SizedDelimKind::Paren,
            TokenKind::LBracket => SizedDelimKind::Bracket,
            TokenKind::Other('.') => SizedDelimKind::Invisible,
            _ => {
                self.diag(
                    DiagnosticKind::Unsupported,
                    delim.span,
                    "Unsupported \\left delimiter",
                    None,
                );
                SizedDelimKind::Unknown
            }
        };
        Some((kind, end))
    }

    fn parse_sized_comma_items(&mut self) -> Option<Vec<Expr>> {
        let mut items = Vec::new();
        if !self.at_right_delimiter() {
            while let Some(_t) = self.peek() {
                items.push(self.parse_equation()?);
                if self.peek().is_some_and(|t| t.kind == TokenKind::Comma) {
                    self.next();
                } else {
                    break;
                }
            }
        }
        Some(items)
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

    fn consume_right_delimiter(&mut self, open_span: Range<usize>, expected: SizedDelimKind) {
        if self.at_right_delimiter() {
            self.next();
            if let Some(close_tok) = self.peek().cloned() {
                self.next();
                if !expected.matches(&close_tok.kind) {
                    self.diag(
                        DiagnosticKind::Incomplete,
                        open_span.start..close_tok.span.end,
                        format!(
                            "Mismatched closing delimiter '{}'; expected {}",
                            &self.source[close_tok.span],
                            expected.label()
                        ),
                        None,
                    );
                }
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

        // Optional _base for \log_b and ^power in either order (\log_2^2 or \log^2_2)
        let mut log_base = None;
        let mut post_power: Option<Expr> = None;
        let mut inverse_ambig = false;
        loop {
            if name == "log"
                && log_base.is_none()
                && self.peek().is_some_and(|t| t.kind == TokenKind::Underscore)
            {
                self.next();
                log_base = self.parse_script_expr("Expected logarithm base after '\\log_'");
                continue;
            }
            if post_power.is_none()
                && !inverse_ambig
                && self.peek().is_some_and(|t| t.kind == TokenKind::Caret)
            {
                self.next();
                if let Some(exp) = self.parse_script_expr("Expected exponent after function '^'") {
                    let exp_end = self
                        .tokens
                        .get(self.pos.saturating_sub(1))
                        .map_or(fn_span.end, |t| t.span.end);
                    if is_minus_one(&exp) && is_trig_or_log_inverse_ambiguous(name) {
                        inverse_ambig = true;
                        let alt = if let Some(inv_fn) = inverse_function_hint(name) {
                            format!("Use {inv_fn}(x) or (\\{name}(x))^{{-1}}")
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
                            Some(
                                "Wrap the function call in parentheses before applying '^'".into(),
                            ),
                        );
                    }
                }
                continue;
            }
            break;
        }

        let mut args = if self.peek().is_some_and(|t| {
            matches!(t.kind, TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace)
                || matches!(&t.kind, TokenKind::Command(c) if matches!(c.as_str(), "left" | "bigl" | "Bigl" | "biggl" | "Biggl"))
        }) {
            let parsed = self.parse_parenthesized_args()?;
            if parsed.is_empty() {
                self.diag(
                    DiagnosticKind::Incomplete,
                    fn_span,
                    format!("Expected at least one argument for '\\{name}'"),
                    None,
                );
                return None;
            }
            parsed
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
                if self.peek().is_some_and(|t| t.kind == TokenKind::LParen) {
                    self.next();
                    let args = self.parse_sized_comma_items()?;
                    self.consume_right_delimiter(tok.span, SizedDelimKind::Paren);
                    Some(args)
                } else {
                    let expr = self.parse_sized_delimiter(tok.span)?;
                    Some(vec![expr])
                }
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
        while let Some(tok) = self.peek() {
            match &tok.kind {
                TokenKind::Plus => {
                    self.next();
                }
                TokenKind::Minus => {
                    self.next();
                    neg = !neg;
                }
                _ => break,
            }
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

    fn starts_bare_var_or_const(&mut self) -> bool {
        let Some(tok) = self.peek() else {
            return false;
        };
        match &tok.kind {
            TokenKind::Ident(_) => !self.in_integral || !self.at_differential(),
            TokenKind::Command(c) => constant_atom(c).is_some() || greek_variable(c).is_some(),
            _ => false,
        }
    }

    fn parse_big_op_body(&mut self) -> Option<Expr> {
        self.parse_multiplicative()
    }

    pub(super) fn parse_sub_and_sup(&mut self) -> (ScriptSlice<'a>, ScriptSlice<'a>) {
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

    pub(super) fn try_consume_var_name(&mut self) -> Option<String> {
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
                let Some(body) = self.parse_big_op_body() else {
                    self.diag(
                        DiagnosticKind::Incomplete,
                        op_span,
                        "Expected expression body after bounds",
                        None,
                    );
                    return None;
                };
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
        let (expr, at_eof) = self.with_sub(tokens, |p| (p.parse_equation(), p.at_eof()))?;
        let Some(expr) = expr else {
            self.diag(
                DiagnosticKind::Incomplete,
                span,
                "Expected set literal after '\\in'",
                None,
            );
            return None;
        };
        if !at_eof {
            self.diag(
                DiagnosticKind::Incomplete,
                span,
                "Unexpected trailing tokens after set literal in '\\in'",
                None,
            );
            return None;
        }
        if !matches!(expr.0.as_str(), "set" | "list") || expr.1.is_empty() {
            self.diag(
                DiagnosticKind::Unsupported,
                span,
                "Indexed membership requires a finite non-empty set \\{...\\}",
                None,
            );
            return None;
        }
        let mut items = expr.1;
        if expr.0 == "set" {
            let mut seen = HashSet::new();
            items.retain(|item| seen.insert(item.clone()));
        }
        Some(items)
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
}

fn script_slice_span(slice: &[Token], fallback: &Range<usize>) -> Range<usize> {
    slice
        .first()
        .zip(slice.last())
        .map_or_else(|| fallback.clone(), |(a, b)| a.span.start..b.span.end)
}

pub(super) fn fold_nary(op: &str, items: Vec<Expr>) -> Option<Expr> {
    let mut iter = items.into_iter();
    let first = iter.next()?;
    Some(iter.fold(first, |acc, item| Expr(op.into(), vec![acc, item])))
}

fn is_minus_one(e: &Expr) -> bool {
    e.0 == "neg" && e.1.len() == 1 && e.1[0].0 == "1" && e.1[0].1.is_empty()
}

#[derive(Clone, Copy)]
enum SizedDelimKind {
    Paren,
    Bracket,
    Pipe,
    DoublePipe,
    Floor,
    Ceil,
    SetBrace,
    Invisible,
    Unknown,
}

impl SizedDelimKind {
    fn matches(self, kind: &TokenKind) -> bool {
        match self {
            Self::Paren => *kind == TokenKind::RParen,
            Self::Bracket => *kind == TokenKind::RBracket,
            Self::Pipe => *kind == TokenKind::Pipe,
            Self::DoublePipe => *kind == TokenKind::DoublePipe,
            Self::Floor => matches!(kind, TokenKind::Command(c) if c == "rfloor"),
            Self::Ceil => matches!(kind, TokenKind::Command(c) if c == "rceil"),
            Self::SetBrace => *kind == TokenKind::SetRBrace,
            Self::Invisible | Self::Unknown => true,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Paren => "')'",
            Self::Bracket => "']'",
            Self::Pipe => "'|'",
            Self::DoublePipe => "'\\|'",
            Self::Floor => "'\\rfloor'",
            Self::Ceil => "'\\rceil'",
            Self::SetBrace => "'\\}'",
            Self::Invisible | Self::Unknown => "delimiter",
        }
    }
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
    if expr.1.is_empty() {
        return if expr.0 == var {
            clone_within_budget(val, budget)
        } else {
            Some(expr.clone())
        };
    }
    let Some(binder) = expr.binder() else {
        let args = expr
            .1
            .iter()
            .map(|child| subst_ast(child, var, val, budget))
            .collect::<Option<_>>()?;
        return Some(Expr(expr.0.clone(), args));
    };
    let args = &expr.1;
    *budget = budget.checked_sub(1 + usize::from(!args[1].1.is_empty()))?;
    let mut name = binder.0.clone();
    let body = if name == var {
        clone_within_budget(&args[0], budget)?
    } else if val.has_free(&name) && args[0].has_free(var) {
        // Rename only the inner binder. Its bounds still see the outer variable.
        let fresh = (0..=MAX_NODES)
            .map(|n| format!("t{n}"))
            .find(|v| v != var && !expr.contains_atom(v) && !val.contains_atom(v))?;
        let renamed = subst_ast(&args[0], &name, &Expr(fresh.clone(), vec![]), budget)?;
        name = fresh;
        subst_ast(&renamed, var, val, budget)?
    } else {
        subst_ast(&args[0], var, val, budget)?
    };
    let mut declaration = Expr(name, vec![]);
    if !args[1].1.is_empty() {
        let mut parts = vec![declaration];
        for bound in &args[1].1[1..] {
            parts.push(subst_ast(bound, var, val, budget)?);
        }
        declaration = Expr(args[1].0.clone(), parts);
    }
    let mut children = vec![body, declaration];
    for child in &args[2..] {
        children.push(subst_ast(child, var, val, budget)?);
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
