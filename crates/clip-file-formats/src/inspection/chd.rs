//! CHD v3–5. Read the header and linked metadata, never expand compressed
//! hunks or resolve a parent. Checksums are declarations, not validation.
use super::{AtomicBool, File, Inspection, Ordering, Report};
use little_clip_core::file_inventory::format_size;
use std::{collections::HashSet, os::unix::fs::FileExt};

type Result<T> = std::result::Result<T, String>;

struct Header {
    version: u64,
    size: u64,
    bytes: u64,
    hunk: u64,
    unit: u64,
    map: u64,
    metadata: u64,
    codecs: Vec<String>,
    parent: bool,
}

fn fetch(file: &File, pos: u64, data: &mut [u8]) -> Result<()> {
    file.read_exact_at(data, pos)
        .map_err(|_| "Truncated CHD".to_owned())
}

fn header(file: &File, report: &mut Report) -> Result<Header> {
    let mut raw = [0; 124];
    fetch(file, 0, &mut raw[..16])?;
    if &raw[..8] != b"MComprHD" {
        return Err("Missing CHD signature".into());
    }
    let version = u32::from_be_bytes(raw[12..16].try_into().unwrap());
    let (size, digest) = match version {
        3 => (120, 80),
        4 => (108, 48),
        5 => (124, 84),
        _ => return Err(format!("Unsupported CHD v{version}")),
    };
    if u32::from_be_bytes(raw[8..12].try_into().unwrap()) != size {
        return Err("Invalid CHD header length".into());
    }
    fetch(file, 16, &mut raw[16..size as usize])?;
    let word = |i: usize| u64::from(u32::from_be_bytes(raw[i..i + 4].try_into().unwrap()));
    let long = |i: usize| u64::from_be_bytes(raw[i..i + 8].try_into().unwrap());
    let mut checksum = |name, pos: usize| {
        let hash = &raw[pos..pos + 20];
        if hash.iter().any(|b| *b != 0) {
            let value: String = hash.iter().map(|b| format!("{b:02x}")).collect();
            report.row(name, value, "Stored in the CHD header · unverified");
        }
    };
    checksum("SHA-1", digest);
    checksum("Parent SHA-1", digest + 20);
    if version >= 4 {
        checksum("Data SHA-1", if version == 5 { 64 } else { 88 });
    }
    let mut info = Header {
        version: version.into(),
        size: size.into(),
        bytes: long(28),
        hunk: word(if version == 3 { 76 } else { 44 }),
        unit: 0,
        map: size.into(),
        metadata: long(36),
        codecs: Vec::new(),
        parent: raw[digest + 20..digest + 40].iter().any(|b| *b != 0),
    };
    if version == 5 {
        info.bytes = long(32);
        info.hunk = word(56);
        info.unit = word(60);
        info.map = long(40);
        info.metadata = long(48);
        info.codecs = raw[16..32]
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|s| **s != [0; 4])
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect();
        if info.unit == 0 {
            return Err("Missing CHD unit size".into());
        }
    } else {
        match word(20) {
            0 => (),
            1 | 2 => info.codecs.push("zlib".into()),
            3 => info.codecs.push("avhu".into()),
            _ => return Err("Unknown legacy CHD compressor".into()),
        }
        if info.hunk != 0 && word(24) != info.bytes.div_ceil(info.hunk) {
            return Err("Inconsistent CHD hunk count".into());
        }
    }
    Ok(info)
}

impl Header {
    fn describe(&self, file: &File, len: u64, report: &mut Report) -> Result<u64> {
        if self.bytes == 0 || self.hunk == 0 || self.hunk < self.unit || self.map < self.size {
            return Err("Invalid CHD geometry".into());
        }
        let count = self.bytes.div_ceil(self.hunk);
        if count > u32::MAX.into() {
            return Err("Invalid CHD hunk count".into());
        }
        let map_bytes = if self.version < 5 {
            count * 16
        } else if self.codecs.is_empty() {
            count * 4
        } else {
            let mut n = [0; 4];
            fetch(file, self.map, &mut n)?;
            16 + u64::from(u32::from_be_bytes(n))
        };
        if self.map.saturating_add(map_bytes) > len {
            return Err("Truncated CHD hunk table".into());
        }
        report.row(
            "Compression",
            if self.codecs.is_empty() {
                "None".into()
            } else {
                self.codecs.join(" · ")
            },
            format!(
                "CHD version {} · stored file is {:.2}% of logical size",
                self.version,
                len as f64 * 100. / self.bytes as f64
            ),
        );
        report.row(
            "Hunks",
            format!("{count} × {}", format_size(self.hunk)),
            format!(
                "{} bytes per hunk · {} logical bytes",
                self.hunk, self.bytes
            ),
        );
        if self.unit > 0 {
            report.row(
                "Units",
                self.bytes.div_ceil(self.unit).to_string(),
                format!("{} bytes per unit", self.unit),
            );
        }
        Ok(map_bytes)
    }
}

