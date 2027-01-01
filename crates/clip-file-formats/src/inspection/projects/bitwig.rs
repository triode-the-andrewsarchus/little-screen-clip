//! Bitwig v3 metadata envelope and bounded native arrangement inspection.
mod arrangement;
use super::{Report, check};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    sync::atomic::AtomicBool,
};

const HEADER_BYTES: usize = 58;
const METADATA_BYTES: u64 = 2 << 20;

struct Header {
    version: u64,
    serialization: u64,
    revision: u64,
    objects: u64,
    resources: u64,
}

fn parse_header(header: &[u8; HEADER_BYTES], length: u64) -> Result<Header, String> {
    // Header and field layout documented by alangecker/bitwig-parser and
    // checked against the metadata envelope emitted by Bitwig Studio 6.2.
    if !header.starts_with(b"BtWg") {
        return Err("Invalid Bitwig document signature".into());
    }
    let version = hex(&header[4..8])?;
    let serialization = hex(&header[8..12])?;
    let revision = hex(&header[12..16])?;
    let objects = hex(&header[16..24])?;
    let resources = hex(&header[24..40])?;
    if version != 3
        || serialization != 2
        || header[42..58] != *b"\0\0\0\x04\0\0\0\x04meta\0\0\0\x01"
    {
        return Err("Unsupported Bitwig metadata envelope".into());
    }
    if objects <= HEADER_BYTES as u64 || objects >= length || resources > length {
        return Err("Invalid Bitwig document offsets".into());
    }
    Ok(Header {
        version,
        serialization,
        revision,
        objects,
        resources,
    })
}

struct Index<'a> {
    header: Header,
    object_bytes: u64,
    fields: Vec<(&'a str, String)>,
}

fn index<'a>(
    file: &mut File,
    bytes: &'a mut Vec<u8>,
    cancel: &AtomicBool,
) -> Result<Index<'a>, String> {
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    let mut header = [0; HEADER_BYTES];
    file.read_exact(&mut header)
        .map_err(|_| "Incomplete Bitwig document header")?;
    let header = parse_header(&header, length)?;
    file.take((header.objects - HEADER_BYTES as u64).min(METADATA_BYTES))
        .read_to_end(bytes)
        .map_err(|e| e.to_string())?;
    let fields = metadata(bytes, cancel)?;
    if fields
        .iter()
        .find(|(key, _)| *key == "type")
        .map(|(_, value)| value.as_str())
        != Some("application/bitwig-project")
    {
        return Err("Bitwig document is not a project".into());
    }
    let end = if header.resources > header.objects {
        header.resources
    } else {
        length
    };
    Ok(Index {
        object_bytes: end - header.objects,
        header,
        fields,
    })
}

fn read_objects(file: &mut File, offset: u64, len: u64, bytes: &mut Vec<u8>) -> Result<(), String> {
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| e.to_string())?;
    bytes.clear();
    file.take(len)
        .read_to_end(bytes)
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) fn inventory(file: &mut File, cancel: &AtomicBool) -> Result<super::Inventory, String> {
    let mut bytes = Vec::new();
    let Index {
        header,
        object_bytes,
        fields,
    } = index(file, &mut bytes, cancel)?;
    let mut info = super::Inventory {
        application: "Bitwig Studio".into(),
        ..Default::default()
    };
    for (key, value) in fields {
        match key {
            "title" => info.title = value,
            "creator" | "artist" if info.creator.is_empty() => info.creator = value,
            "application_version_name" => info.application = format!("Bitwig Studio {value}"),
            _ => {}
        }
    }
    if object_bytes <= super::INDEX_LIMIT {
        read_objects(file, header.objects, object_bytes, &mut bytes)?;
        if let Some((tracks, clips)) = arrangement::counts(&bytes, cancel) {
            info.tracks = Some(tracks);
            info.clips = Some(clips);
        }
    }
    check(cancel)?;
    Ok(info)
}

pub(super) fn read(file: &mut File, cancel: &AtomicBool) -> Result<Report, String> {
    let mut bytes = Vec::new();
    let Index {
        header,
        object_bytes,
        fields,
    } = index(file, &mut bytes, cancel)?;
    let Header {
        version,
        serialization,
        revision,
        objects,
        resources,
    } = header;
    let mut report = Report::new("Bitwig Studio project");

    report.summary = "Saved project metadata · Export as DAWproject for arrangement details".into();
    report.row("File format", format!("Version {version}"), format!("Serialization {serialization} · Document revision {revision}\nObject offset: {objects}\nResource offset: {resources}"));
    append_fields(&mut report, fields);
    read_objects(
        file,
        objects,
        object_bytes.min(super::PROJECT_BYTES),
        &mut bytes,
    )?;
    arrangement::append(&mut report, &bytes, cancel);
    report.limited |= object_bytes > super::PROJECT_BYTES;
    check(cancel)?;
    Ok(report)
}

