//! Linux initramfs buffers can mix uncompressed early microcode archives,
//! zero padding and independently compressed newc or crc CPIO archives.
use super::*;
use std::collections::BTreeMap;

const MAX_ENTRIES: usize = 65_536;
const MAX_LAYERS: usize = 64;
pub(super) fn recognizes(head: &[u8]) -> bool {
    let head = skip_padding(head);
    magic(head) || Codec::detect(head).is_some()
}
fn skip_padding(data: &[u8]) -> &[u8] {
    &data[data.iter().position(|&v| v != 0).unwrap_or(data.len())..]
}
fn magic(data: &[u8]) -> bool {
    data.starts_with(b"070701") || data.starts_with(b"070702")
}

struct Entry<'a> {
    path: &'a str,
    mode: u32,
    data: &'a [u8],
}
fn hex(bytes: &[u8]) -> Result<u32> {
    let digits = std::str::from_utf8(bytes).map_err(|_| "Invalid CPIO number")?;
    u32::from_str_radix(digits, 16).map_err(|_| "Invalid CPIO number".into())
}
fn next<'a>(input: &mut &'a [u8], token: &AtomicBool) -> Result<Entry<'a>> {
    let h = input.first_chunk::<110>().ok_or("Truncated CPIO header")?;
    let mode = hex(&h[14..22])?;
    let size = hex(&h[54..62])? as usize;
    let n = hex(&h[94..102])? as usize;
    if !(1..=4096).contains(&n) {
        return Err("Invalid CPIO name length".into());
    }
    let path = input
        .get(110..110 + n)
        .and_then(|s| s.strip_suffix(&[0]))
        .ok_or("Truncated CPIO name")?;
    let path = member_name(path)?;
    let at = (110 + n).next_multiple_of(4);
    let end = at.checked_add(size).ok_or("CPIO size overflow")?;
    let data = input.get(at..end).ok_or("Truncated CPIO data")?;
    if h.starts_with(b"070702") {
        verify_checksum(data, hex(&h[102..110])?, token)?;
    }
    *input = input
        .get(end.next_multiple_of(4)..)
        .ok_or("Truncated CPIO alignment")?;
    Ok(Entry { path, mode, data })
}

fn member_name(path: &[u8]) -> Result<&str> {
    let end = path.iter().position(|&b| b == 0).unwrap_or(path.len());
    if path[end..].iter().any(|&v| v != 0) {
        return Err("Invalid CPIO path padding".into());
    }
    std::str::from_utf8(&path[..end]).map_err(|_| "Non-UTF-8 CPIO path".into())
}
fn verify_checksum(data: &[u8], expected: u32, token: &AtomicBool) -> Result<()> {
    let mut sum = 0u32;
    for bytes in data.chunks(1 << 18) {
        check(token)?;
        sum = sum.wrapping_add(bytes.iter().map(|&b| u32::from(b)).sum::<u32>());
    }
    if sum != expected {
        return Err("CPIO byte checksum mismatch".into());
    }
    Ok(())
}

