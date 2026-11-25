/// One decoded record and the address of the first contributing captured row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub address: u32,
    pub title: String,
    pub value: String,
    pub data: RecordData,
}

/// NDEF wire fields. Unknown types and record IDs survive export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordData {
    pub tnf: u8,
    pub kind: Vec<u8>,
    pub id: Vec<u8>,
    pub payload: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Records {
    pub entries: Vec<Record>,
    pub partial: bool,
}

const MAX_RECORDS: usize = 128;

impl RecordData {
    /// Shows a readable summary while retaining the complete wire fields.
    pub fn summary(&self) -> (String, String) {
        describe(self.tnf, &self.kind, &self.payload, 0)
    }
}

mod compose;
mod layouts;
mod type2_edit;
pub use compose::encode;
pub(super) use layouts::read_flipper_layout;
pub use layouts::{inspect, type2_records};
pub use type2_edit::update_type2_image;

fn read_tlvs(data: &[Option<u8>], source: impl Fn(usize) -> u32) -> Records {
    let mut records = Records::default();
    let mut offset = 0;
    while offset < data.len() {
        match tlv(&mut offset, data) {
            Some(0x00) => continue,
            Some(0xfe) => return records,
            Some(kind) if read_tlv(kind, &mut offset, data, &source, &mut records).is_some() => {}
            _ => {
                records.partial = true;
                return records;
            }
        }
    }
    records
}

fn tlv(offset: &mut usize, data: &[Option<u8>]) -> Option<u8> {
    let value = (*data.get(*offset)?)?;
    *offset += 1;
    Some(value)
}

fn read_tlv(
    kind: u8,
    offset: &mut usize,
    data: &[Option<u8>],
    source: &impl Fn(usize) -> u32,
    records: &mut Records,
) -> Option<()> {
    let len = match tlv(offset, data)? {
        0xff => usize::from(u16::from_be_bytes([tlv(offset, data)?, tlv(offset, data)?])),
        value => usize::from(value),
    };
    let start = *offset;
    let bytes = data.get(start..start + len)?;
    *offset += len;
    if kind == 0x03 && len != 0 {
        let message: Vec<_> = bytes.iter().copied().collect::<Option<_>>()?;
        records
            .entries
            .extend(parse(&message, 0, |offset| source(start + offset))?);
    }
    Some(())
}

struct Raw<'a> {
    first: bool,
    last: bool,
    continues: bool,
    tnf: u8,
    kind: &'a [u8],
    id: &'a [u8],
    payload: &'a [u8],
}

fn take<'a>(remaining: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (head, tail) = remaining.split_at_checked(count)?;
    *remaining = tail;
    Some(head)
}

fn raw<'a>(remaining: &mut &'a [u8]) -> Option<Raw<'a>> {
    let flags = take(remaining, 1)?[0];
    let type_len = usize::from(take(remaining, 1)?[0]);
    let payload_len = if flags & 0x10 != 0 {
        usize::from(take(remaining, 1)?[0])
    } else {
        u32::from_be_bytes(take(remaining, 4)?.try_into().ok()?) as usize
    };
    let id_len = if flags & 0x08 != 0 {
        usize::from(take(remaining, 1)?[0])
    } else {
        0
    };
    let kind = take(remaining, type_len)?;
    let id = take(remaining, id_len)?;
    Some(Raw {
        first: flags & 0x80 != 0,
        last: flags & 0x40 != 0,
        continues: flags & 0x20 != 0,
        tnf: flags & 7,
        kind,
        id,
        payload: take(remaining, payload_len)?,
    })
}

pub(super) fn message(bytes: &[u8], source: impl Fn(usize) -> u32) -> Option<Records> {
    let entries = if bytes.is_empty() {
        Vec::new()
    } else {
        parse(bytes, 0, source)?
    };
    Some(Records {
        entries,
        partial: false,
    })
}

