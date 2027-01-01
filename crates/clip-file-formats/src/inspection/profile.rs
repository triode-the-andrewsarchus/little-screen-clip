//! Passive profiling captures and crash metadata. All input comes from the
//! retained file. Never load modules, symbol servers or captured memory.
mod chrome;
mod dumps;
mod etl;
mod events;
mod perf;
mod perfetto;
mod pprof;
mod stacks;
#[cfg(test)]
mod tests;
mod wire;
pub(super) use wire::Message as ProtoMessage;

use super::{AtomicBool, File, Inspection, Ordering, Report, Visual};
use std::{collections::BTreeMap, io::Read, path::Path, sync::Arc};

type Result<T> = std::result::Result<T, String>;
const EVENTS: usize = 100_000;
const MAX_BYTES: usize = 96 << 20;
const NAMES: usize = 32_768;

/// Only these names warrant a signature probe on the preview worker.
pub fn candidate(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|x| x.to_str()) else {
        return false;
    };
    let ext = path
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "pprof" | "pftrace" | "perfetto-trace" | "etl" | "trace" | "dmp" | "mdmp" | "core"
    ) || matches!(name, "core" | "perf.data" | "perf.data.old")
        || name.starts_with("core.")
        || name.ends_with(".pprof.gz")
        || name.ends_with(".trace.json")
        || name == "trace.json"
        || name.starts_with("trace-") && ext == "json"
}

/// Confirms ambiguous names with a prefix. Other JSON, CAN and radio traces
/// must keep their normal routing.
pub fn identify(path: &Path, head: &[u8]) -> Option<&'static str> {
    if !candidate(path) {
        return None;
    }
    if head.starts_with(b"MDMP") && head.len() >= 32 {
        return Some("capture-dump");
    }
    if head.starts_with(b"\x7fELF") && head.get(16..18) == Some(&[4, 0]) {
        return Some("capture-core");
    }
    if head.starts_with(b"PERFILE2") {
        return Some("capture-perf");
    }
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    if name.ends_with(".etl") && etl::recognizes(head) {
        return Some("capture-etl");
    }
    if name.ends_with(".pprof") || name.ends_with(".pprof.gz") {
        return (!head.is_empty()).then_some("capture-pprof");
    }
    if name.ends_with(".pftrace") || name.ends_with(".perfetto-trace") {
        return matches!(head.first(), Some(10)).then_some("capture-perfetto");
    }
    chrome::recognizes(head).then_some("capture-chrome")
}

pub(super) fn read(file: &mut File, tag: &str, cancel: &AtomicBool) -> Result<Inspection> {
    let report = match tag {
        "capture-core" => dumps::core(file, cancel)?,
        "capture-dump" => dumps::minidump(file, cancel)?,
        _ => {
            let mut data = super::bytes(file, MAX_BYTES as u64)?;
            check(cancel)?;
            match tag {
                "capture-chrome" => chrome::parse(&data, cancel)?,
                "capture-perfetto" => perfetto::parse(&data, cancel)?,
                "capture-etl" => etl::parse(&data, cancel)?,
                "capture-perf" => perf::parse(&data, cancel)?,
                "capture-pprof" => {
                    if data.starts_with(&[31, 139, 8]) {
                        data = expand(flate2::read::GzDecoder::new(&data[..]), MAX_BYTES, cancel)?;
                    }
                    pprof::parse(&data, cancel)?
                }
                _ => return Err("Unknown profiling capture".into()),
            }
        }
    };
    Ok(Inspection {
        report,
        image: None,
    })
}

fn expand(mut decoder: impl Read, limit: usize, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf = vec![0; 65536];
    loop {
        check(cancel)?;
        let n = decoder.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(out);
        }
        if out.len() + n > limit {
            return Err("Expanded profile exceeds preview budget".into());
        }
        out.extend_from_slice(&buf[..n]);
    }
}
fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err("Profile inspection cancelled".into())
    } else {
        Ok(())
    }
}

// Checked fields shared by the little-endian capture readers.
fn part(bytes: &[u8], at: usize, len: usize) -> Result<&[u8]> {
    bytes
        .get(at..)
        .and_then(|s| s.get(..len))
        .ok_or_else(|| "Capture field outside record".into())
}
fn number<const N: usize>(b: &[u8], at: usize) -> Result<[u8; N]> {
    part(b, at, N)?
        .try_into()
        .map_err(|_| "Incomplete capture field".into())
}
fn u16le(b: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(number(b, at)?))
}
fn u32le(b: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(number(b, at)?))
}
fn u64le(b: &[u8], at: usize) -> Result<u64> {
    Ok(u64::from_le_bytes(number(b, at)?))
}
fn label(s: &str) -> Arc<str> {
    s[..s.floor_char_boundary(256)]
        .replace(char::is_control, " ")
        .into()
}

#[derive(Default, Clone, Copy)]
pub struct Total {
    pub value: f64,
    pub inclusive: f64,
    pub count: u64,
}
pub struct Metric {
    pub name: String,
    pub unit: String,
    pub entries: BTreeMap<Arc<str>, Total>,
    pub sampled: bool,
}
impl Metric {
    fn new(name: &str, unit: &str, sampled: bool) -> Self {
        Self {
            name: name.into(),
            unit: unit.into(),
            entries: BTreeMap::new(),
            sampled,
        }
    }
    pub fn compatible(&self, other: &Self) -> bool {
        self.name == other.name && self.unit == other.unit && self.sampled == other.sampled
    }
    pub fn title(&self) -> String {
        format!("{} · {}", self.name, self.unit)
    }
}
#[derive(Default)]
pub struct Profile {
    pub metrics: Vec<Metric>,
}
impl Profile {
    pub fn sampled(&self) -> bool {
        self.metrics.first().is_some_and(|m| m.sampled)
    }
    pub(super) fn heap_bytes(&self) -> usize {
        self.metrics
            .iter()
            .map(|m| {
                m.name.len()
                    + m.unit.len()
                    + size_of::<Metric>()
                    + m.entries.keys().map(|k| k.len() + 96).sum::<usize>()
            })
            .sum()
    }
}
