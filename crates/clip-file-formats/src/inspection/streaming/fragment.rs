//! Fragmented ISO BMFF. Read box headers and bounded run tables, skipping
//! media payloads by offset. Decode times remain in track ticks without init.
use super::{AtomicBool, File, Ordering, Report, counted, timeline};
use std::os::unix::fs::FileExt;

type Result<T> = std::result::Result<T, String>;

fn u32_at(raw: &[u8], at: usize) -> Result<u32> {
    let b = raw
        .get(at..)
        .and_then(|s| s.first_chunk())
        .ok_or("Truncated fragment field")?;
    Ok(u32::from_be_bytes(*b))
}
fn wide(raw: &[u8], at: usize) -> Result<u64> {
    Ok((u64::from(u32_at(raw, at)?) << 32) | u64::from(u32_at(raw, at + 4)?))
}

struct Reader<'a> {
    file: &'a File,
    token: &'a AtomicBool,
    report: Report,
    budget: usize,
    fragments: u32,
    tracks: u32,
    extends: bool,
    samples: u64,
    payload: u64,
}

#[derive(Default)]
struct Track {
    id: u32,
    duration: Option<u32>,
    size: Option<u32>,
    time: Option<u64>,
}

pub(super) fn read(file: &File, token: &AtomicBool, camera: bool) -> Result<Report> {
    let end = file.metadata().map_err(|e| e.to_string())?.len();
    let mut r = Reader {
        file,
        token,
        report: Report::new("DASH segment"),
        budget: 8 << 20,
        fragments: 0,
        tracks: 0,
        extends: false,
        samples: 0,
        payload: 0,
    };
    let trailer = camera
        .then(|| little_clip_core::media_stream::CameraTrailer::read(file, end))
        .flatten();
    let media_end = trailer.map_or(end, |t| end - t.bytes);
    r.boxes(0, media_end, b"root", 0)?;
    if camera && r.tracks > 0 {
        if let Some(t) = trailer {
            r.report.row(
                "Camera trailer",
                format!("Version {} · {} bytes", t.version, t.bytes),
                "Insta360 metadata after the movie",
            );
            r.report.span(0, media_end as f64, end as f64);
        }
        r.report.title = format!("Insta360 video · {}", counted(r.tracks.into(), "track"));
        r.report.summary = "Recorded track headers · separate camera views are not stitched".into();
        timeline(&mut r.report, "bytes");
        return Ok(r.report);
    }
    if r.fragments == 0 && r.tracks > 0 && r.extends {
        r.report.title = format!("ISO initialization · {}", counted(r.tracks.into(), "track"));
        r.report.summary = "Fragmented movie · inspect each track’s codec and timescale".into();
        timeline(&mut r.report, "bytes");
        return Ok(r.report);
    }
    if r.fragments == 0 {
        return Err("Missing movie fragment (moof)".into());
    }
    r.report.title = format!(
        "ISO media · {} · {}",
        counted(r.fragments.into(), "fragment"),
        counted(r.samples, "sample")
    );
    r.report.summary = format!(
        "{} bytes of media data · track timing in native ticks · no initialization segment loaded",
        r.payload
    );
    timeline(&mut r.report, "bytes");
    Ok(r.report)
}

impl Reader<'_> {
    fn fetch(&mut self, at: u64, len: usize) -> Result<Vec<u8>> {
        self.budget = self
            .budget
            .checked_sub(len)
            .ok_or("Fragment table limit exceeded")?;
        let mut data = vec![0; len];
        self.file
            .read_exact_at(&mut data, at)
            .map_err(|e| e.to_string())?;
        Ok(data)
    }
    fn boxes(&mut self, mut at: u64, end: u64, parent: &[u8], depth: usize) -> Result<()> {
        let mut track = Track::default();
        while at < end {
            if self.token.load(Ordering::Relaxed) {
                return Err("Inspection cancelled".into());
            }
            if self.report.rows.len() >= 4096 {
                self.report.limited = true;
                break;
            }
            let header = self.fetch(at, 8)?;
            let kind = &header[4..];
            let (prefix, length) = match u32_at(&header, 0)? {
                0 => (8, end - at),
                1 => (16, wide(&self.fetch(at + 8, 8)?, 0)?),
                n => (8, u64::from(n)),
            };
            if length < prefix || length > end - at {
                return Err("Invalid media box size".into());
            }
            let offset = at + prefix;
            let next = at + length;
            let body = length - prefix;
            let detail = self.describe(kind, offset, body, &mut track)?;
            if !self.report.row(
                String::from_utf8_lossy(kind),
                detail,
                format!("Offset {at} · {length} bytes"),
            ) {
                break;
            }

            self.report.span(depth, at as f64, next as f64);
            if self.container(parent, kind) {
                self.boxes(offset, next, kind, depth + 1)?;
            }
            at = next;
        }
        Ok(())
    }
    // Fixed parent/child pairs bound recursion and prevent interpreting unknown payloads as boxes.
    fn container(&mut self, parent: &[u8], kind: &[u8]) -> bool {
        match (parent, kind) {
            (b"root", b"moof") => self.fragments += 1,
            (b"moov", b"trak") => self.tracks += 1,
            (b"moov", b"mvex") => self.extends = true,
            (b"root", b"moov")
            | (b"moof", b"traf")
            | (b"trak", b"mdia")
            | (b"mdia", b"minf")
            | (b"minf", b"stbl") => {}
            _ => return false,
        }
        true
    }

    fn describe(&mut self, kind: &[u8], at: u64, len: u64, track: &mut Track) -> Result<String> {
        let length = format!("{len} payload bytes");
        if kind == b"mdat" {
            self.payload += len;
            return Ok(length);
        }
        let n = match kind {
            b"trun" => len,
            b"tkhd" | b"hdlr" | b"mdhd" | b"stsd" | b"trex" => {
                return init_field(kind, &self.fetch(at, len.min(44) as usize)?);
            }
            b"styp" | b"ftyp" | b"tfhd" | b"tfdt" | b"mfhd" | b"sidx" => len.min(48),
            _ => return Ok(length),
        };
        let data = self.fetch(at, usize::try_from(n).map_err(|_| "Oversized media box")?)?;
        self.fragment_field(kind, &data, track)
    }

    fn fragment_field(&mut self, kind: &[u8], data: &[u8], track: &mut Track) -> Result<String> {
        let flags = u32_at(data, 0)?;
        match kind {
            b"styp" | b"ftyp" => Ok(format!("Brand {}", String::from_utf8_lossy(&data[..4]))),
            b"mfhd" => Ok(format!("Sequence {}", u32_at(data, 4)?)),
            b"sidx" => Ok(format!(
                "Reference {} · timescale {}",
                u32_at(data, 4)?,
                u32_at(data, 8)?
            )),
            b"tfhd" => track.header(flags, data),
            b"tfdt" => {
                let time = if data[0] == 1 {
                    wide(data, 4)?
                } else {
                    u64::from(u32_at(data, 4)?)
                };
                track.time = Some(time);
                Ok(format!("Decode time {time} ticks"))
            }
            _ => {
                let count = u32_at(data, 4)?;
                self.samples += u64::from(count);
                track.run(flags, data, count)
            }
        }
    }
}

