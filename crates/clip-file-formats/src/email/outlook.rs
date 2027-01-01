//! Project the same MAPI properties from MSG/OFT streams and TNEF attributes.
//! Message bodies are inert. No embedded messages, scripts, or files are activated.
mod compound;
#[cfg(test)]
mod tests;
mod tnef;

use super::{
    Attachment, Block, Document, MAX_BYTES, MessageParser, clip, field, html_preview,
    message_headers, paragraphs,
};
use little_clip_core::file_format::MailKind;
use std::{
    collections::BTreeMap,
    fmt::Write,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_PARTS: usize = 1024;
const MAX_BODY: usize = 2 << 20;
const MAX_FIELD: usize = 64 << 10;

// Skip body-sized binary properties unless they can produce a message preview.
fn field_limit(id: u16, kind: u16) -> Option<usize> {
    match (id, kind) {
        (0x1000 | 0x1009 | 0x1013, _) => Some(MAX_BODY),
        (0x007d, _) => Some(256 << 10),
        (_, 0x1e | 0x1f) => Some(MAX_FIELD),
        _ => None,
    }
}

#[derive(Default)]
struct Fields {
    data: BTreeMap<u16, (u16, Vec<u8>)>,
    size: Option<usize>,
    embedded: bool,
}

impl Fields {
    fn insert(&mut self, id: u16, kind: u16, bytes: &[u8]) {
        // Prefer Unicode over ANSI if a producer saved both.
        if kind != 0x1e || !self.data.contains_key(&id) {
            self.data.insert(id, (kind, bytes.to_vec()));
        }
    }

    fn number(&self, id: u16) -> Option<u32> {
        let (_, bytes) = self.data.get(&id)?;
        Some(u32::from_le_bytes(*bytes.first_chunk()?))
    }

    fn code_page(&self) -> &'static encoding_rs::Encoding {
        self.number(0x3ffd)
            .or_else(|| self.number(0x3fde))
            .and_then(|id| codepage::to_encoding(u16::try_from(id).ok()?))
            .unwrap_or(encoding_rs::WINDOWS_1252)
    }

    fn text(&self, id: u16, ansi: &'static encoding_rs::Encoding) -> Option<String> {
        let (ty, bytes) = self.data.get(&id)?;
        let encoding = match ty {
            0x1f => encoding_rs::UTF_16LE,
            0x1e => ansi,
            0x102 if id == 0x1013 => {
                if std::str::from_utf8(bytes).is_ok() {
                    encoding_rs::UTF_8
                } else {
                    ansi
                }
            }
            _ => return None,
        };
        let (value, _, _) = encoding.decode(bytes);
        let value = value.trim_end_matches('\0').trim();
        (!value.is_empty()).then(|| value.to_string())
    }

    fn label(&self, ids: &[u16], ansi: &'static encoding_rs::Encoding) -> Option<String> {
        ids.iter()
            .find_map(|id| self.text(*id, ansi))
            .map(|s| field(&s))
    }

    fn attachment_size(&self) -> Option<usize> {
        self.size.or_else(|| self.number(0xe20).map(|n| n as usize))
    }

    fn attachment(&self, idx: usize, ansi: &'static encoding_rs::Encoding) -> Attachment {
        let embedded = self.embedded || self.number(0x3705) == Some(5);
        let fallback = if embedded {
            "Embedded message"
        } else {
            "Attachment"
        };
        Attachment {
            name: self
                .label(&[0x3707, 0x3704, 0x3001], ansi)
                .unwrap_or_else(|| format!("{fallback} {}", idx + 1)),
            bytes: self.attachment_size().unwrap_or(0),
            inline: self.number(0x3714).is_some_and(|flags| flags & 4 != 0)
                || self.data.contains_key(&0x3712),
            content_type: self.label(&[0x370e], ansi).unwrap_or_else(|| {
                if embedded {
                    "message/rfc822".into()
                } else {
                    "application/octet-stream".into()
                }
            }),
        }
    }

    fn time(&self, id: u16) -> Option<chrono::DateTime<chrono::Utc>> {
        let (_, bytes) = self.data.get(&id)?;
        let ticks = u64::from_le_bytes(*bytes.first_chunk()?);
        let seconds = (ticks / 10_000_000) as i64 - 11_644_473_600;
        let time = chrono::DateTime::from_timestamp(seconds, 0)?;
        (seconds < 253_402_300_800).then_some(time)
    }
}

