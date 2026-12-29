//! Ranges are relative to the immutable spec. Only serialize new keys and
//! values. In particular never round-trip a user's expressions or numbers.
use super::*;
use serde_json::value::RawValue;
use std::collections::BTreeMap;

pub(super) type Patch = (Range<usize>, String);

pub(super) fn quote(text: &str) -> String {
    serde_json::to_string(text).unwrap()
}

pub(super) struct Node {
    pub span: Range<usize>,
    kind: Kind,
}

enum Kind {
    Object(Vec<(String, usize, Node)>),
    Array(Vec<Node>),
    Text(String),
    Numeric(f64),
    Bool,
    Null,
}

impl Node {
    pub fn parse(s: &str) -> Result<Self, String> {
        let raw = serde_json::from_str::<&RawValue>(s.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("Check the chart JSON. {e}"))?;
        let root = Self::read(s, raw, 0, &mut 32_768).ok_or(
            "Use distinct property names and a chart with at most 32,768 values and 64 levels.",
        )?;
        if !root.object() {
            return Err("The chart specification should be a JSON object.".into());
        }
        Ok(root)
    }

    fn read(s: &str, raw: &RawValue, depth: usize, budget: &mut usize) -> Option<Self> {
        *budget = budget.checked_sub(1)?;
        if depth > 64 {
            return None;
        }
        let v = raw.get();
        let start = v.as_ptr() as usize - s.as_ptr() as usize;
        let span = start..start + v.len();
        let child = |r: &RawValue| Self::read(s, r, depth + 1, budget);
        let kind = match v.as_bytes()[0] {
            b'{' => Self::properties(s, v, start, child)?,
            b'[' => {
                let items: Vec<&RawValue> = serde_json::from_str(v).ok()?;
                Kind::Array(items.into_iter().map(child).collect::<Option<_>>()?)
            }
            b'"' => Kind::Text(serde_json::from_str(v).ok()?),
            b't' | b'f' => Kind::Bool,
            b'n' => Kind::Null,
            _ => Kind::Numeric(serde_json::from_str(v).ok()?),
        };
        Some(Self { span, kind })
    }

    fn properties(
        s: &str,
        v: &str,
        start: usize,
        mut child: impl FnMut(&RawValue) -> Option<Node>,
    ) -> Option<Kind> {
        let map: BTreeMap<String, &RawValue> = serde_json::from_str(v).ok()?;
        let mut pairs: Vec<_> = map.into_iter().collect();
        pairs.sort_unstable_by_key(|(_, val)| val.get().as_ptr());
        let mut previous = start + 1;
        let mut props = Vec::with_capacity(pairs.len());
        for (key, val) in pairs {
            let value = child(val)?;
            let between = &s[previous..value.span.start];
            let at = previous + between.find('"')?;
            // A repeated key would leave the earlier pair in this slice.
            let token = s[at..value.span.start].trim_end().strip_suffix(':')?;
            if serde_json::from_str::<String>(token).ok()? != key {
                return None;
            }
            previous = value.span.end;
            props.push((key, at, value));
        }
        Some(Kind::Object(props))
    }

