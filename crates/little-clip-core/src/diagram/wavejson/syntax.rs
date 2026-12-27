//! Index the concrete parser's trivia once. All edits use disjoint byte ranges
//! in this revision, so adjacent comments and untouched literals survive.
use json_five::rt::parser::{JSONArrayValue, JSONKeyValuePair, JSONText, JSONValue};
use serde_json::Value;
use std::collections::BTreeMap;
use std::ops::Range;

#[derive(Default, Debug)]
pub(super) struct Syntax {
    pub span: Range<usize>,
    pub fields: BTreeMap<String, Self>,
    pub items: Vec<Self>,
    comma: Option<usize>,
}

impl Syntax {
    pub fn parse(source: &str) -> Result<Self, String> {
        let bare = source.trim_start_matches('\u{feff}');
        let ast = parse_syntax(bare)?;
        if ast.to_string() != bare {
            return Err("Use Source for JSON5 syntax that cannot round-trip exactly.".into());
        }
        let mut offset =
            source.len() - bare.len() + ast.context.ok_or("Missing document trivia")?.wsc.0.len();
        Self::index(&ast.value, &mut offset)
    }

    fn index(node: &JSONValue, offset: &mut usize) -> Result<Self, String> {
        let mut result = Self::default();
        let start = *offset;
        match node {
            JSONValue::JSONArray { values, context } => {
                *offset += 1 + context.as_ref().ok_or("Missing array trivia")?.wsc.0.len();
                result.items = values
                    .iter()
                    .map(|item| Self::element(item, offset))
                    .collect::<Result<_, _>>()?;
                *offset += 1;
            }
            JSONValue::JSONObject {
                key_value_pairs,
                context,
            } => {
                *offset += 1 + context.as_ref().ok_or("Missing object trivia")?.wsc.0.len();
                for pair in key_value_pairs {
                    result.member(pair, offset)?;
                }
                *offset += 1;
            }
            _ => *offset += node.to_string().len(),
        }
        result.span = start..*offset;
        Ok(result)
    }

    fn element(item: &JSONArrayValue, offset: &mut usize) -> Result<Self, String> {
        let wsc = &item.context.as_ref().ok_or("Missing item trivia")?.wsc;
        let mut child = Self::index(&item.value, offset)?;
        child.suffix(offset, &wsc.0, &wsc.1);
        Ok(child)
    }

    fn member(&mut self, pair: &JSONKeyValuePair, offset: &mut usize) -> Result<(), String> {
        let wsc = &pair.context.as_ref().ok_or("Missing field trivia")?.wsc;
        let token = pair.key.to_string();
        *offset += token.len() + 1 + wsc.0.len() + wsc.1.len();
        let mut child = Self::index(&pair.value, offset)?;
        child.suffix(offset, &wsc.2, &wsc.3);
        let key = decoded_key(&token)?;
        if self.fields.insert(key.clone(), child).is_some() {
            return Err(format!(
                "Duplicate {key} field. Resolve it in Source before editing."
            ));
        }
        Ok(())
    }

    fn suffix(&mut self, offset: &mut usize, before: &str, after: &Option<String>) {
        *offset += before.len();
        if let Some(trivia) = after {
            self.comma = Some(*offset);
            *offset += 1 + trivia.len();
        }
    }

    pub fn unwrap_group(&self, edits: &mut Edits) {
        let Range { start, end } = self.span;
        edits.push((start..start + 1, String::new()));
        self.remove(edits, 0..1);
        if let Some(pos) = self.items.last().and_then(|item| item.comma) {
            edits.push((pos..pos + 1, String::new()));
        }
        edits.push((end - 1..end, String::new()));
    }

    pub fn at(&self, path: &[usize]) -> &Self {
        path.iter().fold(self, |item, &index| &item.items[index])
    }

    /// Append just before the existing trailing comma / closing trivia.
    pub fn append(&self, edits: &mut Edits, value: String) {
        let last = self
            .items
            .last()
            .map(|child| child.span.end)
            .or_else(|| self.fields.values().map(|child| child.span.end).max());
        let tail = last.unwrap_or(self.span.start + 1);
        edits.push((
            tail..tail,
            if last.is_some() || edits.iter().any(|(span, _)| *span == (tail..tail)) {
                format!(", {value}")
            } else {
                value
            },
        ));
    }

