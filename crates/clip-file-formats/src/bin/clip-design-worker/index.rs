//! Only the fixed, passive metadata projection. The full layer reader owns
//! geometry, tiles, attributed strings and archived drawing commands.
use super::{Result, Value, json};
use rusqlite::{Connection, Row, types::ValueRef};
use std::collections::BTreeMap;

pub struct Layers {
    pub rows: Vec<Value>,
    pub limited: bool,
    dimensions: Option<(u32, u32)>,
    remaining: usize,
}

pub fn row(name: &str, kind: &str, detail: &str) -> Value {
    json!([name.chars().take(512).collect::<String>(), kind, detail, {"sheet":0}])
}

impl Layers {
    pub fn read(db: &Connection, pro: bool) -> Result<Self> {
        let mut layers = Self {
            rows: Vec::new(),
            limited: false,
            dimensions: dimensions(db, pro)?,
            remaining: 4 << 20,
        };
        if pro {
            let attrs = pro_attributes(db)?;
            layers.collect(
                db,
                "SELECT id, type, parent_identifier, index_at_parent
                FROM document_layers ORDER BY index_at_parent LIMIT 8193",
                |r| pro_record(r, &attrs),
            )?;
        } else {
            let attrs = classic_attributes(db)?;
            layers.collect(
                db,
                "SELECT layer_uuid, type, parent_uuid, index_at_parent
                FROM document_layer ORDER BY index_at_parent LIMIT 8193",
                |r| classic_record(r, &attrs),
            )?;
        }
        Ok(layers)
    }

