//! Resolve timed picture tracks and their alpha references from the movie.
//! An HEIF poster item can share its numeric ID with the timed stream.
use std::{
    collections::HashMap,
    fs::File,
    os::unix::fs::FileExt,
    sync::atomic::{AtomicBool, Ordering},
};

type Result<T> = std::result::Result<T, String>;

#[derive(Default)]
pub(super) struct Tracks {
    pub pictures: Vec<u32>,
    pub dimensions: Option<(u32, u32)>,
    pub timing: Option<(u64, f64)>,
    pub alpha: HashMap<u32, u32>,
}

fn field<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N]> {
    bytes
        .get(at..)
        .and_then(|b| b.first_chunk())
        .copied()
        .ok_or_else(|| "Short HEIF field".into())
}

struct Atom {
    kind: [u8; 4],
    header: usize,
    size: usize,
}

fn atom(bytes: &[u8], remaining: usize) -> Result<Atom> {
    let kind = field(bytes, 4)?;
    let (header, size) = match u32::from_be_bytes(field(bytes, 0)?) {
        0 => (8, remaining),
        1 => (
            16,
            usize::try_from(u64::from_be_bytes(field(bytes, 8)?))
                .map_err(|_| "Oversize HEIF box")?,
        ),
        n => (8, n as usize),
    };
    if !(header..=remaining).contains(&size) {
        return Err("Invalid HEIF box length".into());
    }
    Ok(Atom { kind, header, size })
}

fn movie(file: &File, token: &AtomicBool) -> Result<Vec<u8>> {
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    if length > 512 << 20 {
        return Err("HEIF file exceeds 512 MiB".into());
    }
    // Only read the index. Skip mdat and other large boxes by offset.
    let mut at = 0;
    for _ in 0..4096 {
        if token.load(Ordering::Relaxed) {
            return Err("HEIF inspection cancelled".into());
        }
        let remaining = length as usize - at;
        if remaining == 0 {
            break;
        }
        let mut data = [0; 16];
        file.read_exact_at(&mut data[..remaining.min(16)], at as u64)
            .map_err(|e| e.to_string())?;
        let item = atom(&data, remaining)?;
        if &item.kind == b"moov" {
            let n = item.size - item.header;
            if n > 16 << 20 {
                return Err("Oversized HEIF sequence index".into());
            }
            let mut buf = vec![0; n];
            file.read_exact_at(&mut buf, (at + item.header) as u64)
                .map_err(|e| e.to_string())?;
            return Ok(buf);
        }
        at += item.size;
    }
    Err("Missing HEIF sequence index".into())
}

struct Child<'a> {
    kind: [u8; 4],
    body: &'a [u8],
}

fn children(mut data: &[u8]) -> Result<Vec<Child<'_>>> {
    let mut out = Vec::new();
    while !data.is_empty() {
        if out.len() == 4096 {
            return Err("Too many HEIF boxes".into());
        }
        let item = atom(data, data.len())?;
        out.push(Child {
            kind: item.kind,
            body: &data[item.header..item.size],
        });
        data = &data[item.size..];
    }
    Ok(out)
}

fn find<'a>(items: &[Child<'a>], tag: &[u8; 4]) -> Result<&'a [u8]> {
    items
        .iter()
        .find(|c| c.kind == *tag)
        .map(|c| c.body)
        .ok_or_else(|| "Missing HEIF track field".into())
}

// As in FFmpeg's mov_read_tkhd, the 16.16 display dimensions follow the
// track matrix. Version 1 has twelve more bytes of time fields.
fn display_size(header: &[u8]) -> Result<(u32, u32)> {
    let at = match header.first() {
        Some(0) => 40,
        Some(1) => 52,
        _ => return Err("Unknown HEIF track version".into()),
    };
    let number = |n: usize| field(header, at + n).map(u32::from_be_bytes);
    let (w, h) = (number(36)? >> 16, number(40)? >> 16);
    if w == 0 || h == 0 {
        return Err("Missing HEIF track dimensions".into());
    }
    let turn = number(0)? == 0 && number(16)? == 0 && number(4)? != 0 && number(12)? != 0;
    Ok(if turn { (h, w) } else { (w, h) })
}

