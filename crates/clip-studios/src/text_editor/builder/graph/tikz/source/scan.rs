//! Skip comments and take groups as units. Never index the contents of
//! a macro definition, loop body, label or coordinate expression as commands.
use std::ops::Range;

pub(super) struct Token {
    pub kind: u8,
    pub span: Range<usize>,
}
impl Token {
    pub fn inner(&self) -> Range<usize> {
        self.span.start + 1..self.span.end - 1
    }
}

pub(super) struct Tokens<'a> {
    s: &'a str,
    pos: usize,
}
impl<'a> Tokens<'a> {
    pub fn new(s: &'a str) -> Self {
        Self {
            s,
            pos: s.len() - s.trim_start_matches('\u{feff}').len(),
        }
    }
    fn byte(&self) -> Option<u8> {
        self.s.as_bytes().get(self.pos).copied()
    }
    fn space(&mut self) {
        while let Some(b) = self.byte() {
            match b {
                b'%' => self.comment(),
                b if b.is_ascii_whitespace() => self.pos += 1,
                _ => break,
            }
        }
    }
    fn comment(&mut self) {
        self.pos += self.s[self.pos..]
            .find('\n')
            .unwrap_or_else(|| self.s.len() - self.pos);
    }
    fn escape(&mut self) {
        self.pos += 1;
        let start = self.pos;
        while self
            .byte()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'@')
        {
            self.pos += 1;
        }
        if self.pos == start
            && let Some(c) = self.s[start..].chars().next()
        {
            self.pos += c.len_utf8();
        }
    }
    fn grouped(&mut self, start: u8, end: u8) -> Option<()> {
        self.pos += 1;
        let mut depth = 1;
        let mut braces = 0;
        while let Some(b) = self.byte() {
            match b {
                b'%' => {
                    self.comment();
                    continue;
                }
                b'\\' => {
                    self.escape();
                    continue;
                }
                b'{' if start != b'{' => braces += 1,
                b'}' if start != b'{' => braces -= 1,
                _ if braces > 0 => {}
                _ if b == start => depth += 1,
                _ if b == end => depth -= 1,
                _ => {}
            }
            self.pos += 1;
            if depth == 0 {
                return Some(());
            }
        }
        None
    }

    pub fn group(&mut self, kind: u8) -> Option<Range<usize>> {
        self.space();
        if self.byte() != Some(kind) {
            return None;
        }
        Some(self.next()?.inner())
    }

    pub fn next(&mut self) -> Option<Token> {
        self.space();
        let start = self.pos;
        let byte = self.byte()?;
        match byte {
            b'\\' => self.escape(),
            b'[' => self.grouped(b'[', b']')?,
            b'{' => self.grouped(b'{', b'}')?,
            b'(' => self.grouped(b'(', b')')?,
            b';' => self.pos += 1,
            _ => {
                self.pos += 1;
                while self.byte().is_some_and(|c| {
                    !matches!(c, b'[' | b'{' | b'(' | b'%' | b';' | b'\\')
                        && !c.is_ascii_whitespace()
                }) {
                    self.pos += 1;
                }
            }
        }
        Some(Token {
            kind: byte,
            span: start..self.pos,
        })
    }
}
