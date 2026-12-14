use super::*;
use serde_json::Value;
const FORMATS: &[&str] = &["JSON", "YAML", "TOML", "XML", "CSV"];
#[derive(Default)]
pub(super) struct Editor {
    text: String,
    from: usize,
    to: usize,
    tree: bool,
    cache: Cache<(String, usize, usize), (Value, Result<String>)>,
}
fn convert(
    (text, from, to): (String, usize, usize),
    _: &AtomicBool,
) -> Result<(Value, Result<String>)> {
    let value: Value = match from {
        0 => serde_json::from_str(&text).map_err(|e| e.to_string())?,
        1 => serde_saphyr::from_str(&text).map_err(|e| e.to_string())?,
        2 => toml::from_str(&text).map_err(|e| e.to_string())?,
        3 => quick_xml::de::from_str(&text).map_err(|e| e.to_string())?,
        _ => {
            let mut reader = csv::Reader::from_reader(text.as_bytes());
            let headers = reader.headers().map_err(|e| e.to_string())?.clone();
            if headers
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
                != headers.len()
            {
                return Err("CSV column names must be unique".into());
            }
            let rows = reader
                .records()
                .map(|r| {
                    let r = r.map_err(|e| e.to_string())?;
                    Ok(Value::Object(
                        headers
                            .iter()
                            .zip(r.iter())
                            .map(|(k, v)| (k.to_owned(), Value::String(v.into())))
                            .collect(),
                    ))
                })
                .collect::<Result<Vec<_>>>()?;
            Value::Array(rows)
        }
    };
    let out = match to {
        0 => serde_json::to_string_pretty(&value).map_err(|e| e.to_string()),
        1 => serde_saphyr::to_string(&value).map_err(|e| e.to_string()),
        2 => toml::to_string_pretty(&value).map_err(|e| e.to_string()),
        3 => quick_xml::se::to_string_with_root("root", &value).map_err(|e| e.to_string()),
        _ => to_csv(&value),
    };
    Ok((value, out))
}
fn to_csv(v: &Value) -> Result<String> {
    let rows = v.as_array().ok_or("CSV requires an array of records")?;
    let columns = rows
        .first()
        .and_then(Value::as_object)
        .ok_or("Expected a nonempty array of objects")?;
    let mut w = csv::Writer::from_writer(Vec::new());
    w.write_record(columns.keys()).map_err(|e| e.to_string())?;
    for row in rows {
        let row = row
            .as_object()
            .filter(|row| row.keys().eq(columns.keys()))
            .ok_or("Rows need identical columns")?;
        w.write_record(
            row.values()
                .map(|v| v.as_str().map_or_else(|| v.to_string(), String::from)),
        )
        .map_err(|e| e.to_string())?;
    }
    String::from_utf8(w.into_inner().map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
fn branch(ui: &mut Ui, key: &str, v: &Value, depth: usize) {
    if !v.is_object() && !v.is_array() {
        ui.horizontal_wrapped(|ui| {
            ui.weak(key);
            ui.monospace(v.to_string());
        });
        return;
    }
    egui::CollapsingHeader::new(key)
        .default_open(depth < 1)
        .show(ui, |ui| {
            if let Some(obj) = v.as_object() {
                for (k, v) in obj.iter().take(500) {
                    branch(ui, k, v, depth + 1)
                }
            }
            if let Some(arr) = v.as_array() {
                for (i, v) in arr.iter().take(500).enumerate() {
                    branch(ui, &format!("[{i}]"), v, depth + 1)
                }
            }
            if v.as_array().is_some_and(|a| a.len() > 500)
                || v.as_object().is_some_and(|a| a.len() > 500)
            {
                ui.weak("First 500 entries");
            }
        });
}
impl Editor {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.columns(2, |cols| {
            let [l, r] = cols else {
                return;
            };
            l.horizontal_wrapped(|ui| {
                ui.strong("From");
                controls(ui, &mut self.from, FORMATS);
            });
            r.horizontal_wrapped(|ui| {
                ui.strong("To");
                controls(ui, &mut self.to, FORMATS);
                ui.separator();
                ui.toggle_value(&mut self.tree, "Tree");
            });
            let h = l.available_height();
            editor(l, &mut self.text, h, "Paste a document");
            if self.text.trim().is_empty() {
                return;
            }
            if let Some((v, out)) =
                self.cache
                    .get(r, false, (self.text.clone(), self.from, self.to), convert)
            {
                if self.tree {
                    ScrollArea::vertical().show(r, |ui| branch(ui, "Document", v, 0));
                } else {
                    match out {
                        Ok(text) => output(r, "Formatted", text),
                        Err(e) => {
                            r.colored_label(r.visuals().error_fg_color, e);
                        }
                    }
                }
            }
        });
    }
}
#[test]
fn preserves_csv_quoting() {
    let (_, csv) = convert(
        ("name,tags\nAda,\"x,y\"\n".into(), 4, 4),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(csv.unwrap().contains("\"x,y\""));
}