fn append_fields(report: &mut Report, fields: Vec<(&str, String)>) {
    for (key, value) in fields {
        if value.trim().is_empty() {
            continue;
        }
        if key == "used_files" {
            for path in value.lines().filter(|p| !p.is_empty()) {
                report.media_reference(path);
                if !report.row("Media reference", path, "Saved media path") {
                    break;
                }
            }
            continue;
        }
        let label = match key {
            "application_version_name" => "Saved with Bitwig Studio",
            "revision_no" => "Application build",
            "title" => "Title",
            "creator" => "Creator",
            "album" => "Album",
            "artist" => "Artist",
            "year" => "Year",
            "comment" => "Comment",
            "genre" => "Genre",

            _ => continue,
        };
        if !report.row(
            label,
            value.lines().next().unwrap_or_default(),
            value.clone(),
        ) {
            break;
        }
    }
}

fn hex(bytes: &[u8]) -> Result<u64, String> {
    std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| u64::from_str_radix(text, 16).ok())
        .ok_or_else(|| "Invalid Bitwig header field".into())
}

type ResultField<T> = Result<T, &'static str>;

fn take<'a>(input: &mut &'a [u8], length: usize) -> ResultField<&'a [u8]> {
    let (bytes, rest) = input
        .split_at_checked(length)
        .ok_or("Incomplete Bitwig metadata value")?;
    *input = rest;
    Ok(bytes)
}

fn word(input: &mut &[u8]) -> ResultField<u32> {
    let bytes: [u8; 4] = take(input, 4)?
        .try_into()
        .map_err(|_| "Invalid Bitwig integer")?;
    Ok(u32::from_be_bytes(bytes))
}

fn text<'a>(input: &mut &'a [u8]) -> ResultField<&'a [u8]> {
    let length = word(input)? as usize;
    take(input, length)
}

fn metadata<'a>(
    mut input: &'a [u8],
    cancel: &AtomicBool,
) -> Result<Vec<(&'a str, String)>, String> {
    let mut fields = Vec::new();
    for _ in 0..512 {
        check(cancel)?;
        let key =
            std::str::from_utf8(text(&mut input)?).map_err(|_| "Invalid Bitwig metadata key")?;
        if let Some(value) = field(&mut input, 0)? {
            fields.push((key, value));
        }
        match word(&mut input)? {
            0 => return Ok(fields),
            1 => {}
            _ => return Err("Invalid Bitwig metadata entry marker".into()),
        }
    }
    Err("Bitwig metadata exceeds the preview record limit".into())
}

fn field(input: &mut &[u8], depth: u8) -> ResultField<Option<String>> {
    if depth >= 16 {
        return Err("Bitwig metadata exceeds the preview nesting limit");
    }
    let kind = take(input, 1)?[0];
    match kind {
        0x03 => return Ok(Some(word(input)?.to_string())),
        0x08 => {
            let bytes = text(input)?;
            return Ok(Some(
                String::from_utf8_lossy(&bytes[..bytes.len().min(8192)]).into_owned(),
            ));
        }
        0x0d => {
            text(input)?;
        }
        0x09 => skip_object(input, depth + 1)?,
        0x12 => skip_objects(input, depth + 1)?,
        0x19 => return strings(input).map(Some),
        _ => {
            take(input, fixed_width(kind)?)?;
        }
    }
    Ok(None)
}

fn fixed_width(kind: u8) -> ResultField<usize> {
    match kind {
        0x0a => Ok(0),
        0x01 | 0x05 => Ok(1),
        0x02 => Ok(2),
        0x06 | 0x0b => Ok(4),
        0x04 | 0x07 => Ok(8),
        0x15 | 0x16 => Ok(16),
        _ => Err("Unsupported Bitwig metadata value type"),
    }
}

fn strings(input: &mut &[u8]) -> ResultField<String> {
    let count = word(input)?;
    if count > 4096 {
        return Err("Bitwig metadata string list exceeds the preview limit");
    }
    let mut value = String::new();
    for _ in 0..count {
        let bytes = text(input)?;
        if value.len() < 8192 {
            value.push_str(&String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]));
            value.push('\n');
        }
    }
    Ok(value)
}

fn skip_objects(input: &mut &[u8], depth: u8) -> ResultField<()> {
    for _ in 0..4096 {
        if input.starts_with(&3_u32.to_be_bytes()) {
            take(input, 4)?;
            return Ok(());
        }
        skip_object(input, depth)?;
    }
    Err("Bitwig metadata object list exceeds the preview limit")
}

fn skip_object(input: &mut &[u8], depth: u8) -> ResultField<()> {
    if word(input)? == 1 {
        word(input)?;
        return Ok(());
    }
    for _ in 0..4096 {
        if word(input)? == 0 {
            return Ok(());
        }
        field(input, depth)?;
    }
    Err("Bitwig metadata object exceeds the preview limit")
}