#[derive(Default)]
struct Media {
    kind: &'static str,
    tracks: Vec<(usize, u64, String)>,
    sections: Vec<(u64, u64, usize, &'static str)>,
}

impl Media {
    fn metadata(
        &mut self,
        file: &File,
        mut at: u64,
        len: u64,
        report: &mut Report,
        cancel: &AtomicBool,
    ) -> Result<()> {
        let mut seen = HashSet::new();
        while at != 0 {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            if seen.len() >= 512 {
                report.limited = true;
                break;
            }
            if !seen.insert(at) || at < 108 {
                return Err("Invalid CHD metadata chain".into());
            }
            let mut header = [0; 16];
            fetch(file, at, &mut header)?;
            let tag = String::from_utf8_lossy(&header[..4]);
            let size = u32::from_be_bytes(header[4..8].try_into().unwrap()) & 0xffffff;
            let end = at.saturating_add(16 + u64::from(size));
            if end > len {
                return Err("CHD metadata outside file".into());
            }
            let row = report.rows.len();
            let mut data = vec![0; size.min(2048) as usize];
            fetch(file, at + 16, &mut data)?;
            let text = String::from_utf8_lossy(&data);
            self.record(report, &tag, text.trim_end_matches('\0'), size)?;
            self.sections.push((at, end, row, "Metadata"));
            at = u64::from_be_bytes(header[8..].try_into().unwrap());
        }
        Ok(())
    }

    fn record(&mut self, report: &mut Report, tag: &str, text: &str, size: u32) -> Result<()> {
        match tag {
            "CHTR" | "CHT2" | "CHT3" | "CHGD" | "CHGT" => {
                self.kind = if tag.starts_with("CHG") {
                    "GD-ROM"
                } else {
                    "CD"
                };
                let field = |key: &str| {
                    text.split_ascii_whitespace()
                        .find_map(|v| v.strip_prefix(key))
                };
                let frames = field("FRAMES:")
                    .and_then(|s| s.parse::<u32>().ok())
                    .filter(|n| *n > 0)
                    .ok_or("Bad CHD track duration")?;
                let kind = field("TYPE:").unwrap_or("Track");
                let track = field("TRACK:").unwrap_or("?");
                self.tracks
                    .push((report.rows.len(), frames.into(), kind.into()));
                report.row(
                    format!("Track {track}"),
                    format!("{kind} · {frames} frames"),
                    text,
                );
            }
            "GDDD" => {
                self.kind = "Hard disk";
                report.row("Geometry", text, "CHS and bytes per sector");
            }
            _ => {
                match tag {
                    "CHCD" => self.kind = "CD",
                    "DVD " => self.kind = "DVD",
                    "AVAV" => self.kind = "LaserDisc / A/V",
                    _ => (),
                }
                report.row(tag, format_size(size.into()), "CHD metadata block");
            }
        }
        Ok(())
    }

