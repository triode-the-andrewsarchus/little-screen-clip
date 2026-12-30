//! Format-specific headers with file offsets kept distinct from declared
//! machine addresses. Do not emulate a loader or consult its environment.
use super::super::hardware;
use super::*;
const UBOOT: &[u8] = b"\x27\x05\x19\x56";
const ZIMAGE: &[u8] = b"\x18\x28\x6f\x01";
const FDT: &[u8] = b"\xd0\x0d\xfe\xed";

pub(super) fn identify(head: &[u8], loader: bool) -> Option<&'static str> {
    if head.starts_with(b"\x7fELF") {
        return Some(if loader { "boot-uboot-elf" } else { "boot-elf" });
    }
    if head.starts_with(UBOOT) {
        return Some("boot-uimage");
    }
    if head.starts_with(FDT) && head.windows(7).any(|w| w == b"images\0") {
        return Some("boot-fit");
    }
    if head.get(510..512) == Some(b"\x55\xaa") && head.get(514..518) == Some(b"HdrS") {
        return Some("boot-x86");
    }
    if loader {
        return loader_type(head);
    }
    if head.get(4..8) == Some(b"zimg") && head.starts_with(b"MZ") {
        return Some("boot-zboot");
    }
    if head.get(36..40) == Some(ZIMAGE) {
        return Some("boot-zimage");
    }
    if native(head).is_some() {
        return Some("boot-image");
    }
    Codec::detect(head).map(|_| "boot-compressed")
}

fn native(data: &[u8]) -> Option<&'static str> {
    match data.get(56..60)? {
        b"ARMd" => Some("AArch64"),
        b"RSC\x05" => Some("RISC-V"),
        _ if data.get(48..56) == Some(b"RISCV\0\0\0") => Some("RISC-V"),
        _ => None,
    }
}

fn loader_type(data: &[u8]) -> Option<&'static str> {
    if data.get(4..12) == Some(b"eGON.BT0") {
        return Some("boot-sunxi");
    }
    if data.get(20..30) == Some(b"CHSETTINGS") {
        return Some("boot-omap");
    }
    banner(data).map(|_| "boot-uboot")
}
fn banner(data: &[u8]) -> Option<&str> {
    let start = data
        .windows(9)
        .position(|w| w == b"U-Boot 20" || w == b"U-Boot SP")?;
    let bytes = &data[start..][..(data.len() - start).min(160)];
    let len = bytes
        .iter()
        .take_while(|b| b.is_ascii_graphic() || **b == b' ')
        .count();
    std::str::from_utf8(&bytes[..len]).ok()
}

pub(super) fn parse(
    data: &[u8],
    tag: &str,
    full: bool,
    index: &mut Index,
    token: &AtomicBool,
) -> Result<Report> {
    match tag {
        "boot-elf" => kernel::elf(data, "Linux kernel · vmlinux", full, index, token),
        "boot-uboot-elf" => kernel::elf(data, "U-Boot · ELF", full, index, token),
        "boot-uimage" => legacy(data, token),
        "boot-fit" => fit(data, token),
        "boot-x86" => x86(data, full, index, token),
        "boot-zboot" => zboot(data, full, index, token),
        "boot-zimage" => arm32(data),
        "boot-image" => image(data),
        "boot-compressed" => {
            let codec = Codec::detect(data).ok_or("Missing compression signature")?;
            let (bytes, _) = codec.decode(data, OUTPUT, token)?;
            let mut doc = decoded(&bytes, full, index, token)?;
            doc.row(
                "Compression",
                codec.name(),
                format!("{} B → {} B", data.len(), bytes.len()),
            );
            doc.summary = format!("{} · {}", codec.name(), doc.summary);
            Ok(doc)
        }
        "boot-uboot" | "boot-sunxi" | "boot-omap" => loader(data, tag),
        _ => Err("Unsupported boot image".into()),
    }
}

fn word(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(*data[at..].first_chunk().expect("fixed header checked"))
}
fn wide(data: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(*data[at..].first_chunk().expect("fixed header checked"))
}
fn short(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}
fn range(doc: &mut Report, name: &str, start: usize, end: usize, detail: &str) {
    if end <= start {
        return;
    }
    let row = doc.rows.len();
    if doc.row(
        name,
        format!("{} B", end - start),
        format!("File offsets 0x{start:X} – 0x{:X}\n{detail}", end - 1),
    ) {
        doc.map_range(start as u64, end as u64, row, "Payload");
    }
}

