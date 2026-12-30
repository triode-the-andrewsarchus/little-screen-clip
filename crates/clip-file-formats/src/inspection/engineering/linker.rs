//! The four toolchains print different tables. Keep their native source lines
//! in row details, while indexing addresses and sizes as unsigned integers.
use super::super::MAX_ROWS;
use super::{AtomicBool, Report, check};

#[derive(Clone, Copy)]
pub(super) enum Format {
    Gnu,
    Lld { has_lma: bool },
    Arm,
    Iar,
}

impl Format {
    fn name(self) -> &'static str {
        match self {
            Self::Gnu => "GNU ld",
            Self::Lld { .. } => "LLVM lld",
            Self::Arm => "Keil armlink",
            Self::Iar => "IAR",
        }
    }
}

pub(super) fn dialect(text: &str) -> Option<Format> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if text.starts_with(['{', '[', ')']) || text.contains('\0') {
        return None;
    }
    text.lines().find_map(|line| {
        let line = line.trim();
        match line {
            "Memory Configuration"
            | "Linker script and memory map"
            | "Discarded input sections"
            | "Merging program properties"
            | "Archive member included to satisfy reference by file (symbol)"
            | "Allocating common symbols" => Some(Format::Gnu),
            "Memory Map of the image" | "Section Cross References" => Some(Format::Arm),
            "*** PLACEMENT SUMMARY" => Some(Format::Iar),
            _ if line.contains("IAR ELF Linker") => Some(Format::Iar),
            _ if line.contains("Tool: armlink") => Some(Format::Arm),
            _ => {
                let mut words = line.split_ascii_whitespace();
                let has_lma = match words.next() {
                    Some("VMA") if words.next() == Some("LMA") => true,
                    Some("Address") => false,
                    _ => return None,
                };
                words
                    .eq(["Size", "Align", "Out", "In", "Symbol"])
                    .then_some(Format::Lld { has_lma })
            }
        }
    })
}

