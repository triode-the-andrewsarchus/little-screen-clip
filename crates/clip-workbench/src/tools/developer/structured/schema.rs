use super::{CAPNP, PROTO, Result, Value, c, capn, protobuf};
use prost_reflect::MessageDescriptor;
use std::collections::HashSet;

pub(super) const LIMIT: usize = 65_536;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Ty {
    Bool,
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F32,
    F64,
    Text(usize),
    Data,
    Named(String),
}
use Ty::*;

// Each integer has the same bit representation in a C field and a Cap'n Proto
// data slot. Protobuf keeps its own descriptor for wire types and field numbers.
const TYPES: &[(Ty, &str, &str, &str)] = &[
    (Bool, "Bool", "bool", "bool"),
    (I8, "Int8", "int32", "int8_t"),
    (U8, "UInt8", "uint32", "uint8_t"),
    (I16, "Int16", "int32", "int16_t"),
    (U16, "UInt16", "uint32", "uint16_t"),
    (I32, "Int32", "int32", "int32_t"),
    (U32, "UInt32", "uint32", "uint32_t"),
    (I64, "Int64", "int64", "int64_t"),
    (U64, "UInt64", "uint64", "uint64_t"),
    (F32, "Float32", "float", "float"),
    (F64, "Float64", "double", "double"),
    (Text(0), "Text", "string", "char"),
    (Data, "Data", "bytes", ""),
];

impl Ty {
    pub fn capnp(name: &str) -> Self {
        TYPES
            .iter()
            .find(|t| t.1 == name)
            .map_or_else(|| Named(name.into()), |t| t.0.clone())
    }

    pub fn c(name: &str) -> Option<Self> {
        TYPES
            .iter()
            .find(|t| t.3 == name && !name.is_empty())
            .map(|t| t.0.clone())
    }

    pub fn spelling(&self, format: usize) -> &str {
        if let Named(name) = self {
            return name;
        }
        let ty = if matches!(self, Text(_)) {
            &Text(0)
        } else {
            self
        };
        let row = TYPES.iter().find(|t| &t.0 == ty).expect("primitive type");
        match format {
            CAPNP => row.1,
            PROTO => row.2,
            _ => row.3,
        }
    }

    pub fn width(&self) -> usize {
        match self {
            Bool | I8 | U8 => 1,
            I16 | U16 => 2,
            I32 | U32 | F32 => 4,
            I64 | U64 | F64 => 8,
            _ => 0,
        }
    }

    pub fn bits(&self, value: &Value) -> Result<u64> {
        let invalid = || format!("Expected a value in the range of {}", self.spelling(CAPNP));
        let s = value.as_str().unwrap_or_default();
        let bits = self.width() * 8;
        match self {
            Bool => value
                .as_bool()
                .or_else(|| s.parse().ok())
                .map(u64::from)
                .ok_or_else(invalid),
            I8 | I16 | I32 | I64 => {
                let n = value
                    .as_i64()
                    .or_else(|| s.parse().ok())
                    .ok_or_else(invalid)?;
                let max = i64::MAX >> (64 - bits);
                if n < !max || n > max {
                    return Err(invalid());
                }
                Ok(n as u64)
            }
            U8 | U16 | U32 | U64 => value
                .as_u64()
                .or_else(|| s.parse().ok())
                .filter(|v| *v <= u64::MAX >> (64 - bits))
                .ok_or_else(invalid),
            F32 | F64 => {
                let n = value
                    .as_f64()
                    .or_else(|| s.parse().ok())
                    .ok_or_else(invalid)?;
                if !n.is_finite() || (*self == F32 && !(n as f32).is_finite()) {
                    return Err(invalid());
                }
                Ok(if *self == F32 {
                    u64::from((n as f32).to_bits())
                } else {
                    n.to_bits()
                })
            }
            _ => Err(invalid()),
        }
    }

    pub fn value(&self, bits: u64) -> Result<Value> {
        let v = match self {
            Bool if bits <= 1 => Value::Bool(bits == 1),
            Bool => return Err("Boolean byte must be 0 or 1".into()),
            I8 => Value::from(bits as i8),
            I16 => Value::from(bits as i16),
            I32 => Value::from(bits as i32),
            I64 => Value::from(bits as i64),
            U8 | U16 | U32 | U64 => Value::from(bits),
            F32 => Value::from(f32::from_bits(bits as u32)),
            F64 => Value::from(f64::from_bits(bits)),
            _ => return Err("Expected a scalar type".into()),
        };
        if v.is_null() {
            return Err("Non-finite floating point value".into());
        }
        Ok(v)
    }
}

