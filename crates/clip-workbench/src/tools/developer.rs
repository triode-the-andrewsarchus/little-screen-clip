//! Scratch buffers live only in this workbench session.
mod patterns;
mod sql;
mod structured;
mod systemd;
use super::cache::Cache;
use base64::prelude::*;
use egui::{ScrollArea, TextEdit, Ui};
use sha2::Digest;
use std::sync::atomic::AtomicBool;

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
    hashes: Hashes,
    timestamp: String,
    uuid: String,
    units: systemd::Units,
    sql: sql::Sql,
    generator: Generator,
}

impl State {
    pub(super) fn show(&mut self, ui: &mut Ui, index: usize) {
        match index {
            0 => self.patterns.show(ui),
            1 => self.structured.show(ui),
            2 => self.codec.show(ui),
            3 => self.hashes.show(ui),
            4 => timestamp(ui, &mut self.timestamp),
            5 => uuid(ui, &mut self.uuid),
            6 => self.units.show(ui),
            7 => self.sql.show(ui),
            _ => self.generator.show(ui),
        }
    }
}
fn editor(ui: &mut Ui, text: &mut String, height: f32, hint: &str) {
    ScrollArea::both()
        .max_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_sized(
                [ui.available_width(), height],
                TextEdit::multiline(text)
                    .code_editor()
                    .hint_text(hint)
                    .char_limit(1_000_000),
            );
        });
}
fn output(ui: &mut Ui, title: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.strong(title);
        if ui.button("Copy").clicked() {
            ui.ctx().copy_text(value.to_owned());
        }
    });
    ScrollArea::both()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.monospace(value);
        });
}
fn field(ui: &mut Ui, label: &str, value: impl ToString) {
    let value = value.to_string();
    ui.horizontal_wrapped(|ui| {
        ui.weak(label);
        if ui
            .button(egui::RichText::new(&value).monospace())
            .on_hover_text("Copy")
            .clicked()
        {
            ui.ctx().copy_text(value);
        }
    });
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
    cache: Cache<(String, usize, bool), String>,
}
impl Codec {
    fn show(&mut self, ui: &mut Ui) {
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
        ui.columns(2, |c| {
            c[0].strong("Input");
            let h = c[0].available_height();
            editor(&mut c[0], &mut self.text, h, "Paste text");
            if let Some(s) = self.cache.get(
                &mut c[1],
                false,
                (self.text.clone(), self.kind, self.decode),
                |(s, k, d), _| codec(&s, k, d),
            ) {
                output(&mut c[1], "Result", s);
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
                utf8(b.decode(s.trim()).map_err(|e| e.to_string())?)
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
#[derive(Default)]
struct Hashes {
    source: usize,
    text: String,
    path: String,
    expected: String,
    cache: Cache<(String, bool, u64), [String; 4]>,
    revision: u64,
}
fn hash((s, file, _): (String, bool, u64), cancel: &AtomicBool) -> Result<[String; 4]> {
    use std::io::Read;
    let mut reader: Box<dyn Read> = if file {
        Box::new(
            little_clip_core::file_source::open_regular_file(std::path::Path::new(&s), true)
                .map_err(|e| e.to_string())?,
        )
    } else {
        Box::new(s.as_bytes())
    };
    let (mut md, mut sha, mut a, mut b) = (
        md5::Md5::new(),
        sha1::Sha1::new(),
        sha2::Sha256::new(),
        sha2::Sha512::new(),
    );
    let mut buf = vec![0; 65536];
    loop {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        md.update(&buf[..n]);
        sha.update(&buf[..n]);
        a.update(&buf[..n]);
        b.update(&buf[..n]);
    }
    Ok([
        hex::encode(a.finalize()),
        hex::encode(b.finalize()),
        hex::encode(sha.finalize()),
        hex::encode(md.finalize()),
    ])
}
impl Hashes {
    fn show(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            controls(ui, &mut self.source, &["Text", "File"]);
        });
        let file = self.source == 1;
        if file {
            ui.horizontal(|ui| {
                if ui
                    .add(
                        TextEdit::singleline(&mut self.path)
                            .desired_width(ui.available_width() - 130.)
                            .hint_text("File path"),
                    )
                    .changed()
                {
                    self.revision = 0;
                }
                if ui.button("Hash file").clicked() {
                    self.revision += 1;
                }
            });
            if self.revision == 0 {
                self.cache.cancel();
                return;
            }
        } else {
            editor(ui, &mut self.text, 112., "Text to hash");
        }
        ui.add(
            TextEdit::singleline(&mut self.expected)
                .hint_text("Compare with expected digest")
                .desired_width(f32::INFINITY),
        );
        ui.separator();
        let input = if file { &self.path } else { &self.text };
        if let Some(digests) = self
            .cache
            .get(ui, false, (input.clone(), file, self.revision), hash)
        {
            if !self.expected.is_empty() {
                let found = digests
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(self.expected.trim()));
                ui.colored_label(
                    if found {
                        ui.visuals().hyperlink_color
                    } else {
                        ui.visuals().error_fg_color
                    },
                    if found {
                        "Digest matches"
                    } else {
                        "No matching digest"
                    },
                );
            }
            for (name, digest) in ["SHA-256", "SHA-512", "SHA-1", "MD5"]
                .into_iter()
                .zip(digests)
            {
                field(ui, name, digest);
            }
        }
    }
}
fn timestamp(ui: &mut Ui, s: &mut String) {
    ui.horizontal(|ui| {
        ui.add(
            TextEdit::singleline(s)
                .desired_width(370.)
                .hint_text("Epoch seconds, milliseconds or ISO 8601"),
        );
        if ui.button("Now").clicked() {
            *s = chrono::Utc::now().to_rfc3339();
        }
    });
    if s.is_empty() {
        return;
    }
    if let Some(ts) = crate::detect_timestamp(s.trim()) {
        ui.separator();
        field(ui, "UTC", ts.utc_iso);
        field(ui, "Local", ts.human_readable);
        field(ui, "Unix seconds", ts.epoch_sec);
        field(ui, "Offset", ts.relative);
        ui.label(ts.day_info);
    } else {
        ui.label("Unrecognized timestamp");
    }
}
fn uuid(ui: &mut Ui, s: &mut String) {
    ui.horizontal_wrapped(|ui| {
        ui.add(
            TextEdit::singleline(s)
                .desired_width(400.)
                .hint_text("Paste a UUID to inspect"),
        );
        if ui.button("Random v4").clicked() {
            *s = uuid::Uuid::new_v4().to_string();
        }
        if ui.button("Time-ordered v7").clicked() {
            *s = uuid::Uuid::now_v7().to_string();
        }
    });
    if s.is_empty() {
        return;
    }
    let Ok(id) = uuid::Uuid::parse_str(s.trim()) else {
        ui.label("Invalid UUID");
        return;
    };
    ui.separator();
    ui.heading(format!(
        "Version {} · {}",
        id.get_version_num(),
        id.get_variant()
    ));
    field(ui, "Canonical", id);
    field(ui, "Compact", id.simple());
    field(ui, "URN", id.urn());
    if let Some(t) = id.get_timestamp() {
        let (s, n) = t.to_unix();
        if let Some(dt) = chrono::DateTime::from_timestamp(s as i64, n) {
            field(ui, "UTC", dt.to_rfc3339());
        }
    }
}
struct Generator {
    count: usize,
    first: i64,
    step: i64,
    kind: usize,
    result: String,
}
impl Default for Generator {
    fn default() -> Self {
        Self {
            count: 20,
            first: 1,
            step: 1,
            kind: 0,
            result: String::new(),
        }
    }
}
impl Generator {
    fn show(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            controls(
                ui,
                &mut self.kind,
                &["CSV", "JSON", "Sequence", "Random numbers", "Lorem ipsum"],
            );
            ui.label("Rows");
            ui.add(egui::DragValue::new(&mut self.count).range(1..=5000));
            if self.kind < 3 {
                ui.label("Start");
                ui.add(egui::DragValue::new(&mut self.first));
                ui.label("Step");
                ui.add(egui::DragValue::new(&mut self.step));
            }
            if ui.button("Generate").clicked() {
                self.result = self.generate();
            }
        });
        output(ui, "Output", &self.result);
    }
    fn generate(&self) -> String {
        let mut rows = vec![];
        if self.kind == 0 {
            rows.push("id,name,email,score".into());
        }
        for i in 0..self.count {
            let id = self.first as i128 + self.step as i128 * i as i128;
            let score = rand::random_range(0..100);
            let name = format!(
                "{} {}",
                ["Ali", "Bea", "Jin", "Kai", "Tess"][rand::random_range(0..5)],
                ["Chen", "Patel", "Jones", "Diaz"][rand::random_range(0..4)]
            );
            rows.push(match self.kind{
                0=>format!("{id},{name},user{id}@example.org,{score}"),
                1=>format!(r#"  {{"id":{id},"name":"{name}","email":"user{id}@example.org","score":{score}}}"#),
                2=>id.to_string(),3=>rand::random::<f64>().to_string(),
                _=>"Lorem ipsum dolor sit amet, consectetur adipiscing elit. Sed posuere urna vel justo pretium, ac tempus ligula consequat.".into(),
            });
        }
        if self.kind == 1 {
            format!("[\n{}\n]", rows.join(",\n"))
        } else {
            rows.join("\n")
        }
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
