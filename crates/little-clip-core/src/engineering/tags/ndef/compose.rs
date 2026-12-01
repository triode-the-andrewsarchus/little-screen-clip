use super::{MAX_RECORDS, PREFIXES, RecordData, valid_fields};
use crate::engineering::tags::{Error, MAX_MEMORY_BYTES};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};

/// Encodes the records as a standard binary NDEF message, preserving record IDs and payloads.
///
/// # Errors
/// Returns an error for invalid fields or a message beyond the saved-file limits.
pub fn encode(records: &[RecordData]) -> Result<Vec<u8>, Error> {
    if records.is_empty() {
        return Ok(vec![0xd0, 0, 0]);
    }
    if records.len() > MAX_RECORDS {
        return Err(Error::Limit("NDEF record count"));
    }
    let mut bytes = Vec::new();
    for (index, record) in records.iter().enumerate() {
        valid_fields(record.tnf, &record.kind, &record.id, &record.payload)
            .ok_or(Error::Invalid("NDEF record fields"))?;
        let type_len =
            u8::try_from(record.kind.len()).map_err(|_| Error::Limit("NDEF type length"))?;
        let id_len = u8::try_from(record.id.len()).map_err(|_| Error::Limit("NDEF ID length"))?;
        let payload_len =
            u32::try_from(record.payload.len()).map_err(|_| Error::Limit("NDEF payload length"))?;
        let total =
            bytes.len() as u64 + u64::from(type_len) + u64::from(id_len) + u64::from(payload_len);
        let short = payload_len <= 255;
        let id = id_len != 0;
        let header = if short { 3 } else { 6 } + u64::from(id);
        if total + header > MAX_MEMORY_BYTES {
            return Err(Error::Limit("NDEF message length"));
        }
        let flags = record.tnf
            | (u8::from(index == 0) << 7)
            | (u8::from(index == records.len() - 1) << 6)
            | (u8::from(short) << 4)
            | (u8::from(id) << 3);
        bytes.extend([flags, type_len]);
        if short {
            bytes.push(payload_len as u8);
        } else {
            bytes.extend(payload_len.to_be_bytes());
        }
        if id {
            bytes.push(id_len);
        }
        bytes.extend(&record.kind);
        bytes.extend(&record.id);
        bytes.extend(&record.payload);
    }
    Ok(bytes)
}

impl RecordData {
    /// Creates a UTF-8 NFC Forum Text record.
    pub fn text(language: &str, text: &str) -> Result<Self, Error> {
        if language.len() > 63 || !language.is_ascii() {
            return Err(Error::Invalid("NDEF text language code"));
        }
        let mut payload = vec![language.len() as u8];
        payload.extend(language.as_bytes());
        payload.extend(text.as_bytes());
        Ok(Self::new(1, b"T", payload))
    }

    /// Creates a URI record using the longest applicable NFC Forum prefix.
    pub fn uri(uri: &str) -> Result<Self, Error> {
        if uri.trim() != uri
            || uri.is_empty()
            || !uri.contains(':')
            || uri.chars().any(char::is_control)
        {
            return Err(Error::Invalid("NDEF URI"));
        }
        let (code, prefix) = PREFIXES
            .iter()
            .enumerate()
            .filter(|(_, prefix)| uri.starts_with(**prefix))
            .max_by_key(|(_, prefix)| prefix.len())
            .unwrap_or((0, &""));
        let mut payload = vec![code as u8];
        payload.extend_from_slice(&uri.as_bytes()[prefix.len()..]);
        Ok(Self::new(1, b"U", payload))
    }

    /// Builds an NFC Forum smart poster from a URI and a localized title.
    pub fn smart_poster(uri: &str, language: &str, title: &str) -> Result<Self, Error> {
        let records = [Self::uri(uri)?, Self::text(language, title)?];
        Ok(Self::new(1, b"Sp", encode(&records)?))
    }

    /// Creates a contact with common vCard fields.
    pub fn contact(
        name: &str,
        phone: &str,
        email: &str,
        organization: &str,
    ) -> Result<Self, Error> {
        if name.trim().is_empty() {
            return Err(Error::Invalid("missing contact name"));
        }
        use std::fmt::Write as _;
        let mut card = String::from("BEGIN:VCARD\r\nVERSION:3.0\r\n");
        let name = card_value(name);
        let _ = write!(card, "N:{name};;;;\r\nFN:{name}\r\n");
        for (field, value) in [("TEL", phone), ("EMAIL", email), ("ORG", organization)] {
            if !value.is_empty() {
                let _ = write!(card, "{field}:{}\r\n", card_value(value));
            }
        }
        card.push_str("END:VCARD\r\n");
        Ok(Self::new(2, b"text/vcard", card.into_bytes()))
    }

