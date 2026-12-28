//! A deliberately small C declaration grammar. Never preprocess or compile pasted code.
use super::{
    Result, Value,
    schema::{Field, LIMIT, Record, Schema, Ty},
};
use regex::Regex;
use std::sync::LazyLock;

pub(super) fn parse(text: &str) -> Result<Vec<Record>> {
    static COMMENTS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s:/\*.*?\*/)|//[^\n]*|(?m:^[ \t]*#[ \t]*include[ \t]*<(?:stdint|stdbool|stddef)\.h>[ \t]*$)").unwrap()
    });
    static TOKENS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[a-zA-Z_]\w*|[0-9]+|\S").unwrap());
    let clean = COMMENTS.replace_all(text, " ");
    let tokens: Vec<_> = TOKENS.find_iter(&clean).map(|s| s.as_str()).collect();
    if tokens.contains(&"union") {
        return Err("Unions have no unambiguous active member".into());
    }
    if tokens.contains(&"*") {
        return Err("C pointers cannot be followed in pasted bytes".into());
    }
    if tokens.contains(&":") {
        return Err("C bit-field layout is implementation-defined".into());
    }
    let mut rest = tokens.as_slice();
    let mut records = Vec::new();
    while !rest.is_empty() {
        let end = rest
            .iter()
            .position(|s| *s == "}")
            .ok_or("Expected a C struct ending in };")?;
        let (body, tail) = rest.split_at(end);
        let start = body
            .iter()
            .position(|s| *s == "{")
            .ok_or("Expected struct Name { ... };")?;
        let header = &body[..start];
        let (name, remaining) = match (header, tail) {
            (["struct", tag], ["}", ";", rest @ ..]) => (*tag, rest),
            (["typedef", "struct"], ["}", alias, ";", rest @ ..]) => (*alias, rest),
            (["typedef", "struct", tag], ["}", alias, ";", rest @ ..]) => {
                identifier(tag)?;
                (*alias, rest)
            }
            _ => {
                return Err("Expected struct Name { ... }; or typedef struct { ... } Name;".into());
            }
        };
        let fields = parse_fields(&body[start + 1..], &records)?;
        records.push(Record {
            name: identifier(name)?,
            fields,
        });
        rest = remaining;
    }
    records.reverse(); // C declares its dependencies before the outer record.
    Ok(records)
}

fn identifier(s: &str) -> Result<String> {
    if !s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') || !s.is_ascii() {
        return Err(format!("Invalid C identifier {s}"));
    }
    Ok(s.into())
}

fn parse_fields(tokens: &[&str], previous: &[Record]) -> Result<Vec<Field>> {
    if tokens.last() != Some(&";") {
        return Err("Expected C fields with terminating semicolons".into());
    }
    let mut fields = Vec::new();
    for line in tokens[..tokens.len() - 1].split(|t| *t == ";") {
        let mut parts = line.split(|t| *t == ",");
        let (spec, first, len) = declarator(parts.next().unwrap())?;
        let ty = field_type(spec, previous)?;
        fields.push(field(first, &ty, len)?);
        for part in parts {
            let (extra, name, len) = declarator(part)?;
            if !extra.is_empty() {
                return Err("Invalid C declarator".into());
            }
            fields.push(field(name, &ty, len)?);
        }
    }
    Ok(fields)
}

fn declarator<'a>(tokens: &'a [&'a str]) -> Result<(&'a [&'a str], &'a str, Option<usize>)> {
    match tokens {
        [spec @ .., name, "[", n, "]"] => {
            let radix = if n.starts_with('0') { 8 } else { 10 };
            let n = usize::from_str_radix(n, radix)
                .ok()
                .filter(|n| (1..=LIMIT).contains(n))
                .ok_or("Expected a fixed C array length from 1 to 65536")?;
            Ok((spec, name, Some(n)))
        }
        [.., "]"] => Err("Use a fixed one-dimensional C array".into()),
        [spec @ .., name] => Ok((spec, name, None)),
        [] => Err("Expected a C field".into()),
    }
}

fn field(name: &str, ty: &Ty, len: Option<usize>) -> Result<Field> {
    let (ty, count) = match ty {
        Ty::Text(_) => (
            Ty::Text(len.ok_or("Use char[N] for text or int8_t / uint8_t for one byte")?),
            None,
        ),
        _ => (ty.clone(), len),
    };
    Ok(Field {
        name: identifier(name)?,
        ty,
        count,
    })
}

fn field_type(spec: &[&str], previous: &[Record]) -> Result<Ty> {
    use Ty::*;
    let name = spec.join(" ");
    if let Some(ty) = Ty::c(&name) {
        return Ok(ty);
    }
    let short = name.strip_prefix("struct ").unwrap_or(&name);
    if previous.iter().any(|r| r.name == short) {
        return Ok(Named(short.into()));
    }
    Ok(match name.as_str() {
        "_Bool" => Bool,
        "signed char" => I8,
        "unsigned char" => U8,
        "short" | "short int" | "signed short" | "signed short int" => I16,
        "unsigned short" | "unsigned short int" => U16,
        "signed" | "signed int" | "int" => I32,
        "unsigned" | "unsigned int" => U32,
        "long" | "long int" | "long long" | "long long int" | "signed long"
        | "signed long long" => I64,
        "unsigned long"
        | "unsigned long int"
        | "unsigned long long"
        | "unsigned long long int"
        | "size_t" => U64,
        _ => return Err(format!("Unsupported C type or declaration {name:?}")),
    })
}

struct Layout<'a> {
    record: &'a Record,
    size: usize,
    align: usize,
    slots: Vec<Slot<'a>>,
}

