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
        ARCHIVE_FILTER_BZIP2, ARCHIVE_FILTER_GZIP, ARCHIVE_FILTER_XZ, ARCHIVE_FILTER_ZSTD,
        ARCHIVE_FORMAT_7ZIP, ARCHIVE_FORMAT_CAB, ARCHIVE_FORMAT_CPIO, ARCHIVE_FORMAT_EMPTY,
        ARCHIVE_FORMAT_LHA, ARCHIVE_FORMAT_RAR, ARCHIVE_FORMAT_RAR_V5, ARCHIVE_FORMAT_RAW,
        ARCHIVE_FORMAT_TAR,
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
    let (filter, tar) = compression(kind);
    let formats: &[i32] = match (kind, filter, tar) {
        (_, Some(_), false) => &[ARCHIVE_FORMAT_RAW, ARCHIVE_FORMAT_EMPTY],
        ("tar", _, _) | (_, Some(_), true) => &[ARCHIVE_FORMAT_TAR],
        ("rar", _, _) => &[ARCHIVE_FORMAT_RAR, ARCHIVE_FORMAT_RAR_V5],
        ("cab", _, _) => &[ARCHIVE_FORMAT_CAB],
        ("7z", _, _) => &[ARCHIVE_FORMAT_7ZIP],
        ("cpio", _, _) => &[ARCHIVE_FORMAT_CPIO],
        ("lha" | "lzh", _, _) => &[ARCHIVE_FORMAT_LHA],
        _ => return Err("Unsupported archive format".into()),
    };
    for &format in formats {
        if reader.support_format_by_code(format) != Status::Ok {
            return Err("Archive reader unavailable".into());
        }
    }
    if let Some(filter) = filter
        && reader.support_filter_by_code(filter) != Status::Ok
    {
        return Err("Compression reader unavailable".into());
    }
    if reader.open_file_handle(file) != Status::Ok {
        return Err(reader
            .error_string()
            .unwrap_or("Cannot open archive")
            .into());
    }
    if filter.is_some_and(|filter| reader.filter_code(0) != filter) {
        return Err("Input does not match the requested compression format".into());
    }
    Ok(reader)
}

fn compression(kind: &str) -> (Option<i32>, bool) {
    match kind {
        "gz" => (Some(ARCHIVE_FILTER_GZIP), false),
        "bz2" => (Some(ARCHIVE_FILTER_BZIP2), false),
        "xz" => (Some(ARCHIVE_FILTER_XZ), false),
        "zst" => (Some(ARCHIVE_FILTER_ZSTD), false),
        "tgz" => (Some(ARCHIVE_FILTER_GZIP), true),
        "tbz2" => (Some(ARCHIVE_FILTER_BZIP2), true),
        "txz" => (Some(ARCHIVE_FILTER_XZ), true),
        "tzst" => (Some(ARCHIVE_FILTER_ZSTD), true),
        _ => (None, false),
    }
}

fn member_type(entry: &Entry) -> Result<bool> {
    if entry.is_encrypted() != 0 || entry.hardlink_is_set() || entry.symlink().is_some() {
        return Err("Encrypted or linked members are unsupported".into());
    }
    match entry.filetype() {
        AE_IFREG if entry.nlink() > 1 => Err("Linked members are unsupported".into()),
        AE_IFREG => Ok(false),
        AE_IFDIR => Ok(true),
        _ => Err("Unsupported member type".into()),
    }
}

fn header<'a>(entry: &'a Entry, left: &mut usize) -> Result<(&'a str, bool, u64)> {
    let directory = member_type(entry)?;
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

fn stream_size(reader: &mut ArchiveRead, budget: u64) -> Result<u64> {
    let mut entry = Entry::new();
    match reader.next_header2(&mut entry) {
        Status::Eof => return Ok(0),
        Status::Ok => (),
        _ => return Err("Cannot read compressed stream".into()),
    }
    let mut buffer = [0_u8; 64 * 1024];
    let mut remaining = budget;
    loop {
        let count = u64::try_from(reader.read_data(&mut buffer))?;
        if count == 0 {
            return Ok(budget - remaining);
        }
        remaining = remaining
            .checked_sub(count)
            .ok_or("Compressed stream exceeds the reading limit")?;
    }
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

fn inherited_input(path: &str) -> Result<File> {
    let descriptor: i32 = path
        .strip_prefix("/proc/self/fd/")
        .ok_or("Expected inherited input")?
        .parse()?;
    if descriptor < 3 {
        return Err("Invalid inherited input descriptor".into());
    }
    // Reopen only the parent's pinned descriptor to keep its cursor independent.
    let file = File::open(format!("/proc/self/fd/{descriptor}"))?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > 512 * 1024 * 1024 {
        return Err("Expected a regular archive of at most 512 MiB".into());
    }
    Ok(file)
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
    if args.next().is_some() || budget > 64 * 1024 * 1024 {
        return Err("Invalid archive reader arguments".into());
    }
    let file = inherited_input(&path)?;
    let mut output = BufWriter::new(io::stdout().lock());
    let mut reader = open(file, &kind)?;
    if matches!(compression(&kind), (Some(_), false)) {
        if !matches!(request, Selection::List) {
            return Err("Compressed streams support listing only".into());
        }
        let size = stream_size(&mut reader, 64 * 1024 * 1024)?;
        serde_json::to_writer(&mut output, &("contents", false, size))?;
        output.write_all(b"\n")?;
    } else {
        scan(&mut reader, request, budget, &mut output)?;
    }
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
