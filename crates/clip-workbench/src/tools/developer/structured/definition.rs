use super::{
    CAPNP, PROTO, Result, Value,
    schema::{Field, LIMIT, Record, Schema, Ty},
};
use heck::{ToLowerCamelCase, ToUpperCamelCase};
use std::{
    collections::HashSet,
    hash::{DefaultHasher, Hash, Hasher},
};

// Infer types only when asked for a definition. Encoding always requires an
// explicit, reviewable definition, especially for field order and field numbers.
pub(super) fn infer(value: &Value) -> Result<Schema> {
    let mut schema = Schema {
        records: Vec::new(),
        descriptor: None,
    };
    infer_record(&mut schema, "Record".into(), value, 0)?;
    schema.validate()?;
    Ok(schema)
}

fn infer_record(schema: &mut Schema, name: String, value: &Value, depth: usize) -> Result<()> {
    let obj = value
        .as_object()
        .ok_or("Expected one object to infer a definition")?;
    if obj.len() > 512 || depth > 12 || schema.records.len() >= 64 {
        return Err("Object too large or deeply nested to infer a definition".into());
    }
    let index = schema.records.len();
    schema.records.push(Record {
        name,
        fields: Vec::new(),
    });
    for (key, v) in obj {
        let (ty, count) = match v {
            Value::Object(_) => {
                let name = key.to_upper_camel_case();
                infer_record(schema, name.clone(), v, depth + 1)?;
                (Ty::Named(name), None)
            }
            Value::Array(a) => {
                let first = a.first().ok_or("Cannot infer a type from an empty list")?;
                let ty = infer_scalar(first)?;
                for other in &a[1..] {
                    let next = infer_scalar(other)?;
                    if ty != next && !matches!((&ty, &next), (Ty::Text(_), Ty::Text(_))) {
                        return Err(format!("List {key} needs one element type"));
                    }
                }
                (ty, Some(a.len()))
            }
            _ => (infer_scalar(v)?, None),
        };
        schema.records[index].fields.push(Field {
            name: key.clone(),
            ty,
            count,
        });
    }
    Ok(())
}

fn infer_scalar(v: &Value) -> Result<Ty> {
    Ok(match v {
        Value::Bool(_) => Ty::Bool,
        Value::String(s) => Ty::Text(s.len() + 1),
        Value::Number(n) if n.is_i64() => {
            if n.as_i64().is_some_and(|n| i32::try_from(n).is_ok()) {
                Ty::I32
            } else {
                Ty::I64
            }
        }
        Value::Number(n) if n.is_u64() => Ty::U64,
        Value::Number(_) => Ty::F64,
        _ => return Err("Cannot infer a scalar type from null, objects or nested lists".into()),
    })
}

fn name(s: &str, format: usize, is_type: bool) -> Result<String> {
    if s.is_empty()
        || s.starts_with(|c: char| c.is_ascii_digit())
        || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(format!("Invalid identifier {s:?}"));
    }
    if format != CAPNP {
        return Ok(s.into());
    }
    let out = if is_type {
        s.to_upper_camel_case()
    } else {
        s.to_lower_camel_case()
    };
    if out.is_empty() {
        return Err(format!("Invalid Cap’n Proto identifier {s:?}"));
    }
    Ok(out)
}

fn declaration(f: &Field, i: usize, format: usize) -> Result<String> {
    let key = name(&f.name, format, false)?;
    let ty = match &f.ty {
        Ty::Named(n) => name(n, format, true)?,
        ty => ty.spelling(format).to_string(),
    };
    let list = f.count.is_some();
    Ok(match format {
        CAPNP => {
            let ty = if list { format!("List({ty})") } else { ty };
            format!("{key} @{i} :{ty};")
        }
        PROTO => {
            let prefix = if list { "repeated " } else { "" };
            format!("{prefix}{ty} {key} = {};", i + 1)
        }
        _ => {
            let suffix = match (&f.ty, f.count) {
                (Ty::Data, _) | (_, Some(0)) => {
                    return Err(format!(
                        "Specify a fixed C array length for {key} in a C definition"
                    ));
                }
                (Ty::Text(_), Some(_)) => return Err("C arrays of strings are unsupported".into()),
                (Ty::Text(n), None) => format!("[{}]", if *n == 0 { 64 } else { *n }),
                (_, Some(n)) => format!("[{n}]"),
                (_, None) => String::new(),
            };
            format!("{ty} {key}{suffix};")
        }
    })
}

fn emit(
    schema: &Schema,
    record: &Record,
    format: usize,
    emitted: &mut HashSet<String>,
    out: &mut String,
) -> Result<()> {
    if !emitted.insert(record.name.clone()) {
        return Ok(());
    }
    if format == super::C {
        for f in &record.fields {
            if let Ty::Named(n) = &f.ty {
                emit(schema, schema.record(n)?, format, emitted, out)?;
            }
        }
    }
    let ty = name(&record.name, format, true)?;
    let prefix = match format {
        CAPNP => "struct",
        PROTO => "message",
        _ => "typedef struct",
    };
    out.push_str(&format!("{prefix} {ty} {{\n"));
    for (i, f) in record.fields.iter().enumerate() {
        out.push_str(&format!("  {}\n", declaration(f, i, format)?));
    }
    out.push('}');
    if format == super::C {
        out.push_str(&format!(" {ty};"));
    }
    out.push_str("\n\n");
    Ok(())
}

pub(super) fn render(schema: &Schema, format: usize) -> Result<String> {
    let mut body = String::new();
    let mut emitted = HashSet::new();
    for record in &schema.records {
        emit(schema, record, format, &mut emitted, &mut body)?;
    }
    if body.len() > LIMIT {
        return Err("Generated definition exceeds 64 KiB".into());
    }
    let header = match format {
        CAPNP => {
            let mut hash = DefaultHasher::new();
            body.hash(&mut hash);
            format!("@0x{:016x};", hash.finish() | (1 << 63))
        }
        PROTO => "syntax = \"proto3\";".into(),
        _ => "#include <stdint.h>\n#include <stdbool.h>".into(),
    };
    let text = format!("{header}\n\n{}\n", body.trim_end());
    // Catch collisions after case conversion and unrepresentable target types.
    Schema::parse(&text, format)?;
    Ok(text)
}
