//! Outlook's root storage holds the message. Each recipient and attachment
//! is an immediate child. Do not walk embedded messages or open attachment data.
use super::*;
use std::{
    io::{Cursor, Read},
    path::{Path, PathBuf},
};
type Storage<'a> = cfb::CompoundFile<Cursor<&'a [u8]>>;
const PROPERTIES: &str = "__properties_version1.0";

struct Budget<'a> {
    bytes: usize,
    entries: usize,
    cancel: &'a AtomicBool,
}

impl Budget<'_> {
    fn check(&mut self) -> Result<(), String> {
        self.entries = self
            .entries
            .checked_sub(1)
            .ok_or("Too many message properties")?;
        if self.cancel.load(Ordering::Relaxed) {
            return Err("Cancelled Outlook message".into());
        }
        Ok(())
    }
    fn stream(
        &mut self,
        ole: &mut Storage<'_>,
        path: &Path,
        len: usize,
    ) -> Result<Vec<u8>, String> {
        self.bytes = self
            .bytes
            .checked_sub(len)
            .ok_or("Outlook property budget exceeded")?;
        let mut bytes = vec![0; len];
        ole.open_stream(path)
            .and_then(|mut stream| stream.read_exact(&mut bytes))
            .map_err(|e| e.to_string())?;
        Ok(bytes)
    }
}

fn property(name: &str) -> Option<(u16, u16)> {
    let hex = name.strip_prefix("__substg1.0_")?;
    if hex.len() != 8 {
        return None;
    }
    let tag = u32::from_str_radix(hex, 16).ok()?;
    Some(((tag >> 16) as u16, tag as u16))
}

fn fixed(fields: &mut Fields, bytes: &[u8], header: usize) -> Result<(), String> {
    let props = bytes.get(header..).ok_or("Short Outlook property header")?;
    let (entries, remainder) = props.as_chunks::<16>();
    if entries.len() > 16384 || !remainder.is_empty() {
        return Err("Invalid Outlook property table size".into());
    }
    for chunk in entries {
        let kind = u16::from_le_bytes([chunk[0], chunk[1]]);
        let id = u16::from_le_bytes([chunk[2], chunk[3]]);
        if matches!(kind, 2..=7 | 10 | 11 | 20 | 64) {
            fields.insert(id, kind, &chunk[8..]);
        }
    }
    Ok(())
}

// Directory traversal borrows the compound file. Collect only the property
// streams before opening any of them, with one budget across child storages.
fn entries(
    ole: &Storage<'_>,
    folder: &Path,
    fields: &mut Fields,
    budget: &mut Budget<'_>,
) -> Result<Vec<cfb::Entry>, String> {
    let mut streams = Vec::new();
    for entry in ole.read_storage(folder).map_err(|e| e.to_string())? {
        budget.check()?;
        if entry.is_storage() {
            fields.embedded |= entry.name() == "__substg1.0_3701000D";
        } else if entry.is_stream() {
            streams.push(entry);
        }
    }
    Ok(streams)
}

fn fields(
    ole: &mut Storage<'_>,
    folder: &Path,
    header: usize,
    budget: &mut Budget<'_>,
    problems: &mut Vec<String>,
) -> Result<Fields, String> {
    let mut result = Fields::default();
    for entry in entries(ole, folder, &mut result, budget)? {
        let len = usize::try_from(entry.len()).map_err(|_| "Outlook property size overflow")?;
        if entry.name() == PROPERTIES {
            let bytes = budget.stream(ole, entry.path(), len)?;
            fixed(&mut result, &bytes, header)?;
        } else if let Some((id, kind)) = property(entry.name()) {
            if id == 0x3701 {
                result.size = Some(len);
                continue;
            }
            let Some(limit) = super::field_limit(id, kind) else {
                continue;
            };
            if len > limit {
                if problems.len() < 8 {
                    problems.push(format!("Property 0x{id:04X} exceeds the preview limit."));
                }
                continue;
            }
            let contents = budget.stream(ole, entry.path(), len)?;
            result.insert(id, kind, &contents);
        }
    }
    Ok(result)
}

pub(super) fn read(bytes: &[u8], cancel: &AtomicBool) -> Result<Envelope, String> {
    let mut ole =
        Storage::open(Cursor::new(bytes)).map_err(|e| format!("Invalid Outlook storage: {e}"))?;
    if !ole.is_stream(PROPERTIES) {
        return Err("Missing Outlook message properties".into());
    }
    let mut budget = Budget {
        bytes: MAX_BYTES,
        entries: 16384,
        cancel,
    };
    let mut folders: Vec<(bool, PathBuf)> = Vec::new();
    for entry in ole.read_root_storage().filter(|e| e.is_storage()) {
        let attachment = entry.name().starts_with("__attach_version1.0_#");
        if attachment || entry.name().starts_with("__recip_version1.0_#") {
            if folders.len() == MAX_PARTS {
                return Err("Too many Outlook recipients or attachments".into());
            }
            folders.push((attachment, entry.path().to_owned()));
        }
    }
    let mut envelope = Envelope::default();
    envelope.message = fields(
        &mut ole,
        Path::new("/"),
        32,
        &mut budget,
        &mut envelope.problems,
    )?;
    folders.sort_unstable();
    for (attached, path) in folders {
        let data = fields(&mut ole, &path, 8, &mut budget, &mut envelope.problems)?;
        if attached {
            envelope.attachments.push(data);
        } else {
            envelope.recipients.push(data);
        }
    }
    Ok(envelope)
}
