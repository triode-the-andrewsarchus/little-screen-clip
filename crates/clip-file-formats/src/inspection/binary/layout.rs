//! Bounded structural inspection for Files, Canvas and the clipboard display.
use little_clip_core::ImageThumbnail;
use object::{
    Object, ObjectSection,
    read::{ReadCache, ReadRef, archive::ArchiveFile},
};
use std::{fs::File, os::unix::fs::FileExt, path::Path};

const MAX_SECTIONS: usize = 4096;

/// File names which should open the byte inspector after more specific readers.
pub fn known(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    name.rsplit_once(".so.")
        .is_some_and(|(_, version)| version.as_bytes().first().is_some_and(u8::is_ascii_digit))
        || matches!(
            path.extension()
                .and_then(|s| s.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref(),
            Some("bin" | "elf" | "so" | "dll" | "exe" | "o" | "a" | "dylib" | "wasm")
        )
}

/// Named, nonempty byte range with an exclusive end.
pub struct Section {
    pub start: u64,
    pub end: u64,
    pub name: String,
    pub color: [u8; 3],
}

/// File metadata without a whole-file read or access to sibling files.
pub struct Layout {
    pub size: u64,
    pub description: String,
    pub sections: Vec<Section>,
    pub icon: Option<ImageThumbnail>,
    pub uf2: bool,
}

// Check requested allocations before ReadCache allocates its buffers.
#[derive(Clone, Copy)]
struct Headers<'a> {
    cache: &'a ReadCache<File>,
    budget: &'a std::cell::Cell<u64>,
}
impl<'a> object::read::ReadRef<'a> for Headers<'a> {
    fn len(self) -> Result<u64, ()> {
        self.cache.len()
    }
    fn read_bytes_at(self, offset: u64, size: u64) -> Result<&'a [u8], ()> {
        self.budget
            .set(self.budget.get().checked_sub(size).ok_or(())?);
        self.cache.read_bytes_at(offset, size)
    }
    fn read_bytes_at_until(
        self,
        range: std::ops::Range<u64>,
        delimiter: u8,
    ) -> Result<&'a [u8], ()> {
        self.budget
            .set(self.budget.get().checked_sub(4096).ok_or(())?);
        self.cache.read_bytes_at_until(range, delimiter)
    }
}

pub(super) fn word(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}
fn format_binary_format(format: object::BinaryFormat) -> String {
    use object::BinaryFormat::*;
    match format {
        Coff => "COFF".into(),
        Elf => "ELF".into(),
        MachO => "Mach-O".into(),
        Pe => "PE".into(),
        Wasm => "Wasm".into(),
        Xcoff => "XCOFF".into(),
        other => format!("{other:?}"),
    }
}

fn format_architecture(arch: object::Architecture) -> String {
    use object::Architecture::*;
    match arch {
        Aarch64 => "ARM64".into(),
        Aarch64_Ilp32 => "ARM64 (ILP32)".into(),
        Arm => "ARM".into(),
        I386 => "x86".into(),
        X86_64 => "x86_64".into(),
        X86_64_X32 => "x86_64 (x32)".into(),
        Riscv32 => "RISC-V 32".into(),
        Riscv64 => "RISC-V 64".into(),
        Wasm32 => "Wasm32".into(),
        Wasm64 => "Wasm64".into(),
        Unknown => "Unknown arch".into(),
        other => format!("{other:?}"),
    }
}

fn format_object_kind(kind: object::ObjectKind) -> String {
    use object::ObjectKind::*;
    match kind {
        Executable => "executable".into(),
        Dynamic => "shared library".into(),
        Relocatable => "relocatable object".into(),
        Core => "core dump".into(),
        Unknown => "unknown kind".into(),
        other => format!("{other:?}"),
    }
}

fn section_color(kind: object::SectionKind) -> [u8; 3] {
    use object::SectionKind::*;
    match kind {
        Text => [117, 180, 230],
        ReadOnlyData | ReadOnlyString => [113, 199, 157],
        Data | Tls => [231, 179, 99],
        Debug | DebugString | Metadata => [185, 142, 218],
        _ => [151, 158, 171],
    }
}

