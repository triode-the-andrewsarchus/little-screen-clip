//! Regular PERFILE2 captures. Resolve only names and mapping offsets present
//! in the recording. Never open a filename taken from a memory map.
use super::{stacks::Samples, *};

struct Layout {
    flags: u64,
    event: String,
}
fn attributes(attr: &[u8]) -> Result<(u32, u64, u64)> {
    Ok((u32le(attr, 0)?, u64le(attr, 8)?, u64le(attr, 24)?))
}
fn layout(data: &[u8]) -> Result<Layout> {
    let stride = u64le(data, 16)? as usize;
    let len = u64le(data, 32)? as usize;
    if stride < 56 || len == 0 || !len.is_multiple_of(stride) || len / stride > 512 {
        return Err("Unsupported perf attribute table".into());
    }
    let mut attrs = part(data, u64le(data, 24)? as usize, len)?.chunks_exact(stride);
    let first = attrs.next().ok_or("Missing perf attributes")?;
    let (kind, config, flags) = attributes(first)?;
    for attr in attrs {
        if attributes(attr)? != (kind, config, flags) {
            return Err("Mixed perf events require per-record attribute selection".into());
        }
    }
    let event = match (kind, config) {
        (0, 0) => "CPU cycles".into(),
        (0, 1) => "Instructions".into(),
        (1, 0) => "CPU clock".into(),
        (1, 1) => "Task clock".into(),
        _ => format!("perf {kind}/{config}"),
    };
    Ok(Layout { flags, event })
}
struct Mapping {
    name: Arc<str>,
    end: u64,
    offset: u64,
}
#[derive(Default)]
struct Symbols {
    ranges: BTreeMap<(u32, u64), Mapping>,
}
impl Symbols {
    fn add(&mut self, r: &[u8], kind: u32) -> Result<()> {
        let (pid, start, len, offset, at) = if kind == 17 {
            (u32::MAX, u64le(r, 8)?, u64::from(u32le(r, 16)?), 0, 24)
        } else {
            (
                u32le(r, 8)?,
                u64le(r, 16)?,
                u64le(r, 24)?,
                u64le(r, 32)?,
                if kind == 10 { 72 } else { 40 },
            )
        };
        let raw = r
            .get(at..)
            .ok_or("Truncated perf mapping")?
            .split(|&b| b == 0)
            .next()
            .unwrap_or_default();
        let text = String::from_utf8_lossy(raw);
        let name = label(text.rsplit('/').next().unwrap_or_default());
        if self.ranges.len() >= NAMES {
            return Err("Too many perf mappings".into());
        }
        self.ranges.insert(
            (pid, start),
            Mapping {
                name,
                end: start.saturating_add(len),
                offset,
            },
        );
        Ok(())
    }
    fn name(&self, pid: u32, ip: u64) -> Arc<str> {
        for id in [pid, u32::MAX] {
            if let Some(((_, base), m)) = self.ranges.range((id, 0)..=(id, ip)).next_back()
                && ip < m.end
            {
                return format!("{}+0x{:x}", m.name, (ip - base).saturating_add(m.offset)).into();
            }
        }
        format!("0x{ip:x}").into()
    }
}
fn sample_header(r: &[u8], flags: u64) -> Result<(u64, u32, usize)> {
    let mut at = 8;
    let mut field = |bit: u32| -> Result<u64> {
        if flags & (1u64 << bit) == 0 {
            return Ok(0);
        }
        let n = u64le(r, at)?;
        at += 8;
        Ok(n)
    };
    field(16)?; // sample identifier precedes IP
    let ip = field(0)?;
    let pid = field(1)? as u32;
    for bit in [2, 3, 6, 9, 7, 8] {
        field(bit)?;
    }
    Ok((ip, pid, at))
}
fn sample(r: &[u8], flags: u64, symbols: &Symbols, samples: &mut Samples) -> Result<()> {
    let (ip, pid, at) = sample_header(r, flags)?;
    let mut stack = vec![];
    if flags & 32 != 0 && flags & 16 == 0 {
        let count = u64le(r, at)? as usize;
        if count > 1024 {
            return Err("perf call chain exceeds depth limit".into());
        }
        for i in 0..count {
            let addr = u64le(r, at + 8 + i * 8)?;
            if addr < u64::MAX - 4095 {
                stack.push(symbols.name(pid, addr));
            }
        }
    } else if flags & 32 != 0 {
        samples.partial = true;
    }
    if stack.is_empty() && flags & 1 != 0 {
        stack.push(symbols.name(pid, ip));
    }
    if stack.is_empty() {
        stack.push("[no IP]".into());
    }
    samples.record(&stack, &[1.])
}

fn capture(data: &[u8]) -> Result<(Layout, &[u8])> {
    if !data.starts_with(b"PERFILE2") || u64le(data, 8)? < 72 {
        return Err("Expected a regular perf.data file".into());
    }
    let layout = layout(data)?;
    let stream = part(data, u64le(data, 40)? as usize, u64le(data, 48)? as usize)?;
    Ok((layout, stream))
}
pub(super) fn parse(data: &[u8], token: &AtomicBool) -> Result<Report> {
    let (layout, mut stream) = capture(data)?;
    let mut samples = Samples::new(vec![Metric::new(&layout.event, "samples", true)], 0);
    let mut symbols = Symbols::default();
    let mut count = 0;
    let mut compressed = false;
    while !stream.is_empty() {
        check(token)?;
        if count >= EVENTS {
            samples.partial = true;
            break;
        }
        let kind = u32le(stream, 0)?;
        let len = u16le(stream, 6)? as usize;
        if len < 8 {
            return Err("Bad perf record size".into());
        }
        let r = part(stream, 0, len)?;
        match kind {
            1 | 10 | 17 => symbols.add(r, kind)?,
            9 => sample(r, layout.flags, &symbols, &mut samples)?,
            2 | 13 => samples.partial = true,
            81 | 83 => {
                samples.partial = true;
                compressed = true;
            }
            _ => (),
        }
        stream = &stream[len..];
        count += 1;
    }
    let mut doc = samples.finish("Linux perf.data");
    doc.row("Recorded event",layout.event,format!("{count} records · {} recorded mappings · sample mask 0x{:X}\nOnly recorded mappings and kernel symbol records are used.",symbols.ranges.len(),layout.flags));
    if compressed {
        doc.row(
            "Compressed records",
            "Omitted",
            "Compressed perf streams are unsupported.",
        );
    }
    Ok(doc)
}
