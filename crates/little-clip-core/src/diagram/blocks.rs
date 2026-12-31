//! Source ranges for the BlockDiag family. Quoted delimiters, comments
//! and multiline options must never become extra graph elements.
//! All byte ranges refer to the original source passed to [`Document::read`].
//! The scanner finds statements for editing. Renderers must still check the
//! grammar and semantics of the particular dialect they support.
use super::{entry_line, source_newline};
use regex::Regex;
use std::{ops::Range, sync::LazyLock};

mod scan;

#[derive(Default)]
pub struct Document {
    pub sections: Vec<Section>,
    pub entries: Vec<Entry>,
}

#[derive(Default)]
pub struct Section {
    pub parent: usize,
    pub heading: Entry,
    pub body: Range<usize>,
}

#[derive(Default, Clone)]
pub struct Entry {
    pub owner: usize,
    pub span: Range<usize>,
    pub terms: Vec<Range<usize>>,
    pub options: Vec<Range<usize>>,
    pub append: Option<usize>,
}

pub fn content(s: &str, span: Range<usize>) -> Range<usize> {
    let raw = &s[span.clone()];
    for delimiter in ["\"\"\"", "'''", "\"", "'"] {
        if raw.starts_with(delimiter)
            && raw.ends_with(delimiter)
            && span.len() >= 2 * delimiter.len()
        {
            return span.start + delimiter.len()..span.end - delimiter.len();
        }
    }
    span
}

pub fn value(s: &str, r: Range<usize>) -> &str {
    &s[content(s, r)]
}

impl Entry {
    pub fn term<'a>(&self, s: &'a str, index: usize) -> Option<&'a str> {
        self.terms.get(index).map(|r| &s[r.clone()])
    }

    pub fn option(&self, s: &str, key: &str) -> Option<Range<usize>> {
        self.options.windows(3).rev().find_map(|group| {
            let [a, eq, b] = group else {
                return None;
            };
            (s[a.clone()].eq_ignore_ascii_case(key) && &s[eq.clone()] == "=").then(|| b.clone())
        })
    }

    pub fn assignment<'a>(&self, s: &'a str) -> Option<(&'a str, Range<usize>)> {
        let [key, eq, token] = self.terms.as_slice() else {
            return None;
        };
        (&s[eq.clone()] == "=").then(|| (&s[key.clone()], token.clone()))
    }

    pub fn removable(&self, s: &str) -> Range<usize> {
        let mut span = self.span.clone();
        let tail = &s[span.end..];
        if let Some(after) = tail.trim_start_matches([' ', '\t']).strip_prefix(';') {
            span.end = s.len() - after.len();
        }
        if let Some(line) = entry_line(s, span.clone())
            && s[span.end..line.end].trim().is_empty()
        {
            return line;
        }
        span
    }
}

impl Section {
    pub fn span(&self) -> Range<usize> {
        self.heading.span.start..self.body.end + 1
    }
    pub fn indent<'a>(&self, s: &'a str) -> &'a str {
        let before = &s[..self.heading.span.start];
        let prefix = before.rsplit_once('\n').map_or(before, |(_, line)| line);
        &prefix[..prefix.len() - prefix.trim_start().len()]
    }

    /// Insert just before the closing brace, on a fresh line for multiline
    /// sections. Keep the indentation of the first declaration if present.
    pub fn insertion(&self, s: &str, body: &str) -> (Range<usize>, String) {
        let end = self.body.end;
        let content = &s[self.body.clone()];
        let Some((before, last)) = content.rsplit_once('\n') else {
            return (end..end, format!(" {body} "));
        };
        let parent = self.indent(s);
        let prefix = before
            .lines()
            .skip(1)
            .find(|line| !line.trim().is_empty())
            .map(|line| &line[..line.len() - line.trim_start().len()])
            .filter(|w| w.len() > parent.len());
        let indent = prefix.map_or_else(|| format!("{parent}  "), str::to_owned);
        let nl = source_newline(s);
        let line = body
            .lines()
            .map(|line| format!("{indent}{line}{nl}"))
            .collect::<String>();
        if last.trim().is_empty() {
            let at = end - last.len();
            (at..at, line)
        } else {
            (end..end, format!("{nl}{line}{parent}"))
        }
    }
}

impl Document {
    pub fn read(s: &str) -> Result<Self, String> {
        scan::parse(s)
    }
    pub fn property(&self, s: &str, section: usize, key: &str) -> Option<Range<usize>> {
        self.entries
            .iter()
            .rev()
            .filter(|e| e.owner == section)
            .find_map(|entry| {
                let (k, range) = entry.assignment(s)?;
                k.eq_ignore_ascii_case(key).then_some(range)
            })
    }
    pub fn set(&self, s: &str, section: usize, key: &str, body: &str) -> String {
        let token = format!("\"{body}\"");
        let (range, text) = self
            .property(s, section, key)
            .map(|r| (r, token.clone()))
            .unwrap_or_else(|| self.sections[section].insertion(s, &format!("{key} = {token};")));
        let mut result = s.to_owned();
        result.replace_range(range, &text);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_quotes_crlf_and_partial_lines_remain_separate() {
        let s = "blockdiag {\r\n  // x -> z\r\n  a [label = \"say \\\"Hello\\\";}\"] b; # a;\r\n  group g { c [label='''line\n} 2''']; }\r\n}\r\n";
        let d = Document::read(s).unwrap();
        assert_eq!(d.sections.len(), 2);
        assert_eq!(d.entries.len(), 3);
        assert_eq!(
            value(s, d.entries[0].option(s, "label").unwrap()),
            "say \\\"Hello\\\";}"
        );
        assert_eq!(
            value(s, d.entries[2].option(s, "label").unwrap()),
            "line\n} 2"
        );
        assert_eq!(&s[d.entries[1].removable(s)], "b;");
        let changed = d.set(s, 0, "orientation", "portrait");
        assert!(changed.ends_with("  orientation = \"portrait\";\r\n}\r\n"));
    }
    #[test]
    fn malformed_blocks_and_excessive_nesting_do_not_become_slices() {
        for s in [
            "x",
            "blockdiag {",
            "diagram { a [label=\"unfinished]; }",
            "diagram { x[y=a }",
            "diagram {}}",
            "diagram {} diagram {}",
        ] {
            assert!(Document::read(s).is_err(), "{s}");
        }
        assert!(Document::read(&format!("{}{}", "{".repeat(40), "}".repeat(40))).is_err());
    }
}
