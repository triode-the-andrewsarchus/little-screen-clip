use super::hex;
use egui::{ComboBox, Grid, TextEdit, Ui};
use little_clip_core::engineering::tags::ndef::RecordData;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Text,
    Link,
    Contact,
    Address,
    Location,
    Phone,
    Sms,
    Email,
    Wifi,
    Bluetooth,
    App,
    Poster,
    Mime,
    External,
    Raw,
}

impl Kind {
    pub(super) const ALL: &[Self] = &[
        Self::Text,
        Self::Link,
        Self::Contact,
        Self::Address,
        Self::Location,
        Self::Phone,
        Self::Sms,
        Self::Email,
        Self::Wifi,
        Self::Bluetooth,
        Self::App,
        Self::Poster,
        Self::Mime,
        Self::External,
        Self::Raw,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Link => "URL or URI",
            Self::Contact => "Contact",
            Self::Address => "Street address",
            Self::Location => "Coordinates",
            Self::Phone => "Phone",
            Self::Sms => "SMS",
            Self::Email => "Email",
            Self::Wifi => "Wi-Fi",
            Self::Bluetooth => "Bluetooth",
            Self::App => "Android application",
            Self::Poster => "Smart poster",
            Self::Mime => "MIME text",
            Self::External => "External type",
            Self::Raw => "Raw record",
        }
    }

    fn fields(self) -> &'static [&'static str] {
        match self {
            Self::Text => &["Language", "Text"],
            Self::Link => &["URL or URI"],
            Self::Contact => &["Name", "Phone", "Email", "Organization"],
            Self::Address => &["Address"],
            Self::Location => &["Latitude", "Longitude"],
            Self::Phone => &["Phone number"],
            Self::Sms => &["Phone number", "Message"],
            Self::Email => &["Recipient", "Subject", "Message"],
            Self::Wifi => &["Network name", "Network key"],
            Self::Bluetooth => &["MAC address", "Device name"],
            Self::App => &["Package name"],
            Self::Poster => &["URL or URI", "Language", "Title"],
            Self::Mime => &["MIME type", "Text"],
            Self::External => &["Type (domain:name)", "Text"],
            Self::Raw => &["Type bytes (hex)", "ID bytes (hex)", "Payload (hex)"],
        }
    }
}

const WIFI: [(&str, u16, u16); 5] = [
    ("WPA2 Personal · AES", 0x20, 8),
    ("WPA/WPA2 Personal · TKIP/AES", 0x22, 12),
    ("WPA Personal · TKIP", 2, 4),
    ("WEP", 1, 2),
    ("Open", 1, 1),
];
const BLUETOOTH: [&str; 3] = ["Classic", "LE public address", "LE random address"];
const RAW_TYPES: [&str; 6] = [
    "Empty",
    "NFC well-known",
    "MIME",
    "Absolute URI",
    "NFC external",
    "Unknown",
];

pub(super) struct Form {
    pub index: Option<usize>,
    kind: Kind,
    fields: [String; 4],
    option: usize,
    id: Vec<u8>,
}

impl Form {
    pub fn new(kind: Kind) -> Self {
        let mut result = Self {
            index: None,
            kind,
            fields: Default::default(),
            option: 0,
            id: Vec::new(),
        };
        match kind {
            Kind::Text => result.fields[0] = "en".into(),
            Kind::Poster => result.fields[1] = "en".into(),
            Kind::Mime => result.fields[0] = "text/plain".into(),
            Kind::Raw => result.option = 5,
            _ => {}
        }
        result
    }

