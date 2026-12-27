//! Read fields in place. Unwritten labels have an insertion point in the
//! existing statement so adding one retains semicolons, spacing and spelling.
use super::*;
use regex::Regex;
use std::sync::LazyLock;

static IF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:if|elseif)\s*\((.*?)\)\s*(?:then|is)()\s*(?:\((.*)\))?\s*(?:then)?$").unwrap()
});
static LOOP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:repeat\s+)?while\s*\((.*?)\)()(?:\s*(?:is|equals?)\s*\((.*?)\))?()(?:\s*not\s*\((.*?)\))?$").unwrap()
});
static NAMED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:switch|case)\s*\((.*)\)$").unwrap());
static OPTIONAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:end\s*while|while\s*end|else)()(?:\s*\((.*)\))?$").unwrap());

struct Args<'a> {
    parts: regex::Captures<'a>,
    base: usize,
}

impl<'a> Args<'a> {
    fn read(line: &Line<'a>, pattern: &Regex) -> Result<Self, &'static str> {
        let parts = pattern
            .captures(line.text)
            .ok_or("Unsupported condition or label")?;
        Ok(Self {
            parts,
            base: line.start,
        })
    }

    fn field(&self, index: usize, name: &'static str) -> Field {
        let part = self.parts.get(index).unwrap();
        Field::new(name, self.base + part.start()..self.base + part.end())
    }

    fn optional(&self, index: usize, name: &'static str, prefix: &'static str) -> Field {
        if self.parts.get(index).is_some() {
            return self.field(index, name);
        }
        let mut slot = self.field(index - 1, name);
        slot.prefix = Some(prefix);
        slot
    }
}

impl Line<'_> {
    pub(super) fn decision(&self) -> Result<Vec<Field>, &'static str> {
        let args = Args::read(self, &IF)?;
        Ok(vec![
            args.field(1, "Condition"),
            args.optional(3, "Label", " ("),
        ])
    }

    pub(super) fn cycle(&self, post: bool) -> Result<Vec<Field>, &'static str> {
        let args = Args::read(self, &LOOP)?;
        let mut fields = vec![
            args.field(1, "Condition"),
            args.optional(3, "Repeat", " is ("),
        ];
        if post {
            fields.push(args.optional(5, "Exit", " not ("));
        } else if args.parts.get(5).is_some() {
            return Err("Put the exit label on endwhile");
        }
        Ok(fields)
    }

    pub(super) fn optional(&self, name: &'static str) -> Result<Field, &'static str> {
        Ok(Args::read(self, &OPTIONAL)?.optional(2, name, " ("))
    }

    pub(super) fn named(&self, name: &'static str) -> Result<Field, &'static str> {
        Ok(Args::read(self, &NAMED)?.field(1, name))
    }

    pub(super) fn group(&self) -> Result<Field, &'static str> {
        let (_, name) = self
            .text
            .split_once(char::is_whitespace)
            .ok_or("Missing group name")?;
        let raw = name.trim_end_matches('{').trim();
        let label = raw
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(raw);
        if label.is_empty() || label.contains(['"', '#', '{', '}']) {
            return Err("Use Source for decorated groups");
        }
        let start = self.start + self.text.len() - name.len() + name.find(label).unwrap();
        Ok(Field::new("Group", start..start + label.len()))
    }

    pub(super) fn activity(&self) -> Result<(Field, appearance::Style), &'static str> {
        let marker = self.text.find(':').ok_or("Missing action marker")?;
        let end = self
            .text
            .match_indices(';')
            .find_map(|(i, _)| {
                let next = self.text[i + 1..].trim_start();
                (next.is_empty() || next.starts_with("<<") || next.starts_with("[[")).then_some(i)
            })
            .ok_or("Missing semicolon after action")?;
        if end <= marker {
            return Err("Use Source for this action style");
        }
        let text = &self.text[marker + 1..end];
        let first = self.start + end - text.trim_start().len();
        let span = first..first + text.trim().len();
        let style = appearance::Style::read(&self.text[end + 1..], self.start + self.text.len());
        Ok((Field::new("Action", span), style))
    }
}