fn text(data: &[u8]) -> String {
    String::from_utf8_lossy(data.split(|&x| x == 0).next().unwrap_or_default())
        .trim()
        .to_string()
}
fn x86(data: &[u8], full: bool, index: &mut Index, token: &AtomicBool) -> Result<Report> {
    let h = data
        .first_chunk::<0x250>()
        .ok_or("Truncated x86 boot header")?;
    let protocol = short(h, 0x206);
    if protocol < 0x200 || identify(h, false) != Some("boot-x86") {
        return Err("Invalid x86 boot protocol".into());
    }
    let setup = (match h[0x1f1] {
        0 => 4,
        n => usize::from(n),
    } + 1)
        * 512;
    if setup >= data.len() {
        return Err("Truncated x86 setup area".into());
    }
    let version = usize::from(short(h, 0x20e));
    let version = if version == 0 || 512 + version >= setup {
        "Unspecified".into()
    } else {
        text(&data[512 + version..setup.min(512 + version + 512)])
    };
    let mut doc = Report::new("Linux kernel · x86 boot image");
    doc.map_size(data.len() as u64, "bytes");
    doc.row("Kernel version", &version, "Saved version string");
    doc.row(
        "Boot protocol",
        format!("{}.{:02}", protocol >> 8, protocol & 255),
        format!(
            "Load flags 0x{:02X} · 32-bit start 0x{:08X}",
            h[0x211],
            word(h, 0x214)
        ),
    );
    if protocol >= 0x20c {
        doc.row(
            "Kernel width",
            if short(h, 0x236) & 1 != 0 {
                "64-bit"
            } else {
                "32-bit"
            },
            format!("Extended load flags 0x{:04X}", short(h, 0x236)),
        );
    }
    range(
        &mut doc,
        "Boot and setup",
        0,
        setup,
        "Boot sector and real-mode setup code",
    );
    let offset = word(h, 0x248) as usize;
    let len = word(h, 0x24c) as usize;
    if protocol < 0x208 || offset == 0 || len == 0 {
        range(
            &mut doc,
            "Protected-mode code",
            setup,
            data.len(),
            "No declared payload extent",
        );
        doc.summary = format!("{version} · {} B", data.len());
        return Ok(doc);
    }
    let at = setup + offset;
    let body = data.get(at..at + len).ok_or("x86 payload exceeds file")?;
    range(
        &mut doc,
        "Protected-mode prefix",
        setup,
        at,
        "Code before the kernel payload",
    );
    payload(&mut doc, body, at, full, index, token)?;
    doc.summary = format!(
        "{} · {}",
        version.split_whitespace().next().unwrap_or("Linux"),
        doc.summary
    );
    range(
        &mut doc,
        "Trailing bytes",
        at + len,
        data.len(),
        "Outside the declared payload",
    );
    Ok(doc)
}

fn zboot(data: &[u8], full: bool, index: &mut Index, token: &AtomicBool) -> Result<Report> {
    let h = data
        .first_chunk::<64>()
        .ok_or("Truncated EFI zboot header")?;
    let at = word(h, 8) as usize;
    let n = word(h, 12) as usize;
    if at < 64 || n == 0 {
        return Err("Invalid EFI payload range".into());
    }
    let bytes = data.get(at..at + n).ok_or("Truncated EFI zboot payload")?;
    let mut doc = Report::new("Linux kernel · EFI zboot");
    doc.map_size(data.len() as u64, "bytes");
    doc.row("Declared codec", text(&h[24..56]), "EFI zboot header");
    range(&mut doc, "EFI stub", 0, at, "");
    payload(&mut doc, bytes, at, full, index, token)?;
    range(
        &mut doc,
        "Trailing bytes",
        at + n,
        data.len(),
        "Outside the declared payload",
    );
    Ok(doc)
}

fn decoded(bytes: &[u8], full: bool, index: &mut Index, token: &AtomicBool) -> Result<Report> {
    match identify(bytes, false) {
        Some("boot-elf") => kernel::elf(bytes, "Linux kernel · ELF payload", full, index, token),
        Some("boot-image") => image(bytes),
        Some("boot-zimage") => arm32(bytes),
        _ => Err("No supported kernel header in decoded payload".into()),
    }
}

