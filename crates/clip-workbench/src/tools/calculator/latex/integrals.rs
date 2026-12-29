//! Integral, contour, box-product, and Leibniz/partial derivative parsing for the LaTeX parser.
use super::super::expression::{Expr, is_variable};
use super::DiagnosticKind;
use super::lexer::{Token, TokenKind};
use super::parser::{MAX_NODES, Parser, subst_ast};
use std::collections::HashSet;
use std::ops::Range;

impl<'a, 'b> Parser<'a, 'b> {
    pub(super) fn try_derivative_operator(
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

    pub(super) fn parse_integral(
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

        let outer = self.in_integral;
        self.in_integral = true;
        let parsed = self.parse_integral_body(dims, op_span.clone());
        self.in_integral = outer;
        let (integrand, vars) = parsed?;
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

    fn consume_trailing_differentials(&mut self, diffs: &mut Vec<String>, needed_diffs: usize) {
        while diffs.len() < needed_diffs {
            if let Some(v2) = self.try_consume_differential() {
                diffs.push(v2);
            } else {
                break;
            }
        }
    }

    fn consume_integral_factor_op(&mut self) -> Option<&'static str> {
        match self.peek().map(|t| &t.kind) {
            Some(TokenKind::Star) => {
                self.next();
                Some("*")
            }
            Some(TokenKind::Slash) => {
                self.next();
                Some("/")
            }
            Some(TokenKind::Command(c)) if matches!(c.as_str(), "cdot" | "times" | "ast") => {
                self.next();
                Some("*")
            }
            Some(TokenKind::Command(c)) if c == "div" => {
                self.next();
                Some("/")
            }
            _ if self.starts_implicit_factor() => Some("*"),
            _ => None,
        }
    }

    fn parse_integral_term(&mut self, needed_diffs: usize) -> Option<(Expr, Vec<String>)> {
        let mut factors: Vec<Expr> = Vec::new();
        let mut diffs: Vec<String> = Vec::new();
        let mut pending_op: Option<&'static str> = None;

        loop {
            if diffs.len() < needed_diffs {
                if let Some(v) = self.try_consume_differential() {
                    if pending_op == Some("/") {
                        self.diag(
                            DiagnosticKind::Unsupported,
                            self.tokens[self.pos - 1].span.clone(),
                            "A differential cannot be a divisor",
                            None,
                        );
                        return None;
                    }
                    diffs.push(v);
                    self.consume_trailing_differentials(&mut diffs, needed_diffs);
                    if factors.is_empty()
                        && let Some(op) = self.consume_integral_factor_op()
                    {
                        if op == "/" {
                            factors.push(self.atom("1"));
                            pending_op = Some("/");
                        }
                        continue;
                    }
                    break;
                }
                if pending_op != Some("/")
                    && let Some((frac_expr, frac_var)) = self.try_parse_differential_frac()
                {
                    if let Some(op) = pending_op.take() {
                        let prev = factors.pop().unwrap();
                        factors.push(self.node(op, vec![prev, frac_expr]));
                    } else {
                        factors.push(frac_expr);
                    }
                    diffs.push(frac_var);
                    self.consume_trailing_differentials(&mut diffs, needed_diffs);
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
                self.consume_trailing_differentials(&mut diffs, needed_diffs);
                break;
            }

            if let Some(op) = self.consume_integral_factor_op() {
                pending_op = Some(op);
            } else {
                break;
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

    pub(super) fn at_differential(&mut self) -> bool {
        let (pos, nodes, diagnostics) = (self.pos, *self.nodes, self.diagnostics.len());
        let found = self.try_consume_differential().is_some();
        self.pos = pos;
        *self.nodes = nodes;
        self.diagnostics.truncate(diagnostics);
        found
    }

    fn try_consume_differential(&mut self) -> Option<String> {
        let saved = self.pos;
        let tok = self.peek()?.clone();
        match &tok.kind {
            TokenKind::Ident(s) => {
                if let Some(rest) = s.strip_prefix('d') {
                    if rest.is_empty() {
                        self.next();
                        if let Some(v) = self.try_consume_var_name()
                            && is_variable(&v)
                        {
                            return Some(v);
                        }
                        self.pos = saved;
                        return None;
                    }
                    if rest.len() == 1 && is_variable(rest) {
                        self.next();
                        let mut name = rest.to_owned();
                        if self.peek().is_some_and(|t| t.kind == TokenKind::Underscore)
                            && let Some(e) = self.maybe_subscripted_var(name.clone(), tok.span)
                        {
                            name = e.0;
                        }
                        if is_variable(&name) {
                            return Some(name);
                        }
                        self.pos = saved;
                        return None;
                    }
                }
                None
            }
            TokenKind::Text { macro_name, body }
                if matches!(macro_name.as_str(), "mathrm" | "operatorname")
                    && body.trim() == "d" =>
            {
                self.next();
                if let Some(v) = self.try_consume_var_name()
                    && is_variable(&v)
                {
                    return Some(v);
                }
                self.pos = saved;
                None
            }
            _ => None,
        }
    }

    fn try_parse_differential_frac(&mut self) -> Option<(Expr, String)> {
        let tok = self.peek()?;
        if !matches!(&tok.kind, TokenKind::Command(c) if matches!(c.as_str(), "frac" | "dfrac" | "tfrac"))
        {
            return None;
        }
        let span = tok.span.clone();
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
        let Some(den_tokens) = self.read_braced_token_slice(span.clone(), "") else {
            self.pos = saved;
            self.diagnostics.truncate(saved_diags);
            *self.nodes = saved_nodes;
            return None;
        };

        let num_res = self.with_sub(num_tokens, |p| {
            p.in_integral = true;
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
        let Some(den_expr) = self.parse_slice(
            den_tokens,
            span,
            "Empty denominator in differential fraction",
        ) else {
            self.pos = saved;
            self.diagnostics.truncate(saved_diags);
            *self.nodes = saved_nodes;
            return None;
        };
        let frac = self.node("/", vec![num_expr, den_expr]);
        Some((frac, vars.into_iter().next().unwrap()))
    }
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
        ("-", [a, b]) if b.1.is_empty() && is_variable(&b.0) => Some((b.0.clone(), a.clone())),
        ("+", [a, b]) if a.1.is_empty() && is_variable(&a.0) => {
            Some((a.0.clone(), Expr("neg".into(), vec![b.clone()])))
        }
        ("+", [a, b]) if b.1.is_empty() && is_variable(&b.0) => {
            Some((b.0.clone(), Expr("neg".into(), vec![a.clone()])))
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
