//! Windows Installer table preview. Read a fixed set of root streams only.
//! No transforms, custom actions, cabinet payloads or external media are opened.
use super::{Inventory, Package};
use std::{
    borrow::Cow,
    cell::Cell,
    collections::{HashMap, HashSet},
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom},
    os::unix::fs::FileExt,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const MAX_ARCHIVE: u64 = 512 << 20;
const MAX_ROWS: usize = 16_000;
const TABLE_MARKER: char = '\u{4840}';

pub(super) fn read(file: &mut File, cancel: &AtomicBool) -> Result<Package, String> {
    let limits = Limits {
        cancel,
        deadline: Instant::now() + Duration::from_secs(8),
        remaining: Cell::new(12 << 20),
    };
    inspect(file, &limits).map_err(|error| error.to_string())
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

struct Limits<'a> {
    cancel: &'a AtomicBool,
    deadline: Instant,
    remaining: Cell<usize>,
}

impl Limits<'_> {
    fn check(&self) -> io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::other("Installer inspection cancelled"));
        }
        if Instant::now() > self.deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Installer inspection timed out",
            ));
        }
        Ok(())
    }
}

// Bound metadata reads even if a broken DIFAT repeats a FAT sector. Keep the
// original length fixed across the seeks cfb uses to size its sector tables.
struct Input<'a> {
    file: &'a mut File,
    limits: &'a Limits<'a>,
    size: u64,
}

impl Read for Input<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.limits.check()?;
        let remaining = self.limits.remaining.get();
        if remaining == 0 {
            return Err(invalid("Installer exceeds the read budget"));
        }
        let len = out.len().min(remaining);
        let n = self.file.read(&mut out[..len])?;
        self.limits.remaining.set(remaining - n);
        Ok(n)
    }
}

impl Seek for Input<'_> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.limits.check()?;
        let at = self.file.seek(pos)?;
        if at > self.size || (pos == SeekFrom::End(0) && at != self.size) {
            return Err(invalid("Invalid installer offset or changed file"));
        }
        Ok(at)
    }
}

fn dword(raw: &[u8]) -> u32 {
    u32::from_le_bytes(*raw.first_chunk().unwrap())
}

fn inspect(file: &mut File, limits: &Limits<'_>) -> io::Result<Package> {
    let mut db = open(file, limits)?;
    let count = check_tables(&db, limits)?;
    let pool = stream(&mut db, "_StringPool", 2 << 20)?;
    let data = stream(&mut db, "_StringData", 8 << 20)?;
    let strings = Strings::new(&pool, &data, limits)?;
    let mut package = Package::default();
    properties(&mut db, &strings, limits, &mut package)?;
    package.field("Table streams", &count.to_string());
    if db.is_stream(table_name("File")) {
        files(&mut db, &strings, limits, &mut package)?;
    }
    limits.check()?;
    Ok(package)
}

fn open<'a>(file: &'a mut File, limits: &'a Limits<'_>) -> io::Result<Database<'a>> {
    limits.check()?;
    let size = file.metadata()?.len();
    if !(1536..=MAX_ARCHIVE).contains(&size) {
        return Err(invalid("Truncated or oversized MSI compound document"));
    }
    let mut header = [0; 512];
    file.read_exact_at(&mut header, 0)?;
    if !header.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") {
        return Err(invalid("Expected an MSI compound document"));
    }
    let sector = match header[30..32] {
        [9, 0] => 512,
        [12, 0] => 4096,
        _ => return Err(invalid("Invalid installer sector size")),
    };
    preflight(file, &header, sector, limits)?;
    // Real-world MSI writers sometimes emit adjacent red directory nodes.
    // cfb's normal mode tolerates these and still checks directory and FAT cycles.
    let db = cfb::CompoundFile::open(BufReader::with_capacity(
        sector,
        Input { file, limits, size },
    ))?;
    limits.remaining.set(24 << 20);
    Ok(db)
}

fn check_tables(db: &Database<'_>, limits: &Limits<'_>) -> io::Result<usize> {
    let mut count = 0;
    for entry in db.read_root_storage() {
        limits.check()?;
        if entry.is_stream() && entry.name().starts_with(TABLE_MARKER) {
            count += 1;
        }
    }
    for name in ["_Tables", "Property", "_StringPool", "_StringData"] {
        if !db.is_stream(table_name(name)) {
            return Err(invalid("Missing Windows Installer tables"));
        }
    }
    Ok(count)
}