    /// Insert at an array boundary, before the next item's leading trivia.
    pub fn insert(&self, edits: &mut Edits, at: usize, text: String) {
        if at == 0 && !self.items.is_empty() {
            let start = self.span.start + 1;
            edits.push((start..start, format!("{text}, ")));
        } else if at > 0 {
            let tail = self.items[at - 1].span.end;
            edits.push((tail..tail, format!(", {text}")));
        } else {
            self.append(edits, text);
        }
    }

    pub fn set(&self, edits: &mut Edits, key: &str, value: String) {
        if let Some(old) = self.fields.get(key) {
            edits.push((old.span.clone(), value));
        } else {
            self.append(edits, format!("\"{key}\": {value}"));
        }
    }

    pub fn set_string(&self, edits: &mut Edits, source: &str, key: &str, text: &str) {
        let original = self
            .fields
            .get(key)
            .map_or("", |node| &source[node.span.clone()]);
        self.set(edits, key, quote(original, text));
    }

    /// Remove array elements and only the necessary comma tokens. In
    /// particular, do not manufacture trailing commas in strict JSON.
    pub fn remove(&self, edits: &mut Edits, range: Range<usize>) {
        let first = range.start;
        let last = range.end;
        for child in &self.items[range] {
            edits.push((child.span.clone(), String::new()));
            if let Some(pos) = child.comma {
                edits.push((pos..pos + 1, String::new()));
            }
        }
        if last == self.items.len()
            && first > 0
            && let Some(pos) = self.items[first - 1].comma
        {
            edits.push((pos..pos + 1, String::new()));
        }
    }
}

fn decoded_key(token: &str) -> Result<String, String> {
    // Delegate identifier and quoted escape semantics to the same parser.
    let key: BTreeMap<String, Value> =
        json_five::from_str(&format!("{{{token}:null}}")).map_err(|error| error.to_string())?;
    key.into_keys()
        .next()
        .ok_or_else(|| "Missing property name".into())
}

pub(super) fn quote(original: &str, text: &str) -> String {
    let encoded = Value::String(text.into()).to_string();
    if original.starts_with('\'') {
        let inner = encoded[1..encoded.len() - 1]
            .replace("\\\"", "\"")
            .replace('\'', "\\'");
        format!("'{inner}'")
    } else {
        encoded
    }
}

pub(super) type Edits = Vec<(Range<usize>, String)>;

pub(super) fn check(snapshot: &str, source: &str) -> Result<(), String> {
    if snapshot != source {
        return Err("Source changed. Wait for the Wave editor to refresh.".into());
    }
    Ok(())
}

/// Rotate declaration values within their current slots. Separators, external
/// comments and line endings remain exactly where the author put them.
pub(super) fn rotate(source: &str, edits: &mut Edits, mut spans: Vec<Range<usize>>, forward: bool) {
    if spans.len() < 2 {
        return;
    }
    let original = spans.clone();
    if forward {
        spans.rotate_left(1);
    } else {
        spans.rotate_right(1);
    }
    edits.extend(
        original
            .into_iter()
            .zip(spans)
            .map(|(at, span)| (at, source[span].to_owned())),
    );
}

pub(super) fn apply(source: &str, mut edits: Edits) -> Result<String, String> {
    edits.sort_by_key(|(range, _)| range.start);
    let mut output = String::with_capacity(source.len());
    let mut at = 0;
    for (range, value) in edits {
        output.push_str(
            source
                .get(at..range.start)
                .ok_or("Overlapping WaveJSON changes")?,
        );
        output.push_str(&value);
        at = range.end;
    }
    output.push_str(&source[at..]);
    if output.len() > super::MAX_SOURCE {
        return Err("Edited source exceeds the WaveJSON source budget.".into());
    }
    Ok(output)
}

pub(super) fn parse_syntax(source: &str) -> Result<JSONText, String> {
    let mut tokens =
        json_five::tokenize::tokenize_rt_str(source).map_err(|error| error.to_string())?;
    // json-five 0.3.1 reports a block comment's closing slash as its exclusive
    // end. Correct that public span before the concrete parser captures trivia.
    // The exact-roundtrip check still rejects every other representation drift.
    for (start, kind, end) in &mut tokens.tok_spans {
        if *kind == json_five::tokenize::TokType::BlockComment
            && source
                .get(*start..*end)
                .is_some_and(|text| text.ends_with('*'))
            && source.as_bytes().get(*end) == Some(&b'/')
        {
            *end += 1;
        }
    }
    json_five::rt::parser::from_tokens(&tokens).map_err(|error| error.to_string())
}
