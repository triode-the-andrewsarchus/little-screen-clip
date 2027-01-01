//! Line and log statistics from complete bounded snapshots. A large file still
//! gets its language and BOM but a prefix is never presented as a total.
mod code;
mod structure;
use super::{Field, Input, Ordering, Summary, prefix};
use little_clip_core::syntax;
use std::borrow::Cow;
use unicode_width::UnicodeWidthStr;

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    const CAP: u64 = 4 << 20;
    let complete = input.file.metadata().map_err(|e| e.to_string())?.len() <= CAP;
    let bytes = prefix(input.file, if complete { CAP as usize } else { 8192 })?;
    let (encoding, skip) = encoding(&bytes);
    out.flag(Field::Bom, skip > 0);
    if complete || skip > 0 {
        out.text(Field::Encoding, encoding);
    }
    let Some(text) = decode(&bytes[skip..], encoding) else {
        return Ok(());
    };
    let sample = &text[..text.floor_char_boundary(8192.min(text.len()))];
    let extension = if input.ext.is_empty() {
        input
            .entry
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .trim_start_matches('.')
    } else {
        input.ext
    };
    let language = syntax::detect_language(sample, Some(extension));
    out.text(Field::Language, syntax::language_display_name(language));
    out.flag(
        Field::HasShebang,
        sample.starts_with("#!") && !sample.starts_with("#!["),
    );
    if !complete {
        return Ok(());
    }
    let mut shape = Shape::default();
    let mut logs = (input.ext == "log").then(Log::default);
    let text = normalize(text, out);
    for (i, line) in text.lines().enumerate() {
        if i % 256 == 0 && input.cancel.load(Ordering::Relaxed) {
            return Err("Text scan cancelled".into());
        }
        shape.line(line);
        if let Some(log) = &mut logs {
            log.line(line);
        }
    }
    shape.report(out);
    structure::inspect(&text, language, input.wants(&[Field::SchemaCheck]), out);
    if input.wants(&[
        Field::CodeLines,
        Field::CommentLines,
        Field::CodeMarkers,
        Field::Complexity,
        Field::Functions,
        Field::TypeDecls,
        Field::Exports,
        Field::Tests,
        Field::Assertions,
        Field::Imports,
        Field::DocRatio,
    ]) {
        code::analyze(&text, language, input.cancel, out);
    }
    if let Some(log) = logs {
        log.report(out);
    }
    Ok(())
}

fn encoding(bytes: &[u8]) -> (&'static str, usize) {
    match bytes {
        [0xff, 0xfe, 0, 0, ..] => ("UTF-32LE", 4),
        [0, 0, 0xfe, 0xff, ..] => ("UTF-32BE", 4),
        [0xff, 0xfe, ..] => ("UTF-16LE", 2),
        [0xfe, 0xff, ..] => ("UTF-16BE", 2),
        [0xef, 0xbb, 0xbf, ..] => ("UTF-8", 3),
        _ if bytes.is_ascii() => ("ASCII", 0),
        _ if str::from_utf8(bytes).is_ok() => ("UTF-8", 0),
        _ => ("8-bit", 0),
    }
}

fn decode<'a>(bytes: &'a [u8], encoding: &str) -> Option<Cow<'a, str>> {
    let le = encoding.ends_with("LE");
    let text = match encoding {
        "UTF-16LE" | "UTF-16BE" if bytes.len().is_multiple_of(2) => {
            let words = bytes.as_chunks::<2>().0.iter().map(|&w| {
                if le {
                    u16::from_le_bytes(w)
                } else {
                    u16::from_be_bytes(w)
                }
            });
            Cow::Owned(
                char::decode_utf16(words)
                    .collect::<Result<String, _>>()
                    .ok()?,
            )
        }
        "UTF-32LE" | "UTF-32BE" if bytes.len().is_multiple_of(4) => Cow::Owned(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&w| {
                    char::from_u32(if le {
                        u32::from_le_bytes(w)
                    } else {
                        u32::from_be_bytes(w)
                    })
                })
                .collect::<Option<String>>()?,
        ),
        "8-bit" => Cow::Owned(bytes.iter().copied().map(char::from).collect()),
        "ASCII" | "UTF-8" => Cow::Borrowed(str::from_utf8(bytes).ok()?),
        _ => return None,
    };
    (!text.contains('\0')).then_some(text)
}

fn normalize<'a>(text: Cow<'a, str>, out: &mut Summary) -> Cow<'a, str> {
    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count() - crlf;
    let cr = text.matches('\r').count() - crlf;
    out.text(
        Field::Endings,
        match (crlf, lf, cr) {
            (0, 0, 0) => "None",
            (0, 0, _) => "CR",
            (0, _, 0) => "LF",
            (_, 0, 0) => "CRLF",
            _ => "Mixed",
        },
    );
    if cr + crlf == 0 {
        text
    } else {
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    }
}

