//! Scratch buffers live only in this workbench session.
mod generator;
mod hashes;
mod inspect;
mod patterns;
mod transform;
use super::view;
use view::{code, copy, editor, field, heading, panel, primary};
mod sql;
mod structured;
mod systemd;
use super::cache::Cache;
use base64::prelude::*;
use egui::{ScrollArea, TextEdit, Ui};

use std::sync::atomic::AtomicBool;

pub(super) const HASH_PAGE: usize = 3;
pub(super) const TABS: &[&str] = &[
    "Regex",
    "Structured data",
    "Encode",
    "Hashes",
    "Timestamp",
    "UUID",
    "Systemd",
    "SQLite",
    "Generate",
];
type Result<T> = std::result::Result<T, String>;
#[derive(Default)]
pub(super) struct State {
    patterns: patterns::Patterns,
    structured: structured::Editor,
    codec: Codec,
    hashes: hashes::Hashes,
    timestamp: inspect::Timestamp,
    uuid: inspect::Ids,
    units: systemd::Units,
    sql: sql::Sql,
    generator: generator::Generator,
}

impl State {
    pub(super) fn suspend(&mut self) {
        self.sql.cancel();
    }
    pub(super) fn hash_drop(&mut self, path: Option<std::path::PathBuf>, hovered: bool) {
        self.hashes.hovered = hovered;
        if let Some(path) = path {
            self.hashes.open(path);
        }
    }
    pub(super) fn show(&mut self, ui: &mut Ui, index: usize, hand: Option<&str>) {
        if index != 7 {
            self.sql.cancel();
        }
        ui.push_id(("developer", index), |ui| match index {
            0 => self.patterns.show(ui, hand),
            1 => self.structured.show(ui, hand),
            2 => self.codec.show(ui, hand),
            HASH_PAGE => self.hashes.show(ui, hand),
            4 => self.timestamp.show(ui),
            5 => self.uuid.show(ui),
            6 => self.units.show(ui),
            7 => self.sql.show(ui, hand),
            _ => self.generator.show(ui),
        });
    }
}
fn controls(ui: &mut Ui, selected: &mut usize, names: &[&str]) {
    for (i, name) in names.iter().enumerate() {
        ui.selectable_value(selected, i, *name);
    }
}
#[derive(Default)]
struct Codec {
    text: String,
    kind: usize,
    decode: bool,
    swap: transform::Swap,
    cache: Cache<(String, usize, bool), String>,
}
impl Codec {
    fn show(&mut self, ui: &mut Ui, hand: Option<&str>) {
        ui.horizontal_wrapped(|ui| {
            controls(
                ui,
                &mut self.kind,
                &["Base64", "Base64 URL", "Hex", "URL", "HTML", "Unicode"],
            );
            ui.separator();
            ui.selectable_value(&mut self.decode, false, "Encode");
            ui.selectable_value(&mut self.decode, true, "Decode");
        });
        ui.separator();
        let (input, output) = if self.decode {
            ("Encoded input", "Decoded text")
        } else {
            ("Plain text", "Encoded result")
        };
        ui.columns(2, |cols| {
            let [l, r] = cols else {
                return;
            };
            if let Some((k, d)) = self.swap.source(
                l,
                input,
                "Type or paste UTF-8 text",
                &mut self.text,
                [self.kind, self.decode as usize],
                hand,
            ) {
                self.kind = k;
                self.decode = d != 0;
            }
            if self.text.is_empty() {
                let plain = "Café & tea / 2";
                let encoded = codec(plain, self.kind, false).unwrap_or_default();
                let (a, b) = if self.decode {
                    (encoded.as_str(), plain)
                } else {
                    (plain, encoded.as_str())
                };
                transform::reference(r, output, a, b);
                return;
            }
            if let Some(result) = self.cache.get(
                r,
                false,
                (self.text.clone(), self.kind, self.decode),
                |(s, k, d), _| codec(&s, k, d),
            ) {
                heading(r, output, |ui| {
                    copy(ui, "Copy", result);
                    if ui
                        .add_enabled(result.len() <= 1_000_000, egui::Button::new("Reverse"))
                        .on_hover_text("Use the result as input and switch direction")
                        .clicked()
                    {
                        self.swap.replace(
                            &mut self.text,
                            [self.kind, self.decode as usize],
                            result,
                        );
                        self.decode = !self.decode;
                    }
                    ui.weak(format!("{} bytes", result.len()));
                });
                code(r, result, r.available_height());
            }
        });
    }
}
fn codec(s: &str, kind: usize, decode: bool) -> Result<String> {
    use percent_encoding::*;
    let utf8 = |v| String::from_utf8(v).map_err(|_| "Decoded bytes are not UTF-8".to_string());
    match (kind, decode) {
        (0 | 1, _) => {
            let b = if kind == 0 {
                BASE64_STANDARD
            } else {
                BASE64_URL_SAFE_NO_PAD
            };
            if decode {
                let compact = s.split_ascii_whitespace().collect::<String>();
                let decoded = b
                    .decode(&compact)
                    .or_else(|_| {
                        if kind == 0 {
                            BASE64_STANDARD_NO_PAD.decode(&compact)
                        } else {
                            BASE64_URL_SAFE.decode(&compact)
                        }
                    })
                    .map_err(|e| e.to_string())?;
                utf8(decoded)
            } else {
                Ok(b.encode(s))
            }
        }
        (2, false) => Ok(hex::encode(s)),
        (2, true) => {
            let hex = s.split_whitespace().collect::<String>();
            if !hex.is_ascii() || !hex.len().is_multiple_of(2) {
                return Err("Enter pairs of hexadecimal digits".into());
            }
            utf8(
                (0..hex.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|e| e.to_string()))
                    .collect::<Result<Vec<_>>>()?,
            )
        }
        (3, false) => Ok(utf8_percent_encode(s, NON_ALPHANUMERIC).to_string()),
        (3, true) => utf8(percent_decode_str(s).collect()),
        (4, false) => Ok(htmlize::escape_all_quotes(s).into_owned()),
        (4, true) => Ok(htmlize::unescape(s).into_owned()),
        (_, false) => Ok(s.encode_utf16().map(|n| format!("\\u{n:04x}")).collect()),
        (_, true) => serde_json::from_str(&format!("\"{s}\"")).map_err(|e| e.to_string()),
    }
}
#[test]
fn codecs_roundtrip_unicode() {
    for k in 0..6 {
        let text = "Cat 🐈 <&>\n";
        assert_eq!(
            codec(&codec(text, k, false).unwrap(), k, true).unwrap(),
            text
        );
    }
}