fn clean_name(name: &str) -> String {
    name.chars()
        .filter(|ch| !ch.is_control())
        .take(48)
        .collect()
}

/// Payload size of an individual, signature-checked UF2 block.
pub fn uf2_payload_size(block: &[u8; 512]) -> Option<u16> {
    (word(block, 0) == Some(0x0a324655)
        && word(block, 4) == Some(0x9e5d5157)
        && word(block, 508) == Some(0x0ab16f30))
    .then(|| word(block, 16).unwrap_or(0).min(476) as u16)
}

impl Layout {
    /// Reads sections from a pinned file with a 16 MiB header budget.
    /// Callers seeking further data should reset the shared file position.
    ///
    /// # Errors
    /// Returns an error when the file cannot be read. Unrecognized objects
    /// fall back to a raw byte layout.
    pub fn read(file: &File) -> Result<Self, String> {
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        let mut prefix = [0; 512];
        let count = file.read_at(&mut prefix, 0).map_err(|e| e.to_string())?;
        let uf2 = count == 512 && size.is_multiple_of(512) && uf2_payload_size(&prefix).is_some();
        let cache = ReadCache::new(file.try_clone().map_err(|e| e.to_string())?);
        let budget = std::cell::Cell::new(16 * 1024 * 1024);
        let headers = Headers {
            cache: &cache,
            budget: &budget,
        };
        let mut sections = Vec::new();
        let mut icon = None;
        let description = if let Ok(object) = object::File::parse(headers) {
            icon = object_sections(&object, size, &mut sections);
            format!(
                "{} · {} {}-bit · {} · {} sections · entry 0x{:x}",
                format_binary_format(object.format()),
                format_architecture(object.architecture()),
                if object.is_64() { 64 } else { 32 },
                format_object_kind(object.kind()),
                sections.len(),
                object.entry()
            )
        } else if uf2 {
            format!(
                "UF2 firmware · {} blocks · target 0x{:08x} · family 0x{:08x}",
                size / 512,
                word(&prefix, 12).unwrap_or(0),
                if word(&prefix, 8).unwrap_or(0) & 0x2000 != 0 {
                    word(&prefix, 28).unwrap_or(0)
                } else {
                    0
                }
            )
        } else if let Ok(archive) = ArchiveFile::parse(headers) {
            archive_layout(archive, size, &mut sections)
        } else if prefix.starts_with(b"\0asm\x01\0\0\0") {
            wasm_layout(headers, size, &mut sections)
        } else {
            "Raw binary".into()
        };
        sections.sort_by_key(|s| s.start);
        Ok(Self {
            size,
            sections,
            icon,
            description,
            uf2,
        })
    }
}

fn object_sections<'data>(
    object: &impl Object<'data>,
    size: u64,
    sections: &mut Vec<Section>,
) -> Option<ImageThumbnail> {
    let mut icon = None;
    for section in object.sections().take(MAX_SECTIONS) {
        if let Some((offset, length)) = section.file_range().filter(|(_, length)| *length > 0) {
            if offset >= size {
                continue;
            }
            let name = clean_name(section.name().unwrap_or("section"));
            if name == ".rsrc"
                && icon.is_none()
                && length <= 8 * 1024 * 1024
                && let Ok(bytes) = section.data()
            {
                icon = super::icon::extract(
                    bytes,
                    section
                        .address()
                        .saturating_sub(object.relative_address_base()),
                );
            }
            sections.push(Section {
                start: offset,
                end: offset.saturating_add(length).min(size),
                color: section_color(section.kind()),
                name,
            });
        }
    }
    icon
}

