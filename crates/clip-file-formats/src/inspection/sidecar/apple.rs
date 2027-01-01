use super::{super::property_list::properties, Record};
use flate2::read::{DeflateDecoder, ZlibDecoder};
use plist::Value;
use serde_json::Value as Json;
use std::io::Read;

pub(super) fn parse(data: &[u8]) -> Result<Record, String> {
    let plist = properties(data).ok_or("Unreadable Apple property list")?;
    let dict = plist
        .as_dictionary()
        .filter(|d| {
            d.contains_key("adjustmentData") || d.contains_key("adjustmentFormatIdentifier")
        })
        .ok_or("Expected a Photos adjustment sidecar")?;
    let mut record = Record::default();
    for (key, value) in dict {
        if key == "adjustmentData"
            && let Some(bytes) = value.as_data()
        {
            if !adjustments(&mut record, bytes) {
                record.limited = true;
                record.push(
                    key,
                    &format!("{} bytes · opaque adjustments", bytes.len()),
                    "Apple Photos",
                );
            }
        } else {
            property(&mut record, key, value, "Apple Photos", 0);
        }
    }
    Ok(record)
}

fn property(record: &mut Record, key: &str, value: &Value, source: &str, depth: usize) {
    if depth > 20 || record.rows.len() >= 2048 {
        record.limited = true;
        return;
    }
    match value {
        Value::Dictionary(dict) => {
            for (k, v) in dict {
                property(record, k, v, key, depth + 1)
            }
        }
        Value::Array(items) => {
            for item in items {
                property(record, key, item, source, depth + 1)
            }
        }
        Value::String(s) => record.push(key, s, source),
        Value::Date(date) => record.push(key, &date.to_xml_format(), source),
        Value::Data(bytes) => record.push(key, &format!("{} bytes", bytes.len()), source),
        Value::Boolean(v) => record.push(key, &v.to_string(), source),
        Value::Integer(v) => record.push(key, &v.to_string(), source),
        Value::Real(v) => record.push(key, &v.to_string(), source),
        _ => record.limited = true,
    }
}

fn expand(reader: impl Read) -> Option<Vec<u8>> {
    const LIMIT: usize = 2 << 20;
    let mut bytes = Vec::new();
    reader
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    (!bytes.is_empty() && bytes.len() <= LIMIT).then_some(bytes)
}

fn adjustments(record: &mut Record, bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }
    if payload(record, bytes) {
        return true;
    }
    // Photos commonly uses raw DEFLATE, without a zlib envelope.
    expand(DeflateDecoder::new(bytes)).is_some_and(|data| payload(record, &data))
        || expand(ZlibDecoder::new(bytes)).is_some_and(|data| payload(record, &data))
}

fn payload(record: &mut Record, bytes: &[u8]) -> bool {
    let start = record.rows.len();
    if bytes.starts_with(b"bplist00") || bytes.starts_with(b"<?xml") {
        if let Some(list) = properties(bytes) {
            property(record, "Adjustments", &list, "Apple Photos", 0);
        }
    } else if bytes.len() <= 2 << 20
        && let Ok(data) = serde_json::from_slice::<Json>(bytes)
    {
        if let Some(items) = data.get("adjustments").and_then(Json::as_array) {
            for item in items.iter().take(256) {
                let name = item
                    .get("identifier")
                    .and_then(Json::as_str)
                    .unwrap_or("Adjustment");
                let enabled = item.get("enabled").and_then(Json::as_bool).unwrap_or(true);
                record.push(
                    if enabled {
                        "Enabled edit"
                    } else {
                        "Disabled edit"
                    },
                    name,
                    "Apple Photos",
                );
                if let Some(settings) = item.get("settings") {
                    flatten(record, name, "settings", settings, 0);
                    if name == "Crop" && enabled {
                        crop(record, &data["metadata"], settings);
                    }
                }
            }
            record.limited |= items.len() > 256;
            flatten(record, "Original", "metadata", &data["metadata"], 0);
            flatten(record, "Version", "versionInfo", &data["versionInfo"], 0);
        } else {
            flatten(record, "Apple Photos", "adjustmentData", &data, 0);
        }
    }
    record.rows.len() > start
}

fn flatten(record: &mut Record, source: &str, key: &str, value: &Json, depth: usize) {
    if depth > 16 || record.rows.len() >= 2048 {
        record.limited = true;
        return;
    }
    match value {
        Json::Object(map) => {
            for (k, v) in map {
                flatten(record, source, k, v, depth + 1)
            }
        }
        Json::Array(items) => {
            for item in items {
                flatten(record, source, key, item, depth + 1)
            }
        }
        Json::String(s) => record.push(key, s, source),
        Json::Null => {}
        _ => record.push(key, &value.to_string(), source),
    }
}

fn crop(record: &mut Record, metadata: &Json, settings: &Json) -> Option<()> {
    if metadata["orientation"].as_i64() != Some(1)
        || settings["straightenAngle"].as_f64().unwrap_or(0.) != 0.
    {
        return None;
    }
    let w = metadata["masterWidth"].as_f64()? as f32;
    let h = metadata["masterHeight"].as_f64()? as f32;
    let x = settings["xOrigin"].as_f64()? as f32;
    let y = settings["yOrigin"].as_f64()? as f32;
    let width = settings["width"].as_f64()? as f32;
    let height = settings["height"].as_f64()? as f32;
    record.set_crop(
        [x / w, 1. - (y + height) / h, (x + width) / w, 1. - y / h],
        "Apple Photos · normalized",
    );
    Some(())
}