    fn layout(self, report: &mut Report, len: u64) {
        if self.tracks.is_empty() {
            report.map_size(len, "bytes");
            for (start, end, row, kind) in self.sections {
                report.map_range(start, end, row, kind);
            }
        } else {
            report.map_size(self.tracks.iter().map(|t| t.1).sum(), "frames");
            let mut at = 0;
            for (row, frames, kind) in self.tracks {
                report.map_range(at, at + frames, row, &kind);
                at += frames;
            }
        }
    }
}

pub(super) fn geometry(file: &File) -> Result<super::storage::Geometry> {
    let h = header(file, &mut Report::default())?;
    Ok(super::storage::Geometry {
        format: format!("CHD v{}", h.version),
        capacity: h.bytes,
        unit: Some(h.hunk),
        ..Default::default()
    })
}

pub(super) fn read(file: &File, cancel: &AtomicBool) -> Result<Inspection> {
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    let mut report = Report::new("CHD");
    let info = header(file, &mut report)?;
    let map_bytes = info.describe(file, len, &mut report)?;
    let mut media = Media {
        kind: "Disk image",
        ..Default::default()
    };
    media
        .sections
        .push((0, info.size, report.rows.len(), "Header"));
    report.row(
        "CHD header",
        format!("v{}", info.version),
        format!("{} bytes", info.size),
    );
    media.sections.push((
        info.map,
        info.map + map_bytes,
        report.rows.len(),
        "Hunk table",
    ));
    report.row(
        "Hunk table",
        format_size(map_bytes),
        format!("{map_bytes} bytes at {}", info.map),
    );
    media.metadata(file, info.metadata, len, &mut report, cancel)?;
    report.title = format!("CHD v{} · {}", info.version, media.kind);
    let tracks = if media.tracks.is_empty() {
        String::new()
    } else {
        format!(" · {} tracks", media.tracks.len())
    };
    report.summary = format!(
        "{} logical · {} stored{tracks}",
        format_size(info.bytes),
        format_size(len)
    );
    if media.tracks.is_empty() && info.version == 5 && info.codecs.is_empty() {
        super::virtual_disk::chd_map(
            file,
            cancel,
            &mut report,
            info.bytes,
            info.hunk,
            info.map,
            info.parent,
        )?;
    } else {
        media.layout(&mut report, len);
    }
    Ok(Inspection {
        report,
        image: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inspect(data: &[u8]) -> Result<Report> {
        let file = tempfile::tempfile().unwrap();
        file.write_all_at(data, 0).unwrap();
        read(&file, &AtomicBool::new(false)).map(|preview| preview.report)
    }

    #[test]
    fn optical_tracks_share_frame_offsets_and_cyclic_metadata_fails_closed() {
        let mut data = vec![0; 132];
        data[..8].copy_from_slice(b"MComprHD");
        for (at, value) in [
            (8, 124u32),
            (12, 5),
            (36, 2448 * 16),
            (44, 124),
            (52, 132),
            (56, 2448 * 8),
            (60, 2448),
        ] {
            data[at..at + 4].copy_from_slice(&value.to_be_bytes());
        }
        data[64..84].fill(0x31);
        for (track, frames) in [(1, 12), (2, 4)] {
            let label = format!("TRACK:{track} TYPE:MODE1 SUBTYPE:NONE FRAMES:{frames}\0");
            let next = if track == 1 {
                data.len() + 16 + label.len()
            } else {
                0
            };
            data.extend_from_slice(b"CHTR");
            data.extend_from_slice(&(label.len() as u32).to_be_bytes());
            data.extend_from_slice(&(next as u64).to_be_bytes());
            data.extend_from_slice(label.as_bytes());
        }
        let report = inspect(&data).unwrap();
        assert_eq!(report.title, "CHD v5 · CD");
        assert_eq!(report.rows[0].value, "31".repeat(20));
        let map = report.storage.map.unwrap();
        assert_eq!(map.unit, "frames");
        assert_eq!((map.ranges[1].start, map.ranges[1].end), (12, 16));
        assert!(inspect(&data[..data.len() - 1]).is_err());
        data[140..148].copy_from_slice(&132u64.to_be_bytes());
        assert!(inspect(&data).is_err());
    }

    #[test]
    fn sparse_hunks_distinguish_backing_and_implicit_zeroes() {
        let mut raw = vec![0; 1024];
        raw[..8].copy_from_slice(b"MComprHD");
        for (pos, n) in [
            (8, 124u32),
            (12, 5),
            (36, 1024),
            (44, 124),
            (56, 512),
            (60, 512),
            (124, 1),
        ] {
            raw[pos..pos + 4].copy_from_slice(&n.to_be_bytes());
        }
        for (flag, kind) in [(0, "Zero"), (1, "Backing")] {
            raw[104] = flag;
            let layout = inspect(&raw).unwrap().storage.map.unwrap();
            assert_eq!(layout.ranges[0].kind, "Allocated");
            assert_eq!(layout.ranges[1].kind, kind);
        }
        raw[127] = 4;
        assert!(inspect(&raw).is_err());
    }

    #[test]
    fn legacy_disks_validate_map_length_and_hunk_geometry() {
        for (version, header, offset) in [(3u32, 120usize, 76), (4, 108, 44)] {
            let mut data = vec![0; header + 32];
            data[..8].copy_from_slice(b"MComprHD");
            for (at, value) in [
                (8, header as u32),
                (12, version),
                (20, 1),
                (24, 2),
                (32, 8192),
                (offset, 4096),
            ] {
                data[at..at + 4].copy_from_slice(&value.to_be_bytes());
            }
            let report = inspect(&data).unwrap();
            assert_eq!(report.rows[0].value, "zlib");
            assert!(inspect(&data[..header + 31]).is_err());
            data[offset..offset + 4].fill(0);
            assert!(inspect(&data).is_err());
        }
    }
}