fn address(name: Option<String>, mail: Option<String>) -> String {
    match (name, mail) {
        (Some(n), Some(a)) if n != a => format!("{n} <{a}>"),
        (Some(v), _) | (_, Some(v)) => v,
        _ => String::new(),
    }
}

#[derive(Default)]
struct Envelope {
    message: Fields,
    recipients: Vec<Fields>,
    attachments: Vec<Fields>,
    problems: Vec<String>,
}

impl Envelope {
    fn attachment_metadata(&self) -> Vec<Attachment> {
        let ansi = self.message.code_page();
        self.attachments
            .iter()
            .enumerate()
            .map(|(i, a)| a.attachment(i, ansi))
            .collect()
    }

    fn addresses(&self, kind: u32) -> String {
        let ansi = self.message.code_page();
        self.recipients
            .iter()
            .filter(|r| r.number(0x0c15).unwrap_or(1) == kind)
            .map(|r| address(r.label(&[0x3001], ansi), r.label(&[0x39fe, 0x3003], ansi)))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("; ")
    }

    fn headers(&self, transport: &str) -> Vec<(String, String)> {
        let mut headers = MessageParser::new()
            .parse_headers(transport)
            .map(|m| message_headers(&m))
            .unwrap_or_default();
        let m = &self.message;
        let ansi = m.code_page();
        let from = address(
            m.label(&[0x0c1a, 0x0042], ansi),
            m.label(&[0x5d01, 0x5d02, 0x0c1f, 0x0065], ansi),
        );
        let mut add = |label: &str, value: Option<String>| {
            if let Some(value) = value.filter(|s| !s.is_empty())
                && !headers.iter().any(|(name, _)| name == label)
            {
                headers.push((label.to_owned(), field(&value)));
            }
        };
        add("From", Some(from));
        for (label, kind, id) in [("To", 1, 0xe04), ("Cc", 2, 0xe03), ("Bcc", 3, 0xe02)] {
            let people = self.addresses(kind);
            add(
                label,
                if people.is_empty() {
                    m.label(&[id], ansi)
                } else {
                    Some(people)
                },
            );
        }
        add("Date", m.time(0x39).map(|t| t.to_rfc2822()));
        add("Message-ID", m.label(&[0x1035], ansi));
        add("In-Reply-To", m.label(&[0x1042], ansi));
        headers
    }

    fn body(&mut self, cancel: &AtomicBool) -> Vec<Block> {
        let m = &self.message;
        let ansi = m.code_page();
        if let Some(html) = m.text(0x1013, ansi) {
            let sample = clip(&html, super::BODY_CHARS);
            if sample.len() < html.len() {
                self.problems.push("HTML preview is truncated.".into());
            }
            match html_preview::parse(&sample, |_| None) {
                Ok(blocks) if !blocks.is_empty() => return blocks,
                Ok(_) => (),
                Err(e) => self.problems.push(format!("Could not display HTML: {e}")),
            }
        }
        let mut body = m.text(0x1000, ansi);
        if body.is_none()
            && let Some((_, rtf)) = m.data.get(&0x1009)
        {
            match crate::inspection::outlook_text(rtf, cancel) {
                Ok((text, complete)) => {
                    body = Some(text);
                    if !complete {
                        self.problems
                            .push("Rich text is shown as a partial text preview.".into());
                    }
                }
                Err(e) => self.problems.push(format!("Rich text unavailable: {e}")),
            }
        }
        let Some(text) = body else { return Vec::new() };
        let sample = clip(&text, super::BODY_CHARS);
        if sample.len() < text.len() {
            self.problems
                .push("Message body preview is truncated.".into());
        }
        paragraphs(&sample, &mut self.problems)
    }

