//! Immutable media pages. The UI only reads peak summaries. Playback workers
//! materialize the pages intersecting their block and retain a bounded cache.
use crate::{Clip, Id, Kind, MAX_CHANNELS, MAX_TIME, Project};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Weak},
};

pub type Bank = BTreeMap<Id, Arc<Audio>>;

#[derive(Clone)]
pub struct Session {
    pub project: Project,
    pub media: Bank,
}

impl Session {
    pub fn new(title: &str, rate: u32) -> Self {
        Self {
            project: Project::new(title, rate),
            media: Bank::new(),
        }
    }

    pub fn append(
        &mut self,
        audio: impl Into<Arc<Audio>>,
        name: &str,
        start: f64,
        row: Option<Id>,
    ) -> Id {
        let audio = audio.into();
        let source = self.project.allocate();
        let id = self.project.allocate();
        let duration = audio.duration();
        self.media.insert(source, audio);
        let target = row
            .filter(|&i| self.project.track(i).is_some_and(|t| t.kind == Kind::Audio))
            .unwrap_or_else(|| self.project.add_track(Kind::Audio, name));
        self.project
            .track_mut(target)
            .unwrap()
            .clips
            .push(Clip::new(id, source, name, start, duration));
        id
    }

    pub fn validate(&self) -> Result<(), String> {
        self.project.validate()?;
        self.validate_render_media()?;
        for layer in self.project.tracks.iter().flat_map(|t| &t.sequence.layers) {
            if !self.media.contains_key(&layer.source) {
                return Err(format!("Missing sample for {}", layer.name));
            }
        }
        for c in self
            .project
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .flat_map(Clip::family)
        {
            let a = self
                .media
                .get(&c.source)
                .ok_or_else(|| format!("Missing audio for {}", c.name))?;
            let end = a.duration() + 1. / a.rate as f64;
            for cut in &*c.cuts {
                let hidden = self
                    .media
                    .get(&cut.region.source)
                    .ok_or("Missing cut line audio")?;
                if cut.at > end || a.rate != hidden.rate || a.channels() != hidden.channels() {
                    return Err(format!("Cut line does not match its source in {}", c.name));
                }
            }
            if c.source_end() > end {
                return Err(format!("Trim outside audio in {}", c.name));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Peak {
    pub lo: f32,
    pub hi: f32,
}
impl Peak {
    fn merge(a: Self, b: Self) -> Self {
        Self {
            lo: a.lo.min(b.lo),
            hi: a.hi.max(b.hi),
        }
    }
    pub(crate) fn of(samples: &[f32]) -> Self {
        samples
            .iter()
            .map(|&v| Self { lo: v, hi: v })
            .reduce(Self::merge)
            .unwrap_or_default()
    }
}

/// Peak summary stride is also the fine summary granularity in AUP3/AUP4.
pub const STRIDE: usize = 256;

enum Storage {
    Silence,
    Memory(Arc<[f32]>),
    Deferred(Box<dyn Fn() -> Result<Vec<f32>, String> + Send + Sync>),
}

pub struct Page {
    frames: u64,
    storage: Storage,
    peaks: Vec<Vec<Peak>>,
}

impl Page {
    pub fn silent(frames: u64) -> Arc<Self> {
        Arc::new(Self {
            frames,
            storage: Storage::Silence,
            peaks: vec![],
        })
    }
    pub fn samples(pcm: Vec<f32>) -> Result<Arc<Self>, String> {
        valid_samples(&pcm)?;
        let peaks = pcm.chunks(STRIDE).map(Peak::of).collect();
        Ok(Self::new(
            pcm.len() as u64,
            Storage::Memory(pcm.into()),
            peaks,
        ))
    }
    pub fn deferred(
        frames: u64,
        peaks: Vec<Peak>,
        loader: impl Fn() -> Result<Vec<f32>, String> + Send + Sync + 'static,
    ) -> Result<Arc<Self>, String> {
        if peaks.len() as u64 != frames.div_ceil(STRIDE as u64)
            || peaks
                .iter()
                .any(|p| !p.lo.is_finite() || !p.hi.is_finite() || p.lo > p.hi)
        {
            return Err("Invalid waveform summary".into());
        }
        Ok(Self::new(
            frames,
            Storage::Deferred(Box::new(loader)),
            peaks,
        ))
    }
    fn new(frames: u64, storage: Storage, base: Vec<Peak>) -> Arc<Self> {
        let mut peaks = vec![base];
        while peaks.last().unwrap().len() > 1 {
            let next = peaks
                .last()
                .unwrap()
                .chunks(8)
                .map(|group| group.iter().copied().reduce(Peak::merge).unwrap())
                .collect();
            peaks.push(next);
        }
        Arc::new(Self {
            frames,
            storage,
            peaks,
        })
    }
    fn peak(&self, start: u64, end: u64) -> Peak {
        if let Storage::Memory(pcm) = &self.storage
            && end - start < STRIDE as u64
        {
            return Peak::of(&pcm[start as usize..end as usize]);
        }
        let Some(first) = self.peaks.first() else {
            return Peak::default();
        };
        let (mut level, mut stride) = (first, STRIDE as u64);
        for coarser in self.peaks.iter().skip(1) {
            if end - start < stride * 8 {
                break;
            }
            stride *= 8;
            level = coarser;
        }
        level[(start / stride) as usize..end.div_ceil(stride) as usize]
            .iter()
            .copied()
            .reduce(Peak::merge)
            .unwrap_or_default()
    }
}

fn valid_samples(pcm: &[f32]) -> Result<(), String> {
    if pcm.is_empty() || !pcm.iter().all(|v| v.is_finite()) {
        Err("Empty or non-finite audio".into())
    } else {
        Ok(())
    }
}

struct Entry {
    page: Weak<Page>,
    pcm: Arc<[f32]>,
    used: u64,
}

/// Cache is local to a render or export job. No global locks or audio thread I/O.
#[derive(Default)]
pub struct PageCache {
    clock: u64,
    samples: usize,
    loaded: HashMap<usize, Entry>,
}
impl PageCache {
    fn resolve(&mut self, page: &Arc<Page>) -> Result<Option<Arc<[f32]>>, String> {
        let load = match &page.storage {
            Storage::Silence => return Ok(None),
            Storage::Memory(data) => return Ok(Some(data.clone())),
            Storage::Deferred(load) => load,
        };
        let key = Arc::as_ptr(page) as usize;
        self.clock += 1;
        if let Some(entry) = self.loaded.get_mut(&key) {
            debug_assert!(entry.page.strong_count() > 0);
            entry.used = self.clock;
            return Ok(Some(entry.pcm.clone()));
        }
        let data = load()?;
        if data.len() as u64 != page.frames {
            return Err("Incorrect audio block length".into());
        }
        valid_samples(&data)?;
        let pcm: Arc<[f32]> = data.into();
        self.evict(pcm.len());
        self.samples += pcm.len();
        self.loaded.insert(
            key,
            Entry {
                page: Arc::downgrade(page),
                pcm: pcm.clone(),
                used: self.clock,
            },
        );
        Ok(Some(pcm))
    }
    fn evict(&mut self, needed: usize) {
        const LIMIT: usize = (64 << 20) / size_of::<f32>();
        while self.samples + needed > LIMIT || self.loaded.len() >= 512 {
            let Some(&key) = self
                .loaded
                .iter()
                .min_by_key(|(_, e)| e.used)
                .map(|(k, _)| k)
            else {
                break;
            };
            self.samples -= self.loaded.remove(&key).unwrap().pcm.len();
        }
    }
}

struct Segment {
    start: u64,
    page: Arc<Page>,
}

impl Segment {
    fn end(&self) -> u64 {
        self.start + self.page.frames
    }
}

struct Channel(Vec<Segment>);
impl Channel {
    fn new(pages: Vec<Arc<Page>>) -> Result<Self, String> {
        let mut start = 0u64;
        let mut segments = Vec::with_capacity(pages.len());
        for page in pages {
            if page.frames == 0 {
                return Err("Empty audio page".into());
            }
            let segment = Segment { start, page };
            start = start
                .checked_add(segment.page.frames)
                .ok_or("Audio length overflow")?;
            segments.push(segment);
        }
        Ok(Self(segments))
    }
    fn frames(&self) -> u64 {
        self.0.last().map_or(0, Segment::end)
    }
    fn intersect(&self, start: u64, end: u64) -> impl Iterator<Item = (&Segment, u64, u64)> {
        let i = self.0.partition_point(|s| s.end() <= start);
        self.0[i..]
            .iter()
            .take_while(move |s| s.start < end)
            .map(move |s| (s, start.saturating_sub(s.start), end.min(s.end()) - s.start))
    }
}

pub struct Audio {
    pub rate: u32,
    channels: Vec<Channel>,
    frames: u64,
}

impl Audio {
    pub fn planar(rate: u32, pcm: Vec<Vec<f32>>) -> Result<Self, String> {
        let channels = pcm
            .into_iter()
            .map(|c| Page::samples(c).map(|page| vec![page]))
            .collect::<Result<_, _>>()?;
        Self::pages(rate, channels)
    }
    pub fn pages(rate: u32, channels: Vec<Vec<Arc<Page>>>) -> Result<Self, String> {
        if !(1000..=768000).contains(&rate) || !(1..=MAX_CHANNELS).contains(&channels.len()) {
            return Err("Invalid source rate or channel count".into());
        }
        let channels = channels
            .into_iter()
            .map(Channel::new)
            .collect::<Result<Vec<_>, _>>()?;
        let frames = channels[0].frames();
        if frames == 0
            || frames as f64 > MAX_TIME * rate as f64
            || channels.iter().any(|c| c.frames() != frames)
        {
            return Err("Empty, excessive or mismatched channel lengths".into());
        }
        Ok(Self {
            rate,
            channels,
            frames,
        })
    }
    pub fn duration(&self) -> f64 {
        self.frames as f64 / self.rate as f64
    }
    pub fn channels(&self) -> usize {
        self.channels.len()
    }
    pub fn frames(&self) -> u64 {
        self.frames
    }
    /// Returns the range in the resident waveform summary. Never loads PCM.
    pub fn peak(&self, channel: usize, start: u64, end: u64) -> Peak {
        let Some(c) = self.channels.get(channel).filter(|_| start < end) else {
            return Peak::default();
        };
        c.intersect(start, end)
            .map(|(s, a, b)| s.page.peak(a, b))
            .reduce(Peak::merge)
            .unwrap_or_default()
    }
    /// Read source samples on a worker thread. Beyond EOF the output is silent.
    pub fn read(&self, channel: usize, start: u64, out: &mut [f32]) -> Result<(), String> {
        self.read_cached(channel, start, out, &mut PageCache::default())
    }
    pub fn read_cached(
        &self,
        channel: usize,
        start: u64,
        out: &mut [f32],
        cache: &mut PageCache,
    ) -> Result<(), String> {
        let c = self.channels.get(channel).ok_or("Invalid source channel")?;
        out.fill(0.);
        for (s, a, b) in c.intersect(start, start.saturating_add(out.len() as u64)) {
            if let Some(data) = cache.resolve(&s.page)? {
                let at = (s.start + a - start) as usize;
                out[at..at + (b - a) as usize].copy_from_slice(&data[a as usize..b as usize]);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn repeated_pages_touch_no_pcm_until_render_and_load_once() {
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        let p = Page::deferred(3, vec![Peak { lo: -1., hi: 0.5 }], move || {
            seen.fetch_add(1, Ordering::Relaxed);
            Ok(vec![-1., 0.25, 0.5])
        })
        .unwrap();
        let a = Audio::pages(44100, vec![vec![p.clone(), Page::silent(2), p]]).unwrap();
        assert_eq!(a.peak(0, 1, 6), Peak { lo: -1., hi: 0.5 });
        assert_eq!(count.load(Ordering::Relaxed), 0);
        let mut out = [0.; 8];
        a.read(0, 1, &mut out).unwrap();
        assert_eq!(out, [0.25, 0.5, 0., 0., -1., 0.25, 0.5, 0.]);
        assert_eq!(count.load(Ordering::Relaxed), 1);
    }
}