    /// Creates an email draft URI with optional subject and body.
    pub fn email(address: &str, subject: &str, body: &str) -> Result<Self, Error> {
        if !address.contains('@')
            || address
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '?' | '#'))
        {
            return Err(Error::Invalid("email recipient"));
        }
        let subject = utf8_percent_encode(subject, NON_ALPHANUMERIC);
        let body = utf8_percent_encode(body, NON_ALPHANUMERIC);
        Self::uri(&format!("mailto:{address}?subject={subject}&body={body}"))
    }

    /// Creates a phone or SMS URI.
    pub fn phone(number: &str, message: Option<&str>) -> Result<Self, Error> {
        let number: String = number
            .chars()
            .filter(|c| !c.is_ascii_whitespace() && !matches!(c, '(' | ')'))
            .collect();
        if !number.chars().any(|c| c.is_ascii_digit())
            || !number
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-'))
        {
            return Err(Error::Invalid("phone number"));
        }
        match message {
            Some(body) => {
                let body = utf8_percent_encode(body, NON_ALPHANUMERIC);
                Self::uri(&format!("sms:{number}?body={body}"))
            }
            None => Self::uri(&format!("tel:{number}")),
        }
    }

    /// Creates a map search URI from a street address or place name.
    pub fn address(address: &str) -> Result<Self, Error> {
        if address.trim().is_empty() {
            return Err(Error::Invalid("missing address"));
        }
        let query = utf8_percent_encode(address, NON_ALPHANUMERIC);
        Self::uri(&format!("geo:0,0?q={query}"))
    }

    /// Creates a Bluetooth carrier configuration record from displayed MAC order.
    pub fn bluetooth(address: [u8; 6], name: &str, le_random: Option<bool>) -> Result<Self, Error> {
        if name.len() > 252 {
            return Err(Error::Limit("Bluetooth name length"));
        }
        let mut address = address;
        address.reverse();
        let mut payload = Vec::new();
        let kind: &[u8] = if let Some(random) = le_random {
            payload.extend([8, 0x1b]);
            payload.extend(address);
            payload.push(u8::from(random));
            payload.extend([2, 0x1c, 0]); // LE peripheral role.
            b"application/vnd.bluetooth.le.oob"
        } else {
            payload.extend([0, 0]);
            payload.extend(address);
            b"application/vnd.bluetooth.ep.oob"
        };
        if !name.is_empty() {
            payload.extend([(name.len() + 1) as u8, 0x09]);
            payload.extend(name.as_bytes());
        }
        if le_random.is_none() {
            let size = (payload.len() as u16).to_le_bytes();
            payload[..2].copy_from_slice(&size);
        }
        Ok(Self::new(2, kind, payload))
    }

    /// Creates an NFC WSC Wi-Fi credential record.
    pub fn wifi(ssid: &str, key: &str, auth: u16, encryption: u16) -> Result<Self, Error> {
        if ssid.is_empty() || ssid.len() > 32 || key.len() > 64 {
            return Err(Error::Invalid("Wi-Fi SSID or key length"));
        }
        let mut credential = Vec::new();
        wsc(&mut credential, 0x1026, &[1]);
        wsc(&mut credential, 0x1045, ssid.as_bytes());
        wsc(&mut credential, 0x1003, &auth.to_be_bytes());
        wsc(&mut credential, 0x100f, &encryption.to_be_bytes());
        wsc(&mut credential, 0x1027, key.as_bytes());
        wsc(&mut credential, 0x1020, &[0xff; 6]);
        let mut payload = Vec::new();
        wsc(&mut payload, 0x100e, &credential);
        Ok(Self::new(2, b"application/vnd.wfa.wsc", payload))
    }

    /// Creates a raw record. Message framing is validated by [encode].
    pub fn new(tnf: u8, kind: &[u8], payload: Vec<u8>) -> Self {
        Self {
            tnf,
            kind: kind.to_vec(),
            id: Vec::new(),
            payload,
        }
    }
}

fn wsc(bytes: &mut Vec<u8>, key: u16, value: &[u8]) {
    bytes.extend(key.to_be_bytes());
    bytes.extend((value.len() as u16).to_be_bytes());
    bytes.extend(value);
}

fn card_value(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace(['\r', '\n'], "\\n")
        .replace(';', "\\;")
        .replace(',', "\\,")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engineering::tags::ndef::message;

    #[test]
    fn mixed_messages_round_trip_with_custom_payloads_and_ids() {
        let mut custom = RecordData::new(4, b"example.org:custom", vec![0xa5; 600]);
        custom.id = b"reference".to_vec();
        let records = [
            RecordData::uri("https://www.example.org").unwrap(),
            RecordData::text("en", "Tag sample").unwrap(),
            RecordData::smart_poster("https://example.org", "en", "Documentation").unwrap(),
            RecordData::wifi("Test network", "sample passphrase", 0x20, 8).unwrap(),
            RecordData::bluetooth([1, 2, 3, 4, 5, 6], "Test headset", None).unwrap(),
            custom,
        ];
        let bytes = encode(&records).unwrap();
        let decoded = message(&bytes, |_| 0).unwrap();
        assert_eq!(
            decoded
                .entries
                .into_iter()
                .map(|record| record.data)
                .collect::<Vec<_>>(),
            records
        );
        let empty = encode(&[]).unwrap();
        assert_eq!(empty, [0xd0, 0, 0]);
        assert!(message(&empty, |_| 0).unwrap().entries.is_empty());
    }
}
