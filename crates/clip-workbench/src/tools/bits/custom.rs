use super::{Icon, Word};
use crate::tools::settings::{JsonFile, STORAGE, Writer};
use egui::{Button, TextEdit, Ui};
use little_clip_core::{config::get_user_config_path, jobs::task::Task};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Clone, Serialize, Deserialize)]
struct Parameters {
    polynomial: String,
    initial: String,
    #[serde(default)]
    refin: bool,
    #[serde(default)]
    refout: bool,
    #[serde(default = "zero")]
    xor: String,
}

fn zero() -> String {
    "0".into()
}
impl Parameters {
    fn parse(&self, width: u32) -> Option<(u16, u16)> {
        Self::hex(&self.xor, width)?;
        Some((
            Self::hex(&self.polynomial, width)?,
            Self::hex(&self.initial, width)?,
        ))
    }
    fn hex(s: &str, width: u32) -> Option<u16> {
        if s.len() > 16 {
            return None;
        }
        let s = s.trim();
        let digits = s
            .strip_prefix("0x")
            .or_else(|| s.strip_prefix("0X"))
            .unwrap_or(s);
        if digits.len() > (width / 4) as usize || !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        u16::from_str_radix(digits, 16).ok()
    }

    fn row(&mut self, ui: &mut Ui, width: u32, data: &[u8], advanced: bool) -> bool {
        let digits = (width / 4) as usize;
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("CRC-{width} (Custom)")).on_hover_text(
                "Open Details for reflection and final XOR. Omit the leading polynomial term.",
            );
            for (label, text) in [("Poly", &mut self.polynomial), ("Init", &mut self.initial)] {
                ui.weak(label);
                changed |= ui
                    .add(
                        TextEdit::singleline(text)
                            .align(egui::Align2::LEFT_CENTER)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(72.),
                    )
                    .on_hover_text(format!(
                        "Enter 1–{digits} hex digits, optionally prefixed with 0x"
                    ))
                    .changed();
            }
            if let Some((poly, init)) = self.parse(width) {
                let value = self.calculate(data, width, poly, init);
                let hex = format!("0x{value:0digits$X}");
                let icon = Icon::Copy.image_tinted(15., ui.visuals().text_color());
                if ui
                    .add(Button::image(icon).frame(false))
                    .on_hover_text("Copy CRC")
                    .clicked()
                {
                    ui.ctx().copy_text(hex.clone());
                }
                ui.monospace(hex);
            } else {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    if Self::hex(&self.xor, width).is_none() {
                        format!("XOR out needs 1–{digits} hex digits")
                    } else {
                        format!("Poly and Init need 1–{digits} hex digits")
                    },
                );
            }
        });
        if advanced || Self::hex(&self.xor, width).is_none() {
            ui.horizontal_wrapped(|ui| {
                changed |= ui
                    .checkbox(&mut self.refin, "RefIn")
                    .on_hover_text("Reverse each input byte")
                    .changed();
                changed |= ui
                    .checkbox(&mut self.refout, "RefOut")
                    .on_hover_text("Reverse the final register before XOR")
                    .changed();
                ui.label("XOR out");
                changed |= ui
                    .add(
                        TextEdit::singleline(&mut self.xor)
                            .align(egui::Align2::LEFT_CENTER)
                            .desired_width(76.),
                    )
                    .changed();
            });
        }
        changed
    }
    fn calculate(&self, data: &[u8], width: u32, poly: u16, init: u16) -> u16 {
        let mut bytes = data.to_vec();
        if self.refin {
            bytes.iter_mut().for_each(|v| *v = v.reverse_bits());
        }
        let crc = checksum(&bytes, width, poly, init);
        let result = if self.refout {
            crc.reverse_bits() >> (16 - width)
        } else {
            crc
        };
        result ^ Self::hex(&self.xor, width).unwrap_or(0)
    }
}

// The word is at most eight bytes, so dynamic polynomials need no lookup table.
fn checksum(data: &[u8], width: u32, poly: u16, mut crc: u16) -> u16 {
    let top = 1 << (width - 1);
    for &byte in data {
        crc ^= u16::from(byte) << (width - 8);
        for _ in 0..8 {
            crc = (crc << 1) ^ if crc & top != 0 { poly } else { 0 };
        }
    }
    crc & (u16::MAX >> (16 - width))
}

#[derive(Clone, Serialize, Deserialize)]
struct Settings {
    crc8: Parameters,
    crc16: Parameters,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            crc8: Parameters {
                polynomial: "07".into(),
                refin: false,
                refout: false,
                xor: zero(),
                initial: "00".into(),
            },
            crc16: Parameters {
                polynomial: "1021".into(),
                refin: false,
                refout: false,
                xor: zero(),
                initial: "FFFF".into(),
            },
        }
    }
}

pub(super) struct Custom {
    load: Option<Task<Result<Document, String>>>,
    document: Option<Document>,
    writer: Writer<JsonFile>,
    dirty: Option<Instant>,
    error: Option<String>,
}

struct Document {
    fields: Settings,
    valid: Settings,
    file: JsonFile,
    invalid: bool,
}