#[derive(Clone, Copy)]
enum Entry<'a> {
    Region(&'a str, u64, u64),
    Section(&'a str, u64, u64),
    Symbol(&'a str, u64, Option<u64>),
    Reference(&'a str, &'a str),
}

#[derive(Default)]
struct Tables<'a> {
    layout: Vec<(Entry<'a>, &'a str)>,
    symbols: Vec<(Entry<'a>, &'a str)>,
    references: Vec<(Entry<'a>, &'a str)>,
    limit: u64,
    limited: bool,
}

impl<'a> Tables<'a> {
    // armlink prints cross-references and symbols before its memory map.
    // Reserve space independently so a large index cannot hide the layout.
    fn add(&mut self, entry: Entry<'a>, line: &'a str) -> Result<(), String> {
        let group = match entry {
            Entry::Section(name, 0, _)
                if matches!(name, ".symtab" | ".strtab" | ".shstrtab" | ".comment")
                    || name.starts_with(".debug") =>
            {
                return Ok(());
            }
            Entry::Region(_, address, size) | Entry::Section(_, address, size) => {
                if size == 0 {
                    return Ok(());
                }
                let end = address
                    .checked_add(size)
                    .ok_or("Linker address range overflow")?;
                self.limit = self.limit.max(end);
                &mut self.layout
            }
            Entry::Symbol(..) => &mut self.symbols,
            Entry::Reference(..) => &mut self.references,
        };
        if group.len() < MAX_ROWS {
            group.push((entry, line));
        } else {
            self.limited = true;
        }
        Ok(())
    }

    fn report(self, format: Format) -> Result<Report, String> {
        if self.layout.is_empty() && self.symbols.is_empty() {
            return Err("No linker addresses found".into());
        }
        let mut report = Report::new(format!("{} linker map", format.name()));
        report.limited = self.limited;
        report.map_size(self.limit, "address");
        report.summary = format!(
            "{} ranges · {} symbols · {} cross-references",
            self.layout.len(),
            self.symbols.len(),
            self.references.len()
        );
        for (entry, source) in self
            .layout
            .into_iter()
            .chain(self.symbols)
            .chain(self.references)
        {
            let row = report.rows.len();
            let (name, addr, size, kind) = match entry {
                Entry::Region(name, addr, size) => (name, addr, Some(size), "Region"),
                Entry::Section(name, addr, size) => (name, addr, Some(size), "Section"),
                Entry::Symbol(name, addr, size) => (name, addr, size, "Symbol"),
                Entry::Reference(name, object) => {
                    if !report.row(name, object, format!("Cross-reference\n{source}")) {
                        break;
                    }
                    continue;
                }
            };
            let mut value = format!("{addr:#010x}");
            if let Some(n) = size {
                value += &format!(" · {n} B");
            }
            if !report.row(name, value, format!("{kind}\n{source}")) {
                break;
            }
            if let Entry::Section(_, _, n) | Entry::Region(_, _, n) = entry {
                report.map_range(addr, addr + n, row, kind);
            }
        }
        Ok(report)
    }
}

pub(super) fn parse(text: &str, cancel: &AtomicBool) -> Result<Report, String> {
    let text = text.trim_start_matches('\u{feff}');
    let format = dialect(&text[..text.floor_char_boundary(8192.min(text.len()))])
        .ok_or("Unrecognized linker map")?;
    let mut tables = Tables::default();
    let mut previous = "";
    let mut heading = "";
    let mut symbol = "";
    for line in text.lines() {
        check(cancel)?;
        if line.len() > 16_384 {
            tables.limited = true;
            previous = "";
            continue;
        }
        let trimmed = line.trim();
        if matches!(
            trimmed,
            "Memory Configuration"
                | "Linker script and memory map"
                | "Cross Reference Table"
                | "Global Symbols"
                | "Local Symbols"
                | "Memory Map of the image"
                | "Image component sizes"
                | "Unused ranges:"
        ) || trimmed.starts_with("*** ")
        {
            heading = trimmed;
            previous = "";
            continue;
        }
        let entry = match format {
            Format::Gnu | Format::Lld { .. } if heading == "Cross Reference Table" => {
                cross_reference(line, &mut symbol)
            }
            Format::Gnu => gnu(line, previous, heading),
            Format::Lld { has_lma } => lld(line, has_lma),
            Format::Arm => arm(trimmed, heading),
            Format::Iar => iar(trimmed, previous, heading),
        };
        if let Some(entry) = entry {
            tables.add(entry, trimmed)?;
        }
        previous = line;
    }
    tables.report(format)
}

// IAR prints grouped digits such as 0x2000'1000. All linker addresses and
// section lengths here are hexadecimal, including lld's unprefixed columns.
fn hex(token: &str) -> Option<u64> {
    let digits = token
        .strip_prefix("0x")
        .or_else(|| token.strip_prefix("0X"))?;
    if digits.contains('\'') {
        return u64::from_str_radix(&digits.replace('\'', ""), 16).ok();
    }
    u64::from_str_radix(digits, 16).ok()
}

fn cross_reference<'a>(line: &'a str, symbol: &mut &'a str) -> Option<Entry<'a>> {
    let text = line.trim();
    if text.is_empty() || text.split_ascii_whitespace().eq(["Symbol", "File"]) {
        return None;
    }
    let object = if line.starts_with(char::is_whitespace) {
        text
    } else {
        let (name, rest) = text
            .split_once("  ")
            .or_else(|| text.split_once(char::is_whitespace))?;
        *symbol = name;
        rest.trim()
    };
    (!symbol.is_empty()).then_some(Entry::Reference(symbol, object))
}

fn gnu<'a>(line: &'a str, previous: &'a str, heading: &str) -> Option<Entry<'a>> {
    let mut words = line.split_ascii_whitespace();
    let first = words.next()?;
    let kind = match heading {
        "Memory Configuration" if first != "*default*" => Entry::Region,
        "Linker script and memory map" if line.starts_with(char::is_whitespace) => {
            let rest = line.trim_start().strip_prefix(first)?.trim();
            return gnu_indented(previous, hex(first)?, rest);
        }
        "Linker script and memory map" => Entry::Section,
        _ => return None,
    };
    Some(kind(
        first,
        words.next().and_then(hex)?,
        words.next().and_then(hex)?,
    ))
}

fn gnu_indented<'a>(previous: &'a str, address: u64, rest: &'a str) -> Option<Entry<'a>> {
    let first = rest.split_ascii_whitespace().next()?;
    if let Some(size) = hex(first) {
        // Long output section names occupy a line by themselves. Indented
        // names are input contributions, already included in their output.
        return (!previous.starts_with(char::is_whitespace)
            && previous.split_ascii_whitespace().count() == 1)
            .then_some(Entry::Section(previous.trim(), address, size));
    }
    if matches!(
        first,
        "." | "PROVIDE" | "ASSERT" | "LOAD" | "BYTE" | "SHORT" | "LONG" | "QUAD"
    ) {
        return None;
    }
    // Demangled function names can contain spaces. Remove only an explicit
    // linker-script assignment, leaving the full symbol in the index.
    let name = rest.split_once(" = ").map_or(rest, |(name, _)| name);
    Some(Entry::Symbol(name, address, None))
}

fn lld(mut line: &str, has_lma: bool) -> Option<Entry<'_>> {
    let mut column = |radix| {
        let (word, rest) = line.trim_start().split_once(char::is_whitespace)?;
        line = rest;
        u64::from_str_radix(word, radix).ok()
    };
    let vma = column(16)?;
    if has_lma {
        column(16)?;
    }
    let size = column(16)?;
    column(10)?; // alignment
    let name = line.trim();
    if name.is_empty() || name.contains(":(") {
        return None;
    }
    if line.starts_with(char::is_whitespace) {
        return Some(Entry::Symbol(name, vma, Some(size)));
    }
    Some(Entry::Section(name, vma, size))
}

