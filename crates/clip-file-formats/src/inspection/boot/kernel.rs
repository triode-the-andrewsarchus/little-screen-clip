use super::*;
use object::{Object, ObjectSection, ObjectSymbol, SectionFlags, SymbolKind};
use std::collections::BTreeMap;

fn line(raw: &str) -> Option<(u64, char, &str)> {
    let mut parts = raw.split_ascii_whitespace();
    let addr = parts.next()?;
    let kind = parts.next()?;
    let name = parts.next()?;
    if !matches!(addr.len(), 8 | 16)
        || kind.len() != 1
        || name.len() > 1024
        || parts.next().is_some()
    {
        return None;
    }
    let code = kind.chars().next()?;
    if !code.is_ascii_alphabetic() && !matches!(code, '?' | '!') {
        return None;
    }
    Some((u64::from_str_radix(addr, 16).ok()?, code, name))
}

pub(super) fn recognizes_map(head: &[u8]) -> bool {
    let sample = std::str::from_utf8(head).unwrap_or_default();
    sample
        .lines()
        .find(|s| !s.trim().is_empty())
        .and_then(line)
        .is_some()
}

struct Addresses {
    first: u64,
    last: u64,
    count: usize,
}
pub(super) fn symbols(
    bytes: &[u8],
    full: bool,
    index: &mut Index,
    token: &AtomicBool,
) -> Result<Report> {
    let text = std::str::from_utf8(bytes).map_err(|_| "Invalid System.map text")?;
    let mut types = BTreeMap::new();
    let mut locations = Vec::new();
    let mut count = 0usize;
    for (i, raw) in text.lines().enumerate() {
        if i % 2048 == 0 {
            check(token)?;
        }
        if raw.trim().is_empty() {
            continue;
        }
        let (addr, code, name) =
            line(raw).ok_or_else(|| format!("Invalid System.map record on line {}", i + 1))?;
        if full {
            index.add(Group::Symbol, name, code, Some(addr), None);
        }
        if !matches!(code, 'A' | 'a' | 'U') && addr != u64::MAX && locations.len() < 524_288 {
            locations.push((addr, name));
        }
        count += 1;
        let a = types.entry(code).or_insert(Addresses {
            first: addr,
            last: addr,
            count: 0,
        });
        a.count += 1;
        a.first = a.first.min(addr);
        a.last = a.last.max(addr);
    }
    if count == 0 {
        return Err("Empty System.map".into());
    }
    let mut report = Report::new("Linux kernel · System.map");
    report.summary = format!(
        "Symbols · {count}   Types · {}   Addresses only",
        types.len()
    );
    let mut groups: Vec<_> = types.into_iter().collect();
    groups.sort_by_key(|(_, a)| std::cmp::Reverse(a.count));
    for (kind, a) in groups {
        let class = match kind.to_ascii_uppercase() {
            'T' => "Code",
            'D' => "Data",
            'B' => "BSS",
            'R' => "Read-only data",
            'A' => "Absolute",
            'W' => "Weak",
            'U' => "Undefined",
            _ => "Other",
        };
        report.row(
            format!("{kind} · {class}"),
            format!("{} symbol{}", a.count, if a.count == 1 { "" } else { "s" }),
            format!(
                "First 0x{:016X}\nLast 0x{:016X}\nSystem.map does not specify symbol sizes.",
                a.first, a.last
            ),
        );
    }
    if count > 524_288 {
        report.limited = true;
    }
    address_bands(&mut report, locations);
    Ok(report)
}

// Spans run from the first observed address to the last in each group.
// Separate distant banks so a gap doesn't read as one huge occupied region.
fn address_bands(report: &mut Report, mut locations: Vec<(u64, &str)>) {
    locations.sort_unstable_by_key(|v| v.0);
    let Some(last) = locations.last() else { return };
    report.map_size(last.0 + 1, "address");
    let n = locations.len().div_ceil(128).max(2);
    for bank in locations.chunk_by(|a, b| b.0 - a.0 < 16 << 20) {
        for group in bank.chunks(n) {
            let (start, first) = group[0];
            let (end, last) = group[group.len() - 1];
            let row = report.rows.len();
            if !report.row(
                format!("0x{start:016X}"),
                format!(
                    "{} symbol{}",
                    group.len(),
                    if group.len() == 1 { "" } else { "s" }
                ),
                format!(
                    "{first} – {last}
0x{start:016X} – 0x{end:016X}
Observed addresses only. Gaps can include unrelated data."
                ),
            ) {
                return;
            }
            report.map_range(start, end + 1, row, "Symbols");
        }
    }
}

