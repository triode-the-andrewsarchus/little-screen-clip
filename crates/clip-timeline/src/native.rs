//! Versioned, self-contained arrangement. The bounded JSON index describes
//! edits. Each following planar PCM page has a CRC and a small waveform
//! summary, so reopening or drawing an overview need not decode all audio.
//! Nothing in this format is a path to a resource or executable.
use crate::{Audio, Bank, Id, Page, PageCache, Peak, Project, STRIDE, Session};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    io::Write,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub const EXT: &str = "lscdaw";
const MAGIC: &[u8; 8] = b"LSCDAW\0\x01";
const INDEX_LIMIT: usize = 32 << 20;
const FRAMES: usize = 1 << 18;
const MAX_SAMPLES: u64 = 3_000_000_000;
type Reader = dyn Fn(u64, &mut [u8]) -> Result<(), String> + Send + Sync;

#[derive(Serialize, Deserialize)]
struct Asset {
    id: Id,
    rate: u32,
    channels: usize,
    frames: u64,
}

#[derive(Serialize, Deserialize)]
struct Index {
    project: Project,
    assets: Vec<Asset>,
}

impl Project {
    pub fn media_ids(&self) -> BTreeSet<Id> {
        self.tracks
            .iter()
            .flat_map(|t| {
                t.clips
                    .iter()
                    .flat_map(crate::Clip::family)
                    .map(|c| c.source)
                    .chain(t.sequence.layers.iter().map(|l| l.source))
            })
            .flat_map(|id| std::iter::once(id).chain(self.renders.get(&id).map(|r| r.original)))
            .collect()
    }
}

impl Index {
    fn new(s: &Session) -> Result<Self, String> {
        s.validate()?;
        let assets = s
            .project
            .media_ids()
            .into_iter()
            .map(|id| {
                let a = &s.media[&id];
                Asset {
                    id,
                    rate: a.rate,
                    channels: a.channels(),
                    frames: a.frames(),
                }
            })
            .collect();
        let mut project = s.project.clone();
        project.retain_renders();
        let index = Self { project, assets };
        index.validate()?;
        Ok(index)
    }
    fn validate(&self) -> Result<(), String> {
        self.project.validate()?;
        let mut expected = self.project.media_ids();
        let mut budget = MAX_SAMPLES;
        for a in &self.assets {
            if !expected.remove(&a.id)
                || !self.project.allocated(a.id)
                || !(1000..=768000).contains(&a.rate)
                || !(1..=crate::MAX_CHANNELS).contains(&a.channels)
                || a.frames == 0
            {
                return Err("Invalid arrangement source index".into());
            }
            let size = a.frames.saturating_mul(a.channels as u64);
            budget = budget
                .checked_sub(size)
                .ok_or("Arrangement exceeds the 12 GB audio limit")?;
        }
        if !expected.is_empty() {
            return Err("Missing audio in arrangement".into());
        }
        Ok(())
    }
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Timeline operation cancelled".into())
    } else {
        Ok(())
    }
}

fn write(out: &mut impl Write, bytes: &[u8]) -> Result<(), String> {
    out.write_all(bytes).map_err(|e| e.to_string())
}

pub fn save(s: &Session, out: &mut impl Write, cancel: &AtomicBool) -> Result<(), String> {
    check(cancel)?;
    let index = Index::new(s)?;
    let json = serde_json::to_vec(&index).map_err(|e| e.to_string())?;
    if json.len() > INDEX_LIMIT {
        return Err("Arrangement index exceeds 32 MiB".into());
    }
    write(out, MAGIC)?;
    write(out, &(json.len() as u32).to_le_bytes())?;
    write(out, &crc32fast::hash(&json).to_le_bytes())?;
    write(out, &json)?;
    let mut cache = PageCache::default();
    let mut data = vec![0.; FRAMES];
    let mut bytes = Vec::with_capacity(FRAMES * 4);
    for asset in index.assets {
        let audio = &s.media[&asset.id];
        for c in 0..asset.channels {
            for start in (0..asset.frames).step_by(FRAMES) {
                check(cancel)?;
                let n = (asset.frames - start).min(FRAMES as u64) as usize;
                audio.read_cached(c, start, &mut data[..n], &mut cache)?;
                encode_page(out, &mut bytes, &data[..n])?;
            }
        }
    }
    check(cancel)
}