fn payload(
    doc: &mut Report,
    bytes: &[u8],
    at: usize,
    full: bool,
    index: &mut Index,
    token: &AtomicBool,
) -> Result<()> {
    let codec = Codec::detect(bytes);
    let label = codec.map_or("Raw or other compression", Codec::name);
    doc.summary = format!("{label} · {} B payload", bytes.len());
    doc.row("Compression", label, "Detected from the payload signature");
    range(doc, "Kernel payload", at, at + bytes.len(), label);
    if !full {
        return Ok(());
    }
    let inner = match codec {
        Some(c) => c
            .decode(bytes, OUTPUT, token)
            .and_then(|(data, _)| decoded(&data, true, index, token)),
        None => decoded(bytes, true, index, token),
    };
    match inner {
        Ok(inner) => {
            doc.summary += &format!(" · {}", inner.summary);
            doc.limited |= inner.limited;
            for r in inner.rows {
                if !doc.row(r.name, r.value, r.detail) {
                    break;
                }
            }
        }
        Err(e) => {
            check(token)?;
            *index = Index::default();
            doc.row("Payload inspection", "Header only", e);
            doc.limited = true;
        }
    }
    Ok(())
}

fn image(data: &[u8]) -> Result<Report> {
    let h = data.first_chunk::<64>().ok_or("Truncated kernel Image")?;
    let arch = native(h).ok_or("Unknown Image magic")?;
    let size = wide(h, 16);
    let offset = if size == 0 && arch == "AArch64" {
        0x80000
    } else {
        wide(h, 8)
    };
    let mut doc = Report::new(format!("Linux kernel · {arch} Image"));
    doc.summary = format!("{arch} · {} B · load offset 0x{offset:X}", data.len());
    doc.row(
        "Load offset",
        format!("0x{offset:X}"),
        "Relative to the architecture's aligned base",
    );
    doc.row(
        "Effective memory size",
        if size == 0 {
            "Unspecified".into()
        } else {
            format!("{size} B")
        },
        "Declared in memory, including uninitialized data where applicable",
    );
    doc.row(
        "Flags",
        format!("0x{:X}", wide(h, 24)),
        if wide(h, 24) & 1 == 0 {
            "Little endian"
        } else {
            "Big endian"
        },
    );
    if arch == "RISC-V" {
        doc.row(
            "Header version",
            format!("{}.{}", short(h, 34), short(h, 32)),
            "",
        );
    }
    doc.map_size(data.len() as u64, "bytes");
    range(&mut doc, "Image header", 0, 64, arch);
    range(&mut doc, "Kernel", 64, data.len(), "File payload");
    Ok(doc)
}

fn arm32(data: &[u8]) -> Result<Report> {
    let h = data.first_chunk::<48>().ok_or("Truncated ARM zImage")?;
    let (start, end) = (word(h, 40), word(h, 44));
    let length = end
        .checked_sub(start)
        .filter(|&n| n >= 48)
        .ok_or("Invalid ARM zImage range")? as usize;
    if length > data.len() {
        return Err("Truncated ARM zImage payload".into());
    }
    let mut doc = Report::new("Linux kernel · ARM zImage");
    doc.summary = format!("ARM · {length} B · 0x{start:08X} – 0x{end:08X}");
    doc.row(
        "Image start",
        format!("0x{start:08X}"),
        "Start from zImage header",
    );
    doc.row("Image end", format!("0x{end:08X}"), "Exclusive");
    doc.map_size(data.len() as u64, "bytes");
    range(&mut doc, "Header", 0, 48, "ARM zImage signature");
    range(&mut doc, "Image body", 48, length, "");
    range(
        &mut doc,
        "Appended data",
        length,
        data.len(),
        "Beyond the declared image",
    );
    Ok(doc)
}

