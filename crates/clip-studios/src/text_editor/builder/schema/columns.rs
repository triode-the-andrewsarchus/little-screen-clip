//! The DBML parser owns the settings list, including each literal inside
//! its attribute. Keep the spelling of untouched settings and separators.
use super::*;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum DefaultKind {
    #[default]
    None,
    Text,
    Value,
    Expression,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Values {
    pub kind: DefaultKind,
    pub value: String,
    pub note: String,
}

#[derive(Default)]
pub(super) struct Column {
    pub bracket: Option<Range<usize>>,
    pub entries: Vec<Entry>,
    pub values: Values,
}

pub(super) struct Entry {
    pub span: Range<usize>,
    pub key: String,
    pub value: Option<Range<usize>>,
}

fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

type Wanted = Vec<(&'static str, String)>;

impl Values {
    pub fn validate(&self) -> Result<(), &'static str> {
        let value = self.value.trim();
        match self.kind {
            DefaultKind::Value if !scalar(value) => {
                Err("Enter a number, boolean, enum or null. Use Text for a string.")
            }
            DefaultKind::Expression
                if value.is_empty() || value.contains(['\x60', ';', '\n', '\r']) =>
            {
                Err("Enter one expression without backticks, such as now().")
            }
            _ => Ok(()),
        }
    }

    fn desired(&self, flags: Flags) -> Wanted {
        let mut out = flags
            .db()
            .into_iter()
            .map(|key| (key, String::new()))
            .collect::<Wanted>();
        let value = match self.kind {
            DefaultKind::Text => Some(quoted(&self.value)),
            DefaultKind::Expression => Some(format!("\x60{}\x60", self.value)),
            DefaultKind::Value => Some(self.value.trim().into()),
            DefaultKind::None => None,
        };
        if let Some(value) = value {
            out.push(("default", value));
        }
        if !self.note.is_empty() {
            out.push(("note", quoted(&self.note)));
        }
        out
    }

    pub fn suffix(&self, flags: Flags, target: Option<&str>) -> String {
        let mut settings = self.desired(flags);
        if let Some(key) = target {
            settings.push(("ref", format!("> {key}")));
        }
        if settings.is_empty() {
            return String::new();
        }
        format!(" [{}]", format_entries(settings).join(", "))
    }
}

fn scalar(value: &str) -> bool {
    value.parse::<f64>().is_ok_and(f64::is_finite) || value.split('.').all(edits::identifier)
}

fn format_entries(values: Wanted) -> Vec<String> {
    values
        .into_iter()
        .map(|(key, value)| {
            if value.is_empty() {
                key.to_owned()
            } else {
                format!("{key}: {value}")
            }
        })
        .collect()
}

impl Entry {
    fn rewrite(&self, s: &str, wanted: &mut Wanted, old: &Values, d: &Draft) -> Option<String> {
        let text = &s[self.span.clone()];
        let key = match self.key.as_str() {
            "primary key" => "pk",
            "pk" | "not null" | "unique" | "increment" | "default" | "note" => &self.key,
            "null" if d.flags.required => return None,
            _ => return Some(text.into()),
        };
        let unchanged = match key {
            "default" => old.kind == d.column.kind && old.value == d.column.value,
            "note" => old.note == d.column.note,
            _ => false,
        };
        let index = wanted.iter().position(|(name, _)| *name == key);
        if unchanged && index.is_none() {
            return Some(text.into());
        }
        let (_, next) = wanted.remove(index?);
        if let Some(range) = &self.value
            && !unchanged
        {
            let mut out = s[self.span.start..range.start].to_owned();
            out.push_str(&next);
            out.push_str(&s[range.end..self.span.end]);
            return Some(out);
        }
        Some(text.into())
    }
}

impl Column {
    pub fn patch(&self, s: &str, field: &Member, d: &Draft) -> Result<Option<Patch>, &'static str> {
        if self.values == d.column && field.flags == d.flags {
            return Ok(None);
        }
        if self.values.kind != d.column.kind || self.values.value != d.column.value {
            d.column.validate()?;
        }
        let at = field
            .typed
            .as_ref()
            .ok_or("Edit this field in Source.")?
            .end;
        let Some(range) = &self.bracket else {
            return Ok(Some((at..at, d.column.suffix(d.flags, None))));
        };
        let next = self
            .settings(s, range, d)
            .ok_or("Use Source for settings with comments or custom separators.")?;
        let start = if next.is_empty() && s[at..range.start].trim().is_empty() {
            at
        } else {
            range.start
        };
        Ok(Some((start..range.end, next)))
    }

    fn settings(&self, s: &str, bracket: &Range<usize>, d: &Draft) -> Option<String> {
        let mut wanted = d.column.desired(d.flags);
        let inner = bracket.start + 1..bracket.end - 1;
        let mut cursor = inner.start;
        let lead = &s[cursor..self.entries.first().map_or(inner.end, |e| e.span.start)];
        if !lead.trim().is_empty() {
            return None;
        }
        let mut next = String::new();
        for entry in &self.entries {
            let sep = s.get(cursor..entry.span.start)?;
            if cursor != inner.start && sep.trim() != "," {
                return None;
            }
            if let Some(text) = entry.rewrite(s, &mut wanted, &self.values, d) {
                next.push_str(if next.is_empty() { lead } else { sep });
                next.push_str(&text);
            }
            cursor = entry.span.end;
        }
        for text in format_entries(wanted) {
            next.push_str(if next.is_empty() { lead } else { ", " });
            next.push_str(&text);
        }
        let tail = &s[cursor..inner.end];
        if !matches!(tail.trim(), "" | ",") {
            return None;
        }
        Some(if next.is_empty() {
            String::new()
        } else {
            format!("[{next}{tail}]")
        })
    }
}