#[derive(Default)]
struct Inventory {
    layers: Vec<String>,
    entries: usize,
    paths: BTreeMap<String, (&'static str, u64)>,
    path_bytes: usize,
    limited: bool,
    modules: usize,
    total: u64,
}
fn module_name(path: &str) -> Option<&str> {
    let raw = path
        .strip_suffix(".xz")
        .or_else(|| path.strip_suffix(".zst"))
        .or_else(|| path.strip_suffix(".gz"))
        .unwrap_or(path);
    if !raw.ends_with(".ko") {
        return None;
    }
    Some(
        raw.split_once("lib/modules/")
            .and_then(|(_, p)| p.split_once('/'))
            .map_or(raw, |(_, rest)| rest),
    )
}

impl Inventory {
    fn record(&mut self, entry: Entry<'_>, index: &mut Index) -> Result<()> {
        let mut parts = entry
            .path
            .split('/')
            .filter(|s| !s.is_empty() && *s != ".")
            .peekable();
        let mut path = String::new();
        while let Some(component) = parts.next() {
            if component == ".." || component.chars().any(char::is_control) {
                return Err("Invalid initramfs member name".into());
            }
            if !path.is_empty() {
                path.push('/');
            }
            path.push_str(component);
            if path.len() > 480 || path.matches('/').count() > 32 {
                self.limited = true;
                index.partial = true;
                return Ok(());
            }
            if parts.peek().is_some() {
                self.store(&path, "Directory", 0);
            }
        }
        if path.is_empty() {
            return Ok(());
        }
        let kind = match entry.mode & 0o170000 {
            0o040000 => "Directory",
            0o120000 => "Link",
            0o100000 => "File",
            _ => "Special",
        };
        if kind == "File" {
            self.modules += add_modules(&path, entry.data, index);
        }
        let size = entry.data.len() as u64;
        self.total += size;
        self.store(&path, kind, size);
        Ok(())
    }
    fn store(&mut self, path: &str, kind: &'static str, size: u64) {
        if self.paths.len() >= 16_000 || self.path_bytes + path.len() > 4 << 20 {
            self.limited = true;
            return;
        }
        let key = format!("{:02}/{path}", self.layers.len());
        if self.paths.insert(key, (kind, size)).is_none() {
            self.path_bytes += path.len();
        }
    }
    fn layer<'a>(
        &mut self,
        mut data: &'a [u8],
        codec: &str,
        index: &mut Index,
        token: &AtomicBool,
    ) -> Result<&'a [u8]> {
        if !magic(data) || self.layers.len() >= MAX_LAYERS {
            return Err("Expected a newc/crc archive within the initramfs layer limit".into());
        }
        self.layers.push(codec.to_owned());
        self.paths
            .insert(format!("{:02}", self.layers.len()), ("Directory", 0));
        while magic(data) {
            check(token)?;
            let entry = next(&mut data, token)?;
            if entry.path == "TRAILER!!!" {
                break;
            }
            if self.entries == MAX_ENTRIES {
                return Err("Initramfs member limit reached".into());
            }
            self.entries += 1;
            self.record(entry, index)?;
        }
        Ok(data)
    }
    fn report(self) -> Report {
        let mut doc = Report::new("Linux · initramfs");
        doc.summary = format!(
            "{} layer{} · {} {} · {} module{} · {} B unpacked",
            self.layers.len(),
            if self.layers.len() == 1 { "" } else { "s" },
            self.entries,
            if self.entries == 1 {
                "entry"
            } else {
                "entries"
            },
            self.modules,
            if self.modules == 1 { "" } else { "s" },
            self.total
        );
        doc.limited = self.limited;
        for (i, codec) in self.layers.iter().enumerate() {
            doc.row(
                format!("Layer {:02}", i + 1),
                codec,
                "CPIO · stored paths only, links are not followed",
            );
        }
        let first = doc.rows.len();
        let mut sizes = Vec::new();
        for (path, (kind, n)) in self.paths {
            let value = if kind == "Directory" {
                kind.into()
            } else {
                format!("{n} B")
            };
            if !doc.row(path, value, format!("{kind} · {n} bytes in archive")) {
                break;
            }
            sizes.push(n);
        }
        doc.inventory(first, &sizes);
        doc
    }
}

fn add_modules(path: &str, bytes: &[u8], index: &mut Index) -> usize {
    if let Some(name) = module_name(path) {
        index.add(Group::Module, name, 'M', None, Some(bytes.len() as u64));
        return 1;
    }
    if path.rsplit('/').next() == Some("modules.builtin") {
        let Ok(text) = std::str::from_utf8(bytes) else {
            index.partial = true;
            return 0;
        };
        for (i, line) in text.lines().enumerate() {
            if i == MAX_ENTRIES {
                index.partial = true;
                break;
            }
            if let Some(name) = module_name(line) {
                index.add(Group::Builtin, name, 'B', None, None);
            }
        }
    }
    0
}

pub(super) fn parse(mut data: &[u8], index: &mut Index, token: &AtomicBool) -> Result<Report> {
    let mut inv = Inventory::default();
    let mut budget = OUTPUT;
    let mut streams = 0;
    loop {
        check(token)?;
        data = skip_padding(data);
        if data.is_empty() {
            break;
        }
        if let Some(codec) = Codec::detect(data) {
            streams += 1;
            if streams > MAX_LAYERS {
                return Err("Excessive initramfs streams".into());
            }
            let (plain, used) = codec.decode(data, budget, token)?;
            budget -= plain.len();
            let mut cpio = skip_padding(&plain);
            while !cpio.is_empty() {
                cpio = skip_padding(inv.layer(cpio, codec.name(), index, token)?);
            }
            data = &data[used..];
        } else {
            data = inv.layer(data, "Uncompressed", index, token)?;
        }
    }
    if inv.layers.is_empty() {
        return Err("No CPIO archives in initramfs".into());
    }
    Ok(inv.report())
}