    fn inventory(&self, label: &str, transport: &str) -> String {
        let mut source = format!(
            "{label}\nRecipients  {}\nAttachments  {}\n\n",
            self.recipients.len(),
            self.attachments.len()
        );
        if !transport.is_empty() {
            source.push_str(transport);
            source.push_str("\n\n");
        }
        source.push_str("Saved message properties\n");
        for (&id, (kind, bytes)) in &self.message.data {
            let _ = writeln!(source, "0x{id:04X}{kind:04X}    {} bytes", bytes.len());
        }
        source
    }
}

struct Opened {
    label: &'static str,
    envelope: Envelope,
    headers: super::Headers,
    transport: String,
}

pub(super) fn inventory(
    kind: MailKind,
    bytes: &[u8],
    cancel: &AtomicBool,
) -> Result<super::Inventory, String> {
    let Opened {
        headers,
        envelope,
        transport,
        ..
    } = open(kind, bytes, cancel)?;
    let parsed = MessageParser::new().parse_headers(&transport);
    let (recipients, cc) = if envelope.recipients.is_empty() {
        parsed
            .as_ref()
            .map(super::recipient_counts)
            .unwrap_or_default()
    } else {
        let cc = envelope
            .recipients
            .iter()
            .filter(|r| r.number(0x0c15) == Some(2))
            .count();
        (Some(envelope.recipients.len()), Some(cc))
    };
    let complete = envelope.problems.is_empty();
    let bytes = envelope
        .attachments
        .iter()
        .try_fold(0u64, |n, a| n.checked_add(a.attachment_size()? as u64));
    Ok(super::Inventory {
        headers,
        recipients,
        cc,
        received: envelope
            .message
            .time(0xe06)
            .or_else(|| parsed.as_ref().and_then(super::delivery)),
        attachments: complete.then(|| envelope.attachment_metadata()),
        attachment_bytes: bytes.filter(|_| complete),
    })
}

fn open(kind: MailKind, bytes: &[u8], cancel: &AtomicBool) -> Result<Opened, String> {
    let (label, envelope) = match kind {
        MailKind::Tnef => ("Outlook TNEF", tnef::read(bytes, cancel)?),
        MailKind::Message => ("Outlook message", compound::read(bytes, cancel)?),
        MailKind::Template => ("Outlook template", compound::read(bytes, cancel)?),
        MailKind::Mime => return Err("Expected Outlook content".into()),
    };
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled mail preview".into());
    }
    let m = &envelope.message;
    let ansi = m.code_page();
    let transport = m.text(0x007d, ansi).unwrap_or_default();
    let headers = envelope.headers(&transport);
    let subject = m
        .label(&[0x0037, 0x0e1d], ansi)
        .or_else(|| {
            MessageParser::new()
                .parse_headers(&transport)?
                .subject()
                .map(field)
        })
        .unwrap_or_else(|| format!("{label} · No subject"));
    Ok(Opened {
        label,
        envelope,
        headers: super::Headers {
            subject,
            fields: headers,
        },
        transport,
    })
}

pub(super) fn read(kind: MailKind, bytes: &[u8], cancel: &AtomicBool) -> Result<Document, String> {
    let Opened {
        label,
        mut envelope,
        headers: super::Headers {
            subject,
            fields: headers,
        },
        transport,
    } = open(kind, bytes, cancel)?;
    let source = envelope.inventory(label, &transport);
    let attachments = envelope.attachment_metadata();
    let body = envelope.body(cancel);
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled mail preview".into());
    }
    Ok(Document {
        subject,
        headers,
        body,
        attachments,
        source,
        source_label: "Properties",
        source_truncated: false,
        source_lossy: false,
        problems: envelope.problems,
    })
}
