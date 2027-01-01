//! SMPTE ST 268. Inspect the fixed DPX header without loading pixel data.
use super::{AtomicBool, File, ImageThumbnail, Inspection, Report, sandbox, single, thumbnail};
use std::{os::unix::fs::FileExt, sync::atomic::Ordering, time::Duration};

fn timecode(value: u32) -> Option<String> {
    let bcd = |n: u8| (n & 15 <= 9 && n >> 4 <= 9).then_some((n >> 4) * 10 + (n & 15));
    let [h, m, s, f] = value.to_be_bytes();
    let h = bcd(h & 63)?;
    let m = bcd(m & 127)?;
    let s = bcd(s & 127)?;
    let sep = if f & 64 == 0 { ':' } else { ';' };
    let f = bcd(f & 63)?;
    (h < 24 && m < 60 && s < 60).then(|| format!("{h:02}:{m:02}:{s:02}{sep}{f:02}"))
}

fn descriptor(code: u8) -> String {
    let model = match code {
        1 => "Red",
        2 => "Green",
        3 => "Blue",
        4 => "Alpha",
        6 => "Luma",
        7 => "Chroma",
        8 => "Depth",
        50 => "RGB",
        51 => "RGBA",
        52 => "ABGR",
        100 => "CbYCrY",
        101 => "CbYACrYA",
        102 => "CbYCr",
        103 => "CbYCrA",
        _ => return format!("Descriptor {code}"),
    };
    model.into()
}

fn color_name(index: u8, transfer: bool) -> String {
    const LABELS: [&str; 13] = [
        "User defined",
        "Printing density",
        "Linear",
        "Logarithmic",
        "Unspecified video",
        "SMPTE 274M",
        "ITU-R BT.709",
        "ITU-R BT.601 (625)",
        "ITU-R BT.601 (525)",
        "NTSC",
        "PAL",
        "Z linear",
        "Z homogeneous",
    ];
    if !transfer && matches!(index, 2 | 3 | 11 | 12) {
        return index.to_string();
    }
    LABELS
        .get(index as usize)
        .map_or_else(|| index.to_string(), |s| (*s).to_owned())
}

struct Header {
    data: [u8; 2048],
    big_endian: bool,
}

impl Header {
    fn read(file: &File, size: u64) -> Result<Self, String> {
        let mut data = [0; 2048];
        let len = size.min(2048) as usize;
        file.read_exact_at(&mut data[..len], 0)
            .map_err(|e| e.to_string())?;
        let big_endian = match &data[..4] {
            b"SDPX" => true,
            b"XPDS" => false,
            _ => return Err("Missing DPX file header".into()),
        };
        Ok(Self { data, big_endian })
    }

    // All header fields have fixed offsets. Only the 1–8 element records repeat.
    fn short(&self, at: usize) -> u16 {
        let bytes = self.data[at..].first_chunk().unwrap();
        if self.big_endian {
            u16::from_be_bytes(*bytes)
        } else {
            u16::from_le_bytes(*bytes)
        }
    }

    fn word(&self, at: usize) -> u32 {
        let bytes = self.data[at..].first_chunk().unwrap();
        if self.big_endian {
            u32::from_be_bytes(*bytes)
        } else {
            u32::from_le_bytes(*bytes)
        }
    }

    fn text(&self, at: usize, length: usize) -> String {
        let raw = &self.data[at..at + length];
        let mut field = raw.split(|b| *b == 0).next().unwrap_or_default();
        while matches!(field.first(), Some(b' ' | 0xff)) {
            field = &field[1..];
        }
        while matches!(field.last(), Some(b' ' | 0xff)) {
            field = &field[..field.len() - 1];
        }
        field
            .iter()
            .map(|&b| if b.is_ascii() { char::from(b) } else { '�' })
            .collect()
    }

    fn text_rows(&self, report: &mut Report, fields: &[(&str, usize, usize)]) {
        for &(label, at, length) in fields {
            let value = self.text(at, length);
            if !value.is_empty() {
                report.row(label, value, "");
            }
        }
    }

