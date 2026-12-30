//! Read metadata ranges only. A core can be sparse and far larger than RAM.
//! Paths are display-only basenames. Do not dereference captured addresses.
use super::*;
use std::os::unix::fs::FileExt;

struct Reader<'a> {
    file: &'a File,
    len: u64,
    budget: usize,
    token: &'a AtomicBool,
}
impl<'a> Reader<'a> {
    fn new(file: &'a File, token: &'a AtomicBool) -> Result<Self> {
        Ok(Self {
            file,
            len: file.metadata().map_err(|e| e.to_string())?.len(),
            budget: 32 << 20,
            token,
        })
    }
    fn contains(&self, offset: u64, len: u64) -> bool {
        offset <= self.len && len <= self.len - offset
    }
    fn read(&mut self, at: u64, n: usize) -> Result<Vec<u8>> {
        check(self.token)?;
        if !self.contains(at, n as u64) || n > self.budget {
            return Err("Dump directory outside file or metadata limit".into());
        }
        self.budget -= n;
        let mut data = vec![0; n];
        self.file
            .read_exact_at(&mut data, at)
            .map_err(|e| e.to_string())?;
        Ok(data)
    }
    fn stream(&self, entry: &[u8]) -> Result<(u32, u64, usize)> {
        let kind = u32le(entry, 0)?;
        let len = u32le(entry, 4)? as usize;
        let at = u32le(entry, 8)? as u64;
        if !self.contains(at, len as u64) {
            return Err("Minidump stream outside file".into());
        }
        Ok((kind, at, len))
    }
    fn module_name(&mut self, at: u64) -> Result<String> {
        let len = u32le(&self.read(at, 4)?, 0)? as usize;
        if !len.is_multiple_of(2) || len > 8192 {
            return Err("Invalid module name extent".into());
        }
        let raw = self.read(at + 4, len)?;
        let text = String::from_utf16_lossy(
            &raw.as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(u16::from_le_bytes)
                .collect::<Vec<_>>(),
        );
        Ok(basename(&text))
    }
}
fn basename(path: &str) -> String {
    label(path.rsplit(['/', '\\']).next().unwrap_or_default()).to_string()
}
#[derive(Default)]
struct Regions(Vec<(u64, u64, usize)>);
impl Regions {
    fn add(
        &mut self,
        doc: &mut Report,
        start: u64,
        size: u64,
        name: &str,
        detail: String,
    ) -> Result<()> {
        let end = start.checked_add(size).ok_or("Dump address overflow")?;
        let row = doc.rows.len();
        if doc.row(name, format!("0x{start:X} · {size} B"), detail) && size != 0 {
            self.0.push((start, end, row));
        }
        Ok(())
    }
    fn load_segment(&mut self, doc: &mut Report, ph: &[u8], width: usize, size: u64) -> Result<()> {
        let off = width;
        let addr = word(ph, off + width, width)?;
        let mem = word(ph, off + 4 * width, width)?;
        let flags = u32le(ph, if width == 8 { 4 } else { 24 })?;
        let access = format!(
            "{}{}{}",
            if flags & 4 != 0 { "R" } else { "-" },
            if flags & 2 != 0 { "W" } else { "-" },
            if flags & 1 != 0 { "X" } else { "-" }
        );
        if size > mem {
            doc.limited = true;
        }
        self.add(
            doc,
            addr,
            mem,
            &format!("Mapping · {access}"),
            format!("Declared file bytes · {size}\nMemory contents omitted"),
        )?;
        Ok(())
    }
    fn finish(self, doc: &mut Report) {
        if let Some(end) = self.0.iter().map(|r| r.1).max() {
            doc.map_size(end, "address");
            for (a, b, i) in self.0 {
                doc.map_range(a, b, i, "Mapping");
            }
        }
    }
}
fn word(data: &[u8], at: usize, width: usize) -> Result<u64> {
    if width == 8 {
        u64le(data, at)
    } else {
        u32le(data, at).map(u64::from)
    }
}
struct CoreHeader {
    width: usize,
    arch: &'static str,
    bytes: Vec<u8>,
}

impl CoreHeader {
    fn read(input: &mut Reader<'_>) -> Result<Self> {
        let h = input.read(0, 52)?;
        if !h.starts_with(b"\x7fELF") || h[5] != 1 || u16le(&h, 16)? != 4 {
            return Err("Expected a little-endian ELF core".into());
        }
        let width = match h[4] {
            1 => 4,
            2 => 8,
            _ => return Err("Unknown core class".into()),
        };
        let h = input.read(0, if width == 8 { 64 } else { 52 })?;
        let arch = match u16le(&h, 18)? {
            3 => "x86",
            62 => "x86-64",
            40 => "ARM",
            183 => "Arm64",
            243 => "RISC-V",
            _ => "Other",
        };
        Ok(Self {
            width,
            arch,
            bytes: h,
        })
    }
    fn segments(&self, input: &mut Reader<'_>) -> Result<(Vec<u8>, usize)> {
        let width = self.width;
        let h = &self.bytes;
        let at = word(h, 24 + width, width)?;
        let stride = u16le(h, if width == 8 { 54 } else { 42 })? as usize;
        let n = u16le(h, if width == 8 { 56 } else { 44 })? as usize;
        if !(1..=16384).contains(&n) || stride < if width == 8 { 56 } else { 32 } {
            return Err("Bad ELF program directory".into());
        }
        let table = input.read(at, stride * n)?;
        Ok((table, stride))
    }
}

