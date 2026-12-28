//! LaTeX environment parsing (`cases`, `matrix`/`pmatrix`/`bmatrix`, chained comparisons, and conditions).
use super::super::expression::Expr;
use super::DiagnosticKind;
use super::lexer::{Token, TokenKind};
use super::parser::{Parser, fold_nary};
use std::ops::Range;

impl<'a, 'b> Parser<'a, 'b> {
    pub(super) fn parse_environment(&mut self, begin_span: Range<usize>) -> Option<Expr> {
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
        let row_count = rows.len();
        for (row_idx, row) in rows.into_iter().enumerate() {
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
            if cond.0 == "otherwise" && cond.1.is_empty() && row_idx + 1 != row_count {
                let sp = cols[1]
                    .first()
                    .zip(cols[1].last())
                    .map_or_else(|| span.clone(), |(a, b)| a.span.start..b.span.end);
                self.diag(
                    DiagnosticKind::Unsupported,
                    sp,
                    "\\text{otherwise} must be the final branch in cases",
                    None,
                );
                return None;
            }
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
            if self.peek().is_some_and(|t| t.kind == TokenKind::LParen)
                && self.parens_contain_bool_or_rel()
            {
                let open_span = self.peek().unwrap().span.clone();
                self.next();
                let inner = self.parse_bool_or()?;
                if self.peek().is_some_and(|t| t.kind == TokenKind::RParen) {
                    self.next();
                } else {
                    self.diag(DiagnosticKind::Incomplete, open_span, "Unclosed '('", None);
                }
                return Some(inner);
            }
            self.parse_chained_comparison()
        })();
        self.leave();
        res
    }

    fn parens_contain_bool_or_rel(&self) -> bool {
        let mut depth = 0usize;
        for tok in &self.tokens[self.pos..] {
            match &tok.kind {
                TokenKind::LParen => depth += 1,
                TokenKind::RParen => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break;
                    }
                }
                kind if depth >= 1 && is_bool_or_rel_token(kind) => return true,
                _ => {}
            }
        }
        false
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

fn is_bool_or_rel_token(kind: &TokenKind) -> bool {
    match kind {
        TokenKind::Lt | TokenKind::Gt | TokenKind::Eq => true,
        TokenKind::Command(c) => matches!(
            c.as_str(),
            "le" | "leq"
                | "leqslant"
                | "ge"
                | "geq"
                | "geqslant"
                | "ne"
                | "neq"
                | "lor"
                | "vee"
                | "land"
                | "wedge"
                | "lnot"
                | "neg"
        ),
        TokenKind::Text { body, .. } => {
            let b = body.trim();
            b.eq_ignore_ascii_case("and") || b.eq_ignore_ascii_case("or")
        }
        _ => false,
    }
}

fn optional_row_spacing_len(tokens: &[Token]) -> Option<usize> {
    if !matches!(tokens.first().map(|t| &t.kind), Some(TokenKind::LBracket)) {
        return None;
    }
    let mut j = 1usize;
    if matches!(
        tokens.get(j).map(|t| &t.kind),
        Some(TokenKind::Plus | TokenKind::Minus)
    ) {
        j += 1;
    }
    if !matches!(tokens.get(j).map(|t| &t.kind), Some(TokenKind::Number(_))) {
        return None;
    }
    j += 1;
    if matches!(
        tokens.get(j).map(|t| &t.kind),
        Some(TokenKind::Ident(u))
            if matches!(
                u.as_str(),
                "pt" | "pc" | "in" | "bp" | "cm" | "mm" | "dd" | "cc" | "sp" | "em" | "ex" | "mu"
            )
    ) {
        j += 1;
    } else {
        return None;
    }
    matches!(tokens.get(j).map(|t| &t.kind), Some(TokenKind::RBracket)).then_some(j + 1)
}

fn split_env_rows(tokens: &[Token]) -> Vec<&[Token]> {
    let mut rows = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < tokens.len() {
        match &tokens[i].kind {
            TokenKind::Command(c) if c == "begin" => depth += 1,
            TokenKind::Command(c) if c == "end" => depth = depth.saturating_sub(1),
            TokenKind::RowSep if depth == 0 => {
                rows.push(&tokens[start..i]);
                let mut next_start = i + 1;
                if let Some(len) = optional_row_spacing_len(&tokens[next_start..]) {
                    next_start += len;
                    start = next_start;
                    i = next_start;
                    continue;
                }
                start = next_start;
            }
            _ => {}
        }
        i += 1;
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