fn parse(bytes: &[u8], depth: usize, source: impl Fn(usize) -> u32) -> Option<Vec<Record>> {
    if bytes == [0xd0, 0, 0] {
        return Some(Vec::new());
    }
    let mut remaining = bytes;
    let mut records = Vec::new();
    for index in 0..MAX_RECORDS {
        let offset = bytes.len() - remaining.len();
        let record = raw(&mut remaining)?;
        if record.first != (index == 0) || record.tnf >= 6 {
            return None;
        }
        let (payload, last) = complete_payload(&record, &mut remaining)?;
        valid_fields(record.tnf, record.kind, record.id, &payload)?;
        let (title, value) = describe(record.tnf, record.kind, &payload, depth);
        records.push(Record {
            address: source(offset),
            title,
            value,
            data: RecordData {
                tnf: record.tnf,
                kind: record.kind.to_vec(),
                id: record.id.to_vec(),
                payload: payload.into_owned(),
            },
        });
        if last {
            return remaining.is_empty().then_some(records);
        }
    }
    None
}

fn valid_fields(tnf: u8, kind: &[u8], id: &[u8], payload: &[u8]) -> Option<()> {
    let valid = match tnf {
        0 => kind.is_empty() && id.is_empty() && payload.is_empty(),
        1..=4 => !kind.is_empty(),
        5 => kind.is_empty(),
        _ => false,
    };
    valid.then_some(())
}

fn complete_payload<'a>(
    record: &Raw<'a>,
    remaining: &mut &'a [u8],
) -> Option<(std::borrow::Cow<'a, [u8]>, bool)> {
    if !record.continues {
        return Some((record.payload.into(), record.last));
    }
    if record.last {
        return None;
    }
    let mut payload = record.payload.to_vec();
    loop {
        let chunk = raw(remaining)?;
        if chunk.tnf != 6
            || !chunk.kind.is_empty()
            || !chunk.id.is_empty()
            || chunk.first
            || (chunk.last && chunk.continues)
        {
            return None;
        }
        payload.extend_from_slice(chunk.payload);
        if !chunk.continues {
            return Some((payload.into(), chunk.last));
        }
    }
}

fn describe(tnf: u8, kind: &[u8], payload: &[u8], depth: usize) -> (String, String) {
    let text = || String::from_utf8_lossy(payload).into_owned();
    let type_name = String::from_utf8_lossy(kind);
    match (tnf, kind) {
        (1, b"U") => uri(payload)
            .map(|value| (uri_title(&value).into(), value))
            .unwrap_or_else(|| ("URI".into(), "Invalid URI record".into())),
        (1, b"T") => (
            "Text".into(),
            text_record(payload).unwrap_or_else(|| "Invalid text record".into()),
        ),
        (1, b"Sp") if depth < 3 => ("Smart poster".into(), nested_message(payload, depth)),
        (1, b"Hr" | b"Hs") if depth < 3 => {
            let title = if kind == b"Hr" {
                "Handover request"
            } else {
                "Handover select"
            };
            let value = payload.split_first().map_or_else(
                || "Missing handover version".into(),
                |(&version, nested)| {
                    format!(
                        "{}.{:x}\n{}",
                        version >> 4,
                        version & 15,
                        nested_message(nested, depth)
                    )
                },
            );
            (title.into(), value)
        }
        (2, _)
            if matches!(
                type_name.to_ascii_lowercase().as_str(),
                "text/vcard" | "text/x-vcard"
            ) =>
        {
            ("Contact · vCard".into(), text())
        }
        (2, _) if type_name.starts_with("text/") || type_name == "application/json" => {
            (type_name.into_owned(), text())
        }
        (2, b"application/vnd.wfa.wsc") => ("Wi-Fi configuration".into(), wifi_summary(payload)),
        (2, b"application/vnd.bluetooth.ep.oob" | b"application/vnd.bluetooth.le.oob") => (
            "Bluetooth pairing".into(),
            bluetooth_summary(payload, kind == b"application/vnd.bluetooth.le.oob")
                .unwrap_or_else(|| format!("Invalid Bluetooth record · {} bytes", payload.len())),
        ),
        (3, _) => (uri_title(&type_name).into(), type_name.into_owned()),
        (4, b"android.com:pkg") => ("Android application".into(), text()),
        (_, _) => (
            if type_name.is_empty() {
                "NDEF record".into()
            } else {
                type_name.into_owned()
            },
            format!("{} payload bytes", payload.len()),
        ),
    }
}

