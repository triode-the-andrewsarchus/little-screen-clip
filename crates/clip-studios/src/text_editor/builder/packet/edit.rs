//! Mermaid packet addresses form one continuous stream. Recalculate the
//! affected absolute endpoints on the same draft as the field operation.
//! The native worker then checks the full packet and its rendered output.
use super::*;
use source::{Field, LIMIT, MAX_BITS, MAX_FIELDS};

#[derive(Debug, Clone)]
pub(super) struct NewField {
    pub name: String,
    pub width: usize,
    pub relative: bool,
}

pub(super) enum Edit {
    Title(String),
    Describe(NewField),
    Width(usize),
    Boundary(usize),
    Move(usize),
    Insert(usize, NewField),
    Split(NewField),
    Join,
    Remove,
    Option(settings::OptionEdit),
}

type Patch = (Range<usize>, String);
type ResultOf<T> = Result<T, &'static str>;

struct Part<'a> {
    from: &'a Field,
    width: usize,
    relative: bool,
}

struct Plan<'a> {
    parts: Vec<Part<'a>>,
    extra: Option<(usize, NewField)>,
}

const INVALID: &str = "Select a packet field.";
const SIZE: &str = "Keep at least one bit in each field.";

impl Document {
    pub fn change(&self, i: usize, edit: Edit) -> ResultOf<(String, usize)> {
        let mut plan = Plan {
            parts: self
                .fields
                .iter()
                .map(|f| Part {
                    from: f,
                    width: f.bits.len(),
                    relative: f.relative,
                })
                .collect(),
            extra: None,
        };
        let mut changes = Vec::new();
        let next = match edit {
            Edit::Title(text) => return Ok((text, i)),
            Edit::Option(key) => return Ok((self.layout.change(&self.source, key)?, i)),
            Edit::Describe(field) => {
                let f = self.fields.get(i).ok_or(INVALID)?;
                if f.label != field.name {
                    let quote = self.source.as_bytes()[f.caption.start - 1] as char;
                    changes.push((f.caption.clone(), escape(&field.name, quote)?));
                }
                plan.parts[i].relative = field.relative;
                plan.arrange(i, f, Edit::Width(field.width))?
            }
            Edit::Insert(at, field) => plan.add(at, field)?,
            _ => {
                let f = self.fields.get(i).ok_or(INVALID)?;
                plan.arrange(i, f, edit)?
            }
        };
        Ok((plan.write(self, changes)?, next))
    }
}

impl Plan<'_> {
    fn add(&mut self, at: usize, field: NewField) -> ResultOf<usize> {
        if self.parts.len() >= MAX_FIELDS || at > self.parts.len() || field.width > MAX_BITS {
            return Err(LIMIT);
        }
        if field.width == 0 {
            return Err(SIZE);
        }
        self.extra = Some((at, field));
        Ok(at)
    }

    fn arrange(&mut self, i: usize, f: &Field, edit: Edit) -> ResultOf<usize> {
        match edit {
            Edit::Width(width) if (1..=MAX_BITS).contains(&width) => self.parts[i].width = width,
            Edit::Width(_) => return Err(SIZE),
            Edit::Boundary(at) => self.balance(i, at)?,
            Edit::Move(to) if to < self.parts.len() => {
                let field = self.parts.remove(i);
                self.parts.insert(to, field);
                return Ok(to);
            }
            Edit::Split(field) => {
                if field.width >= f.bits.len() {
                    return Err(SIZE);
                }
                self.parts[i].width -= field.width;
                return self.add(i + 1, field);
            }
            Edit::Join if i + 1 < self.parts.len() => {
                let extra = self.parts[i + 1].width;
                self.parts[i].width += extra;
                self.parts[i + 1].width = 0;
            }
            Edit::Remove if self.parts.len() > 1 => {
                self.parts[i].width = 0;
                return Ok(i.min(self.parts.len() - 2));
            }
            Edit::Remove => return Err("Keep one field in the packet."),
            _ => return Err(INVALID),
        }
        Ok(i)
    }

    fn balance(&mut self, index: usize, bit: usize) -> ResultOf<()> {
        let start = self.parts[index].from.bits.start;
        let end = self.parts.get(index + 1).ok_or(INVALID)?.from.bits.end;
        if bit <= start || bit >= end {
            return Err(SIZE);
        }
        self.parts[index].width = bit - start;
        self.parts[index + 1].width = end - bit;
        Ok(())
    }

    fn write(self, doc: &Document, mut changes: Vec<Patch>) -> ResultOf<String> {
        let s = &doc.source;
        let mut bit = 0;
        let mut added = None;
        for (i, part) in self.parts.iter().enumerate() {
            if let Some((at, field)) = &self.extra
                && i == *at
            {
                added = Some(field.line(doc, i, bit)?);
                bit += field.width;
            }
            let dest = &doc.fields[i];
            if part.width == 0 {
                changes.push(removal(s, dest));
                continue;
            }
            if let Some(patch) = part.write(s, dest, bit) {
                changes.push(patch);
            }
            bit += part.width;
        }
        if let Some((at, field)) = self.extra
            && at == self.parts.len()
        {
            added = Some(field.line(doc, at, bit)?);
            bit += field.width;
        }
        if bit > MAX_BITS {
            return Err(LIMIT);
        }
        // A new line can start exactly where a following field's address
        // changes. Apply the existing field first at that shared offset.
        changes.extend(added);
        Ok(patches(s, changes))
    }
}