pub(super) fn core(file: &File, token: &AtomicBool) -> Result<Report> {
    let mut input = Reader::new(file, token)?;
    let header = CoreHeader::read(&mut input)?;
    let CoreHeader { width, arch, .. } = header;
    let (table, stride) = header.segments(&mut input)?;
    let mut doc = Report::new("Linux ELF core");
    let mut ranges = Regions::default();
    let mut threads = 0;
    for ph in table.chunks_exact(stride) {
        let off = width;
        let offset = word(ph, off, width)?;
        let size = word(ph, off + 3 * width, width)?;
        match u32le(ph, 0)? {
            4 => {
                threads += notes(
                    &mut doc,
                    &input.read(
                        offset,
                        usize::try_from(size).map_err(|_| "Note size overflow")?,
                    )?,
                    width,
                    token,
                )?
            }
            1 => {
                if !input.contains(offset, size) {
                    doc.limited = true;
                }
                ranges.load_segment(&mut doc, ph, width, size)?;
            }
            _ => (),
        }
    }
    doc.summary = format!(
        "{arch} · Threads {threads} · Mappings {} · Metadata only",
        ranges.0.len()
    );
    ranges.finish(&mut doc);
    Ok(doc)
}
fn note<'a>(cursor: &mut &'a [u8]) -> Result<(&'a [u8], u32, &'a [u8])> {
    let data = *cursor;
    let n = u32le(data, 0)? as usize;
    let len = u32le(data, 4)? as usize;
    let kind = u32le(data, 8)?;
    let owner = part(data, 12, n)?;
    let start = 12 + n.next_multiple_of(4);
    let value = part(data, start, len)?;
    *cursor = data
        .get(start + len.next_multiple_of(4)..)
        .unwrap_or_default();

    Ok((owner, kind, value))
}
fn notes(doc: &mut Report, mut data: &[u8], width: usize, token: &AtomicBool) -> Result<usize> {
    let mut threads = 0;
    while data.len() >= 12 {
        check(token)?;
        let (owner, kind, value) = note(&mut data)?;
        if !matches!(owner, b"CORE\0" | b"CORE") {
            continue;
        }
        match kind {
            1 => {
                let tid = u32le(value, if width == 8 { 32 } else { 24 })?;
                doc.row(
                    format!("Thread {tid}"),
                    format!("Signal {}", u16le(value, 12)?),
                    "NT_PRSTATUS · register data omitted",
                );
                threads += 1;
            }
            3 => {
                let pid = u32le(value, if width == 8 { 24 } else { 12 })?;
                doc.row(
                    "Process",
                    pid.to_string(),
                    "NT_PRPSINFO · arguments omitted",
                );
            }
            0x53494749 => signal_info(doc, value, width)?,
            0x46494c45 => mapped_files(doc, value, width)?,
            _ => (),
        }
    }
    Ok(threads)
}
fn signal_info(doc: &mut Report, value: &[u8], width: usize) -> Result<()> {
    let signal = u32le(value, 0)?;
    let code = u32le(value, 8)? as i32;
    let mut detail = format!("Signal code {code}");
    if matches!(signal, 4 | 7 | 8 | 11) && code > 0 {
        detail += &format!(
            "\nFault address 0x{:X}",
            word(value, if width == 8 { 16 } else { 12 }, width)?
        );
    }
    doc.row("Signal", signal.to_string(), detail);
    Ok(())
}
fn mapped_files(doc: &mut Report, data: &[u8], width: usize) -> Result<()> {
    let n = word(data, 0, width)?;
    if n > 65536 {
        return Err("ELF mapped file limit".into());
    }
    let raw = part(data, 2 * width, 3 * width * n as usize)?;
    let mut names = data[2 * width + raw.len()..].split(|&x| x == 0);
    for item in raw.chunks_exact(width * 3) {
        let path = names.next().ok_or("Missing ELF mapping name")?;
        let name = basename(&String::from_utf8_lossy(path));
        if !doc.row(
            name,
            format!(
                "0x{:X} – 0x{:X}",
                word(item, 0, width)?,
                word(item, width, width)?
            ),
            "NT_FILE · saved file reference",
        ) {
            break;
        }
    }
    Ok(())
}

