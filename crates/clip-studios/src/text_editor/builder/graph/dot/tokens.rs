//! The renderer's scanner handles comments, multiline strings and HTML.
//! Translate the scanner’s physical line and scalar columns to UTF-8 offsets.
use super::*;
use clip_diagrams::diagram::graphviz_source::{Lexer, ScanState, Token};

pub(super) use clip_diagrams::diagram::graphviz_source::TokenKind as Kind;

struct Word<'a> {
    kind: Kind<'a>,
    span: Range<usize>,
}

pub(super) struct Tokens<'a> {
    input: std::vec::IntoIter<Word<'a>>,
    pub end: usize,
}

impl<'a> Tokens<'a> {
    pub fn scan(s: &'a str) -> Result<Self, String> {
        if s.len() > 256 * 1024 || s.contains('\0') {
            return Err("Use Source for a DOT document with NULs or over 256 KiB.".into());
        }
        // Locations advance monotonically. Follow the scanner with a
        // single cursor instead of allocating a table for every scalar.
        let body = s.trim_start_matches('\u{feff}');
        let mut chars = body.chars();
        let mut position = (1, 1);
        let mut lexer = Lexer::new(body);
        let mut words = vec![];
        loop {
            let token = lexer.next_token().map_err(|e| e.to_string())?;
            while position != (token.line, token.col) {
                match chars.next().ok_or("DOT token outside the document.")? {
                    '\n' => position = (position.0 + 1, 1),
                    _ => position.1 += 1,
                }
            }
            let start = s.len() - chars.as_str().len();
            if token.kind == Kind::Eof {
                if token.state != ScanState::Initial || start != s.len() {
                    return Err("Check the end of the comment, string or graph.".into());
                }
                break;
            }
            if words.len() == 16_384 {
                return Err("Use Source for over 16,384 DOT tokens.".into());
            }
            let span = offsets(s, start, &token).ok_or("Check the DOT value or quoted text.")?;
            words.push(Word {
                kind: token.kind,
                span,
            });
        }
        Ok(Self {
            input: words.into_iter(),
            end: 0,
        })
    }

    pub fn peek(&self) -> &Kind<'a> {
        self.input
            .as_slice()
            .first()
            .map_or(&Kind::Eof, |t| &t.kind)
    }

    pub fn start(&self) -> usize {
        self.input
            .as_slice()
            .first()
            .map_or(self.end, |t| t.span.start)
    }

    pub fn eat(&mut self, kind: Kind<'a>) -> bool {
        if *self.peek() != kind {
            return false;
        }
        self.end = self.input.next().unwrap().span.end;
        true
    }

    pub fn need(&mut self, kind: Kind<'a>) -> Result<(), String> {
        if self.eat(kind) {
            Ok(())
        } else {
            Err(format!("Check DOT syntax near byte {}.", self.start()))
        }
    }

    pub fn atom(&mut self) -> Result<(Range<usize>, String), String> {
        let word = self
            .input
            .next()
            .ok_or("Missing a DOT identifier or value.")?;
        let value = match word.kind {
            Kind::Quoted(_) if *self.peek() == Kind::Plus => {
                return Err("Edit concatenated DOT strings in Source.".into());
            }
            Kind::Ident(v) | Kind::Quoted(v) | Kind::Html(v) => v.into_owned(),
            _ => {
                return Err(format!(
                    "Check the DOT name or value near byte {}.",
                    word.span.start
                ));
            }
        };
        self.end = word.span.end;
        Ok((word.span, value))
    }
}

fn offsets(s: &str, start: usize, token: &Token<'_>) -> Option<Range<usize>> {
    let end = match &token.kind {
        Kind::Quoted(_) => {
            let bytes = s.as_bytes();
            let mut i = start + 1;
            loop {
                match *bytes.get(i)? {
                    b'"' => break i + 1,
                    b'\\' => i += 2,
                    _ => i += 1,
                }
            }
        }
        Kind::Html(inner) => start + inner.len() + 2,
        _ => start + token.text.len(),
    };
    s.get(start..end).map(|_| start..end)
}