fn properties(
    db: &mut Database<'_>,
    strings: &Strings<'_>,
    limits: &Limits<'_>,
    package: &mut Package,
) -> io::Result<()> {
    let mut props = HashMap::new();
    package.limited = rows(db, "Property", b"SS", strings, limits, |row, _| {
        props.insert(row[0], row[1]);
        Ok(())
    })?;
    for (key, label) in [
        ("ProductName", "Name"),
        ("ProductVersion", "Version"),
        ("Manufacturer", "Manufacturer"),
        ("ProductLanguage", "Language ID"),
        ("ProductCode", "Product code"),
        ("UpgradeCode", "Upgrade code"),
        ("ARPCOMMENTS", "Description"),
        ("ARPURLINFOABOUT", "Homepage"),
    ] {
        if let Some(value) = props.get(key) {
            package.field(label, value);
        }
    }
    Ok(())
}

// cfb reserves the entire MiniFAT from its actual FAT chain before reading it.
// Check that chain independently of the declared length and before allocating.
// Sector IDs are zero-based, immediately after the header sector.
fn preflight(
    file: &File,
    header: &[u8; 512],
    sector: usize,
    limits: &Limits<'_>,
) -> io::Result<()> {
    const END: u32 = 0xfffffffe;
    let mut mini = dword(&header[60..]);
    let count = dword(&header[64..]) as usize;
    if count > (2 << 20) / sector || dword(&header[72..]) > 128 {
        return Err(invalid("Installer allocation tables exceed preview limits"));
    }
    let mut fat: Vec<u32> = header[76..]
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(u32::from_le_bytes)
        .collect();
    let position = |id: u32| (u64::from(id) + 1) * sector as u64;
    let mut next = dword(&header[68..]);
    let mut block = vec![0; sector];
    for _ in 0..dword(&header[72..]) {
        limits.check()?;
        file.read_exact_at(&mut block, position(next))?;
        next = dword(&block[sector - 4..]);
        fat.extend(
            block[..sector - 4]
                .as_chunks::<4>()
                .0
                .iter()
                .copied()
                .map(u32::from_le_bytes),
        );
    }
    let mut word = [0; 4];
    let mut visited = HashSet::new();
    for _ in 0..count {
        limits.check()?;
        if !visited.insert(mini) {
            return Err(invalid("Cyclic installer MiniFAT"));
        }
        let index = mini as usize;
        let entries = sector / 4;
        let page = *fat
            .get(index / entries)
            .ok_or_else(|| invalid("Invalid MiniFAT index"))?;
        file.read_exact_at(&mut word, position(page) + (index % entries * 4) as u64)?;
        mini = dword(&word);
    }
    if mini != END {
        return Err(invalid("Invalid installer MiniFAT length"));
    }
    Ok(())
}

// Windows Installer packs two six-bit symbols into a UTF-16 code unit. A
// final unpaired symbol uses 64 in the high position. All names are constants.
fn table_name(name: &str) -> String {
    const ALPHABET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz._";
    let code = |b: u8| ALPHABET.iter().position(|&x| x == b).unwrap() as u32;
    let mut text = String::from(TABLE_MARKER);
    for pair in name.as_bytes().chunks(2) {
        let high = pair.get(1).copied().map_or(64, code);
        text.push(char::from_u32(0x3800 + code(pair[0]) + high * 64).unwrap());
    }
    text
}

type Database<'a> = cfb::CompoundFile<BufReader<Input<'a>>>;

fn stream(db: &mut Database<'_>, name: &str, limit: usize) -> io::Result<Vec<u8>> {
    let mut stream = db.open_stream(table_name(name))?;
    if stream.len() > limit as u64 {
        return Err(invalid("Installer table exceeds preview limits"));
    }
    let mut bytes = vec![0; stream.len() as usize];
    stream.read_exact(&mut bytes)?;
    Ok(bytes)
}

struct Strings<'a> {
    width: usize,
    values: Vec<Cow<'a, str>>,
}

fn encoding(codepage: u32) -> &'static encoding_rs::Encoding {
    use encoding_rs::*;
    match codepage {
        65001 => UTF_8,
        1200 => UTF_16LE,
        1201 => UTF_16BE,
        932 => SHIFT_JIS,
        936 => GBK,
        949 => EUC_KR,
        950 => BIG5,
        874 => WINDOWS_874,
        _ => Encoding::for_label(format!("cp{codepage}").as_bytes()).unwrap_or(WINDOWS_1252),
    }
}

