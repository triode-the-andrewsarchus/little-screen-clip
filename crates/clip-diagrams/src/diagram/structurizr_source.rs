//! Source locations for a validated, self-contained Structurizr model.
//! The AST has no ranges on individual elements. Use the same DSL lexer
//! for matching braces and comments, without building views or rendering.
use std::ops::Range;
use structurizr_dsl::lexer::{Lexer, TokenKind};

#[derive(Debug)]
pub struct Statement {
    pub head: Range<usize>,
    /// Interior only. The closing brace is at body.end.
    pub body: Option<Range<usize>>,
}

pub struct Model {
    pub body: Range<usize>,
    pub rows: Vec<Statement>,
}

pub fn capture(s: &str) -> Result<Model, String> {
    structurizr_dsl::parser::parse_to_ast(s).map_err(|e| e.to_string())?;
    let tokens = Lexer::new(s).tokenize().map_err(|e| e.to_string())?;
    let mut bytes = Vec::with_capacity(s.len() + 1);
    let mut lines = vec![0];
    for (i, c) in s.char_indices() {
        bytes.push(i);
        if c == '\n' {
            lines.push(bytes.len());
        }
    }
    bytes.push(s.len());
    let mut index = Index::default();
    for token in tokens {
        // Lexer locations are one-based character counts. Token lengths can
        // refer to decoded strings, so use starts of delimiter tokens.
        let loc = token.location;
        let at = lines
            .get(loc.line - 1)
            .and_then(|offset| bytes.get(offset + loc.column - 1))
            .copied()
            .ok_or("Invalid workspace source location.")?;
        index.push(s, token.kind, at)?;
    }
    index.model(s)
}

#[derive(Default)]
struct Index {
    rows: Vec<Statement>,
    stack: Vec<usize>,
    start: Option<usize>,
}

impl Index {
    fn push(&mut self, s: &str, kind: TokenKind, at: usize) -> Result<(), String> {
        use TokenKind::*;
        if !matches!(kind, OpenBrace | CloseBrace | Comment | Newline | Eof) {
            self.start.get_or_insert(at);
            return Ok(());
        }
        if let Some(start) = self.start.take() {
            self.rows.push(Statement {
                head: start..start + s[start..at].trim_end().len(),
                body: None,
            });
        }
        match kind {
            OpenBrace => {
                let i = self
                    .rows
                    .len()
                    .checked_sub(1)
                    .ok_or("Missing scope name.")?;
                if self.rows[i].body.replace(at + 1..at + 1).is_some() {
                    return Err("Ambiguous scope declaration.".into());
                }
                self.stack.push(i);
            }
            CloseBrace => {
                let i = self.stack.pop().ok_or("Unexpected closing brace.")?;
                self.rows[i].body.as_mut().unwrap().end = at;
            }
            _ => {}
        }
        Ok(())
    }

    fn model(self, s: &str) -> Result<Model, String> {
        let mut models = self
            .rows
            .iter()
            .filter(|row| s[row.head.clone()].eq_ignore_ascii_case("model"))
            .filter_map(|row| row.body.clone());
        let body = models
            .next()
            .ok_or("Add a model block to this workspace.")?;
        if models.next().is_some() {
            return Err("Use Source for multiple model blocks.".into());
        }
        let rows = self
            .rows
            .into_iter()
            .filter(|r| body.contains(&r.head.start))
            .collect();
        Ok(Model { body, rows })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_byte_ranges_exclude_comments_and_views() {
        let s = "workspace \"Δ\" {\r\n  /* model { */ model  {\r\n    a = softwareSystem \"Test }\" { b = container \"Écran\" } // }\r\n  }\r\n  views { systemLandscape \"Index\" { include * } }\r\n}";
        let model = capture(s).unwrap();
        assert_eq!(model.rows.len(), 2);
        assert_eq!(&s[model.rows[1].head.clone()], "b = container \"Écran\"");
        assert_eq!(
            &s[model.rows[0].body.clone().unwrap()],
            " b = container \"Écran\" "
        );
        assert!(s[model.body.end..].starts_with("}\r\n  views"));
    }
}
