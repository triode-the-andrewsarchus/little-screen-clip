use super::*;
use serde_json::Value;
mod c;
mod capn;
mod conversion;
mod definition;
mod protobuf;
mod schema;
use conversion::{Output, Request, Side, convert};

const CAPNP: usize = 5;
const PROTO: usize = 6;
const C: usize = 7;
const FORMATS: &[&str] = &[
    "JSON",
    "YAML",
    "TOML",
    "XML",
    "CSV",
    "Cap’n Proto",
    "Protobuf",
    "C struct",
];

fn parse_document(text: &str, from: usize) -> Result<Value> {
    let value: Value = match from {
        0 => serde_json::from_str(text).map_err(|e| e.to_string())?,
        1 => serde_saphyr::from_str(text).map_err(|e| e.to_string())?,
        2 => toml::from_str(text).map_err(|e| e.to_string())?,
        3 => quick_xml::de::from_str(text).map_err(|e| e.to_string())?,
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
    Ok(value)
}
fn write_document(value: &Value, to: usize, compact: bool) -> Result<String> {
    match to {
        0 if compact => serde_json::to_string(value).map_err(|e| e.to_string()),
        0 => serde_json::to_string_pretty(value).map_err(|e| e.to_string()),
        1 => serde_saphyr::to_string(value).map_err(|e| e.to_string()),
        2 => toml::to_string_pretty(value).map_err(|e| e.to_string()),
        3 => quick_xml::se::to_string_with_root("root", value).map_err(|e| e.to_string()),
        _ => to_csv(value),
    }
}
fn to_csv(v: &Value) -> Result<String> {
    let rows = if v.is_object() {
        std::slice::from_ref(v)
    } else {
        v.as_array()
            .ok_or("CSV requires an object or an array of records")?
    };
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
    let n = v
        .as_object()
        .map_or_else(|| v.as_array().map_or(0, Vec::len), |o| o.len());
    egui::CollapsingHeader::new(format!("{key}  ·  {n}"))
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
const EXAMPLES: [&str; 5] = [
    r#"[{"name":"Iris","qty":3},{"name":"Mint","qty":6}]"#,
    "- name: Iris\n  qty: 3\n- name: Mint\n  qty: 6",
    "[[plants]]\nname = \"Iris\"\nqty = 3",
    "<plant><name>Iris</name><qty>3</qty></plant>",
    "name,qty\nIris,3\nMint,6",
];
const DEFINITIONS: [&str; 3] = [
    "struct Packet {\n  id @0 :UInt32;\n}",
    "syntax = \"proto3\";\nmessage Packet {\n  uint32 id = 1;\n}",
    "#include <stdint.h>\nstruct Packet {\n  uint32_t id;\n};",
];

impl Side {
    fn output_len(&self, text: &str) -> usize {
        if !self.binary() {
            text.len()
        } else if self.base64 {
            text.len() / 4 * 3 - text.bytes().rev().take_while(|b| *b == b'=').count()
        } else {
            text.len() / 2
        }
    }

    fn controls(&mut self, ui: &mut Ui, title: &str) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(title);
            controls(ui, &mut self.format, FORMATS);
        });
        if self.format >= CAPNP {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.bytes, false, "Definition");
                ui.selectable_value(&mut self.bytes, true, "Bytes");
                if self.bytes {
                    ui.separator();
                    ui.selectable_value(&mut self.base64, false, "Hex");
                    ui.selectable_value(&mut self.base64, true, "Base64");
                    if self.format == CAPNP {
                        ui.checkbox(&mut self.packed, "Packed")
                            .on_hover_text("Cap’n Proto packed stream framing");
                    }
                    if self.format == C {
                        ui.separator();
                        ui.selectable_value(&mut self.big, false, "Little-endian");
                        ui.selectable_value(&mut self.big, true, "Big-endian");
                        ui.checkbox(&mut self.packed, "Packed").on_hover_text(
                            "Skip all alignment padding. Unchecked uses natural LP64 alignment.",
                        );
                    }
                }
            });
        }
        ui.separator();
    }

    fn definition_editor(&mut self, ui: &mut Ui, title: &str) {
        if !self.binary() {
            return;
        }
        ui.push_id(title, |ui| {
            heading(ui, title, |ui| {
                view::clear_text(ui, &mut self.definition);
                copy(ui, "Copy", &self.definition);
            });
            editor(
                ui,
                &mut self.definition,
                (ui.available_height() * 0.36).clamp(76., 220.),
                DEFINITIONS[self.format - CAPNP],
            );
        });
    }
}

impl Request {
    fn example(&mut self) {
        let side = &mut self.from;
        if side.format < CAPNP {
            self.text = if self.to.format >= CAPNP {
                [
                    r#"{"id":150}"#,
                    "id: 150",
                    "id = 150",
                    "<packet><id>150</id></packet>",
                    "id\n150",
                ][side.format]
                    .into()
            } else {
                EXAMPLES[side.format].into()
            };
            return;
        }
        side.definition = DEFINITIONS[side.format - CAPNP].into();
        if side.bytes {
            let bytes: &[u8] = match side.format {
                CAPNP if side.packed => &[16, 2, 16, 1, 1, 150],
                CAPNP => &[
                    0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 150, 0, 0, 0, 0, 0, 0, 0,
                ],
                PROTO => &[8, 150, 1],
                _ if side.big => &[0, 0, 0, 150],
                _ => &[150, 0, 0, 0],
            };
            self.text = side.display_bytes(bytes);
        }
    }