#[derive(Default)]
struct Shape {
    lines: usize,
    blank: usize,
    longest: usize,
    words: usize,
    tabs: bool,
    spaces: bool,
    prev: usize,
    steps: [u32; 9],
}
impl Shape {
    fn line(&mut self, line: &str) {
        self.lines += 1;
        self.longest = self.longest.max(columns(line));
        if line.trim().is_empty() {
            self.blank += 1;
            return;
        }
        self.words += line.split_whitespace().count();
        let indent = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
        self.tabs |= indent.contains('\t');
        self.spaces |= indent.contains(' ');
        if let Some(step) = indent.len().checked_sub(self.prev)
            && step != 0
            && let Some(count) = self.steps.get_mut(step)
        {
            *count += 1
        }
        self.prev = indent.len();
    }
    fn report(self, out: &mut Summary) {
        out.number(Field::Lines, self.lines);
        out.number(Field::NonBlank, self.lines - self.blank);
        out.number(Field::Blank, self.blank);
        out.number(Field::MaxColumns, self.longest);
        out.words(self.words);
        out.text(
            Field::IndentStyle,
            match (self.tabs, self.spaces) {
                (true, true) => "Mixed",
                (true, false) => "Tabs",
                (false, true) => "Spaces",
                _ => "None",
            },
        );
        if !self.tabs
            && let Some(step) = self.steps.iter().copied().max().filter(|n| *n > 0)
            && let Some(size) = self.steps.iter().position(|&n| n == step)
        {
            out.number(Field::IndentSize, size);
        }
    }
}

fn columns(line: &str) -> usize {
    let mut segments = line.split('\t');
    let first = segments.next().unwrap_or("").width();
    segments.fold(first, |n, part| n + 8 - n % 8 + part.width())
}

#[derive(Default)]
struct Log {
    stamped: usize,
    levels: usize,
    warnings: usize,
    errors: usize,
    first: Option<chrono::NaiveDateTime>,
    last: Option<chrono::NaiveDateTime>,
    zones: u8,
}
impl Log {
    fn line(&mut self, line: &str) {
        let line = line[..line.floor_char_boundary(line.len().min(256))]
            .trim_start_matches(['[', ' ', '\t']);
        let (level, when) = log_header(line);
        match level {
            Some("error") => self.errors += 1,
            Some("warning") => self.warnings += 1,
            _ => {}
        }
        self.levels += usize::from(level.is_some());
        if let Some((stamp, zone)) = when {
            self.zones |= zone;
            self.stamped += 1;
            self.first = Some(self.first.map_or(stamp, |t| t.min(stamp)));
            self.last = Some(self.last.map_or(stamp, |t| t.max(stamp)));
        }
    }
    fn report(self, out: &mut Summary) {
        if self.stamped == 0 && self.levels == 0 {
            return;
        }
        out.number(
            Field::LogEntries,
            if self.stamped > 0 {
                self.stamped
            } else {
                self.levels
            },
        );
        out.number(Field::Warnings, self.warnings);
        out.number(Field::Errors, self.errors);
        for (field, stamp) in [(Field::FirstLog, self.first), (Field::LastLog, self.last)] {
            if let Some(stamp) = stamp {
                match self.zones {
                    1 => out.timestamp(field, stamp.and_utc()),
                    2 => out.recorded(field, &format!("{stamp:?}")),
                    _ => {} // Floating and absolute clocks have no shared time base.
                }
            }
        }
    }
}

fn log_header(mut line: &str) -> (Option<&'static str>, Option<(chrono::NaiveDateTime, u8)>) {
    use chrono::{DateTime, NaiveDateTime};
    let mut when = None;
    if line.as_bytes().get(4) == Some(&b'-') {
        if let Ok((t, rest)) = DateTime::parse_and_remainder(line, "%+") {
            line = rest;
            when = Some((t.naive_utc(), 1));
        } else if let Ok((t, rest)) =
            NaiveDateTime::parse_and_remainder(line, "%Y-%m-%d %H:%M:%S%.f")
            && !rest.starts_with(['+', '-', 'Z'])
        {
            line = rest;
            when = Some((t, 2));
        }
    }
    let word = line
        .trim_start_matches([' ', ']', '[', '\t', ':', '-'])
        .split(|c: char| !c.is_ascii_alphabetic())
        .next()
        .unwrap_or("");
    let level = match word.to_ascii_lowercase().as_str() {
        "error" | "err" | "fatal" | "critical" | "panic" => Some("error"),
        "warning" | "warn" => Some("warning"),
        "debug" | "info" | "notice" | "trace" => Some("other"),
        _ => None,
    };
    (level, when)
}
