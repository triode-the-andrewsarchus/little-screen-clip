//! Fixed offsets refer to retained file bytes only. 7-Zip locates the
//! embedded SquashFS in a type 2 AppImage, without starting its ELF runtime.
use super::{File, Package};
use std::os::unix::fs::FileExt;

fn block<const N: usize>(file: &File, offset: u64) -> Result<[u8; N], String> {
    let mut data = [0; N];
    file.read_exact_at(&mut data, offset)
        .map_err(|e| e.to_string())?;
    Ok(data)
}

pub(super) fn inspect(
    file: &File,
    ext: &str,
    package: &mut Package,
) -> Result<&'static str, String> {
    match ext {
        "iso" => {
            iso(file, package)?;
            Ok("Iso")
        }
        "sqfs" | "squashfs" => {
            squash(file, package)?;
            Ok("SquashFS")
        }
        "appimage" => {
            let header = block::<20>(file, 0)?;
            if &header[..4] != b"\x7fELF" || &header[8..11] != b"AI\x02" {
                return Err("Expected a type 2 AppImage".into());
            }
            let machine = [header[18], header[19]];
            let arch = match header[5] {
                1 => u16::from_le_bytes(machine),
                2 => u16::from_be_bytes(machine),
                _ => return Err("Invalid AppImage ELF byte order".into()),
            };
            let name = match arch {
                3 => "x86",
                62 => "x86-64",
                40 => "ARM",
                183 => "AArch64",
                243 => "RISC-V",
                _ => &arch.to_string(),
            };
            package.field("Architecture", name);
            Ok("SquashFS")
        }
        _ => Err("Unknown filesystem image".into()),
    }
}

pub(super) fn iso(file: &File, package: &mut Package) -> Result<(), String> {
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    for sector in 16..80 {
        let offset = sector * 2048;
        let data = block::<2048>(file, offset)?;
        if &data[1..6] != b"CD001" || data[0] == 255 {
            break;
        }
        if data[0] != 1 {
            continue;
        }
        for (key, start, end) in [
            ("Name", 40, 72),
            ("System", 8, 40),
            ("Publisher", 318, 446),
            ("Preparer", 446, 574),
            ("Application", 574, 702),
            ("Created", 813, 829),
            ("Modified", 830, 846),
        ] {
            let text: String = data[start..end]
                .iter()
                .map(|&b| if b.is_ascii() { char::from(b) } else { '�' })
                .collect();
            package.field(key, text.trim_matches([' ', '\0']));
        }
        let blocks = u32::from_le_bytes(data[80..84].try_into().unwrap());
        let bytes = u16::from_le_bytes(data[128..130].try_into().unwrap());
        package.field("Logical blocks", &blocks.to_string());
        package.field("Block bytes", &bytes.to_string());
        package.region("System area", 0, 32768, None);
        package.region("Primary descriptor", offset, 2048, None);
        let end = offset + 2048;
        package.region(
            "Volume remainder",
            end,
            size.checked_sub(end).ok_or("ISO size changed")?,
            None,
        );
        return Ok(());
    }
    Err("No ISO 9660 primary volume".into())
}

pub(super) fn squash(file: &File, package: &mut Package) -> Result<(), String> {
    let data = block::<96>(file, 0)?;
    let short = |at: usize| u16::from_le_bytes(data[at..at + 2].try_into().unwrap());
    let word = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
    let size = u64::from_le_bytes(data[40..48].try_into().unwrap());
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    if &data[..4] != b"hsqs" || short(28) != 4 || !(96..=length).contains(&size) {
        return Err("Invalid SquashFS 4 superblock".into());
    }
    let codec = short(20);
    let compression = match codec {
        1 => "gzip",
        2 => "lzma",
        3 => "lzo",
        4 => "xz",
        5 => "lz4",
        6 => "zstd",
        _ => &codec.to_string(),
    };
    package.field("Version", &format!("4.{}", short(30)));
    package.field("Compression", compression);
    package.field("Block bytes", &word(12).to_string());
    package.field("Inodes", &word(4).to_string());
    package.field("Fragments", &word(16).to_string());
    package.field("Filesystem bytes", &size.to_string());
    package.field("Created (Unix)", &word(8).to_string());

    let names = [
        "ID table",
        "Extended attributes",
        "Inodes",
        "Directories",
        "Fragments",
        "Export table",
    ];
    let mut sections: Vec<_> = data[48..]
        .as_chunks::<8>()
        .0
        .iter()
        .map(|b| u64::from_le_bytes(*b))
        .zip(names)
        .filter(|(pos, _)| (96..size).contains(pos))
        .collect();
    sections.sort_unstable();
    package.region("Superblock", 0, 96, None);
    let (mut start, mut label) = (96, "Data blocks");
    for (end, next) in sections.into_iter().chain([(size, "")]) {
        if end > start {
            package.region(label, start, end - start, None);
        }
        (start, label) = (end, next);
    }
    Ok(())
}