fn legacy(data: &[u8], token: &AtomicBool) -> Result<Report> {
    let mut h = *data.first_chunk::<64>().ok_or("Truncated uImage header")?;
    let size = word(&h, 12).swap_bytes() as usize;
    let payload = data.get(64..64 + size).ok_or("Truncated uImage payload")?;
    let expected = word(&h, 4).swap_bytes();
    h[4..8].fill(0);
    let mut hash = crc32fast::Hasher::new();
    for part in payload.chunks(1 << 20) {
        check(token)?;
        hash.update(part);
    }
    let arch = match h[29] {
        2 => "ARM",
        3 => "x86",
        5 => "MIPS",
        7 => "PowerPC",
        22 => "AArch64",
        24 => "x86-64",
        26 => "RISC-V",
        _ => "Other",
    };
    let codec = [
        "Uncompressed",
        "gzip",
        "bzip2",
        "LZMA",
        "LZO",
        "LZ4",
        "Zstandard",
    ]
    .get(h[31] as usize)
    .copied()
    .unwrap_or("Other");
    let mut doc = Report::new("U-Boot · legacy uImage");
    let name = text(&h[32..64]);
    doc.summary = format!("{arch} · {name} · {codec} · {size} B");
    doc.row(
        "Image name",
        name,
        format!("Created · {} Unix seconds", word(&h, 8).swap_bytes()),
    );
    doc.row(
        "Architecture",
        arch,
        format!(
            "Architecture ID {} · OS ID {} · type ID {} · compression {codec}",
            h[29], h[28], h[30]
        ),
    );
    for (name, offset) in [("Load address", 16), ("Entry point", 20)] {
        doc.row(name, format!("0x{:08X}", word(&h, offset).swap_bytes()), "");
    }
    for (name, stored, actual) in [
        ("Header CRC32", expected, crc32fast::hash(&h)),
        ("Data CRC32", word(&h, 24).swap_bytes(), hash.finalize()),
    ] {
        let ok = stored == actual;
        doc.row(
            name,
            if ok { "Matches" } else { "Mismatch" },
            format!("Stored {stored:08X} · calculated {actual:08X}"),
        );
        if !ok {
            doc.summary += " · CRC mismatch";
        }
    }
    doc.map_size(data.len() as u64, "bytes");
    range(&mut doc, "Header", 0, 64, "U-Boot legacy image");
    range(&mut doc, "Payload", 64, 64 + size, codec);
    range(
        &mut doc,
        "Trailing bytes",
        64 + size,
        data.len(),
        "Outside CRC coverage",
    );
    Ok(doc)
}

fn fit(data: &[u8], token: &AtomicBool) -> Result<Report> {
    let mut doc = hardware::dtb::parse(data, token)?;
    if !doc.rows.iter().any(|r| r.name == "images") {
        return Err("Missing FIT image list".into());
    }
    doc.title = "U-Boot · FIT image".into();
    doc.summary += &format!(" · {} B file · signatures unchecked", data.len());
    Ok(doc)
}
fn loader(data: &[u8], tag: &str) -> Result<Report> {
    let mut doc = Report::new("U-Boot · bootloader");
    doc.map_size(data.len() as u64, "bytes");
    let banner = banner(&data[..data.len().min(1 << 20)]);
    if let Some(version) = banner {
        doc.row("Embedded version", version, "Saved build string");
    }
    let (platform, start, end) = match tag {
        "boot-omap" => {
            let h = data.first_chunk::<520>().ok_or("Truncated OMAP MLO")?;
            let address = word(h, 516);
            doc.row(
                "Load address",
                format!("0x{address:08X}"),
                "TI general purpose header",
            );
            // mkimage includes the eight-byte GP header in the size field.
            ("TI OMAP MLO", 520, 512 + word(h, 512) as usize)
        }
        "boot-sunxi" => {
            let h = data.first_chunk::<32>().ok_or("Truncated Allwinner SPL")?;
            let end = word(h, 16) as usize;
            if end < 32 || !end.is_multiple_of(4) {
                return Err("Invalid eGON SPL length".into());
            }
            doc.row(
                "SPL signature",
                text(&h[4..12]),
                format!("Stored checksum 0x{:08X}", word(h, 12)),
            );
            ("Allwinner SPL", 32, end)
        }
        _ => ("U-Boot binary", 0, data.len()),
    };
    if end <= start || end > data.len() {
        return Err("Bootloader payload outside file".into());
    }
    doc.summary = format!("{platform} · {} B", data.len());
    doc.row("Format", platform, "Byte offsets within the file only");
    range(&mut doc, "Header", 0, start, platform);
    range(&mut doc, platform, start, end, "");
    range(
        &mut doc,
        "Following data",
        end,
        data.len(),
        "After the first stage",
    );
    Ok(doc)
}