impl Document {
    fn read(path: Option<PathBuf>) -> Result<Self, String> {
        let path = path.ok_or("No user configuration directory")?;
        let (file, bytes) = JsonFile::snapshot(&path)?;
        let settings = bytes
            .as_deref()
            .and_then(|bytes| serde_json::from_slice::<Settings>(bytes).ok())
            .filter(|s| s.crc8.parse(8).is_some() && s.crc16.parse(16).is_some());
        let invalid = bytes.is_some() && settings.is_none();
        let valid = settings.unwrap_or_default();
        Ok(Self {
            file,
            fields: valid.clone(),
            valid,
            invalid,
        })
    }
}

impl Custom {
    pub fn load() -> Self {
        Self {
            load: Some(Task::start_unbounded(&STORAGE, |_| {
                Document::read(get_user_config_path().map(|p| p.with_file_name("bit-crc.json")))
            })),
            document: None,
            writer: Writer::default(),
            dirty: None,
            error: None,
        }
    }
    pub fn poll(&mut self, ctx: &egui::Context, closing: bool) -> bool {
        if let Some(task) = &self.load {
            if let Some(result) = task.poll() {
                self.load = None;
                match result.map_err(|e| e.to_string()).and_then(|r| r) {
                    Ok(document) => self.document = Some(document),
                    Err(e) => self.error = Some(e),
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(25));
            }
        }
        let Some(doc) = &mut self.document else {
            return false;
        };
        if let Some(file) = self.writer.poll(ctx) {
            doc.file = file;
            doc.invalid = false;
        }
        if let Some(at) = self.dirty
            && !self.writer.busy()
        {
            if closing || at <= Instant::now() {
                self.dirty = None;
                let mut file = doc.file.clone();
                let settings = doc.valid.clone();
                self.writer.start(ctx, move || {
                    file.write(&settings)?;
                    Ok(file)
                });
            } else {
                ctx.request_repaint_after(at.saturating_duration_since(Instant::now()));
            }
        }
        self.writer.busy() || self.dirty.is_some()
    }
    pub fn show(&mut self, ui: &mut Ui, word: Word, little: bool, advanced: bool) {
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
            if ui.button("Retry loading CRC settings").clicked() {
                *self = Self::load();
            }
            return;
        }
        let Some(doc) = &mut self.document else {
            ui.spinner();
            return;
        };
        if doc.invalid {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Invalid CRC settings. Editing will replace them.",
            );
        }
        let data = word.active_bytes(little);
        let count = if ui.available_width() >= 1070. { 2 } else { 1 };
        let mut save = false;
        ui.columns(count, |cols| {
            for (i, (width, fields, valid)) in [
                (8, &mut doc.fields.crc8, &mut doc.valid.crc8),
                (16, &mut doc.fields.crc16, &mut doc.valid.crc16),
            ]
            .into_iter()
            .enumerate()
            {
                if fields.row(&mut cols[i % count], width, &data, advanced)
                    && fields.parse(width).is_some()
                {
                    *valid = fields.clone();
                    save = true;
                }
            }
        });
        if save {
            self.dirty = Some(Instant::now() + Duration::from_millis(250));
            ui.ctx().request_repaint();
        }
        if let Some(error) = &self.writer.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_reference_crcs() {
        let bytes = b"123456789";
        let mut p = Settings::default().crc16;
        p.refin = true;
        p.refout = true;
        p.xor = "ffff".into();
        assert_eq!(p.calculate(bytes, 16, 0x1021, 0xffff), 0x906e);
        assert_eq!(checksum(bytes, 8, 7, 0), 0xF4);
        assert_eq!(checksum(bytes, 16, 0x1021, 0xffff), 0x29B1);
        assert_eq!(checksum(bytes, 16, 0x1021, 0), 0x31C3);
        assert_eq!(checksum(bytes, 8, 0x1D, 0xFF), 0xB4);
    }

    #[test]
    fn validates_width_and_optional_hex_prefix() {
        let mut p = Parameters {
            polynomial: "0X1d".into(),
            refin: false,
            refout: false,
            xor: zero(),
            initial: "ff".into(),
        };
        assert_eq!(p.parse(8), Some((29, 255)));
        for bad in ["", "0x", "100", "-1", "GG"] {
            p.initial = bad.into();
            assert_eq!(p.parse(8), None);
        }
    }

    #[test]
    fn settings_survive_creation_and_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = Some(dir.path().join("config/bit-crc.json"));
        let mut doc = Document::read(path.clone()).unwrap();
        doc.valid.crc8.polynomial = "1D".into();
        let mut c = Custom {
            document: Some(doc),
            load: None,
            writer: Writer::default(),
            dirty: Some(Instant::now() + Duration::from_secs(60)),
            error: None,
        };
        let ctx = egui::Context::default();
        assert!(c.poll(&ctx, false));
        assert!(!c.writer.busy());
        assert!(c.poll(&ctx, true));
        assert!(c.writer.busy());
        c.document.as_mut().unwrap().valid.crc16.initial = "0xABCD".into();
        c.dirty = Some(Instant::now());
        let deadline = Instant::now() + Duration::from_secs(5);
        while c.poll(&ctx, true) {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(c.writer.error, None);
        let restored = Document::read(path).unwrap();
        assert_eq!(restored.fields.crc8.parse(8), Some((29, 0)));
        assert_eq!(restored.fields.crc16.parse(16), Some((0x1021, 0xABCD)));
    }
}
