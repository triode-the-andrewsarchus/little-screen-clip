//! Parse declarations in place. The source can contain macros, path references,
//! comments and quoted delimiters. Never pass it to a preprocessor or dtc.
use super::{tree::Tree, *};
use std::iter::Peekable;
use std::str::Chars;

pub(super) fn parse(text: &str, ext: &str, cancel: &AtomicBool) -> Result<Report, String> {
    let mut tree = Tree::default();
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    let mut pending = String::new();
    while let Some(c) = chars.next() {
        if pending.len().is_multiple_of(4096) {
            check(cancel)?;
        }
        match c {
            '/' if chars.next_if_eq(&'/').is_some() => {
                chars.by_ref().find(|&c| c == '\n');
                pending.push(' ');
            }
            '/' if chars.next_if_eq(&'*').is_some() => {
                comment(&mut chars)?;
                pending.push(' ');
            }
            '#' if directive(&chars) => {
                note(&mut tree, &format!("#{}", line(&mut chars)));
            }
            '"' | '\'' => {
                let include = pending.trim_end().ends_with("/include/");
                quoted(c, &mut chars, &mut pending)?;
                if include {
                    note(&mut tree, pending.trim());
                    pending.clear();
                }
            }
            '{' if pending.ends_with('&') => quoted('}', &mut chars, &mut pending)?,
            '{' | '}' | ';' => {
                declaration(&mut tree, pending.trim(), c)?;
                pending.clear();
            }
            _ => pending.push(c),
        }
    }
    if !pending.trim().is_empty() {
        return Err("Unterminated device-tree declaration".into());
    }
    tree.finish(ext, cancel)
}

fn declaration(tree: &mut Tree, text: &str, delimiter: char) -> Result<(), String> {
    match delimiter {
        '{' => {
            tree.partial |= text.starts_with('&') || text.starts_with("/omit-if-no-ref/");
            tree.begin(text)
        }
        '}' if text.is_empty() => tree.end().map(|_| ()),
        '}' => Err("Missing property terminator".into()),
        _ if text.is_empty() || text == "/dts-v1/" => Ok(()),
        _ if text.starts_with('/') => {
            note(tree, text);
            Ok(())
        }
        _ => {
            let (name, value) = text.split_once('=').unwrap_or((text, "present"));
            tree.partial |= value.contains("/incbin/");
            if value.trim().is_empty() {
                return Err("Empty device-tree assignment".into());
            }
            tree.property(name.trim(), value.trim())
        }
    }
}

fn comment(chars: &mut Peekable<Chars<'_>>) -> Result<(), String> {
    while let Some(c) = chars.next() {
        if c == '*' && chars.next_if_eq(&'/').is_some() {
            return Ok(());
        }
    }
    Err("Unterminated device-tree comment".into())
}

fn quoted(end: char, chars: &mut Peekable<Chars<'_>>, pending: &mut String) -> Result<(), String> {
    pending.push(if end == '}' { '{' } else { end });
    while let Some(c) = chars.next() {
        pending.push(c);
        if c == end {
            return Ok(());
        }
        if c == '\\' {
            pending.push(chars.next().ok_or("Unterminated device-tree escape")?);
        }
    }
    Err("Unterminated device-tree string or reference".into())
}

fn directive(chars: &Peekable<Chars<'_>>) -> bool {
    // #address-cells and other # prefixed properties are not cpp directives.
    let word: String = chars
        .clone()
        .take_while(|c| c.is_ascii_alphabetic())
        .take(16)
        .collect();
    matches!(
        word.as_str(),
        "include"
            | "define"
            | "undef"
            | "ifdef"
            | "ifndef"
            | "if"
            | "else"
            | "endif"
            | "elif"
            | "pragma"
            | "line"
            | "error"
            | "warning"
    )
}

fn line(chars: &mut Peekable<Chars<'_>>) -> String {
    let mut out = String::new();
    for c in chars.by_ref() {
        if c == '\n' && !out.ends_with('\\') {
            break;
        }
        out.push(c);
    }
    out
}

fn note(tree: &mut Tree, text: &str) {
    tree.partial = true;
    if tree.notes.len() < 4096 {
        tree.notes.push('\n');
        tree.notes.extend(text.chars().take(512));
    }
}
