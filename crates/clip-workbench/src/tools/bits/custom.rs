use super::{Icon, Word};
use egui::{Button, TextEdit, Ui};
use little_clip_core::{
    config::get_user_config_path,
    file_source::{FileSource, create_file_in, read_file_snapshot_with_source},
    kernel_interface::create_content_directory,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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
        let hex = |s: &str| {
            if s.len() > 16 {
                return None;
            }
            let s = s.trim();
            let digits = s
                .strip_prefix("0x")
                .or_else(|| s.strip_prefix("0X"))
                .unwrap_or(s);
            if digits.len() > (width / 4) as usize || !digits.bytes().all(|c| c.is_ascii_hexdigit())
            {
                return None;
            }
            u16::from_str_radix(digits, 16).ok()
        };
        hex(&self.xor)?;
        Some((hex(&self.polynomial)?, hex(&self.initial)?))
    }

    fn row(&mut self, ui: &mut Ui, width: u32, data: &[u8], advanced: bool) -> bool {
        let digits = (width / 4) as usize;
        let mut changed = false;
        ui.horizontal(|ui| {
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
                    format!("1–{digits} hex digits"),
                );
            }
        });
        if advanced {
            ui.horizontal(|ui| {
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
        let xor = self.xor.trim();
        result
            ^ u16::from_str_radix(
                xor.strip_prefix("0x")
                    .or_else(|| xor.strip_prefix("0X"))
                    .unwrap_or(xor),
                16,
            )
            .unwrap_or(0)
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
    fields: Settings,
    valid: Settings,
    path: PathBuf,
    source: Option<FileSource>,
    error: Option<String>,
}

impl Custom {
    pub fn load() -> Self {
        let path = get_user_config_path().map(|p| p.with_file_name("bit-crc.json"));
        Self::read(path)
    }

    fn read(path: Option<PathBuf>) -> Self {
        let mut valid = Settings::default();
        let mut source = None;
        let mut error = None;
        if let Some(path) = &path {
            match read_file_snapshot_with_source(path, 4096) {
                Ok((bytes, file)) => {
                    source = Some(file);
                    match serde_json::from_slice::<Settings>(&bytes) {
                        Ok(saved)
                            if saved.crc8.parse(8).is_some() && saved.crc16.parse(16).is_some() =>
                        {
                            valid = saved
                        }
                        _ => error = Some("Invalid CRC settings. Using defaults.".into()),
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => error = Some(e.to_string()),
            }
        } else {
            error = Some("No user configuration directory".into());
        }
        Self {
            fields: valid.clone(),
            valid,
            path: path.unwrap_or_default(),
            source,
            error,
        }
    }

    fn save(&mut self) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(&self.valid).map_err(|e| e.to_string())?;
        self.source = Some(match &self.source {
            Some(file) => file.write(&self.path, &bytes)?,
            None => {
                let dir = create_content_directory(
                    self.path
                        .parent()
                        .ok_or("No user configuration directory")?,
                )
                .map_err(|e| e.to_string())?;
                FileSource::capture_file(&create_file_in(&self.path, &bytes, &dir)?)?
            }
        });
        Ok(())
    }

    pub fn show(&mut self, ui: &mut Ui, word: Word, little: bool, advanced: bool) {
        let data = word.active_bytes(little);
        let count = if ui.available_width() >= 1070. { 2 } else { 1 };
        let mut save = false;
        ui.columns(count, |cols| {
            for (i, (width, fields, valid)) in [
                (8, &mut self.fields.crc8, &mut self.valid.crc8),
                (16, &mut self.fields.crc16, &mut self.valid.crc16),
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
            self.error = self.save().err();
        }
        if let Some(error) = &self.error {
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
        let mut c = Custom::read(path.clone());
        c.valid.crc8.polynomial = "1D".into();
        c.save().unwrap();
        c.valid.crc16.initial = "0xABCD".into();
        c.save().unwrap();
        let restored = Custom::read(path);
        assert_eq!(restored.fields.crc8.parse(8), Some((29, 0)));
        assert_eq!(restored.fields.crc16.parse(16), Some((0x1021, 0xABCD)));
    }
}
