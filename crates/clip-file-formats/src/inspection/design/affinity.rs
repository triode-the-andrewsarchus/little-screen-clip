//! The #Inf pointer belongs to the current save. Other embedded pictures
//! can be placed artwork or earlier revisions and must never be substituted.
use super::super::{AtomicBool, File, ImageThumbnail, Inspection, Ordering, Report, artwork};
use std::os::unix::fs::FileExt;

fn block<const N: usize>(file: &File, offset: u64) -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    file.read_exact_at(&mut bytes, offset)
        .map_err(|_| "Truncated Affinity record")?;
    Ok(bytes)
}

pub struct AffinityHeader {
    pub timestamp: Option<chrono::DateTime<chrono::Utc>>,
    pub revision: u32,
    pub version: u16,
    fat: u64,
    thumb: u64,
}

pub fn affinity_inventory(file: &File) -> Result<AffinityHeader, String> {
    let h = block::<64>(file, 0)?;
    let version = u16::from_le_bytes([h[4], h[5]]);
    if &h[..4] != b"\0\xffKA"
        || &h[8..16] != b"nsrP#Inf"
        || !(7..=12).contains(&version)
        || h[6] & 3 != 0
    {
        return Err("Unsupported Affinity document header".into());
    }
    let timestamp = u64::from_le_bytes(h[48..56].try_into().unwrap());
    Ok(AffinityHeader {
        version,
        fat: u64::from_le_bytes(h[16..24].try_into().unwrap()),
        thumb: u64::from_le_bytes(h[24..32].try_into().unwrap()),
        timestamp: i64::try_from(timestamp)
            .ok()
            .filter(|t| (1..253402300800).contains(t))
            .and_then(|t| chrono::DateTime::from_timestamp(t, 0)),
        revision: u32::from_le_bytes(h[56..60].try_into().unwrap()),
    })
}

pub(super) fn read(file: &File, ext: &str, token: &AtomicBool) -> Result<Inspection, String> {
    let AffinityHeader {
        version,
        revision,
        timestamp,
        fat,
        thumb,
    } = affinity_inventory(file)?;
    let title = match ext {
        "afphoto" => "Affinity Photo",
        "afpub" => "Affinity Publisher",
        _ => "Affinity Designer",
    };
    let mut report = Report::new(title);
    report.summary = format!("Container v{version} · revision {revision}");
    report.row("Document", title, report.summary.clone());
    if let Some(time) = timestamp {
        report.row("Document timestamp", time.to_rfc3339(), "");
    }
    current_index(&mut report, file, fat)?;
    if token.load(Ordering::Relaxed) {
        return Err("Cancelled design preview".into());
    }
    let image = if thumb == 0 {
        None
    } else {
        preview(file, thumb)
    };
    if let Some(pic) = &image {
        report.row(
            "Saved thumbnail",
            format!("{} × {} px", pic.0, pic.1),
            "Dimensions of the embedded PNG preview",
        );
    } else {
        report.limited = thumb != 0;
        report.summary.push_str(" · No saved preview available");
    }
    Ok(artwork::single(report, "Canvas", image.map(|p| p.2)))
}

fn current_index(report: &mut Report, file: &File, at: u64) -> Result<(), String> {
    let index = block::<59>(file, at)?;
    let tag = &index[..4];
    if !matches!(tag, b"#FAT" | b"#FT2" | b"#FT3" | b"#FT4") {
        return Err("Missing Affinity document index".into());
    }
    let files = u32::from_le_bytes(index[44..48].try_into().unwrap());
    let dirs = u16::from_le_bytes(index[56..58].try_into().unwrap());
    let previous = if index[4..12] == [0; 8] { "no" } else { "yes" };
    report.row(
        "Current index",
        format!("{files} entries · {dirs} folders"),
        format!(
            "{} at byte {at}\nEarlier save available: {previous}",
            String::from_utf8_lossy(tag)
        ),
    );
    Ok(())
}

fn preview(file: &File, at: u64) -> Option<(u32, u32, ImageThumbnail)> {
    let record = block::<29>(file, at).ok()?;
    let value = |i: usize| u32::from_le_bytes(record[i..i + 4].try_into().unwrap()) as u64;
    let (count, block, offset, len) = (value(8), value(12), value(16), value(24));
    if &record[..8] != b"\xff\xff\xff\xffThmb"
        || count == 0
        || offset < 29
        || !(24..=16 << 20).contains(&len)
        || offset + len > 16 + block
    {
        return None;
    }
    let start = at.checked_add(offset)?;
    png(file, start, len)
}

fn png(file: &File, start: u64, len: u64) -> Option<(u32, u32, ImageThumbnail)> {
    if start.checked_add(len)? > file.metadata().ok()?.len() {
        return None;
    }
    let mut png = vec![0; len as usize];
    file.read_exact_at(&mut png, start).ok()?;
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    Some((
        u32::from_be_bytes(png[16..20].try_into().ok()?),
        u32::from_be_bytes(png[20..24].try_into().ok()?),
        artwork::thumbnail(&png)?,
    ))
}
