use super::{schema::Schema, *};
use heck::ToLowerCamelCase;
use std::sync::atomic::Ordering;

#[derive(Clone, Default, PartialEq)]
pub(super) struct Side {
    pub format: usize,
    pub bytes: bool,
    pub definition: String,
    pub base64: bool,
    pub packed: bool,
    pub big: bool,
}

impl Side {
    pub fn binary(&self) -> bool {
        self.format >= CAPNP && self.bytes
    }
    pub fn definition_only(&self) -> bool {
        self.format >= CAPNP && !self.bytes
    }

    pub fn display_bytes(&self, bytes: &[u8]) -> String {
        if self.base64 {
            BASE64_STANDARD.encode(bytes)
        } else {
            hex::encode(bytes)
        }
    }

    fn parse_bytes(&self, text: &str) -> Result<Vec<u8>> {
        let s: String = text.split_whitespace().collect();
        if self.base64 {
            return BASE64_STANDARD
                .decode(s)
                .map_err(|e| format!("Invalid Base64 · {e}"));
        }
        let hex = s
            .replace("0x", "")
            .replace("0X", "")
            .replace([':', ','], "");
        hex::decode(hex).map_err(|e| format!("Invalid hex · {e}"))
    }

    fn decode(&self, schema: &Schema, text: &str) -> Result<Value> {
        let bytes = self.parse_bytes(text)?;
        match &schema.descriptor {
            Some(desc) => protobuf::decode(desc, &bytes),
            None if self.format == CAPNP => capn::decode(schema, &bytes, self.packed),
            None => c::decode(schema, &bytes, self.packed, self.big),
        }
    }

    fn encode(&self, value: &Value, from: usize) -> Result<String> {
        let schema = Schema::parse(&self.definition, self.format)?;
        let mut adapted;
        let v = if self.format == CAPNP || matches!(from, 3 | 4) {
            adapted = value.clone();
            adapt_fields(&schema, schema.root(), &mut adapted, self.format == CAPNP)?;
            &adapted
        } else {
            value
        };
        let bytes = match &schema.descriptor {
            Some(desc) => protobuf::encode(desc, v),
            None if self.format == CAPNP => capn::encode(&schema, v, self.packed),
            None => c::encode(&schema, v, self.packed, self.big),
        }?;
        Ok(self.display_bytes(&bytes))
    }
}

// CSV and XML supply strings. Only coerce booleans for declared boolean fields.
// When a generated Cap'n Proto definition changed snake_case to camelCase,
// accept the original spelling too, but never merge two values.
fn adapt_fields(
    schema: &Schema,
    record: &schema::Record,
    value: &mut Value,
    camel: bool,
) -> Result<()> {
    let obj = value.as_object_mut().ok_or("Expected one record")?;
    if camel {
        for key in obj.keys().cloned().collect::<Vec<_>>() {
            if record.fields.iter().any(|f| f.name == key) {
                continue;
            }
            let name = key.to_lower_camel_case();
            if let Some(v) = obj.remove(&key)
                && obj.insert(name.clone(), v).is_some()
            {
                return Err(format!("Multiple values for {name}"));
            }
        }
    }
    for f in &record.fields {
        let Some(v) = obj.get_mut(&f.name) else {
            continue;
        };
        match &f.ty {
            schema::Ty::Named(n) => adapt_fields(schema, schema.record(n)?, v, camel)?,
            schema::Ty::Bool if v.is_string() => *v = Value::Bool(f.ty.bits(v)? != 0),
            _ => {}
        }
    }
    Ok(())
}

fn xml_fields(v: &mut Value) {
    if let Some(obj) = v.as_object_mut() {
        if obj.len() == 1
            && let Some(text) = obj.remove("$text")
        {
            *v = text;
        } else {
            obj.values_mut().for_each(xml_fields);
        }
    }
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct Request {
    pub text: String,
    pub from: Side,
    pub to: Side,
    pub compact: bool,
}

pub(super) struct Output {
    pub value: Value,
    pub text: Result<String>,
}

impl Request {
    pub fn source(&mut self) -> &mut String {
        if self.from.definition_only() {
            &mut self.from.definition
        } else {
            &mut self.text
        }
    }

    pub fn use_output(&mut self, text: &str) {
        if self.from.format >= CAPNP && self.to.format < CAPNP {
            // Keep the definition ready for encoding the edited record.
            std::mem::swap(&mut self.from, &mut self.to);
            self.to.bytes = true;
        } else {
            self.from = self.to.clone();
        }
        *self.source() = text.into();
    }

    fn read(&self) -> Result<(Value, Option<Schema>)> {
        if self.from.format < CAPNP {
            let mut value = parse_document(&self.text, self.from.format)?;
            if self.from.format == 3 && self.to.format >= CAPNP {
                xml_fields(&mut value);
            }
            return Ok((value, None));
        }
        let schema = Schema::parse(&self.from.definition, self.from.format)?;
        let value = if self.from.bytes {
            self.from.decode(&schema, &self.text)?
        } else {
            schema.template(schema.root())?
        };
        Ok((value, Some(schema)))
    }

    fn write(&self, value: &Value, source: Option<&Schema>) -> Result<String> {
        if self.to.format < CAPNP {
            return write_document(value, self.to.format, self.compact);
        }
        let v = match value {
            Value::Array(rows) if rows.len() == 1 => &rows[0],
            Value::Array(_) => return Err("Select one record to convert to a structure".into()),
            _ => value,
        };
        if self.to.bytes {
            if self.from.definition_only() {
                return Err("A definition describes a type. Convert to JSON first, then use the template as input and fill in the values.".into());
            }
            return self.to.encode(v, self.from.format);
        }
        if self.from.format == self.to.format {
            return Ok(self.from.definition.clone());
        }
        match source {
            Some(schema) => definition::render(schema, self.to.format),
            None => definition::render(&definition::infer(v)?, self.to.format),
        }
    }
}

pub(super) fn convert(req: Request, cancel: &AtomicBool) -> Result<Output> {
    let (value, schema) = req.read()?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    let text = req.write(&value, schema.as_ref());
    Ok(Output { value, text })
}