impl<'a> Strings<'a> {
    fn new(pool: &[u8], mut data: &'a [u8], limits: &Limits<'_>) -> io::Result<Self> {
        let (records, tail) = pool.as_chunks::<4>();
        let mut entries = records.iter();
        if !tail.is_empty() {
            return Err(invalid("Malformed installer string pool"));
        }
        let header = dword(
            entries
                .next()
                .ok_or_else(|| invalid("Missing installer code page"))?,
        );
        let codec = encoding(header & 0x7fffffff);
        let width = if header >> 31 == 0 { 2 } else { 3 };
        let mut values = Vec::with_capacity(entries.len() + 1);
        values.push(Cow::Borrowed(""));
        while let Some(record) = entries.next() {
            limits.check()?;
            // Empty slots keep an index. Long strings occupy two records but one index.
            let mut length = u16::from_le_bytes([record[0], record[1]]) as usize;
            if length == 0 && record[2..] != [0; 2] {
                let extra = entries
                    .next()
                    .ok_or_else(|| invalid("Missing extended MSI string length"))?;
                length = dword(extra) as usize;
                if length < 65536 {
                    return Err(invalid("Invalid extended MSI string"));
                }
            }
            let (raw, rest) = data
                .split_at_checked(length)
                .ok_or_else(|| invalid("Truncated MSI string data"))?;
            values.push(
                codec
                    .decode_without_bom_handling(&raw[..length.min(4096)])
                    .0,
            );
            data = rest;
        }
        if !data.is_empty() {
            return Err(invalid("Inconsistent MSI string pool"));
        }
        Ok(Self { width, values })
    }
}

// Fixed layouts only. Columns are contiguous arrays of string IDs (S),
// biased signed 32-bit integers (I) or unused 16-bit integers (-).
fn rows<'a>(
    db: &mut Database<'_>,
    name: &str,
    layout: &[u8],
    strings: &'a Strings<'_>,
    limits: &Limits<'_>,
    mut visit: impl FnMut([&'a str; 5], Option<u32>) -> io::Result<()>,
) -> io::Result<bool> {
    if !db.is_stream(table_name(name)) {
        return Ok(true);
    }
    let bytes = stream(db, name, 2 << 20)?;
    let width = |ty: &u8| match ty {
        b'S' => strings.width,
        b'I' => 4,
        _ => 2,
    };
    let stride = layout.iter().map(width).sum::<usize>();
    let count = bytes.len() / stride;
    if count == 0 || !bytes.len().is_multiple_of(stride) {
        return Ok(true);
    }
    // Resolve each column once. Skipped columns occupy space in the stream
    // but need no work per row.
    let mut remaining = bytes.as_slice();
    let mut ids = Vec::new();
    let mut sizes = None;
    for kind in layout {
        let (column, tail) = remaining.split_at(width(kind) * count);
        remaining = tail;
        match kind {
            b'S' => ids.push(column.chunks_exact(strings.width)),
            b'I' => sizes = Some(column.as_chunks::<4>().0.iter()),
            _ => {}
        }
    }
    for _ in 0..count.min(MAX_ROWS) {
        limits.check()?;
        let mut fields = [""; 5];
        for (field, column) in fields.iter_mut().zip(&mut ids) {
            let value = column
                .next()
                .ok_or_else(|| invalid("Short MSI string column"))?;
            let mut id = [0; 4];
            id[..value.len()].copy_from_slice(value);
            *field = strings
                .values
                .get(u32::from_le_bytes(id) as usize)
                .ok_or_else(|| invalid("Bad MSI string reference"))?;
        }
        let size = sizes
            .as_mut()
            .and_then(Iterator::next)
            .and_then(|raw| dword(raw).checked_sub(0x80000000));
        visit(fields, size)?;
    }
    Ok(count > MAX_ROWS)
}

type Directories<'a> = HashMap<&'a str, (&'a str, &'a str)>;

fn path<'a>(dirs: &Directories<'a>, mut key: &'a str, file: &str) -> io::Result<String> {
    let mut parts = Vec::new();
    let mut seen = HashSet::new();
    while !key.is_empty() && key != "TARGETDIR" {
        if seen.len() == 30 || !seen.insert(key) {
            return Err(invalid("Cyclic or deep MSI directory tree"));
        }
        let (parent, name) = dirs.get(key).copied().unwrap_or(("", key));
        let target = name.split(':').next().unwrap_or_default();
        let name = target.rsplit('|').next().unwrap_or_default();
        if !matches!(name, "" | ".") {
            parts.push(name);
        }
        key = parent;
    }
    parts.reverse();
    parts.push(file.rsplit('|').next().unwrap_or_default());
    Ok(parts.join("/"))
}