// Decode-time runs count actual samples. A corrupt or fragmented time table
// leaves the timeline unknown without affecting a usable picture header.
fn timing(media: &[Child<'_>]) -> Result<(u64, f64)> {
    let mdhd = find(media, b"mdhd")?;
    let offset = match mdhd.first() {
        Some(0) => 12,
        Some(1) => 20,
        _ => return Err("Invalid movie time version".into()),
    };
    let scale = u32::from_be_bytes(field(mdhd, offset)?);
    let minf = children(find(media, b"minf")?)?;
    let table = children(find(&minf, b"stbl")?)?;
    sample_times(find(&table, b"stts")?, scale)
}

fn sample_times(runs: &[u8], scale: u32) -> Result<(u64, f64)> {
    let n = u32::from_be_bytes(field(runs, 4)?) as usize;
    if scale == 0 || n > 100_000 || runs.len() != 8 + n * 8 {
        return Err("Invalid time table".into());
    }
    let (mut frames, mut ticks) = (0u64, 0u64);
    for run in runs[8..].as_chunks::<8>().0 {
        let count = u64::from(u32::from_be_bytes(field(run, 0)?));
        let duration = u64::from(u32::from_be_bytes(field(run, 4)?));
        frames += count;
        ticks = ticks
            .checked_add(count * duration)
            .ok_or("Invalid sequence duration")?;
    }
    Ok((frames, ticks as f64 / f64::from(scale)))
}

impl Tracks {
    fn add(&mut self, track: &[u8]) -> Result<()> {
        let items = children(track)?;
        let tkhd = find(&items, b"tkhd")?;
        let at = if tkhd.first() == Some(&1) { 20 } else { 12 };
        let id = u32::from_be_bytes(field(tkhd, at)?);
        let media = children(find(&items, b"mdia")?)?;
        let handler = field::<4>(find(&media, b"hdlr")?, 8)?;
        if &handler == b"pict" {
            if self.pictures.is_empty() {
                self.dimensions = display_size(tkhd).ok();
                self.timing = timing(&media).ok();
            }
            self.pictures.push(id);
        } else if &handler == b"auxv"
            && let Ok(refs) = find(&items, b"tref")
        {
            self.auxiliary(track, refs, id)?;
        }
        Ok(())
    }

    fn auxiliary(&mut self, track: &[u8], refs: &[u8], id: u32) -> Result<()> {
        // Do not treat depth or other auxiliary data as a transparency mask.
        if ![b"auxid:1\0".as_slice(), b"auxiliary:alpha\0"]
            .iter()
            .any(|tag| track.windows(tag.len()).any(|w| w == *tag))
        {
            return Ok(());
        }
        for item in children(refs)? {
            if &item.kind == b"auxl" && item.body.len() == 4 {
                self.alpha
                    .insert(u32::from_be_bytes(field(item.body, 0)?), id);
            }
        }
        Ok(())
    }

    pub(super) fn read(file: &File, token: &AtomicBool) -> Result<Self> {
        let mut tracks = Self::default();
        for item in children(&movie(file, token)?)? {
            if token.load(Ordering::Relaxed) {
                return Err("HEIF inspection cancelled".into());
            }
            if &item.kind == b"trak" {
                tracks.add(item.body)?;
            }
        }
        if !(1..=64).contains(&tracks.pictures.len()) {
            return Err("Expected 1–64 timed HEIF picture tracks".into());
        }
        Ok(tracks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotated_picture_size_uses_the_track_header_version() {
        for (version, at) in [(0, 40usize), (1, 52usize)] {
            let mut h = vec![0; at + 44];
            h[0] = version;
            h[at + 4..at + 8].copy_from_slice(&65536_i32.to_be_bytes());
            h[at + 12..at + 16].copy_from_slice(&(-65536_i32).to_be_bytes());
            h[at + 36..at + 38].copy_from_slice(&240_u16.to_be_bytes());
            h[at + 40..at + 42].copy_from_slice(&100_u16.to_be_bytes());
            assert_eq!(display_size(&h).unwrap(), (100, 240));
            assert!(display_size(&h[..at + 43]).is_err());
        }
    }

    #[test]
    fn variable_sample_durations_do_not_count_runs_as_frames() {
        let mdhd = [0, 0, 0, 1000u32].map(u32::to_be_bytes).concat();
        let mut minf = b"\0\0\0\x28stbl\0\0\0\x20stts".to_vec();
        minf.extend([0, 2, 10, 50, 2, 250u32].map(u32::to_be_bytes).concat());
        let media = |bytes: &[u8]| {
            timing(&[
                Child {
                    kind: *b"mdhd",
                    body: &mdhd,
                },
                Child {
                    kind: *b"minf",
                    body: bytes,
                },
            ])
        };
        assert_eq!(media(&minf).unwrap(), (12, 1.));
        minf[23] = 3;
        assert!(media(&minf).is_err());
    }

    #[test]
    fn media_boxes_cannot_escape_their_parent() {
        for bad in [
            b"\0\0\0\x10trak".as_slice(),
            b"\0\0\0\x07free",
            b"\0\0\0\x01moov",
            b"\0\0\0",
        ] {
            assert!(children(bad).is_err());
        }
        let data = b"\0\0\0\x01moov\0\0\0\0\0\0\0\x10\0\0\0\0freeabc";
        let items = children(data).unwrap();
        assert_eq!(items.len(), 2);
        assert!(items[0].body.is_empty());
        assert_eq!(items[1].body, b"abc");
    }

    #[test]
    fn only_an_alpha_urn_and_reference_identify_a_mask() {
        let mut tracks = Tracks::default();
        let refs = b"\0\0\0\x0cauxl\0\0\0\x07";
        tracks.auxiliary(b"auxid:2\0", refs, 1).unwrap();
        tracks
            .auxiliary(b"auxid:1\0", b"\0\0\0\x0cthmb\0\0\0\x07", 2)
            .unwrap();
        assert!(tracks.alpha.is_empty());
        for (id, urn) in [(3, b"auxid:1\0".as_slice()), (4, b"auxiliary:alpha\0")] {
            tracks.auxiliary(urn, refs, id).unwrap();
            assert_eq!(tracks.alpha.get(&7), Some(&id));
        }
    }
}