fn encode_page(out: &mut impl Write, bytes: &mut Vec<u8>, data: &[f32]) -> Result<(), String> {
    bytes.clear();
    for chunk in data.chunks(STRIDE) {
        let p = Peak::of(chunk);
        bytes.extend(p.lo.to_le_bytes());
        bytes.extend(p.hi.to_le_bytes());
    }
    let offset = bytes.len();
    bytes.extend(data.iter().flat_map(|x| x.to_le_bytes()));
    write(out, &crc32fast::hash(&bytes[..offset]).to_le_bytes())?;
    write(out, &crc32fast::hash(&bytes[offset..]).to_le_bytes())?;
    write(out, bytes)
}

fn index(read: &Reader) -> Result<(Index, u64), String> {
    let mut header = [0; 16];
    read(0, &mut header)?;
    if &header[..8] != MAGIC {
        return Err("Not a supported Little Screen arrangement".into());
    }
    let n = u32::from_le_bytes(header[8..12].try_into().unwrap()) as usize;
    if n > INDEX_LIMIT {
        return Err("Arrangement index exceeds 32 MiB".into());
    }
    let mut bytes = vec![0; n];
    read(16, &mut bytes)?;
    verify(&bytes, &header[12..])?;
    let index: Index =
        serde_json::from_slice(&bytes).map_err(|e| format!("Invalid arrangement: {e}"))?;
    index.validate()?;
    Ok((index, 16 + n as u64))
}

pub fn inspect(
    read: impl Fn(u64, &mut [u8]) -> Result<(), String> + Send + Sync + 'static,
) -> Result<Project, String> {
    index(&read).map(|(index, _)| index.project)
}

pub fn load(
    size: u64,
    read: impl Fn(u64, &mut [u8]) -> Result<(), String> + Send + Sync + 'static,
    cancel: &AtomicBool,
) -> Result<Session, String> {
    check(cancel)?;
    let read: Arc<Reader> = Arc::new(read);
    let (index, mut offset) = index(&*read)?;
    let mut media = Bank::new();
    for a in index.assets {
        let mut channels = Vec::with_capacity(a.channels);
        for _ in 0..a.channels {
            let mut pages = Vec::new();
            for start in (0..a.frames).step_by(FRAMES) {
                check(cancel)?;
                let count = (a.frames - start).min(FRAMES as u64) as usize;
                pages.push(read_page(read.clone(), &mut offset, count)?);
            }
            channels.push(pages);
        }
        media.insert(a.id, Arc::new(Audio::pages(a.rate, channels)?));
    }
    if offset != size {
        return Err("Unexpected length of arrangement media".into());
    }
    let session = Session {
        project: index.project,
        media,
    };
    session.validate()?;
    Ok(session)
}

fn verify(bytes: &[u8], expected: &[u8]) -> Result<(), String> {
    if crc32fast::hash(bytes).to_le_bytes() != expected {
        return Err("Damaged timeline data (CRC mismatch)".into());
    }
    Ok(())
}