fn files(
    db: &mut Database<'_>,
    strings: &Strings<'_>,
    limits: &Limits<'_>,
    package: &mut Package,
) -> io::Result<()> {
    let mut dirs = Directories::new();
    package.limited |= rows(
        db,
        "Directory",
        b"SSS",
        strings,
        limits,
        |[key, parent, name, ..], _| {
            dirs.insert(key, (parent, name));
            Ok(())
        },
    )?;
    let mut components = HashMap::new();
    package.limited |= rows(
        db,
        "Component",
        b"SSS-SS",
        strings,
        limits,
        |[key, _, folder, ..], _| {
            components.insert(key, folder);
            Ok(())
        },
    )?;
    let mut inventory = Inventory::default();
    package.limited |= rows(
        db,
        "File",
        b"SSSISS--",
        strings,
        limits,
        |[_, component, name, ..], size| {
            if inventory.full() {
                inventory.limited = true;
                return Ok(());
            }
            let folder = components.get(component).copied().unwrap_or(component);
            let path = path(&dirs, folder, name)?;
            if size
                .and_then(|n| inventory.add(&path, "File", u64::from(n)))
                .is_none()
            {
                inventory.limited = true;
            }
            Ok(())
        },
    )?;
    inventory.finish(package);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn sample(version: cfb::Version, bad_ref: bool) -> Vec<u8> {
        let mut db =
            cfb::CompoundFile::create_with_version(version, Cursor::new(Vec::new())).unwrap();
        let mut pool = (0x8000_0000_u32 | 1252).to_le_bytes().to_vec();
        // Empty string slots are real IDs. The value is at 0x10000, so
        // reading a two-byte reference here would yield the null string.
        pool.extend_from_slice(&[11, 0, 1, 0]);
        pool.resize(65536 * 4, 0);
        pool.extend_from_slice(&[4, 0, 1, 0]);
        let property = [1, 0, 0, u8::from(bad_ref), 0, 1];
        for (name, bytes) in [
            ("_Tables", &[1, 0, 0][..]),
            ("_StringPool", pool.as_slice()),
            ("_StringData", b"ProductNameCaf\xe9"),
            ("Property", &property),
        ] {
            db.create_stream(table_name(name))
                .unwrap()
                .write_all(bytes)
                .unwrap();
        }
        db.into_inner().into_inner()
    }

    fn inspect_bytes(bytes: &[u8]) -> Result<Package, String> {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(bytes).unwrap();
        let result = read(&mut file, &AtomicBool::new(false));
        let mut stored = vec![0; bytes.len()];
        file.read_exact_at(&mut stored, 0).unwrap();
        assert_eq!(stored, bytes);
        result
    }

    #[test]
    fn reads_wide_ids_and_ansi_strings_in_both_sector_sizes() {
        for version in [cfb::Version::V3, cfb::Version::V4] {
            let package = inspect_bytes(&sample(version, false)).unwrap();
            assert_eq!(package.fields[0], ("Name".into(), "Café".into()));
            assert!(!package.limited);
        }
        assert!(inspect_bytes(&sample(cfb::Version::V3, true)).is_err());
    }

    #[test]
    fn extended_strings_consume_two_records_but_keep_one_id() {
        let limits = Limits {
            cancel: &AtomicBool::new(false),
            deadline: Instant::now() + Duration::from_secs(2),
            remaining: Cell::new(0),
        };
        let mut pool = 65001_u32.to_le_bytes().to_vec();
        pool.extend_from_slice(&[0, 0, 1, 0, 0, 0, 1, 0, 2, 0, 1, 0]);
        let mut data = vec![b'a'; 65536];
        data.extend_from_slice("é".as_bytes());
        let strings = Strings::new(&pool, &data, &limits).unwrap();
        assert_eq!(strings.values[1].len(), 4096);
        assert_eq!(strings.values[2], "é");
        assert!(Strings::new(&pool, &data[..65535], &limits).is_err());
        assert!(Strings::new(&pool[..8], &data, &limits).is_err());
        assert_eq!(encoding(1251).decode_without_bom_handling(&[0xc0]).0, "А");
    }

    #[test]
    fn resolves_long_target_names_and_rejects_cycles() {
        let mut dirs = Directories::from([
            ("app", ("root", "APPDIR~1|Application:Source")),
            ("root", ("TARGETDIR", ".")),
        ]);
        assert_eq!(
            path(&dirs, "app", "README~1|Read me.txt").unwrap(),
            "Application/Read me.txt"
        );
        dirs.insert("root", ("app", "."));
        assert!(path(&dirs, "app", "a").is_err());
    }

    #[test]
    fn rejects_bad_minifat_counts_offsets_and_cancellation() {
        let mut bytes = sample(cfb::Version::V3, false);
        let mini = dword(&bytes[60..]) as usize;
        let fat = dword(&bytes[76..]) as usize;
        let at = (fat + 1) * 512 + mini * 4;
        bytes[at..at + 4].copy_from_slice(&(mini as u32).to_le_bytes());
        assert!(inspect_bytes(&bytes).is_err());
        bytes[64..68].fill(0xff);
        assert!(inspect_bytes(&bytes).is_err());
        let mut file = tempfile::tempfile().unwrap();
        assert!(
            read(&mut file, &AtomicBool::new(true))
                .err()
                .unwrap()
                .contains("cancelled")
        );
        file.set_len(MAX_ARCHIVE + 1).unwrap();
        assert!(read(&mut file, &AtomicBool::new(false)).is_err());
    }
}
