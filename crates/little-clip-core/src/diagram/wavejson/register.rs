//! WaveDrom register fields are a stream from least to most significant bit.
//! Flipping and wrapping affect the view, never the declaration order.
use super::syntax::{self, Edits, Syntax};
use serde_json::Value;
use std::ops::Range;

pub const MAX_BITS: usize = 4096;
pub const MAX_LANES: usize = 64;

#[derive(Clone, Debug)]
pub struct Field {
    pub span: Range<usize>,
    pub bits: Range<usize>,
    pub name: String,
    pub attribute: String,
    pub kind: u8,
    pub plain_name: bool,
    pub plain_attribute: bool,
    plain_kind: bool,
}

pub struct Register {
    pub fields: Vec<Field>,
    pub width: usize,
    pub fixed: bool,
    pub lanes: usize,
    pub low_left: bool,
    pub low_first: bool,
    pub offset: i64,
    source: String,
    syntax: Syntax,
}

#[derive(Debug)]
pub enum Edit {
    Describe {
        name: String,
        attribute: String,
        kind: u8,
    },
    /// Move the upper boundary and preserve the width of the pair.
    Boundary(usize),
    Width(usize),
    Split(usize, String),
    MoveTo(usize),
    Append(usize, String),
    Remove,
    Layout {
        lanes: usize,
        low_left: bool,
        low_first: bool,
    },
}

fn count(number: &Value, max: usize) -> Result<usize, String> {
    number
        .as_f64()
        .filter(|n| n.fract() == 0. && *n >= 1. && *n <= max as f64)
        .map(|n| n as usize)
        .ok_or_else(|| format!("Use whole numbers from 1 to {max} in the register editor."))
}

fn label(raw: Option<&Value>) -> (String, bool) {
    match raw {
        None => (String::new(), true),
        Some(Value::String(text)) => (text.clone(), true),
        Some(other) => (other.to_string(), false),
    }
}

impl Register {
    pub(super) fn read(source: &str, value: &Value, syntax: Syntax) -> Result<Self, String> {
        let raw = value["reg"].as_array().ok_or("Missing register fields")?;
        let mut fields = vec![];
        let mut end = 0;
        for (entry, item) in raw.iter().zip(&syntax.fields["reg"].items) {
            let width = count(&entry["bits"], MAX_BITS)?;
            let (name, plain_name) = label(entry.get("name"));
            let (attribute, plain_attribute) = label(entry.get("attr"));
            let kind = entry["type"].as_u64().and_then(|k| u8::try_from(k).ok());
            fields.push(Field {
                span: item.span.clone(),
                bits: end..end + width,
                name,
                attribute,
                kind: kind.unwrap_or(0),
                plain_name,
                plain_attribute,
                plain_kind: entry.get("type").is_none() || kind.is_some(),
            });
            end += width;
        }
        let config = &value["config"];
        let fixed = config.get("bits").is_some();
        let width = if fixed {
            count(&config["bits"], MAX_BITS)?
        } else {
            end
        };
        if width < end || width > MAX_BITS {
            return Err("Fit all register fields in the configured width, up to 4096 bits.".into());
        }
        let lanes = config
            .get("lanes")
            .map(|v| count(v, MAX_LANES))
            .transpose()?
            .unwrap_or(1);
        let offset = config["offset"].as_i64().unwrap_or(0);
        if offset.unsigned_abs() > 1_000_000 {
            return Err("Use Source for large register offsets.".into());
        }
        Ok(Self {
            fields,
            width,
            fixed,
            lanes,
            low_left: config["vflip"].as_bool().unwrap_or(false),
            low_first: config["hflip"].as_bool().unwrap_or(false),
            offset,
            source: source.into(),
            syntax,
        })
    }

    pub fn available(&self) -> usize {
        let max = if self.fixed { self.width } else { MAX_BITS };
        max - self.fields.last().map_or(0, |f| f.bits.end)
    }

    /// Change one field, a pair of adjacent fields, or the display layout.
    ///
    /// # Errors
    /// Rejects stale source, invalid bit counts, and edits to formatted values.
    pub fn edit(&self, source: &str, index: usize, change: Edit) -> Result<String, String> {
        syntax::check(&self.source, source)?;
        let field = self.fields.get(index).ok_or("Select a register field.")?;
        let array = &self.syntax.fields["reg"];
        let item = &array.items[index];
        let mut edits = vec![];
        match change {
            Edit::Describe {
                name,
                attribute,
                kind,
            } => field.describe(item, &mut edits, source, name, attribute, kind)?,
            Edit::Boundary(at) => {
                let next = self
                    .fields
                    .get(index + 1)
                    .ok_or("Choose a shared boundary.")?;
                if at <= field.bits.start || at >= next.bits.end {
                    return Err("Keep at least one bit on each side of the boundary.".into());
                }
                item.set(&mut edits, "bits", (at - field.bits.start).to_string());
                array.items[index + 1].set(&mut edits, "bits", (next.bits.end - at).to_string());
            }
            Edit::Width(bits) => {
                if !(1..=field.bits.len() + self.available()).contains(&bits) {
                    return Err("There is no room for that width.".into());
                }
                item.set(&mut edits, "bits", bits.to_string());
            }
            Edit::Split(keep, name) => {
                if !(1..field.bits.len()).contains(&keep) {
                    return Err("Choose a bit inside the field.".into());
                }
                item.set(&mut edits, "bits", keep.to_string());
                array.insert(&mut edits, index + 1, entry(field.bits.len() - keep, name));
            }
            Edit::MoveTo(to) => {
                let slice = self
                    .fields
                    .get(index.min(to)..=index.max(to))
                    .ok_or("Choose a field to move to.")?;
                syntax::rotate(
                    source,
                    &mut edits,
                    slice.iter().map(|f| f.span.clone()).collect(),
                    index < to,
                );
            }
            Edit::Append(bits, name) => {
                if !(1..=self.available()).contains(&bits) {
                    return Err("No free bits. Split an existing field.".into());
                }
                array.append(&mut edits, entry(bits, name));
            }
            Edit::Remove => {
                if self.fields.len() == 1 {
                    return Err("Keep one field in the register.".into());
                }
                array.remove(&mut edits, index..index + 1);
            }
            Edit::Layout {
                lanes,
                low_left,
                low_first,
            } => self.layout(&mut edits, lanes, low_left, low_first)?,
        }
        syntax::apply(source, edits)
    }