fn read_page(read: Arc<Reader>, offset: &mut u64, count: usize) -> Result<Arc<Page>, String> {
    let mut header = vec![0; 8 + count.div_ceil(STRIDE) * 8];
    read(*offset, &mut header)?;
    verify(&header[8..], &header[..4])?;
    let peaks = header[8..]
        .as_chunks::<8>()
        .0
        .iter()
        .map(|p| Peak {
            lo: f32::from_le_bytes(p[..4].try_into().unwrap()),
            hi: f32::from_le_bytes(p[4..].try_into().unwrap()),
        })
        .collect();
    let pcm_at = *offset + header.len() as u64;
    let crc: [u8; 4] = header[4..8].try_into().unwrap();
    *offset = pcm_at + count as u64 * 4;
    Page::deferred(count as u64, peaks, move || {
        let mut bytes = vec![0; count * 4];
        read(pcm_at, &mut bytes)?;
        verify(&bytes, &crc)?;
        Ok(bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&b| f32::from_le_bytes(b))
            .collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn open(data: Vec<u8>) -> Result<Session, String> {
        load(
            data.len() as u64,
            move |offset, b| {
                let i = offset as usize;
                b.copy_from_slice(data.get(i..i + b.len()).ok_or("Truncated")?);
                Ok(())
            },
            &false.into(),
        )
    }
    #[test]
    fn rendered_splits_share_one_archive_and_survive_pasting_after_the_original_is_gone() {
        let mut s = Session::new("Document", 48000);
        let audio = |v| Audio::planar(48000, vec![vec![v; 4800]]).unwrap();
        let id = s.append(audio(0.25), "Region", 0., None);
        let original = s.project.clip(id).unwrap().source;
        let info = crate::RegionRender {
            original,
            name: "Offline test".into(),
            fingerprint: "a".repeat(64),
            archive: "YWJj".into(),
            first: 0,
            frames: 4800,
            position: 0,
            tempo: 110.,
        };
        s.apply_render(id, info, audio(0.125)).unwrap();
        let next = s.project.split(id, 0.05).unwrap();
        let mut bytes = vec![];
        save(&s, &mut bytes, &false.into()).unwrap();
        let mut copy = open(bytes).unwrap();
        assert_eq!(copy.project.renders.len(), 1);
        let span = crate::Section::clip(Arc::new(copy.clone()), next).unwrap();
        copy.project.tracks[0].clips.clear();
        copy.release_unused_media();
        assert!(copy.media.is_empty() && copy.project.renders.is_empty());
        let mut pasted = span.paste(&copy, 1., false, None).unwrap();
        let p = &mut pasted.session.project;
        let clip = pasted.clips[0];
        let source = p.clip(clip).unwrap().source;
        let entry = p.render_for(source).unwrap();
        assert_eq!(&*entry.archive, "YWJj");
        assert_ne!(entry.original, original);
        assert_eq!(pasted.session.media.len(), 2);
        p.remove_render(clip).unwrap();
        pasted.session.release_unused_media();
        let dry = pasted.session.project.clip(clip).unwrap();
        let mut out = [0.];
        pasted.session.media[&dry.source]
            .read(0, 0, &mut out)
            .unwrap();
        assert_eq!((out, dry.offset), ([0.25], 0.05));
        assert_eq!(pasted.session.media.len(), 1);
    }
    #[test]
    fn media_once_integrity_and_deferred_reads() {
        let mut s = Session::new("Test", 44100);
        let audio =
            Audio::planar(48000, vec![vec![0.5; FRAMES + 1], vec![-0.25; FRAMES + 1]]).unwrap();
        let id = s.append(audio, "Source", 0.05, None);
        s.project.duplicate(id, 1., true);
        s.project.tracks[0].clips[1].reverse = true;
        let mut bytes = Vec::new();
        save(&s, &mut bytes, &false.into()).unwrap();
        let copy = open(bytes.clone()).unwrap();
        assert_eq!(s.project, copy.project);
        assert_eq!(copy.media.len(), 1);
        let mut out = [0.; 3];
        copy.media
            .values()
            .next()
            .unwrap()
            .read(1, FRAMES as u64 - 1, &mut out)
            .unwrap();
        assert_eq!(out, [-0.25, -0.25, 0.]);
        *bytes.last_mut().unwrap() ^= 1;
        let damaged = open(bytes.clone()).unwrap();
        assert!(
            damaged
                .media
                .values()
                .next()
                .unwrap()
                .read(1, FRAMES as u64, &mut out)
                .is_err()
        );
        bytes[22] ^= 1;
        assert!(open(bytes).is_err());
    }
}