fn directory(input: &mut Reader<'_>) -> Result<Vec<u8>> {
    let h = input.read(0, 32)?;
    if !h.starts_with(b"MDMP") || u16le(&h, 4)? != 0xa793 {
        return Err("Invalid minidump header".into());
    }
    let n = u32le(&h, 8)? as usize;
    if !(1..=4096).contains(&n) {
        return Err("Invalid minidump directory count".into());
    }
    input.read(u32le(&h, 12)? as u64, n * 12)
}
pub(super) fn minidump(file: &File, token: &AtomicBool) -> Result<Report> {
    let mut input = Reader::new(file, token)?;
    let table = directory(&mut input)?;
    let mut doc = Report::new("Minidump");
    let mut modules = Regions::default();
    let mut memory = Regions::default();
    let mut threads = 0;
    for entry in table.as_chunks::<12>().0 {
        let (kind, at, len) = input.stream(entry)?;
        if !matches!(kind, 3..=7 | 9 | 15) {
            if kind != 0 {
                doc.row(
                    format!("Stream 0x{kind:X}"),
                    format!("{len} B"),
                    "Payload omitted",
                );
            }
            continue;
        }
        let data = input.read(at, len)?;
        match kind {
            3 => threads += thread_list(&mut doc, &data)?,
            4 => module_list(&mut input, &mut doc, &data, &mut modules)?,
            5 | 9 => memory_list(&mut doc, &data, kind, &mut memory)?,
            _ => metadata(&mut doc, &data, kind)?,
        }
    }
    doc.summary = format!(
        "Threads {threads} · Modules {} · Captured ranges {} · Metadata only",
        modules.0.len(),
        memory.0.len()
    );
    if modules.0.is_empty() {
        memory.finish(&mut doc);
    } else {
        modules.finish(&mut doc);
    }
    Ok(doc)
}
fn list(data: &[u8], stride: usize) -> Result<std::slice::ChunksExact<'_, u8>> {
    let count = u32le(data, 0)? as usize;
    if count > 16384 {
        return Err("Minidump list limit".into());
    }
    let offset = if data.len() == 8 + count * stride {
        8
    } else {
        4
    };
    Ok(part(data, offset, count * stride)?.chunks_exact(stride))
}
fn module_list(
    input: &mut Reader<'_>,
    doc: &mut Report,
    data: &[u8],
    modules: &mut Regions,
) -> Result<()> {
    for item in list(data, 108)? {
        let name = input.module_name(u32le(item, 20)? as u64)?;
        modules.add(
            doc,
            u64le(item, 0)?,
            u32le(item, 8)? as u64,
            &name,
            format!("Module · timestamp {}", u32le(item, 16)?),
        )?;
    }
    Ok(())
}
fn thread_list(doc: &mut Report, data: &[u8]) -> Result<usize> {
    let list = list(data, 48)?;
    let count = list.len();
    for item in list {
        doc.row(
            format!("Thread {}", u32le(item, 0)?),
            format!("{} B stack", u32le(item, 32)?),
            format!(
                "Stack base 0x{:X} · {} B context · contents omitted",
                u64le(item, 24)?,
                u32le(item, 40)?
            ),
        );
    }
    Ok(count)
}
fn memory_list(doc: &mut Report, data: &[u8], kind: u32, memory: &mut Regions) -> Result<()> {
    let items = if kind == 9 {
        let count = u64le(data, 0)?;
        if count > 16384 {
            return Err("Minidump memory range limit".into());
        }
        part(data, 16, count as usize * 16)?.chunks_exact(16)
    } else {
        list(data, 16)?
    };
    for item in items {
        let size = if kind == 9 {
            u64le(item, 8)?
        } else {
            u32le(item, 8)? as u64
        };
        memory.add(
            doc,
            u64le(item, 0)?,
            size,
            "Captured memory",
            "Contents omitted".into(),
        )?;
    }
    Ok(())
}
fn metadata(doc: &mut Report, data: &[u8], kind: u32) -> Result<()> {
    match kind {
        6 => {
            doc.row(
                "Exception",
                format!("0x{:08X}", u32le(data, 8)?),
                format!(
                    "Thread {} · exception address 0x{:X}",
                    u32le(data, 0)?,
                    u64le(data, 24)?
                ),
            );
        }
        7 => {
            let arch = match u16le(data, 0)? {
                0 => "x86",
                5 => "ARM",
                9 => "x86-64",
                12 => "Arm64",
                _ => "Other",
            };
            doc.row(
                "System",
                arch,
                format!(
                    "{} processors · version {}.{} · build {}",
                    data.get(6).ok_or("Short system metadata")?,
                    u32le(data, 8)?,
                    u32le(data, 12)?,
                    u32le(data, 16)?
                ),
            );
        }
        15 if u32le(data, 4)? & 1 != 0 => {
            doc.row("Process", u32le(data, 8)?.to_string(), "Saved process ID");
        }
        _ => (),
    }
    Ok(())
}