fn nested_message(payload: &[u8], depth: usize) -> String {
    parse(payload, depth + 1, |_| 0).map_or_else(
        || "Invalid nested message".into(),
        |records| {
            records
                .into_iter()
                .map(|record| record.value)
                .collect::<Vec<_>>()
                .join("\n")
        },
    )
}

fn text_record(payload: &[u8]) -> Option<String> {
    let (&flags, rest) = payload.split_first()?;
    let (language, text) = rest.split_at_checked(usize::from(flags & 0x3f))?;
    let language = std::str::from_utf8(language).ok()?;
    let value = if flags & 0x80 == 0 {
        std::str::from_utf8(text).ok()?.to_owned()
    } else {
        let (text, little) = if let Some(text) = text.strip_prefix(&[0xff, 0xfe]) {
            (text, true)
        } else {
            (text.strip_prefix(&[0xfe, 0xff]).unwrap_or(text), false)
        };
        let words = text.as_chunks::<2>();
        if !words.1.is_empty() {
            return None;
        }
        let words = words
            .0
            .iter()
            .map(|&word| {
                if little {
                    u16::from_le_bytes(word)
                } else {
                    u16::from_be_bytes(word)
                }
            })
            .collect::<Vec<_>>();
        String::from_utf16(&words).ok()?
    };
    Some(if language.is_empty() {
        value
    } else {
        format!("{language} · {value}")
    })
}

const PREFIXES: &[&str] = &[
    "",
    "http://www.",
    "https://www.",
    "http://",
    "https://",
    "tel:",
    "mailto:",
    "ftp://anonymous:anonymous@",
    "ftp://ftp.",
    "ftps://",
    "sftp://",
    "smb://",
    "nfs://",
    "ftp://",
    "dav://",
    "news:",
    "telnet://",
    "imap:",
    "rtsp://",
    "urn:",
    "pop:",
    "sip:",
    "sips:",
    "tftp:",
    "btspp://",
    "btl2cap://",
    "btgoep://",
    "tcpobex://",
    "irdaobex://",
    "file://",
    "urn:epc:id:",
    "urn:epc:tag:",
    "urn:epc:pat:",
    "urn:epc:raw:",
    "urn:epc:",
    "urn:nfc:",
];

fn uri(payload: &[u8]) -> Option<String> {
    let (&prefix, suffix) = payload.split_first()?;
    Some(format!(
        "{}{}",
        PREFIXES.get(usize::from(prefix))?,
        std::str::from_utf8(suffix).ok()?
    ))
}

fn uri_title(value: &str) -> &'static str {
    match value
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase())
        .as_deref()
    {
        Some("tel") => "Phone number",
        Some("sms" | "smsto") => "Text message",
        Some("mailto") => "Email",
        Some("geo") => "Location",
        Some("http" | "https") => "Link",
        _ => "URI",
    }
}

fn wifi_summary(payload: &[u8]) -> String {
    fn attribute(mut bytes: &[u8], tag: u16) -> Option<&[u8]> {
        while !bytes.is_empty() {
            let id = u16::from_be_bytes(take(&mut bytes, 2)?.try_into().ok()?);
            let count = u16::from_be_bytes(take(&mut bytes, 2)?.try_into().ok()?);
            let value = take(&mut bytes, usize::from(count))?;
            if id == tag {
                return Some(value);
            }
        }
        None
    }
    let credential = attribute(payload, 0x100e).unwrap_or(payload);
    let Some(ssid) = attribute(credential, 0x1045) else {
        return format!("{} bytes", payload.len());
    };
    let mut summary = format!("SSID · {}", String::from_utf8_lossy(ssid));
    let word = |id| {
        Some(u16::from_be_bytes(
            attribute(credential, id)?.try_into().ok()?,
        ))
    };
    let authentication = match word(0x1003) {
        Some(0x0001) => Some("Open"),
        Some(0x0002) => Some("WPA Personal"),
        Some(0x0004) => Some("Shared key"),
        Some(0x0008) => Some("WPA Enterprise"),
        Some(0x0010) => Some("WPA2 Enterprise"),
        Some(0x0020) => Some("WPA2 Personal"),
        Some(0x0022) => Some("WPA/WPA2 Personal"),
        _ => None,
    };
    let cipher = match word(0x100f) {
        Some(1) => Some("None"),
        Some(2) => Some("WEP"),
        Some(4) => Some("TKIP"),
        Some(8) => Some("AES"),
        Some(12) => Some("TKIP/AES"),
        _ => None,
    };
    for (label, value) in [("Authentication", authentication), ("Cipher", cipher)] {
        if let Some(value) = value {
            summary.push_str(&format!("\n{label} · {value}"));
        }
    }
    if let Some(key) = attribute(credential, 0x1027).filter(|key| !key.is_empty()) {
        summary.push_str(&format!("\nNetwork key · {}", String::from_utf8_lossy(key)));
    }
    summary
}