    fn rate(&self, report: &mut Report, at: usize, name: &str) {
        let value = f32::from_bits(self.word(at));
        if value > 0. && value < 100_000. {
            let decimals = (5. - value.log10().floor()) as usize;
            let number = format!("{value:.decimals$}");
            report.row(
                name,
                format!("{} fps", number.trim_end_matches('0').trim_end_matches('.')),
                "",
            );
        }
    }

    fn industry(&self, report: &mut Report, offset: u32) {
        // The optional industry section must fit before user data and image bytes.
        let size = self.word(28);
        if self.word(24) != 1664 || !(256..=offset - 1664).contains(&size) {
            return;
        }
        let mut key = [(1664, 2), (1666, 2), (1668, 2), (1670, 6), (1676, 4)]
            .map(|(at, len)| self.text(at, len));
        if key.iter().any(|value| !value.is_empty()) {
            for part in &mut key {
                if part.is_empty() {
                    part.push('—');
                }
            }
            report.row(
                "Film edge code",
                key.join(" · "),
                "Manufacturer · film type · perforation offset · prefix · count",
            );
        }
        for (name, at) in [
            ("Frame position", 1712),
            ("Sequence length", 1716),
            ("Held count", 1720),
        ] {
            let value = self.word(at);
            if value != u32::MAX {
                report.row(name, value.to_string(), "");
            }
        }
        self.text_rows(
            report,
            &[
                ("Film format", 1680, 32),
                ("Frame ID", 1732, 32),
                ("Slate", 1764, 100),
            ],
        );
        self.rate(report, 1724, "Film rate");
        if size >= 384 {
            if let Some(stamp) = timecode(self.word(1920)) {
                report.row("Timecode", &stamp, "");
                report.summary.push_str(&format!(" · {stamp}"));
            }
            self.rate(report, 1940, "TV rate");
        }
    }

    fn dimensions(&self, size: u64) -> Result<(u32, u32), String> {
        let offset = self.word(4);
        let count = self.short(770);
        let (w, h) = (self.word(772), self.word(776));
        if !(1..=8).contains(&count) || !(1664..size).contains(&u64::from(offset)) || w.min(h) == 0
        {
            return Err("Invalid DPX image layout".into());
        }
        Ok((w, h))
    }

    fn inspect(&self, size: u64) -> Result<(Report, u64), String> {
        let (w, h) = self.dimensions(size)?;
        let count = self.short(770);
        let mut report = Report::new("Digital Picture Exchange");
        let order = if self.big_endian { "big" } else { "little" };
        report.row(
            "Frame",
            format!("{w} × {h}"),
            format!("{} · {order} endian", self.text(8, 8)),
        );
        for i in 0..usize::from(count) {
            let at = 780 + i * 72;
            let model = descriptor(self.data[at + 20]);
            let bits = self.data[at + 23];
            let transfer = color_name(self.data[at + 21], true);
            let color = color_name(self.data[at + 22], false);
            let packing = self.short(at + 24);
            let encoding = self.short(at + 26);
            let text = self.text(at + 40, 32);
            report.row(format!("Element {}",i+1), format!("{model} · {bits} bit"),
                format!("Transfer · {transfer}\nColorimetry · {color}\nPacking · {packing}\nEncoding · {encoding}\n{text}"));
            if i == 0 {
                report.summary = format!("{w} × {h} · {model} · {bits} bit");
            }
        }
        self.text_rows(
            &mut report,
            &[
                ("Creator", 160, 100),
                ("Project", 260, 200),
                ("Copyright", 460, 200),
                ("Created", 136, 24),
                ("Source", 1432, 100),
                ("Device", 1556, 32),
            ],
        );
        self.industry(&mut report, self.word(4));
        Ok((report, u64::from(w) * u64::from(h)))
    }
}

