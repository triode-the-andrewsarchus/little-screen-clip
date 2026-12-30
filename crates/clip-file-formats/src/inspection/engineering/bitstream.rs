use super::{AtomicBool, File, Report, check};
use std::os::unix::fs::FileExt;

const XILINX: &[u8] = b"\x00\x09\x0f\xf0\x0f\xf0\x0f\xf0\x0f\xf0\x00\x00\x01";
const LATTICE: &[u8] = b"\xff\xff\xbd\xb3";
const SOF: &[u8] = b"SOF\x00";

fn preamble(bytes: &[u8]) -> Option<usize> {
    if !bytes
        .strip_prefix(b"LSCC")
        .unwrap_or(bytes)
        .starts_with(b"\xff\x00")
    {
        return None;
    }
    bytes.windows(4).position(|w| w == LATTICE)
}

pub(super) fn recognizes(ext: &str, bytes: &[u8]) -> bool {
    bytes.starts_with(SOF)
        || (ext == "bit" && (bytes.starts_with(XILINX) || preamble(bytes).is_some()))
}

pub(super) fn read(file: &File, ext: &str, cancel: &AtomicBool) -> Result<Report, String> {
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    let mut prefix = vec![0; len.min(64 << 10) as usize];
    file.read_exact_at(&mut prefix, 0)
        .map_err(|e| e.to_string())?;
    if prefix.starts_with(SOF) {
        return altera(file, &prefix, len, cancel);
    }
    if ext == "bit" {
        if prefix.starts_with(XILINX) {
            return xilinx(&prefix, len);
        }
        if let Some(at) = preamble(&prefix) {
            return lattice(&prefix[..at], len);
        }
    }
    Err("Unknown FPGA bitstream header".into())
}

fn xilinx(prefix: &[u8], len: u64) -> Result<Report, String> {
    let mut report = Report::new("Xilinx FPGA bitstream");
    report.map_size(len, "bytes");
    let mut at = XILINX.len();
    let labels = ["Design", "Part", "Build date", "Build time"];
    for (key, label) in b"abcd".iter().zip(labels) {
        let field = prefix.get(at..at + 3).ok_or("Truncated Xilinx header")?;
        let size = u16::from_be_bytes([field[1], field[2]]) as usize;
        let end = at + 3 + size;
        let text = prefix
            .get(at + 3..end)
            .and_then(|b| b.strip_suffix(&[0]))
            .ok_or("Invalid Xilinx metadata length")?;
        if *key != field[0] || text.contains(&0) {
            return Err(format!("Invalid Xilinx {label} field"));
        }
        report.row(
            label,
            String::from_utf8_lossy(text),
            format!("Header field {}", *key as char),
        );
        report.map_range(at as u64, end as u64, report.rows.len() - 1, "Metadata");
        at = end;
    }
    let Some([b'e', a, b, c, d, ..]) = prefix.get(at..) else {
        return Err("Missing Xilinx data field".into());
    };
    let size = u32::from_be_bytes([*a, *b, *c, *d]) as u64;
    let start = at as u64 + 5;
    if size == 0 || start + size > len {
        return Err("Truncated Xilinx payload".into());
    }
    report.row(
        "Configuration",
        format!("{size} B"),
        format!("Data starts at {start:#x}"),
    );
    report.map_range(start, start + size, report.rows.len() - 1, "Payload");
    if start + size < len {
        report.row(
            "Trailing data",
            format!("{} B", len - start - size),
            "Outside the declared payload",
        );
    }
    report.summary = format!("{} · {size} B of configuration data", report.rows[1].value);
    Ok(report)
}

fn lattice(header: &[u8], len: u64) -> Result<Report, String> {
    let start = header.len() as u64;
    if start + 4 >= len {
        return Err("Truncated Lattice bitstream".into());
    }
    let mut report = Report::new("Lattice FPGA bitstream");
    report.map_size(len, "bytes");
    let comments = header.strip_prefix(b"LSCC").unwrap_or(header);
    let comments = &comments[2..];
    let end = comments
        .iter()
        .position(|b| *b == 0xff)
        .unwrap_or(comments.len());
    let mut part = String::new();
    let mut offset = start - comments.len() as u64;
    for field in comments[..end].split(|b| *b == 0) {
        let at = offset;
        offset += field.len() as u64 + 1;
        if field.is_empty() {
            continue;
        }
        if report.rows.len() == 128 {
            report.limited = true;
            break;
        }
        let field = String::from_utf8_lossy(field);
        let (key, value) = field.split_once(':').unwrap_or(("Comment", &field));
        let row = report.rows.len();
        report.row(key.trim(), value.trim(), "Lattice header");
        report.map_range(at, offset.min(start), row, "Metadata");
        if key.trim().eq_ignore_ascii_case("part") {
            part = format!("{} · ", report.rows[row].value);
        }
    }
    let size = len - start;
    report.row(
        "Configuration",
        format!("{size} B"),
        format!("Preamble FF FF BD B3 at {start:#x}"),
    );
    report.map_range(start, len, report.rows.len() - 1, "Payload");
    report.summary = format!("{part}{size} B including the preamble");
    Ok(report)
}

// Quartus SOF records have a little-endian tag and byte length. Only read
// short identification fields. Skip all other bodies, including the FPGA data.
fn altera(file: &File, header: &[u8], len: u64, cancel: &AtomicBool) -> Result<Report, String> {
    let count = header.get(8..12).ok_or("Truncated SOF header")?;
    let count = u32::from_le_bytes(count.try_into().unwrap());
    if !(1..=4096).contains(&count) {
        return Err("Invalid or excessive SOF record count".into());
    }
    let mut report = Report::new("Altera FPGA SRAM object");
    report.map_size(len, "bytes");
    let mut pos = 12u64;
    for _ in 0..count {
        check(cancel)?;
        let mut tag = [0; 6];
        file.read_exact_at(&mut tag, pos)
            .map_err(|_| "Truncated SOF record")?;
        let key = u16::from_le_bytes([tag[0], tag[1]]);
        let size = u32::from_le_bytes(tag[2..].try_into().unwrap()) as u64;
        let end = pos + 6 + size;
        if end > len {
            return Err("SOF record extends beyond the file".into());
        }
        let (name, value) = sof_record(file, key, pos + 6, size)?;
        let detail = format!("Tag {key:#06x} · {size} B at {:#x}", pos + 6);
        let kind = if key == 17 { "Payload" } else { "Record" };
        if report.row(name, value, detail) {
            report.map_range(pos, end, report.rows.len() - 1, kind);
        }
        pos = end;
    }
    if pos != len {
        report.row(
            "Trailing data",
            format!("{} B", len - pos),
            "After the record table",
        );
    }
    report.summary = format!("{count} records · {len} B");
    Ok(report)
}

fn sof_record(
    file: &File,
    key: u16,
    start: u64,
    size: u64,
) -> Result<(&'static str, String), String> {
    let name = match key {
        1 => "Compiler",
        2 => "Part",
        3 => "Description",
        17 => return Ok(("Configuration", format!("{size} B"))),
        _ => return Ok(("Record", format!("{key:#06x} · {size} B"))),
    };
    if size > 4096 {
        return Err("Oversized SOF text field".into());
    }
    let mut bytes = vec![0; size as usize];
    file.read_exact_at(&mut bytes, start)
        .map_err(|e| e.to_string())?;
    Ok((
        name,
        String::from_utf8_lossy(&bytes)
            .trim_end_matches('\0')
            .into(),
    ))
}
