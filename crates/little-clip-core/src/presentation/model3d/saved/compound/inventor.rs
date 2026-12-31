//! Project component and constraint labels from Inventor's saved assembly
//! browser. This is an inventory of browser entries, not a manufactured BOM.
use super::{Ole, Preview, stream, u32_at, wide};
use std::{
    collections::BTreeMap,
    io::Read,
    sync::atomic::{AtomicBool, Ordering},
};

const META: &[u8] = b"\x19\0\0\0RSe Meta Stream Version 8";
const BROWSER: &str = "AmBrowserSegment";
const MAX_SEGMENT: usize = 4 << 20;

pub(super) fn inspect(doc: &mut Ole<'_>, view: &mut Preview, cancel: &AtomicBool) {
    let Some(raw) = browser(doc, cancel) else {
        return;
    };
    let Some(entries) = Inventory::parse(&raw, cancel) else {
        return;
    };
    entries.publish(view);
}

// Only a matching M/B pair directly below RSeStorage is eligible. Embedded
// documents, macros and file-reference paths are deliberately out of scope.
fn browser(doc: &mut Ole<'_>, cancel: &AtomicBool) -> Option<Vec<u8>> {
    let keys: Vec<_> = doc
        .read_storage("RSeStorage")
        .ok()?
        .take(512)
        .filter(|e| e.is_stream())
        .filter_map(|e| {
            e.name()
                .strip_prefix('M')
                .filter(|s| s.len() == 26 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
                .map(str::to_owned)
        })
        .take(128)
        .collect();
    for key in keys {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let mut meta = doc.open_stream(format!("RSeStorage/M{key}")).ok()?;
        let mut header = [0; 83];
        if meta.read_exact(&mut header).is_err() || !header.starts_with(META) {
            continue;
        }
        if u32_at(&header, 47) != Some(16) || wide(&header[51..], 16).as_deref() != Some(BROWSER) {
            continue;
        }
        drop(meta);
        let data = stream(doc, &format!("RSeStorage/B{key}"), MAX_SEGMENT)?;
        // The RSe block key and two version bytes precede the zlib stream.
        let packed = data.get(18..)?;
        let mut decoder = flate2::read::ZlibDecoder::new(packed);
        let mut raw = Vec::new();
        (&mut decoder)
            .take(MAX_SEGMENT as u64 + 1)
            .read_to_end(&mut raw)
            .ok()?;
        return (raw.len() <= MAX_SEGMENT && decoder.total_in() == packed.len() as u64)
            .then_some(raw);
    }
    None
}

#[derive(Default)]
struct Inventory {
    parts: BTreeMap<String, usize>,
    constraints: BTreeMap<String, usize>,
}

impl Inventory {
    fn parse(raw: &[u8], cancel: &AtomicBool) -> Option<Self> {
        let mut entries = Self::default();
        let mut count = 0;
        let mut offset = 0;
        while offset + 24 <= raw.len() {
            if offset % 16384 == 0 && cancel.load(Ordering::Relaxed) {
                return None;
            }
            let Some((name, kind, len)) = record(&raw[offset..]) else {
                offset += 1;
                continue;
            };
            offset += len;
            match kind.as_str() {
                "AmPartInstEntry" | "AmAssemblyInstEntry" if !name.is_empty() => {
                    let base = name
                        .rsplit_once(':')
                        .filter(|(_, id)| id.parse::<u32>().is_ok())
                        .map_or(name.as_str(), |(base, _)| base);
                    *entries.parts.entry(base.into()).or_default() += 1;
                }
                "AmFlushEntry" | "AmInsertEntry" | "AmMateEntry" | "AmAngleEntry"
                | "AmTangentEntry" => {
                    *entries
                        .constraints
                        .entry(kind[2..kind.len() - 5].to_owned())
                        .or_default() += 1;
                }
                _ => continue,
            }
            count += 1;
            if count > 8192 || entries.parts.len() > 1024 {
                return None;
            }
        }
        (!entries.parts.is_empty()).then_some(entries)
    }

    fn publish(self, view: &mut Preview) {
        let count: usize = self.parts.values().sum();
        let summary = format!("{count} instances · {} component names", self.parts.len());
        view.details.push(("Assembly browser".into(), summary));
        for (name, n) in self.parts {
            let short = name
                .strip_suffix(')')
                .and_then(|s| s.rsplit_once('('))
                .map_or("Component", |(_, name)| name);
            view.details.push((format!("{n} × {short}"), name));
        }
        for (kind, n) in self.constraints {
            view.details
                .push((format!("{kind} constraints"), n.to_string()));
        }
    }
}

// Saved labels are a pair of counted UTF-16 strings. Require both lengths
// and an exact class name, never an arbitrary occurrence of a filename.
fn record(bytes: &[u8]) -> Option<(String, String, usize)> {
    let n = u32_at(bytes, 0)?;
    if n > 256 {
        return None;
    }
    let start = 4 + n * 2;
    let k = u32_at(bytes, start)?;
    if !(8..=32).contains(&k) {
        return None;
    }
    let data = bytes.get(start + 4..start + 4 + k * 2)?;
    if !data.starts_with(b"A\0m\0") || !data.ends_with(b"E\0n\0t\0r\0y\0") {
        return None;
    }
    let kind = wide(data, k)?;
    let name = if n == 0 {
        String::new()
    } else {
        let value = wide(&bytes[4..], n)?;
        if value.chars().any(char::is_control) || value.encode_utf16().count() != n {
            return None;
        }
        value
    };
    Some((name, kind, start + 4 + k * 2))
}