fn archive_layout<'data>(
    archive: ArchiveFile<'data, Headers<'data>>,
    size: u64,
    sections: &mut Vec<Section>,
) -> String {
    if archive.is_thin() {
        return "Thin archive · external objects excluded".into();
    }
    for member in archive.members().take(MAX_SECTIONS) {
        let Ok(member) = member else {
            return format!("Archive · {} members before invalid header", sections.len());
        };
        let (start, length) = member.file_range();
        if length == 0 || start >= size || length > size - start {
            continue;
        }
        sections.push(Section {
            start,
            end: start + length,
            name: clean_name(&String::from_utf8_lossy(member.name())),
            color: section_color(object::SectionKind::Text),
        });
    }
    format!("Static archive · {} member ranges", sections.len())
}

// Only the module's section framing is needed. Decode the bounded unsigned
// LEB128 length at each section boundary and skip over the payload.
fn wasm_layout(headers: Headers<'_>, size: u64, sections: &mut Vec<Section>) -> String {
    let mut start = 8;
    while start < size && sections.len() < MAX_SECTIONS {
        let Some(section) = wasm_section(headers, start, size) else {
            return format!(
                "WebAssembly · {} sections before invalid header",
                sections.len()
            );
        };
        start = section.end;
        sections.push(section);
    }
    format!("WebAssembly · {} section ranges", sections.len())
}

fn wasm_section(headers: Headers<'_>, start: u64, size: u64) -> Option<Section> {
    const NAMES: &[&str] = &[
        "Custom",
        "Type",
        "Import",
        "Function",
        "Table",
        "Memory",
        "Global",
        "Export",
        "Start",
        "Element",
        "Code",
        "Data",
        "Data count",
        "Tag",
    ];
    let header = headers.read_bytes_at(start, (size - start).min(6)).ok()?;
    let (&id, bytes) = header.split_first()?;
    let mut length = 0_u64;
    for (i, &b) in bytes.iter().enumerate() {
        length |= u64::from(b & 0x7f) << (7 * i);
        if b < 128 {
            let end = start.checked_add(2 + i as u64 + length)?;
            if length > u64::from(u32::MAX) || end > size {
                return None;
            }
            let kind = match id {
                10 => object::SectionKind::Text,
                11 => object::SectionKind::Data,
                _ => object::SectionKind::Metadata,
            };
            return Some(Section {
                start,
                end,
                name: NAMES.get(id as usize).unwrap_or(&"Unknown").to_string(),
                color: section_color(kind),
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn inspect(bytes: &[u8]) -> Layout {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(bytes).unwrap();
        Layout::read(&file).unwrap()
    }

    #[test]
    fn wasm_offsets_skip_payloads_and_reject_bad_lengths() {
        let mut module = b"\0asm\x01\0\0\0\0\x80\x01".to_vec();
        module.extend([0; 128]);
        module.extend_from_slice(b"\x0a\x01\0");
        let layout = inspect(&module);
        assert_eq!(layout.sections.len(), 2);
        let code = &layout.sections[1];
        assert_eq!(
            (code.name.as_str(), code.start, code.end),
            ("Code", 139, 142)
        );
        for invalid in [
            &b"\x0b\x01"[..],
            b"\x0b\x80\x80\x80\x80\x80\x00",
            b"\x0b\x80\x80\x80\x80\x10",
        ] {
            let mut bytes = module.clone();
            bytes.extend_from_slice(invalid);
            let broken = inspect(&bytes);
            assert_eq!(broken.sections.len(), 2);
            assert!(broken.description.contains("invalid"));
        }
    }

    #[test]
    fn static_library_member_offsets_do_not_include_headers_or_padding() {
        let mut data = b"!<arch>\n".to_vec();
        for name in ["one.o/", "two.o/"] {
            let header = format!(
                "{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}\x60\n",
                0, 0, 0, 100644, 3
            );
            data.extend_from_slice(header.as_bytes());
            data.extend_from_slice(b"abc\n");
        }
        let layout = inspect(&data);
        assert_eq!(layout.sections.len(), 2);
        for (section, expected) in layout.sections.iter().zip(["one.o", "two.o"]) {
            assert_eq!(section.name, expected);
            assert_eq!(&data[section.start as usize..section.end as usize], b"abc");
        }
    }
}
