//! Spanned LaTeX math lexer. All spans are UTF-8 byte offsets into the tokenized slice.
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum TokenKind {
    Number(String),
    Ident(String),
    Command(String),
    Text { macro_name: String, body: String },
    Plus,
    Minus,
    Star,
    DoubleStar,
    Slash,
    Caret,
    Underscore,
    Prime(usize),
    Bang,
    Percent,
    Pipe,
    DoublePipe,
    Comma,
    Amp,
    RowSep,
    Eq,
    ColonEq,
    Lt,
    Gt,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    SetLBrace,
    SetRBrace,
    HashRef(String),
    Degree,
    DotDot,
    Other(char),
}

#[derive(Clone, Debug)]
pub(super) struct Token {
    pub kind: TokenKind,
    pub span: Range<usize>,
}

pub(super) struct LexResult {
    pub tokens: Vec<Token>,
    pub errors: Vec<(Range<usize>, String)>,
}

pub(super) fn tokenize(input: &str) -> LexResult {
    let bytes = input.as_bytes();
    let mut tokens = Vec::new();
    let mut errors = Vec::new();
    let mut i = 0usize;

    while i < input.len() {
        let ch = input[i..].chars().next().unwrap();
        let ch_len = ch.len_utf8();

        if ch.is_ascii_whitespace() {
            i += ch_len;
            continue;
        }
        if ch == '%' {
            while i < input.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        let start = i;
        match ch {
            '\\' => {
                i += 1;
                if i >= input.len() {
                    errors.push((start..i, "Trailing backslash".into()));
                    break;
                }
                let next = input[i..].chars().next().unwrap();
                match next {
                    '\\' => {
                        i += 1;
                        tokens.push(Token {
                            kind: TokenKind::RowSep,
                            span: start..i,
                        });
                    }
                    '{' => {
                        i += 1;
                        tokens.push(Token {
                            kind: TokenKind::SetLBrace,
                            span: start..i,
                        });
                    }
                    '}' => {
                        i += 1;
                        tokens.push(Token {
                            kind: TokenKind::SetRBrace,
                            span: start..i,
                        });
                    }
                    '|' => {
                        i += 1;
                        tokens.push(Token {
                            kind: TokenKind::DoublePipe,
                            span: start..i,
                        });
                    }
                    '%' => {
                        i += 1;
                        tokens.push(Token {
                            kind: TokenKind::Percent,
                            span: start..i,
                        });
                    }
                    c if !c.is_ascii_alphabetic() => {
                        i += c.len_utf8();
                        let name = c.to_string();
                        if !super::symbols::is_ignored_spacing_or_style(&name) {
                            tokens.push(Token {
                                kind: TokenKind::Command(name),
                                span: start..i,
                            });
                        }
                    }
                    _ => {
                        while i < input.len() && bytes[i].is_ascii_alphabetic() {
                            i += 1;
                        }
                        let name = &input[start + 1..i];
                        if matches!(
                            name,
                            "text"
                                | "mathrm"
                                | "operatorname"
                                | "mathit"
                                | "mathbf"
                                | "mathsf"
                                | "mbox"
                        ) {
                            let ws_end = skip_ascii_ws(input, i);
                            if ws_end < input.len()
                                && bytes[ws_end] == b'{'
                                && let Some((body, after)) = read_braced_text(input, ws_end)
                            {
                                i = after;
                                tokens.push(Token {
                                    kind: TokenKind::Text {
                                        macro_name: name.to_owned(),
                                        body,
                                    },
                                    span: start..i,
                                });
                                continue;
                            }
                        }
                        if !super::symbols::is_ignored_spacing_or_style(name) {
                            tokens.push(Token {
                                kind: TokenKind::Command(name.to_owned()),
                                span: start..i,
                            });
                        }
                    }
                }
            }
            '0'..='9' => {
                while i < input.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i < input.len()
                    && bytes[i] == b'.'
                    && !(i + 1 < input.len() && bytes[i + 1] == b'.')
                {
                    i += 1;
                    while i < input.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                consume_scientific_exponent(bytes, &mut i);
                tokens.push(Token {
                    kind: TokenKind::Number(input[start..i].to_owned()),
                    span: start..i,
                });
            }
            '.' => {
                if i + 1 < input.len() && bytes[i + 1] == b'.' {
                    i += 2;
                    tokens.push(Token {
                        kind: TokenKind::DotDot,
                        span: start..i,
                    });
                } else if i + 1 < input.len() && bytes[i + 1].is_ascii_digit() {
                    i += 1;
                    while i < input.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                    consume_scientific_exponent(bytes, &mut i);
                    tokens.push(Token {
                        kind: TokenKind::Number(input[start..i].to_owned()),
                        span: start..i,
                    });
                } else {
                    i += 1;
                    tokens.push(Token {
                        kind: TokenKind::Other('.'),
                        span: start..i,
                    });
                }
            }
            'a'..='z' | 'A'..='Z' => {
                while i < input.len() && bytes[i].is_ascii_alphabetic() {
                    i += 1;
                }
                tokens.push(Token {
                    kind: TokenKind::Ident(input[start..i].to_owned()),
                    span: start..i,
                });
            }
            '#' => {
                i += 1;
                let num_start = i;
                while i < input.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i == num_start {
                    errors.push((start..i, "Expected row number after '#'".into()));
                } else {
                    tokens.push(Token {
                        kind: TokenKind::HashRef(input[start..i].to_owned()),
                        span: start..i,
                    });
                }
            }
            '+' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::Plus,
                    span: start..i,
                });
            }
            '-' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::Minus,
                    span: start..i,
                });
            }
            '−' => {
                i += ch_len;
                tokens.push(Token {
                    kind: TokenKind::Minus,
                    span: start..i,
                });
            }
            '·' | '⋅' | '×' => {
                i += ch_len;
                tokens.push(Token {
                    kind: TokenKind::Star,
                    span: start..i,
                });
            }
            '*' => {
                if i + 1 < input.len() && bytes[i + 1] == b'*' {
                    i += 2;
                    tokens.push(Token {
                        kind: TokenKind::DoubleStar,
                        span: start..i,
                    });
                } else {
                    i += 1;
                    tokens.push(Token {
                        kind: TokenKind::Star,
                        span: start..i,
                    });
                }
            }
            '/' | '÷' => {
                i += ch_len;
                tokens.push(Token {
                    kind: TokenKind::Slash,
                    span: start..i,
                });
            }
            '^' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::Caret,
                    span: start..i,
                });
            }
            '_' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::Underscore,
                    span: start..i,
                });
            }
            '\'' | '′' | '″' | '‴' => {
                i += ch_len;
                let order = match ch {
                    '″' => 2,
                    '‴' => 3,
                    _ => 1,
                };
                tokens.push(Token {
                    kind: TokenKind::Prime(order),
                    span: start..i,
                });
            }
            '!' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::Bang,
                    span: start..i,
                });
            }
            '|' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::Pipe,
                    span: start..i,
                });
            }
            ',' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::Comma,
                    span: start..i,
                });
            }
            '&' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::Amp,
                    span: start..i,
                });
            }
            '=' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::Eq,
                    span: start..i,
                });
            }
            ':' if i + 1 < input.len() && bytes[i + 1] == b'=' => {
                i += 2;
                tokens.push(Token {
                    kind: TokenKind::ColonEq,
                    span: start..i,
                });
            }
            '<' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::Lt,
                    span: start..i,
                });
            }
            '>' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::Gt,
                    span: start..i,
                });
            }
            '(' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::LParen,
                    span: start..i,
                });
            }
            ')' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::RParen,
                    span: start..i,
                });
            }
            '[' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::LBracket,
                    span: start..i,
                });
            }
            ']' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::RBracket,
                    span: start..i,
                });
            }
            '{' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::LBrace,
                    span: start..i,
                });
            }
            '}' => {
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::RBrace,
                    span: start..i,
                });
            }
            '°' => {
                i += ch_len;
                tokens.push(Token {
                    kind: TokenKind::Degree,
                    span: start..i,
                });
            }
            'π' => {
                i += ch_len;
                tokens.push(Token {
                    kind: TokenKind::Command("pi".into()),
                    span: start..i,
                });
            }
            '∞' => {
                i += ch_len;
                tokens.push(Token {
                    kind: TokenKind::Command("infty".into()),
                    span: start..i,
                });
            }
            _ => {
                i += ch_len;
                tokens.push(Token {
                    kind: TokenKind::Other(ch),
                    span: start..i,
                });
            }
        }
    }

    LexResult { tokens, errors }
}

fn skip_ascii_ws(input: &str, mut i: usize) -> usize {
    let bytes = input.as_bytes();
    while i < input.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn consume_scientific_exponent(bytes: &[u8], i: &mut usize) {
    if *i < bytes.len() && matches!(bytes[*i], b'e' | b'E') {
        let mut j = *i + 1;
        if j < bytes.len() && matches!(bytes[j], b'+' | b'-') {
            j += 1;
        }
        if j < bytes.len() && bytes[j].is_ascii_digit() {
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            *i = j;
        }
    }
}

fn read_braced_text(input: &str, open_brace: usize) -> Option<(String, usize)> {
    let bytes = input.as_bytes();
    if bytes.get(open_brace) != Some(&b'{') {
        return None;
    }
    let mut depth = 0usize;
    let mut i = open_brace;
    while i < input.len() {
        let b = bytes[i];
        if b == b'\\' {
            i += 1;
            if i < input.len() {
                let c = input[i..].chars().next().unwrap();
                i += c.len_utf8();
            }
            continue;
        }
        if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some((input[open_brace + 1..i].to_owned(), i + 1));
            }
        }
        i += 1;
    }
    None
}