fn preview(file: &File, token: &AtomicBool) -> Option<ImageThumbnail> {
    // Force a single frame, without image sequence expansion or sidecar reads.
    let request = sandbox::input(file)
        .ok()?
        .timeout(Duration::from_secs(6))
        .max_output_bytes(16 << 20)
        .args([
            "/usr/bin/ffmpeg",
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-max_pixels",
            "67108864",
            "-threads",
            "1",
            "-f",
            "dpx_pipe",
            "-i",
            "/input",
            "-frames:v",
            "1",
            "-an",
            "-vf",
            "scale=w='min(1440,iw)':h='min(1440,ih)':force_original_aspect_ratio=decrease",
            "-threads",
            "1",
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ]);
    thumbnail(&sandbox::output(request, token).ok()?)
}

pub fn frame_dimensions(file: &File) -> Result<(u32, u32), String> {
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    Header::read(file, size)?.dimensions(size)
}

pub(super) fn read(file: &File, token: &AtomicBool) -> Result<Inspection, String> {
    if token.load(Ordering::Relaxed) {
        return Err("DPX inspection cancelled".into());
    }
    let size = file.metadata().map_err(|err| err.to_string())?.len();
    let (mut report, pixels) = Header::read(file, size)?.inspect(size)?;
    let image = if pixels <= 67_108_864 && size <= 512 << 20 {
        preview(file, token)
    } else {
        None
    };
    if token.load(Ordering::Relaxed) {
        return Err("DPX inspection cancelled".into());
    }
    if image.is_some() {
        report.row(
            "Display",
            "8-bit preview",
            "Frame values are not graded or transformed using a film LUT.",
        );
    } else {
        report.limited = true;
        report.row(
            "Image unavailable",
            "Header only",
            "Unsupported encoding or frame exceeds preview limits.",
        );
    }
    Ok(single(report, "Film frame", image))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspection::fixture;

    #[test]
    fn big_endian_film_records_are_read_without_launching_a_codec() {
        let file = fixture("bars.dpx");
        let size = file.metadata().unwrap().len();
        let header = Header::read(&file, size).unwrap();
        let (report, pixels) = header.inspect(size).unwrap();
        assert_eq!(pixels, 192 * 108);
        assert_eq!(report.summary, "192 × 108 · RGB · 10 bit · 01:00:02:19");
        assert!(
            report
                .rows
                .iter()
                .any(|r| r.name == "Film rate" && r.value == "24 fps")
        );
    }

    #[test]
    fn little_endian_header_does_not_treat_pixels_as_industry_records() {
        let mut data = [0; 2048];
        data[..4].copy_from_slice(b"XPDS");
        data[4..8].copy_from_slice(&1664u32.to_le_bytes());
        data[24..28].copy_from_slice(&1664u32.to_le_bytes());
        data[28..32].copy_from_slice(&384u32.to_le_bytes());
        data[770..772].copy_from_slice(&2u16.to_le_bytes());
        data[772..776].copy_from_slice(&65_536u32.to_le_bytes());
        data[776..780].copy_from_slice(&65_536u32.to_le_bytes());
        data[800..804].copy_from_slice(&[51, 2, 6, 16]);
        data[872] = 8;
        data[1920..1924].copy_from_slice(&0x12345649u32.to_le_bytes());
        let file = tempfile::tempfile().unwrap();
        file.write_all_at(&data, 0).unwrap();
        let info = read(&file, &AtomicBool::new(false)).unwrap();
        assert_eq!(info.report.summary, "65536 × 65536 · RGBA · 16 bit");
        assert!(info.report.rows[2].value.starts_with("Depth"));
        assert!(info.report.limited && info.image.is_none());
        assert!(!info.report.rows.iter().any(|r| r.name == "Timecode"));
        assert!(read(&file, &AtomicBool::new(true)).is_err());
        file.set_len(1664).unwrap();
        assert!(read(&file, &AtomicBool::new(false)).is_err());
    }

    #[test]
    fn drop_frame_timecode_checks_bcd_digits_and_clock_ranges() {
        assert_eq!(timecode(0x12345649).as_deref(), Some("12:34:56;09"));
        for invalid in [u32::MAX, 0x24000000, 0x12600000, 0x1234562a] {
            assert!(timecode(invalid).is_none());
        }
    }
}