    fn layout(
        &self,
        edits: &mut Edits,
        lanes: usize,
        low_left: bool,
        low_first: bool,
    ) -> Result<(), String> {
        if !(1..=MAX_LANES).contains(&lanes) {
            return Err("Choose between 1 and 64 rows.".into());
        }
        let Some(config) = self.syntax.fields.get("config") else {
            let value = serde_json::json!({"lanes":lanes,"vflip":low_left,"hflip":low_first});
            self.syntax.set(edits, "config", value.to_string());
            return Ok(());
        };
        if !self.source[config.span.clone()].starts_with('{') {
            return Err("Use an object for register config.".into());
        }
        if lanes != self.lanes {
            config.set(edits, "lanes", lanes.to_string());
        }
        if low_left != self.low_left {
            config.set(edits, "vflip", low_left.to_string());
        }
        if low_first != self.low_first {
            config.set(edits, "hflip", low_first.to_string());
        }
        Ok(())
    }
}

fn entry(bits: usize, name: String) -> String {
    if name.is_empty() {
        return format!(r#"{{"bits":{bits}}}"#);
    }
    serde_json::json!({"name":name,"bits":bits}).to_string()
}

impl Field {
    fn describe(
        &self,
        item: &Syntax,
        edits: &mut Edits,
        source: &str,
        name: String,
        attr: String,
        kind: u8,
    ) -> Result<(), String> {
        for (key, plain, old, new) in [
            ("name", self.plain_name, &self.name, name),
            ("attr", self.plain_attribute, &self.attribute, attr),
        ] {
            if old == &new {
                continue;
            }
            if !plain {
                return Err(format!("Use Source for a formatted {key}."));
            }
            item.set_string(edits, source, key, &new);
        }
        if self.kind != kind {
            if !self.plain_kind || kind > 7 {
                return Err("Use Source for a custom field style.".into());
            }
            item.set(edits, "type", kind.to_string());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Figure, for_edit};
    use super::*;

    fn read(source: &str) -> Register {
        let Figure::Register(reg) = for_edit(source).unwrap() else {
            panic!()
        };
        reg
    }

    #[test]
    fn pair_edits_split_and_reorder_keep_fixed_width_and_source_trivia() {
        let source = "{reg:[{name:'x',bits:3,tag:0x40}, /* field */ {name:'y',bits:5,attr:['rw','0']}], config:{bits:8,lanes:2}}";
        let reg = read(source);
        let resized = reg.edit(source, 0, Edit::Boundary(4)).unwrap();
        assert_eq!(
            resized,
            source
                .replace("bits:3", "bits:4")
                .replace("bits:5", "bits:4")
        );
        let split = reg.edit(source, 1, Edit::Split(2, "Z".into())).unwrap();
        let data = read(&split);
        assert_eq!(data.fields[2].bits, 5..8);
        assert!(split.contains("attr:['rw','0']"));
        let moved = data.edit(&split, 2, Edit::MoveTo(0)).unwrap();
        assert!(moved.contains("/* field */"));
        let data = read(&moved);
        assert_eq!(data.fields[0].name, "Z");
        assert_eq!(data.fields[1].bits, 3..6);
        assert!(reg.edit(source, 0, Edit::Boundary(8)).is_err());
        assert!(reg.edit(source, 0, Edit::Width(4)).is_err());
        assert!(reg.edit(&moved, 0, Edit::Width(2)).is_err());
        assert!(
            reg.edit(
                source,
                1,
                Edit::Describe {
                    name: "x1".into(),
                    attribute: "simplified".into(),
                    kind: 0
                }
            )
            .is_err()
        );
    }

    #[test]
    fn configuration_updates_and_new_fields_preserve_strict_json() {
        let source = r#"{"reg":[{"bits":2},{"bits":2}],"config":{}}"#;
        let mut draft = source.to_owned();
        for change in [
            Edit::Layout {
                lanes: 2,
                low_left: true,
                low_first: true,
            },
            Edit::Describe {
                name: "enable".into(),
                attribute: "R/W".into(),
                kind: 5,
            },
            Edit::Append(3, "counter".into()),
            Edit::Width(3),
            Edit::Remove,
        ] {
            draft = read(&draft).edit(&draft, 0, change).unwrap();
            serde_json::from_str::<Value>(&draft).unwrap();
        }
        let final_reg = read(&draft);
        assert_eq!(final_reg.width, 5);
        assert!(final_reg.low_first && final_reg.low_left);
        assert_eq!(final_reg.lanes, 2);
        assert_eq!(final_reg.fields[1].name, "counter");
        assert!(for_edit("{reg:[{bits:0}]}").is_err());
        assert!(for_edit("{reg:[{bits:4097}]}").is_err());
    }
}