fn bluetooth_summary(mut payload: &[u8], low_energy: bool) -> Option<String> {
    let mut address = None;
    let mut address_kind = "";
    if !low_energy {
        let length = payload.len();
        let encoded = u16::from_le_bytes(take(&mut payload, 2)?.try_into().ok()?);
        if usize::from(encoded) != length {
            return None;
        }
        address = Some(take(&mut payload, 6)?);
    }
    let mut name = None;
    let mut short_name = None;
    while let Some((&len, bytes)) = payload.split_first() {
        if len == 0 {
            break;
        }
        payload = bytes;
        let (&kind, value) = take(&mut payload, usize::from(len))?.split_first()?;
        match (kind, value) {
            (0x09, _) => name = std::str::from_utf8(value).ok(),
            (0x08, _) => short_name = std::str::from_utf8(value).ok(),
            (0x1b, [device @ .., 0 | 1]) if low_energy && device.len() == 6 => {
                address = Some(device);
                address_kind = if value[6] == 0 {
                    " · public"
                } else {
                    " · random"
                };
            }
            _ => {}
        }
    }
    let address = address?
        .iter()
        .rev()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(":");
    let transport = if low_energy {
        "Bluetooth LE"
    } else {
        "Bluetooth Classic"
    };
    let device = name
        .or(short_name)
        .filter(|name| !name.is_empty())
        .unwrap_or(transport);
    Some(format!("{device} · {address}{address_kind}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bluetooth_record_reads_identity_and_bounded_advertising_data() {
        let classic = b"\x0e\0\x06\x05\x04\x03\x02\x01\x05\x09Test";
        assert_eq!(
            bluetooth_summary(classic, false).as_deref(),
            Some("Test · 01:02:03:04:05:06")
        );
        assert_eq!(
            bluetooth_summary(b"\x08\x1b\x06\x05\x04\x03\x02\x01\x01", true).as_deref(),
            Some("Bluetooth LE · 01:02:03:04:05:06 · random")
        );
        assert_eq!(
            bluetooth_summary(&classic[..classic.len() - 1], false),
            None
        );
    }

    #[test]
    fn uri_and_contact_records_preserve_source_pages() {
        let card = b"BEGIN:VCARD\r\nFN:Test Person\r\nEND:VCARD";
        let mut message = b"\x91\x01\x0cU\x04example.org".to_vec();
        message.extend([0x52, 10, card.len() as u8]);
        message.extend(b"text/vcard");
        message.extend(card);
        let mut bytes = vec![Some(3), Some(message.len() as u8)];
        bytes.extend(message.into_iter().map(Some));
        bytes.push(Some(0xfe));
        let records = read_tlvs(&bytes, |offset| 4 + (offset / 4) as u32);
        assert!(!records.partial);
        assert_eq!(
            records
                .entries
                .iter()
                .map(|record| (record.address, record.title.as_str(), record.value.as_str()))
                .collect::<Vec<_>>(),
            [
                (4, "Link", "https://example.org"),
                (8, "Contact · vCard", std::str::from_utf8(card).unwrap())
            ]
        );
        bytes[10] = None;
        let partial = read_tlvs(&bytes, |offset| 4 + (offset / 4) as u32);
        assert!(partial.partial && partial.entries.is_empty());
    }
}