    pub fn raw<'a>(&self, s: &'a str) -> &'a str {
        &s[self.span.clone()]
    }

    pub fn string(&self) -> Option<&str> {
        match &self.kind {
            Kind::Text(s) => Some(s),
            _ => None,
        }
    }

    pub fn number(&self) -> Option<f64> {
        match self.kind {
            Kind::Numeric(n) => Some(n),
            _ => None,
        }
    }

    pub fn boolean(&self) -> bool {
        matches!(self.kind, Kind::Bool)
    }

    pub fn object(&self) -> bool {
        matches!(self.kind, Kind::Object(_))
    }

    pub fn items(&self) -> Option<&[Node]> {
        match &self.kind {
            Kind::Array(xs) => Some(xs),
            _ => None,
        }
    }

    pub fn elements(&self, key: &str) -> &[Node] {
        self.get(key).and_then(Node::items).unwrap_or_default()
    }

    pub fn props(&self) -> &[(String, usize, Node)] {
        match &self.kind {
            Kind::Object(props) => props,
            _ => &[],
        }
    }

    pub fn get(&self, key: &str) -> Option<&Node> {
        self.props()
            .iter()
            .find(|(k, ..)| k == key)
            .map(|(_, _, v)| v)
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        self.get(key)?.string()
    }

    pub fn patch(&self, value: impl Into<String>) -> Patch {
        (self.span.clone(), value.into())
    }

    fn delimiter(&self, s: &str, first: usize) -> String {
        let space = &s[self.span.start + 1..first];
        if space.contains('\n') && space.trim().is_empty() {
            format!(",{space}")
        } else {
            ", ".into()
        }
    }

    pub fn append(&self, s: &str, value: &str) -> Option<Patch> {
        let items = self.items()?;
        let Some(last) = items.last() else {
            let pos = self.span.start + 1;
            return Some((pos..pos, value.into()));
        };
        let sep = self.delimiter(s, items[0].span.start);
        Some((last.span.end..last.span.end, format!("{sep}{value}")))
    }

    pub fn remove_index(&self, i: usize) -> Option<Patch> {
        let rows = self.items()?;
        let span = rows.get(i)?.span.clone();
        Some(removal(span, i, rows.len(), |n| rows[n].span.clone()))
    }

    pub fn rename(&self, s: &str, old: &str, new: &str) -> Option<Patch> {
        let (_, start, value) = self.props().iter().find(|(key, ..)| key == old)?;
        let end = s[*start..value.span.start].rfind('"')? + start + 1;
        Some((*start..end, quote(new)))
    }

    pub fn remove(&self, key: &str) -> Option<Patch> {
        let p = self.props();
        let i = p.iter().position(|(k, ..)| k == key)?;
        let range = |i: usize| p[i].1..p[i].2.span.end;
        Some(removal(range(i), i, p.len(), range))
    }

    pub fn set(&self, s: &str, key: &str, raw: impl Into<String>) -> Option<Patch> {
        self.set_many(s, &[(key, raw.into())])
    }

    pub fn set_many(&self, s: &str, values: &[(&str, String)]) -> Option<Patch> {
        self.update(s, values, None)
    }

    pub fn update(
        &self,
        s: &str,
        values: &[(&str, String)],
        remove: Option<&str>,
    ) -> Option<Patch> {
        if !self.object() {
            return None;
        }
        let mut changes: Vec<_> = remove
            .and_then(|key| self.remove(key))
            .into_iter()
            .collect();
        let mut add = vec![];
        for (key, raw) in values {
            if let Some(node) = self.get(key) {
                changes.push(node.patch(raw));
            } else {
                add.push(format!("{}: {raw}", quote(key)));
            }
        }
        let props = self.props();
        if !add.is_empty() {
            let (at, value) = if let Some((_, _, last)) = props.last() {
                let sep = self.delimiter(s, props[0].1);
                (last.span.end, format!("{sep}{}", add.join(&sep)))
            } else {
                (self.span.start + 1, add.join(", "))
            };
            changes.push((at..at, value));
        }
        if changes.len() == 1 {
            return changes.pop();
        }
        Some(self.patch(self.changed(s, changes)))
    }

    pub fn changed(&self, s: &str, mut edits: Vec<Patch>) -> String {
        for (range, _) in &mut edits {
            range.start -= self.span.start;
            range.end -= self.span.start;
        }
        patches(self.raw(s), edits)
    }
}

fn removal(
    mut span: Range<usize>,
    i: usize,
    len: usize,
    range: impl Fn(usize) -> Range<usize>,
) -> Patch {
    if i > 0 {
        span.start = range(i - 1).end;
    } else if len > 1 {
        span.end = range(1).start;
    }
    (span, String::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escaped_keys_and_simultaneous_additions_preserve_bytes() {
        let s = "\u{feff}{\r\n  \"\\u03b8\":1.00e0,\r\n  \"f\":\"datum.m * 2\"\r\n}\n";
        let root = Node::parse(s).unwrap();
        let patch = root
            .set_many(
                s,
                &[
                    ("θ", "2".into()),
                    ("ax\"is", "true".into()),
                    ("y", "[]".into()),
                ],
            )
            .unwrap();
        let after = patches(s, vec![patch]);
        assert_eq!(
            after,
            s.replace("1.00e0", "2")
                .replace("\r\n}", ",\r\n  \"ax\\\"is\": true,\r\n  \"y\": []\r\n}")
        );
        assert!(Node::parse(r#"{"a":1,"a":2}"#).is_err());
    }
}