fn init_field(kind: &[u8], data: &[u8]) -> Result<String> {
    let time_offset = if data.first() == Some(&1) { 20 } else { 12 };
    let code =
        |at| u32_at(data, at).map(|n| String::from_utf8_lossy(&n.to_be_bytes()).into_owned());
    match kind {
        b"tkhd" => Ok(format!("Track {}", u32_at(data, time_offset)?)),
        b"hdlr" => Ok(format!("Handler {}", code(8)?)),
        b"mdhd" => {
            let scale = u32_at(data, time_offset)?;
            let duration = if time_offset == 20 {
                wide(data, 24)?
            } else {
                u64::from(u32_at(data, 16)?)
            };
            Ok(format!(
                "Timescale {scale} ticks/s · duration {duration} ticks"
            ))
        }
        b"trex" => Ok(format!(
            "Fragment defaults for track {} · {} ticks · {} bytes",
            u32_at(data, 4)?,
            u32_at(data, 12)?,
            u32_at(data, 16)?
        )),
        _ if u32_at(data, 4)? == 0 => Ok("No sample descriptions".into()),
        _ => sample_entry(code(12)?, data),
    }
}

fn sample_entry(codec: String, data: &[u8]) -> Result<String> {
    if matches!(
        codec.as_str(),
        "avc1" | "avc3" | "hvc1" | "hev1" | "av01" | "vp09"
    ) && data.len() >= 44
    {
        let dimensions = u32_at(data, 40)?;
        return Ok(format!(
            "Video · {codec} · {}×{}",
            dimensions >> 16,
            dimensions & 0xffff
        ));
    }
    Ok(format!("First sample entry · {codec}"))
}

impl Track {
    fn header(&mut self, flags: u32, data: &[u8]) -> Result<String> {
        self.id = u32_at(data, 4)?;
        let at = 8 + 8 * usize::from(flags & 1 != 0) + 4 * usize::from(flags & 2 != 0);
        self.duration = (flags & 8 != 0).then(|| u32_at(data, at)).transpose()?;
        self.size = (flags & 16 != 0)
            .then(|| u32_at(data, at + 4 * usize::from(self.duration.is_some())))
            .transpose()?;
        Ok(format!(
            "Track {} · default duration {} · default size {}",
            self.id,
            quantity(self.duration.map(u64::from), "ticks"),
            quantity(self.size.map(u64::from), "bytes")
        ))
    }

    fn run(&mut self, flags: u32, data: &[u8], count: u32) -> Result<String> {
        let start = 8 + 4 * (flags & 5).count_ones() as usize;
        let stride = 4 * (flags & 0xf00).count_ones() as usize;
        let rows = data.get(start..).ok_or("Short sample run")?;
        if stride > 0 && count as usize > rows.len() / stride {
            return Err("Truncated sample table".into());
        }
        let column = |flag: u32, default: Option<u32>| -> Result<Option<u64>> {
            if flags & flag == 0 {
                return Ok(default.map(|v| u64::from(v) * u64::from(count)));
            }
            let offset = 4 * (flags & 0xf00 & (flag - 1)).count_ones() as usize;
            let mut total = 0u64;
            for row in rows.chunks_exact(stride).take(count as usize) {
                total += u64::from(u32_at(row, offset)?);
            }
            Ok(Some(total))
        };
        let duration = column(0x100, self.duration)?;
        let size = column(0x200, self.size)?;
        let start = quantity(self.time, "ticks");
        self.time = self.time.zip(duration).and_then(|(t, d)| t.checked_add(d));
        Ok(format!(
            "Track {} · {} · start {start} · duration {} · {}",
            self.id,
            counted(count.into(), "sample"),
            quantity(duration, "ticks"),
            quantity(size, "bytes")
        ))
    }
}

fn quantity(n: Option<u64>, unit: &str) -> String {
    n.map_or_else(|| "unspecified".into(), |v| format!("{v} {unit}"))
}