impl Part<'_> {
    fn write(&self, s: &str, dest: &Field, first: usize) -> Option<Patch> {
        let f = self.from;
        let same = self.relative == f.relative
            && self.width == f.bits.len()
            && (self.relative || first == f.bits.start);
        let position = f.statement.start..f.number.end;
        if f.line == dest.line {
            return (!same).then(|| (position, self.address(s, first)));
        }
        let body = |field: &Field| {
            let line = field.line.clone();
            line.start..line.start + s[line].trim_end_matches(['\r', '\n']).len()
        };
        let mut moved = s[body(f)].to_owned();
        if !same {
            let local = position.start - f.line.start..position.end - f.line.start;
            moved.replace_range(local, &self.address(s, first));
        }
        Some((body(dest), moved))
    }

    fn address(&self, s: &str, first: usize) -> String {
        let f = self.from;
        let raw = &s[f.number.clone()];
        if self.relative && f.relative {
            let prefix = &s[f.statement.start..f.number.start];
            return format!("{prefix}{}", self.width);
        }
        if !self.relative
            && let Some((left, right)) = raw.split_once('-')
        {
            let gap = &left[left.trim_end().len()..];
            let tail = &right[..right.len() - right.trim_start().len()];
            return format!("{first}{gap}-{tail}{}", first + self.width - 1);
        }
        address(first, self.width, self.relative)
    }
}

fn address(first: usize, width: usize, relative: bool) -> String {
    if relative {
        format!("+{width}")
    } else if width == 1 {
        first.to_string()
    } else {
        format!("{first}-{}", first + width - 1)
    }
}

fn removal(s: &str, f: &Field) -> Patch {
    let remove = if s[f.statement.end..f.line.end].trim().is_empty() {
        f.line.clone()
    } else {
        // Keep an inline note, including its indentation.
        f.statement.clone()
    };
    (remove, String::new())
}

impl NewField {
    fn line(&self, doc: &Document, at: usize, first: usize) -> ResultOf<Patch> {
        let s = &doc.source;
        let anchor = at
            .checked_sub(1)
            .and_then(|i| doc.fields.get(i))
            .or(doc.fields.first());
        let indent = anchor.map_or("    ", |f| &s[f.line.start..f.statement.start]);
        let position = address(first, self.width, self.relative);
        let name = escape(&self.name, '"')?;
        let line = format!(r#"{indent}{position}: "{name}""#);
        let offset = doc
            .fields
            .get(at)
            .map_or_else(|| anchor.map_or(s.len(), |f| f.line.end), |f| f.line.start);
        let nl = newline(s);
        let inserted = if offset > 0 && !s[..offset].ends_with('\n') {
            format!("{nl}{line}")
        } else {
            format!("{line}{nl}")
        };
        Ok((offset..offset, inserted))
    }
}

fn escape(name: &str, quote: char) -> ResultOf<String> {
    if name
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err("Use a label without control characters.");
    }
    Ok(name
        .replace('\\', "\\\\")
        .replace(quote, &format!("\\{quote}"))
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t"))
}
