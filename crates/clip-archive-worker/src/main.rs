//! Disposable archive reader. A pinned input is the only file we open.
//! Member names are data, never paths. The host validates every returned
//! header and owns all extraction decisions and writes.
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use archive::{
    ArchiveRead, Status,
    entry::{AE_IFDIR, AE_IFREG, Entry},
    util::{
        ARCHIVE_FORMAT_7ZIP, ARCHIVE_FORMAT_CAB, ARCHIVE_FORMAT_CPIO, ARCHIVE_FORMAT_LHA,
        ARCHIVE_FORMAT_RAR, ARCHIVE_FORMAT_RAR_V5,
    },
};
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    path::{Component, Path},
    process::ExitCode,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

enum Selection {
    List,
    One(usize),
    All,
}

fn open(file: File, kind: &str) -> Result<ArchiveRead> {
    let mut reader = ArchiveRead::new();
    let formats: &[i32] = match kind {
        "rar" => &[ARCHIVE_FORMAT_RAR, ARCHIVE_FORMAT_RAR_V5],
        "cab" => &[ARCHIVE_FORMAT_CAB],
        "7z" => &[ARCHIVE_FORMAT_7ZIP],
        "cpio" => &[ARCHIVE_FORMAT_CPIO],
        "lha" | "lzh" => &[ARCHIVE_FORMAT_LHA],
        _ => return Err("Unsupported archive format".into()),
    };
    for &format in formats {
        if reader.support_format_by_code(format) != Status::Ok {
            return Err("Archive reader unavailable".into());
        }
    }
    if reader.open_file_handle(file) != Status::Ok {
        return Err(reader
            .error_string()
            .unwrap_or("Cannot open archive")
            .into());
    }
    Ok(reader)
}

fn header<'a>(entry: &'a Entry, left: &mut usize) -> Result<(&'a str, bool, u64)> {
    if entry.is_encrypted() != 0
        || entry.hardlink_is_set()
        || entry.symlink().is_some()
        || (entry.filetype() == AE_IFREG && entry.nlink() > 1)
    {
        return Err("Encrypted or linked members are unsupported".into());
    }
    let directory = match entry.filetype() {
        AE_IFREG => false,
        AE_IFDIR => true,
        _ => return Err("Unsupported member type".into()),
    };
    let name = std::str::from_utf8(entry.pathname().ok_or("Missing member name")?)?;
    if name.is_empty() || name.len() > 4096 || name.contains('\0') {
        return Err("Invalid or oversized member name".into());
    }
    *left = left
        .checked_sub(name.len())
        .ok_or("Too many member name bytes")?;
    let size = if entry.size_is_set() {
        u64::try_from(entry.size())?
    } else if directory {
        0
    } else {
        return Err("Unknown member size".into());
    };
    Ok((name, directory, size))
}

fn payload(reader: &mut ArchiveRead, mut size: u64, output: &mut impl Write) -> Result<()> {
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count =
            usize::try_from(reader.read_data(&mut buffer)).map_err(|_| "Cannot read member")?;
        if count == 0 {
            break;
        }
        size = size
            .checked_sub(count as u64)
            .ok_or("Member exceeds declared size")?;
        output.write_all(&buffer[..count])?;
    }
    if size != 0 {
        return Err("Truncated member".into());
    }
    Ok(())
}

fn scan(
    reader: &mut ArchiveRead,
    request: Selection,
    mut budget: u64,
    output: &mut impl Write,
) -> Result<()> {
    let mut entry = Entry::new();
    let mut names_left = 2 * 1024 * 1024;
    let mut ordinal = 0;
    for index in 0..=4096 {
        match reader.next_header2(&mut entry) {
            Status::Eof => return Ok(()),
            Status::Ok if index == 4096 => return Err("Archive exceeds 4,096 entries".into()),
            Status::Ok => (),
            _ => {
                return Err(reader
                    .error_string()
                    .unwrap_or("Cannot read archive header")
                    .into());
            }
        }
        let row = header(&entry, &mut names_left)?;
        let (name, directory, size) = row;
        // CPIO archives built from a relative tree often include its root.
        // The root has no child path or selectable ordinal in the inventory.
        if directory && size == 0 && Path::new(name).components().eq([Component::CurDir]) {
            continue;
        }
        serde_json::to_writer(&mut *output, &row)?;
        output.write_all(b"\n")?;
        let selected = match request {
            Selection::List => false,
            Selection::One(wanted) => ordinal == wanted,
            Selection::All => true,
        };
        ordinal += 1;
        if !directory && selected {
            budget = budget
                .checked_sub(size)
                .ok_or("Archive payload exceeds the reading limit")?;
            payload(reader, size, output)?;
        }
    }
    Err("Missing archive end marker".into())
}

fn run() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let kind = args.next().ok_or("Missing archive format")?;
    let request = match args.next().ok_or("Missing selection")?.as_str() {
        "none" => Selection::List,
        "all" => Selection::All,
        value => Selection::One(value.parse()?),
    };
    let budget: u64 = args.next().ok_or("Missing budget")?.parse()?;
    let path = args.next().ok_or("Missing inherited input")?;
    let descriptor: i32 = path
        .strip_prefix("/proc/self/fd/")
        .ok_or("Expected inherited input")?
        .parse()?;
    if args.next().is_some() || descriptor < 3 || budget > 64 * 1024 * 1024 {
        return Err("Invalid archive reader arguments".into());
    }
    // Reopen only the parent's pinned descriptor to keep its cursor independent.
    let file = File::open(format!("/proc/self/fd/{descriptor}"))?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > 512 * 1024 * 1024 {
        return Err("Expected a regular archive of at most 512 MiB".into());
    }
    let mut output = BufWriter::new(io::stdout().lock());
    scan(&mut open(file, &kind)?, request, budget, &mut output)?;
    output.flush()?;
    Ok(())
}

fn main() -> ExitCode {
    if let Err(error) = run() {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