    fn collect(
        &mut self,
        db: &Connection,
        query: &str,
        record: impl Fn(&Row<'_>) -> Result<(String, String, String)>,
    ) -> Result<()> {
        let mut statement = db.prepare(query)?;
        let mut rows = statement.query([])?;
        while let Some(r) = rows.next()? {
            let (name, kind, detail) = record(r)?;
            let cost = name.len() + kind.len() + detail.len();
            if self.rows.len() >= 8192 || cost > self.remaining {
                self.limited = true;
                break;
            }
            self.remaining -= cost;
            self.rows.push(row(&name, &kind, &detail));
        }
        Ok(())
    }

    pub fn summary(&self) -> String {
        let prefix = self
            .dimensions
            .as_ref()
            .map(|(w, h)| format!("{w} × {h} px · "))
            .unwrap_or_default();
        let count = self.rows.len();
        let plural = if count == 1 { "" } else { "s" };
        let extra = if self.limited { "+" } else { "" };
        format!("{prefix}{count}{extra} layer{plural}")
    }
}

pub(super) fn dimensions(db: &Connection, pro: bool) -> Result<Option<(u32, u32)>> {
    let query = if pro {
        "SELECT value FROM document_info WHERE key = 'size' LIMIT 1"
    } else {
        "SELECT value FROM document_info WHERE name = 'PTImageIOFormatDocumentSizeInfoKey' LIMIT 1"
    };
    let mut statement = db.prepare(query)?;
    let mut rows = statement.query([])?;
    let Some(record) = rows.next()? else {
        return Ok(None);
    };
    Ok(match (pro, record.get_ref(0)?) {
        (true, ValueRef::Blob(value)) if value.starts_with(b"4-tPzSDB") && value.len() >= 28 => {
            let w = u64::from_le_bytes(value[12..20].try_into()?);
            let h = u64::from_le_bytes(value[20..28].try_into()?);
            u32::try_from(w).ok().zip(u32::try_from(h).ok())
        }
        (false, ValueRef::Text(value)) if value.len() <= 128 => String::from_utf8_lossy(value)
            .trim_matches(['{', '}'])
            .split_once(',')
            .and_then(|(w, h)| Some((w.trim().parse().ok()?, h.trim().parse().ok()?))),
        _ => None,
    })
}

fn classic_record(
    r: &Row<'_>,
    attrs: &BTreeMap<String, Classic>,
) -> Result<(String, String, String)> {
    let id = text(r, 0, 256)?;
    let kind = text(r, 1, 256)?;
    let kind = kind.trim_start_matches("com.pixelmatorteam.pixelmator.layer.");
    let parent = parent(r, 2)?;
    let position = text(r, 3, 64)?;
    let mut detail = format!("Position {position} · parent {parent}");
    let mut name = if kind == "mask.bitmap" {
        "Layer mask"
    } else {
        &id
    };
    if let Some(a) = attrs.get(&id) {
        if !a.name.is_empty() {
            name = &a.name;
        }
        for (key, value) in [("Origin", &a.origin), ("Size", &a.size)] {
            if !value.is_empty() {
                detail.push_str(&format!("\n{key}: {value}"));
            }
        }
    }
    Ok((name.to_owned(), kind.to_owned(), detail))
}

fn pro_record(r: &Row<'_>, attrs: &BTreeMap<i64, Pro>) -> Result<(String, String, String)> {
    let id: i64 = r.get(0)?;
    let kind: i64 = r.get(1)?;
    let parent = parent(r, 2)?;
    let position = text(r, 3, 64)?;
    let mut name = format!("Layer {id}");
    let mut detail = format!("{name} · position {position}\nParent: {parent}");
    let mut description = match kind {
        1 => "Bitmap",
        2 => "Text",
        3 => "Vector",
        4 => "Group",
        _ => "Layer",
    }
    .to_owned();
    if let Some(a) = attrs.get(&id) {
        if !a.name.is_empty() {
            name.clone_from(&a.name);
        }
        if a.hidden {
            description.push_str(" · hidden");
        }
        if let Some(opacity) = a.opacity {
            detail.push_str(&format!("\nOpacity {opacity}%"));
        }
    }
    Ok((name, description, detail))
}

fn text(record: &Row<'_>, column: usize, limit: usize) -> Result<String> {
    Ok(match record.get_ref(column)? {
        ValueRef::Text(bytes) if bytes.len() <= limit => {
            String::from_utf8_lossy(bytes).into_owned()
        }
        ValueRef::Integer(value) => value.to_string(),
        ValueRef::Real(value) => value.to_string(),
        _ => String::new(),
    })
}

fn parent(record: &Row<'_>, column: usize) -> Result<String> {
    let value = text(record, column, 256)?;
    Ok(if value.is_empty() {
        "Canvas".into()
    } else {
        value
    })
}

#[derive(Default)]
struct Classic {
    name: String,
    origin: String,
    size: String,
}

fn classic_attributes(db: &Connection) -> Result<BTreeMap<String, Classic>> {
    let mut stmt = db.prepare(
        "SELECT layer_uuid, name, value FROM layer_info WHERE name IN
        ('PTImageIOFormatLayerNameInfoKey','PTImageIOFormatLayerOriginInfoKey',
         'PTImageIOFormatLayerSizeInfoKey') LIMIT 24576",
    )?;
    let mut rows = stmt.query([])?;
    let mut attributes = BTreeMap::new();
    while let Some(r) = rows.next()? {
        let layer = text(r, 0, 256)?;
        if layer.is_empty() {
            continue;
        }
        let item = attributes.entry(layer).or_insert_with(Classic::default);
        let value = text(r, 2, 4096)?;
        match r.get_ref(1)?.as_str()? {
            "PTImageIOFormatLayerNameInfoKey" => item.name = value,
            "PTImageIOFormatLayerOriginInfoKey" => item.origin = value,
            "PTImageIOFormatLayerSizeInfoKey" => item.size = value,
            _ => {}
        }
    }
    Ok(attributes)
}

#[derive(Default)]
struct Pro {
    name: String,
    opacity: Option<u16>,
    hidden: bool,
}

impl Pro {
    fn set(&mut self, key: &str, value: &[u8]) {
        if !(14..=4096).contains(&value.len()) {
            return;
        }
        let payload = &value[12..];
        match (key, &value[..8]) {
            ("name", b"4-tPnrtS") => {
                if let Some((size, bytes)) = payload.split_first_chunk::<4>()
                    && let Some(text) = bytes.get(..u32::from_le_bytes(*size) as usize)
                {
                    self.name = String::from_utf8_lossy(text).trim_matches('\0').into();
                }
            }
            ("flags", b"4-tP46IU") => self.hidden = payload[0] & 1 == 0,
            ("opacity", b"4-tPcpOL") => {
                self.opacity = Some(u16::from_le_bytes([payload[0], payload[1]]))
            }
            _ => {}
        }
    }
}

fn pro_attributes(db: &Connection) -> Result<BTreeMap<i64, Pro>> {
    let mut stmt = db.prepare(
        "SELECT layer_id, key, value FROM layer_info
        WHERE key IN ('name','flags','opacity') LIMIT 24576",
    )?;
    let mut rows = stmt.query([])?;
    let mut attributes = BTreeMap::new();
    while let Some(r) = rows.next()? {
        let ValueRef::Blob(value) = r.get_ref(2)? else {
            continue;
        };
        let item = attributes.entry(r.get(0)?).or_insert_with(Pro::default);
        item.set(r.get_ref(1)?.as_str()?, value);
    }
    Ok(attributes)
}

#[test]
fn truncated_or_mistyped_pro_values_do_not_override_layer_properties() {
    let mut layer = Pro::default();
    layer.set("name", b"4-tPnrtS\0\0\0\0\x04\0\0\0Sky\0");
    layer.set("name", b"4-tPnrtS\0\0\0\0\x10\0\0\0Bad");
    layer.set("name", b"4-tPnrtS\0\0\0\0\x01\0");
    layer.set("opacity", b"4-tP46IU\0\0\0\0\x32\0");
    assert_eq!(layer.name, "Sky");
    assert_eq!(layer.opacity, None);
}