fn arm<'a>(line: &'a str, heading: &str) -> Option<Entry<'a>> {
    if let Some((objects, name)) = line.rsplit_once(" for ")
        && objects.contains(" refers ")
    {
        return Some(Entry::Reference(name, objects));
    }
    if let Some(rest) = line
        .strip_prefix("Execution Region ")
        .or_else(|| line.strip_prefix("Load Region "))
    {
        return arm_region(rest);
    }
    let mut words = line.split_ascii_whitespace();
    let name = words.next()?;
    if matches!(heading, "Global Symbols" | "Local Symbols") {
        let addr = hex(words.next()?)?;
        let size = words.find_map(|w| w.parse::<u64>().ok());
        return Some(Entry::Symbol(name, addr, size));
    }
    arm_section(hex(name)?, words)
}

fn arm_region(rest: &str) -> Option<Entry<'_>> {
    let (name, attrs) = rest.split_once(" (")?;
    let base = attrs.split_once(": ")?.1.split(',').next()?;
    let size = attrs.split_once("Size: ")?.1.split([',', ')']).next()?;
    Some(Entry::Region(name.trim(), hex(base)?, hex(size)?))
}

fn arm_section<'a>(address: u64, mut words: impl Iterator<Item = &'a str>) -> Option<Entry<'a>> {
    // AC5.06 adds a load-address column before the byte count. A dash
    // replaces the load address for uninitialized data.
    let second = words.next()?;
    let third = words.next()?;
    let size = if let Some(n) = hex(third) {
        words.next()?;
        n
    } else {
        hex(second)?
    };
    let section = words.skip(2).find(|s| *s != "*")?;
    Some(Entry::Section(section, address, size))
}

fn iar<'a>(line: &'a str, previous: &'a str, heading: &str) -> Option<Entry<'a>> {
    let mut words = line.split_ascii_whitespace();
    let first = words.next()?;
    if heading == "*** ENTRY LIST" {
        let (name, addr) = if let Some(addr) = hex(first) {
            (previous.trim(), addr)
        } else {
            (first, hex(words.next()?)?)
        };
        return Some(Entry::Symbol(name, addr, words.next().and_then(hex)));
    }
    if heading != "*** PLACEMENT SUMMARY" {
        return None;
    }
    if let Some((name, rest)) = line.split_once("[from ") {
        let name = if name.is_empty() { previous } else { name };
        return iar_region(name, rest);
    }
    if first == "-" || first.starts_with('"') || line.ends_with("<Block tail>") {
        return None;
    }
    let address = words.find_map(hex)?;
    let size = words.find_map(hex)?;
    Some(Entry::Section(first, address, size))
}

fn iar_region<'a>(name: &'a str, bounds: &str) -> Option<Entry<'a>> {
    let (base, rest) = bounds.split_once(" to ")?;
    let start = hex(base)?;
    let last = hex(rest.split_once(']')?.0)?;
    let size = last.checked_sub(start)?.checked_add(1)?;
    let label = name.trim().strip_prefix('"')?.split_once('"')?.0;
    Some(Entry::Region(label, start, size))
}