struct Slot<'a> {
    field: &'a Field,
    offset: usize,
    width: usize,
    nested: Option<Layout<'a>>,
}

impl<'a> Layout<'a> {
    fn new(schema: &'a Schema, record: &'a Record, packed: bool) -> Result<Self> {
        let mut layout = Self {
            record,
            size: 0,
            align: 1,
            slots: Vec::new(),
        };
        for field in &record.fields {
            let (width, align, nested) = match &field.ty {
                Ty::Named(n) => {
                    let sub = Layout::new(schema, schema.record(n)?, packed)?;
                    (sub.size, sub.align, Some(sub))
                }
                Ty::Text(n) => (*n, 1, None),
                ty => (ty.width(), ty.width(), None),
            };
            let align = if packed { 1 } else { align };
            let offset = layout.size.next_multiple_of(align);
            layout.align = layout.align.max(align);
            layout.size = offset + width * field.count.unwrap_or(1);
            if layout.size > 1_000_000 {
                return Err("C layout exceeds 1 MB".into());
            }
            layout.slots.push(Slot {
                field,
                offset,
                width,
                nested,
            });
        }
        layout.size = layout.size.next_multiple_of(layout.align);
        Ok(layout)
    }

    fn read(&self, bytes: &[u8], big: bool) -> Result<Value> {
        let mut obj = serde_json::Map::new();
        for slot in &self.slots {
            let data = &bytes[slot.offset..];
            let value = if let Some(n) = slot.field.count {
                let values = data
                    .chunks_exact(slot.width)
                    .take(n)
                    .map(|s| slot.read(s, big))
                    .collect::<Result<_>>()?;
                Value::Array(values)
            } else {
                slot.read(&data[..slot.width], big)?
            };
            obj.insert(slot.field.name.clone(), value);
        }
        Ok(Value::Object(obj))
    }

    fn write(&self, bytes: &mut [u8], value: &Value, big: bool) -> Result<()> {
        self.record.check_keys(value)?;
        for slot in &self.slots {
            let key = &slot.field.name;
            let v = value
                .get(key)
                .ok_or_else(|| format!("Missing C field {key}"))?;
            let data = &mut bytes[slot.offset..];
            if let Some(n) = slot.field.count {
                let values = v
                    .as_array()
                    .filter(|a| a.len() == n)
                    .ok_or_else(|| format!("Expected {n} values for {key}"))?;
                for (chunk, v) in data.chunks_exact_mut(slot.width).zip(values) {
                    slot.write(chunk, v, big)?;
                }
            } else {
                slot.write(&mut data[..slot.width], v, big)?;
            }
        }
        Ok(())
    }
}

impl Slot<'_> {
    fn read(&self, data: &[u8], big: bool) -> Result<Value> {
        if let Some(layout) = &self.nested {
            return layout.read(data, big);
        }
        if matches!(self.field.ty, Ty::Text(_)) {
            let end = data.iter().position(|b| *b == 0).unwrap_or(data.len());
            let s = std::str::from_utf8(&data[..end]).map_err(|_| {
                format!(
                    "{} is not UTF-8. Use uint8_t[] for binary fields",
                    self.field.name
                )
            })?;
            return Ok(Value::String(s.into()));
        }
        let mut buf = [0u8; 8];
        buf[..self.width].copy_from_slice(data);
        if big {
            buf[..self.width].reverse();
        }
        self.field.ty.value(u64::from_le_bytes(buf))
    }

    fn write(&self, data: &mut [u8], v: &Value, big: bool) -> Result<()> {
        if let Some(layout) = &self.nested {
            return layout.write(data, v, big);
        }
        if matches!(self.field.ty, Ty::Text(_)) {
            let text = v
                .as_str()
                .filter(|s| !s.contains('\0') && s.len() <= data.len())
                .ok_or_else(|| {
                    format!(
                        "{} needs text up to {} UTF-8 bytes without NUL",
                        self.field.name,
                        data.len()
                    )
                })?;
            data[..text.len()].copy_from_slice(text.as_bytes());
        } else {
            let bits = self
                .field
                .ty
                .bits(v)
                .map_err(|e| format!("{} · {e}", self.field.name))?;
            data.copy_from_slice(&bits.to_le_bytes()[..self.width]);
            if big {
                data.reverse();
            }
        }
        Ok(())
    }
}

pub(super) fn decode(schema: &Schema, bytes: &[u8], packed: bool, big: bool) -> Result<Value> {
    let layout = Layout::new(schema, schema.root(), packed)?;
    if bytes.len() != layout.size {
        return Err(format!(
            "Expected {} bytes including padding, got {}",
            layout.size,
            bytes.len()
        ));
    }
    layout.read(bytes, big)
}

pub(super) fn encode(schema: &Schema, v: &Value, packed: bool, big: bool) -> Result<Vec<u8>> {
    let layout = Layout::new(schema, schema.root(), packed)?;
    let mut bytes = vec![0; layout.size];
    layout.write(&mut bytes, v, big)?;
    Ok(bytes)
}