#[derive(Debug)]
pub(super) struct Field {
    pub name: String,
    pub ty: Ty,
    // None = scalar, zero = variable-length list, positive = C array.
    pub count: Option<usize>,
}
#[derive(Debug)]
pub(super) struct Record {
    pub name: String,
    pub fields: Vec<Field>,
}

pub(super) struct Schema {
    pub records: Vec<Record>,
    pub descriptor: Option<MessageDescriptor>,
}

impl Record {
    pub fn check_keys(&self, value: &Value) -> Result<()> {
        let obj = value
            .as_object()
            .ok_or_else(|| format!("Expected a {} object", self.name))?;
        for key in obj.keys() {
            if !self.fields.iter().any(|f| f.name == *key) {
                return Err(format!("Unknown field {}.{key}", self.name));
            }
        }
        Ok(())
    }
}

impl Schema {
    pub fn parse(text: &str, format: usize) -> Result<Self> {
        if text.trim().is_empty() {
            return Err("Enter a structure definition for these bytes".into());
        }
        if text.len() > LIMIT {
            return Err("Definition exceeds 64 KiB".into());
        }
        // Bound recursion before passing untrusted text to recursive-descent parsers.
        let mut depth = 0usize;
        for b in text.bytes() {
            match b {
                b'{' | b'(' | b'[' => depth += 1,
                b'}' | b')' | b']' => depth = depth.saturating_sub(1),
                _ => continue,
            }
            if depth > 32 {
                return Err("Definition is too deeply nested".into());
            }
        }
        let schema = match format {
            CAPNP => Self {
                records: capn::parse(text)?,
                descriptor: None,
            },
            PROTO => protobuf::parse(text)?,
            _ => Self {
                records: c::parse(text)?,
                descriptor: None,
            },
        };
        schema.validate()?;
        Ok(schema)
    }

    pub fn root(&self) -> &Record {
        &self.records[0]
    }

    pub fn record(&self, name: &str) -> Result<&Record> {
        self.records
            .iter()
            .find(|r| r.name == name)
            .ok_or_else(|| format!("Unknown type {name}"))
    }

    pub fn validate(&self) -> Result<()> {
        if self.records.is_empty() || self.records.len() > 64 {
            return Err("Provide 1 to 64 record definitions".into());
        }
        let mut names = HashSet::new();
        for record in &self.records {
            if record.name.len() > 255 || record.fields.iter().any(|f| f.name.len() > 255) {
                return Err("Type and field names must be at most 255 bytes".into());
            }
            if !names.insert(&record.name) {
                return Err(format!("Duplicate type {}", record.name));
            }
            let mut fields = HashSet::new();
            if record.fields.len() > 512 {
                return Err("Too many fields".into());
            }
            for f in &record.fields {
                if !fields.insert(&f.name) {
                    return Err(format!("Duplicate field {}", f.name));
                }
            }
        }
        let mut budget = LIMIT;
        let mut visited = HashSet::new();
        self.visit(self.root(), 0, &mut budget, &mut visited)?;
        if visited.len() != self.records.len() {
            return Err(format!(
                "Include only types referenced by the root {}",
                self.root().name
            ));
        }
        Ok(())
    }

    fn visit<'a>(
        &'a self,
        record: &'a Record,
        depth: usize,
        budget: &mut usize,
        seen: &mut HashSet<&'a str>,
    ) -> Result<()> {
        if depth > 12 {
            return Err("Recursive or deeply nested records are unsupported".into());
        }
        seen.insert(&record.name);
        for f in &record.fields {
            let count = f.count.unwrap_or(1).max(1);
            *budget = budget
                .checked_sub(count)
                .ok_or("Expanded definition is too large")?;
            if let Named(name) = &f.ty {
                if f.count.is_some() {
                    return Err("Lists of records are unsupported".into());
                }
                self.visit(self.record(name)?, depth + 1, budget, seen)?;
            }
        }
        Ok(())
    }

    pub fn template(&self, record: &Record) -> Result<Value> {
        let mut obj = serde_json::Map::new();
        for f in &record.fields {
            let v = match &f.ty {
                Text(_) | Data => Value::String(String::new()),
                Named(name) => self.template(self.record(name)?)?,
                other => other.value(0)?,
            };
            obj.insert(
                f.name.clone(),
                if let Some(n) = f.count {
                    Value::Array(vec![v; n])
                } else {
                    v
                },
            );
        }
        Ok(Value::Object(obj))
    }
}