    pub fn edit(index: usize, record: &RecordData) -> Self {
        let format_hex = |bytes: &[u8]| hex(bytes.iter().copied().map(Some));
        let mut form = Self::new(Kind::Raw);
        form.index = Some(index);
        form.option = usize::from(record.tnf);
        form.fields[0] = format_hex(&record.kind);
        form.fields[1] = format_hex(&record.id);
        form.fields[2] = format_hex(&record.payload);
        if record.tnf == 1
            && record.kind == b"T"
            && let Some((&size, data)) = record.payload.split_first()
            && size < 64
            && let Some((language, content)) = data.split_at_checked(usize::from(size))
            && let (Ok(language), Ok(content)) =
                (std::str::from_utf8(language), std::str::from_utf8(content))
        {
            form.kind = Kind::Text;
            form.fields = [
                language.into(),
                content.into(),
                String::new(),
                String::new(),
            ];
            form.id = record.id.clone();
        } else if record.tnf == 1 && record.kind == b"U" {
            let (_, uri) = record.summary();
            if RecordData::uri(&uri).is_ok() {
                form.kind = Kind::Link;
                form.fields = [uri, String::new(), String::new(), String::new()];
                form.id = record.id.clone();
            }
        }
        form
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        ui.strong(if self.index.is_some() {
            "Edit record"
        } else {
            self.kind.label()
        });
        Grid::new("ndef form fields")
            .num_columns(2)
            .spacing([12.0, 5.0])
            .show(ui, |ui| {
                if let Some((title, labels)) = match self.kind {
                    Kind::Wifi => Some((
                        "Security",
                        WIFI.iter().map(|option| option.0).collect::<Vec<_>>(),
                    )),
                    Kind::Bluetooth => Some(("Transport", BLUETOOTH.to_vec())),
                    Kind::Raw => Some(("Type name format", RAW_TYPES.to_vec())),
                    _ => None,
                } {
                    ui.label(title);
                    ComboBox::from_id_salt("ndef record option")
                        .selected_text(labels[self.option])
                        .show_ui(ui, |ui| {
                            for (index, label) in labels.into_iter().enumerate() {
                                ui.selectable_value(&mut self.option, index, label);
                            }
                        });
                    ui.end_row();
                }
                for (index, (&label, value)) in
                    self.kind.fields().iter().zip(&mut self.fields).enumerate()
                {
                    if self.kind == Kind::Wifi && self.option == 4 && index == 1 {
                        continue;
                    }
                    ui.label(label);
                    let edit = if matches!(label, "Text" | "Message" | "Payload (hex)") {
                        TextEdit::multiline(value)
                            .desired_rows(4)
                            .font(egui::TextStyle::Monospace)
                    } else {
                        TextEdit::singleline(value).password(label == "Network key")
                    };
                    ui.add(edit.desired_width((ui.available_width() - 150.0).clamp(115.0, 420.0)));
                    ui.end_row();
                }
            });
    }

    pub fn encode(&self) -> Result<RecordData, String> {
        let [first, second, third, fourth] = self.fields.each_ref().map(String::as_str);
        let result = match self.kind {
            Kind::Text => RecordData::text(first, second),
            Kind::Link => RecordData::uri(first.trim()),
            Kind::Contact => RecordData::contact(first, second, third, fourth),
            Kind::Address => RecordData::address(first),
            Kind::Location => {
                let latitude = coordinate(first, -90.0..=90.0)?;
                let longitude = coordinate(second, -180.0..=180.0)?;
                RecordData::uri(&format!("geo:{latitude},{longitude}"))
            }
            Kind::Phone => RecordData::phone(first, None),
            Kind::Sms => RecordData::phone(first, Some(second)),
            Kind::Email => RecordData::email(first.trim(), second, third),
            Kind::Wifi => {
                let (_, auth, cipher) = WIFI[self.option];
                let key = if cipher == 1 { "" } else { second };
                RecordData::wifi(first, key, auth, cipher)
            }
            Kind::Bluetooth => {
                let mac = bytes(&first.replace(':', " "))?
                    .try_into()
                    .map_err(|_| "Enter a six-byte Bluetooth address".to_owned())?;
                RecordData::bluetooth(
                    mac,
                    second,
                    self.option.checked_sub(1).map(|value| value != 0),
                )
            }
            Kind::App => {
                let package = first.trim();
                if !package.contains('.')
                    || !package
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_'))
                {
                    return Err("Enter an Android package name".into());
                }
                Ok(RecordData::new(
                    4,
                    b"android.com:pkg",
                    package.as_bytes().to_vec(),
                ))
            }
            Kind::Poster => RecordData::smart_poster(first.trim(), second, third),
            Kind::Mime | Kind::External => return self.custom(first, second),
            Kind::Raw => {
                let mut record = RecordData::new(self.option as u8, &bytes(first)?, bytes(third)?);
                record.id = bytes(second)?;
                return Ok(record);
            }
        };
        result
            .map(|mut record| {
                record.id = self.id.clone();
                record
            })
            .map_err(|error| error.to_string())
    }

    fn custom(&self, kind: &str, value: &str) -> Result<RecordData, String> {
        let (tnf, separator) = if self.kind == Kind::Mime {
            (2, '/')
        } else {
            (4, ':')
        };
        let kind = kind.trim();
        if !kind
            .split_once(separator)
            .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
            || !kind.bytes().all(|byte| byte.is_ascii_graphic())
        {
            return Err(format!("Enter a valid {}", self.kind.fields()[0]));
        }
        Ok(RecordData::new(
            tnf,
            kind.as_bytes(),
            value.as_bytes().to_vec(),
        ))
    }
}

fn coordinate(value: &str, range: std::ops::RangeInclusive<f64>) -> Result<f64, String> {
    value
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|value| range.contains(value))
        .ok_or_else(|| format!("Enter a number from {} to {}", range.start(), range.end()))
}

fn bytes(value: &str) -> Result<Vec<u8>, String> {
    let characters: Vec<_> = value
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    let (pairs, tail) = characters.as_chunks::<2>();
    if !tail.is_empty() {
        return Err("Hex needs two digits per byte".into());
    }
    pairs
        .iter()
        .map(|pair| {
            std::str::from_utf8(pair)
                .ok()
                .and_then(|word| u8::from_str_radix(word, 16).ok())
                .ok_or_else(|| "Enter hexadecimal byte pairs".into())
        })
        .collect()
}