    fn guidance(&self) -> Option<&'static str> {
        if self.to.definition_only() && self.to.format != self.from.format {
            Some(match self.to.format {
                C => "Check field order and widths. Strings without a known size become char[64].",
                CAPNP => {
                    "Check generated names and widths. Fields use camelCase and fresh ordinals starting at 0."
                }
                _ => {
                    "Check field types and numbers. Tags start at 1 and fixed arrays become repeated fields."
                }
            })
        } else if self.from.definition_only() && self.to.format < CAPNP {
            Some("Template with placeholder values. Use as input to edit the record.")
        } else if self.from.format == C || self.to.format == C {
            Some(
                "LP64 alignment unless packed. Padding is zeroed on write. char[N] holds UTF-8 up to the first NUL.",
            )
        } else if self.from.binary() || self.to.binary() {
            Some(
                "One message per conversion. Field names must match. Binary fields use Base64 inside documents.",
            )
        } else {
            None
        }
    }
}

#[derive(Default)]
pub(super) struct Editor {
    request: Request,
    previous: Option<Request>,
    tree: bool,
    cache: Cache<Request, Output>,
}

impl Editor {
    pub(super) fn show(&mut self, ui: &mut Ui, hand: Option<&str>) {
        ui.columns(2, |cols| {
            let [l, r] = cols else {
                return;
            };
            self.request.from.controls(l, "From");
            self.request.to.controls(r, "To");
            self.input(l, hand);
            self.request.to.definition_editor(r, "Output definition");
            if self.request.source().trim().is_empty()
                && !(self.request.from.binary()
                    && self.request.from.format == PROTO
                    && !self.request.from.definition.trim().is_empty())
            {
                self.reference(r);
                return;
            }
            self.output(r);
        });
    }

    fn input(&mut self, ui: &mut Ui, hand: Option<&str>) {
        self.request.from.definition_editor(ui, "Input definition");
        let from = &self.request.from;
        let (title, hint) = if from.binary() {
            (
                "Bytes",
                if from.base64 {
                    "Paste Base64"
                } else {
                    "Paste hexadecimal bytes"
                },
            )
        } else if from.definition_only() {
            ("Definition", DEFINITIONS[from.format - CAPNP])
        } else {
            ("Source", "Paste a document to format or convert")
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong(title);
            view::left_hand(ui, hand, self.request.source(), 1_000_000);
            if ui.button("Example").clicked() {
                self.previous = Some(self.request.clone());
                self.request.example();
            }
            if ui
                .add_enabled(
                    !self.request.source().is_empty(),
                    egui::Button::new("Clear"),
                )
                .clicked()
            {
                self.previous = Some(self.request.clone());
                self.request.source().clear();
            }
            if self.previous.is_some()
                && ui.button("Restore input").clicked()
                && let Some(prev) = self.previous.take()
            {
                self.request = prev;
            }
        });
        editor(ui, self.request.source(), ui.available_height(), hint);
    }

    fn reference(&mut self, ui: &mut Ui) {
        let mut example = self.request.clone();
        example.example();
        if example.to.binary() && example.to.definition.is_empty() {
            self.cache.cancel();
            ui.weak(
                "Enter the output definition above, then paste one record or load the example.",
            );
            return;
        }
        let input = if example.from.binary() {
            format!("{}\n\n{}", example.from.definition, example.text)
        } else {
            example.source().clone()
        };
        if let Some(out) = self.cache.get(ui, false, example, convert) {
            let text = match &out.text {
                Ok(s) | Err(s) => s,
            };
            transform::reference(ui, "Example conversion", &input, text);
        }
    }

    fn output(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.tree, false, "Output");
            ui.selectable_value(&mut self.tree, true, "Tree");
            if !self.tree && self.request.to.format == 0 {
                ui.checkbox(&mut self.request.compact, "Minify");
            }
        });
        if let Some(msg) = self.request.guidance() {
            ui.weak(msg);
        }
        let Some(out) = self.cache.get(ui, false, self.request.clone(), convert) else {
            return;
        };
        if self.tree {
            let title = if self.request.from.definition_only() {
                "Template"
            } else {
                "Document"
            };
            ScrollArea::both()
                .id_salt("document")
                .show(ui, |ui| branch(ui, title, &out.value, 0));
            return;
        }
        match &out.text {
            Ok(text) => {
                let n = self.request.to.output_len(text);
                ui.horizontal_wrapped(|ui| {
                    copy(ui, "Copy", text);
                    if ui
                        .add_enabled(text.len() <= 1_000_000, egui::Button::new("Use as input"))
                        .clicked()
                    {
                        self.previous = Some(self.request.clone());
                        self.request.use_output(text);
                    }
                    if self.request.to.definition_only()
                        && !self.request.from.definition_only()
                        && ui.button("Use for bytes").clicked()
                    {
                        self.previous = Some(self.request.clone());
                        self.request.to.definition = text.clone();
                        self.request.to.bytes = true;
                    }
                    ui.weak(format!("{n} bytes"));
                });
                if text.is_empty() && self.request.to.binary() {
                    ui.weak("Empty message · 0 bytes");
                }
                code(ui, text, ui.available_height());
            }
            Err(e) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        }
    }
}

#[cfg(test)]
mod tests;