pub(super) fn elf(
    data: &[u8],
    title: &str,
    full: bool,
    index: &mut Index,
    token: &AtomicBool,
) -> Result<Report> {
    let file = object::File::parse(data).map_err(|e| e.to_string())?;
    if file.format() != object::BinaryFormat::Elf {
        return Err("Expected ELF".into());
    }
    let mut report = Report::new(title);
    let arch = format!(
        "{:?} · {}-bit",
        file.architecture(),
        if file.is_64() { 64 } else { 32 }
    );
    report.row(
        "Architecture",
        &arch,
        format!("{:?} · {:?}", file.endianness(), file.kind()),
    );
    report.row(
        "Entry point",
        format!("0x{:X}", file.entry()),
        "ELF virtual address",
    );
    let sections = sections(&file, &mut report, index, token)?;
    report.summary = format!(
        "{arch} · {sections} section{}",
        if sections == 1 { "" } else { "s" }
    );
    if full {
        let n = add_symbols(&file, index, token)?;
        if n == 0 {
            report.row(
                "Symbols",
                "No named definitions",
                "A stripped image can lack a symbol table.",
            );
        } else {
            report.summary += &format!(" · {n} named definition{}", if n == 1 { "" } else { "s" });
        }
    }
    Ok(report)
}

fn sections(
    file: &object::File<'_>,
    report: &mut Report,
    index: &mut Index,
    token: &AtomicBool,
) -> Result<usize> {
    let mut spans = Vec::new();
    let mut count = 0;
    let mut module_budget = 8 << 20;
    for section in file.sections() {
        check(token)?;
        if count >= 4096 {
            report.limited = true;
            index.partial = true;
            break;
        }
        let name = section.name().map_err(|e| e.to_string())?;
        if name.len() > 1024 {
            return Err("Oversized ELF section name".into());
        }
        let addr = section.address();
        let size = section.size();
        let allocated = matches!(section.flags(),SectionFlags::Elf{sh_flags,..} if sh_flags.contains(object::elf::SHF_ALLOC));
        let extent = section.file_range();
        let stored = extent.map_or(0, |(_, n)| n);
        if stored > 0 && section.data().is_err() {
            return Err(format!("ELF section outside source · {name}"));
        }
        let code = if allocated { 'A' } else { '-' };
        let row = report.rows.len();
        let detail = format!(
            "{:?} · {} B stored · virtual address 0x{addr:X}\n{}",
            section.kind(),
            stored,
            extent.map_or_else(
                || "No file payload".into(),
                |(at, _)| format!("ELF file offset 0x{at:X}")
            )
        );
        if !report.row(name, format!("{size} B · 0x{addr:X}"), detail) {
            index.partial = true;
            break;
        }
        index.add(
            Group::Section,
            name,
            code,
            allocated.then_some(addr),
            Some(size),
        );
        if allocated && size > 0 {
            spans.push((
                addr,
                addr.checked_add(size).ok_or("ELF virtual range overflow")?,
                row,
            ));
        }
        if name == ".modinfo" {
            let info = section.data().map_err(|e| e.to_string())?;
            if info.len() > module_budget {
                index.partial = true;
            } else {
                module_budget -= info.len();
                builtins(info, index);
            }
        }
        count += 1;
    }
    if let Some(end) = spans.iter().map(|s| s.1).max() {
        report.map_size(end, "address");
        for (start, end, row) in spans {
            report.map_range(start, end, row, "Section");
        }
    }
    Ok(count)
}

fn builtins(data: &[u8], index: &mut Index) {
    for field in data.split(|&b| b == 0) {
        let Ok(text) = std::str::from_utf8(field) else {
            continue;
        };
        if let Some((name, info)) = text.split_once('.')
            && info.contains('=')
            && !name.is_empty()
        {
            index.add(Group::Builtin, name, 'B', None, None);
        }
    }
}

fn add_symbols(file: &object::File<'_>, index: &mut Index, token: &AtomicBool) -> Result<usize> {
    let before = index.items.len();
    for (i, sym) in file.symbols().enumerate() {
        if i % 2048 == 0 {
            check(token)?;
        }
        if i >= 750_000 || index.items.len() >= 524_288 {
            index.partial = true;
            break;
        }
        if sym.is_undefined() || matches!(sym.kind(), SymbolKind::File | SymbolKind::Section) {
            continue;
        }
        let Ok(name) = sym.name() else {
            index.partial = true;
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let kind = match sym.kind() {
            SymbolKind::Text => 'T',
            SymbolKind::Data => 'D',
            SymbolKind::Tls => 'L',
            _ => '?',
        };
        let code = if sym.is_local() {
            kind.to_ascii_lowercase()
        } else {
            kind
        };
        index.add(
            Group::Symbol,
            name,
            code,
            Some(sym.address()),
            (sym.size() != 0).then_some(sym.size()),
        );
    }
    Ok(index.items.len() - before)
}
