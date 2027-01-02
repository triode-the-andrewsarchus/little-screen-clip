//! A project is a single arrangement. An audio region is a mapping from
//! timeline time to immutable source time. Edits never mutate sample storage.
use crate::{Clock, Curve};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub type Id = u64;
pub const MAX_TIME: f64 = 30. * 86400.;
pub const MAX_TRACKS: usize = 512;
pub const MAX_CHANNELS: usize = 32;

/// Named lanes support MIDI cues and early saved sessions. Imported and
/// user-created label tracks have their own identity, even when names repeat.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LabelLane {
    Named(String),
    Track(Id),
}

impl From<&str> for LabelLane {
    fn from(value: &str) -> Self {
        Self::Named(value.to_owned())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LabelTrack {
    pub id: Id,
    pub name: String,
    /// Number of preceding audio and instrument rows in the source document.
    pub after: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Label {
    pub start: f64,
    pub end: f64,
    pub title: String,
    pub lane: LabelLane,
    /// Independent low and high bounds in Hz. An open end is unbounded.
    #[serde(default)]
    pub band: [Option<f64>; 2],
}

impl Label {
    fn valid(&self, tracks: &HashSet<Id>) -> bool {
        let [lo, hi] = self.band;
        valid_time(self.start)
            && valid_time(self.end)
            && self.start <= self.end
            && self
                .band
                .iter()
                .flatten()
                .all(|f| f.is_finite() && *f >= 0.)
            && lo.zip(hi).is_none_or(|(a, b)| a <= b)
            && match &self.lane {
                LabelLane::Named(_) => true,
                LabelLane::Track(id) => tracks.contains(id),
            }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PanLaw {
    /// Audacity duplicates mono at center and attenuates the far channel.
    Balance,
    /// For mono the centered signal is -3 dB on each side.
    EqualPower,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Send {
    pub bus: Id,
    pub gain: f32,
    pub pre_fader: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Audio,
    Instrument,
    Bus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: Id,
    pub name: String,
    pub kind: Kind,
    pub color: Option<[u8; 3]>,
    pub gain: f32,
    pub pan: f32,
    pub pan_law: PanLaw,
    pub eq: [f32; 3],
    #[serde(default)]
    pub effects: crate::effects::Rack,
    #[serde(default)]
    pub spectral: crate::spectral::Layer,
    pub mute: bool,
    pub solo: bool,
    /// Absolute timeline seconds. Multiplies the track fader.
    pub volume: Curve,
    pub clips: Vec<Clip>,
    /// None routes to the master.
    pub output: Option<Id>,
    pub sends: Vec<Send>,
    pub sequence: crate::Sequence,
    pub rack: Vec<crate::Slot>,
}

impl Track {
    pub fn new(id: Id, kind: Kind, name: impl Into<String>) -> Self {
        Self {
            id,
            kind,
            name: name.into(),
            color: None,
            gain: 1.,
            pan: 0.,
            pan_law: PanLaw::EqualPower,
            eq: [0.; 3],
            effects: Default::default(),
            spectral: Default::default(),
            mute: false,
            solo: false,
            volume: Curve {
                shape: crate::Shape::Log,
                ..Curve::default()
            },
            clips: vec![],
            output: None,
            sends: vec![],
            sequence: Default::default(),
            rack: Vec::new(),
        }
    }

    pub fn end(&self) -> f64 {
        self.clips.iter().map(Clip::end).fold(0., f64::max)
    }

    pub fn destinations(&self) -> impl Iterator<Item = Id> + '_ {
        self.output
            .into_iter()
            .chain(self.sends.iter().map(|s| s.bus))
    }

    fn validate(&self) -> Result<(), String> {
        if !self.spectral.valid() || !self.effects.valid() {
            return Err("Invalid audio track effect chain".into());
        }
        if !crate::device::valid_chain(&self.rack) {
            return Err("Invalid device parameters or an instrument below effects".into());
        }
        if !self.eq.iter().all(|db| (-24.0..=24.).contains(db)) {
            return Err("Invalid EQ band".into());
        }
        if !self.sequence.valid() || (self.kind != Kind::Instrument && !self.sequence.is_empty()) {
            return Err("Invalid MIDI events, layers or tuning on this row".into());
        }
        if !(0.0..=64.).contains(&self.gain)
            || !(-1.0..=1.).contains(&self.pan)
            || !self.volume.valid(0.0..=64.)
        {
            return Err(format!("Invalid mixer settings on {}", self.name));
        }
        if self.sends.len() > 64 || self.sends.iter().any(|s| !(0.0..=16.).contains(&s.gain)) {
            return Err("Invalid send level or too many sends".into());
        }
        if self.kind == Kind::Bus && !self.clips.is_empty() {
            return Err("A bus cannot hold audio regions".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PitchMode {
    /// The timeline's original whole-source, phase-coherent engine.
    #[default]
    General,
    Music,
    Voice,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: Id,
    pub source: Id,
    pub name: String,
    pub start: f64,
    pub duration: f64,
    /// Earliest audible source position, even when reversed, in seconds.
    pub offset: f64,
    pub stretch: f64,
    #[serde(default)]
    pub tempo: crate::ClipTempo,
    pub cents: f64,
    #[serde(default)]
    pub pitch_mode: PitchMode,
    pub reverse: bool,
    pub gain: f32,
    /// Points are anchored to source seconds so trims, splits, reverse and
    /// stretch need no envelope rewrite.
    pub envelope: Curve,
    pub fade_in: f64,
    pub fade_out: f64,
    /// Elapsed and remaining fade time beyond trimmed edges, preserving the
    /// gain trajectory through cuts inside a fade.
    pub(crate) fade_skip: [f64; 2],
    pub muted: bool,
    pub color: Option<[u8; 3]>,
    pub link: Option<Id>,
    pub group: Option<Id>,
    /// Recoverable edits live with the parent and never enter playback on their own.
    #[serde(default, skip_serializing_if = "<[crate::CutLine]>::is_empty")]
    pub cuts: std::sync::Arc<[crate::CutLine]>,
}
impl Clip {
    pub fn new(id: Id, source: Id, name: impl Into<String>, start: f64, duration: f64) -> Self {
        Self {
            id,
            source,
            name: name.into(),
            start,
            duration,
            offset: 0.,
            stretch: 1.,
            tempo: Default::default(),
            cents: 0.,
            pitch_mode: PitchMode::default(),
            reverse: false,
            gain: 1.,
            envelope: Curve {
                shape: crate::Shape::Log,
                points: Vec::new(),
            },
            fade_in: 0.,
            fade_out: 0.,
            fade_skip: [0.; 2],
            muted: false,
            color: None,
            link: None,
            group: None,
            cuts: Default::default(),
        }
    }
    pub fn end(&self) -> f64 {
        self.start + self.duration
    }
    pub fn source_end(&self) -> f64 {
        self.offset + self.duration / self.stretch
    }
    pub fn source_time(&self, at: f64) -> f64 {
        self.offset
            + if self.reverse {
                self.end() - at
            } else {
                at - self.start
            } / self.stretch
    }
    pub fn timeline_time(&self, source: f64) -> f64 {
        let elapsed = (source - self.offset) * self.stretch;
        if self.reverse {
            self.end() - elapsed
        } else {
            self.start + elapsed
        }
    }
    pub fn fades(&self, at: f64) -> f32 {
        let a = if self.fade_in > 0. {
            ((at - self.start + self.fade_skip[0]) / self.fade_in).min(1.)
        } else {
            1.
        };
        let b = if self.fade_out > 0. {
            ((self.end() - at + self.fade_skip[1]) / self.fade_out).min(1.)
        } else {
            1.
        };
        (a * b).max(0.) as f32
    }
    pub fn transformed(&self) -> bool {
        (self.stretch - 1.).abs() > 1e-10 || self.cents.abs() > 1e-8
    }
    pub(crate) fn validate(&self) -> Result<(), String> {
        if !valid_time(self.start)
            || !valid_time(self.end())
            || self.duration <= 0.
            || !(0.0..=MAX_TIME).contains(&self.offset)
            || !(0.125..=8.).contains(&self.stretch)
            || !self.tempo.valid()
            || !(-4800.0..=4800.).contains(&self.cents)
        {
            return Err(format!(
                "Unsupported region timing or pitch for {}",
                self.name
            ));
        }
        if !(0.0..=64.).contains(&self.gain)
            || !self.envelope.valid(0.0..=64.)
            || ![
                self.fade_in,
                self.fade_out,
                self.fade_skip[0],
                self.fade_skip[1],
            ]
            .iter()
            .all(|f| (0.0..=MAX_TIME).contains(f))
        {
            return Err(format!("Invalid level on {}", self.name));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub title: String,
    pub rate: u32,
    pub clock: Clock,
    /// Project-wide playback rate over arrangement time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_warp: Option<crate::timewarp::TimeWarp>,
    pub tracks: Vec<Track>,
    pub labels: Vec<Label>,
    #[serde(default)]
    pub label_tracks: Vec<LabelTrack>,
    pub master: f32,
    #[serde(default)]
    pub master_effects: crate::effects::Rack,
    pub warnings: Vec<String>,
    #[serde(default)]
    pub tags: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub offline_effects: Vec<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) renders: std::collections::BTreeMap<Id, crate::RegionRender>,
    next: Id,
}

fn valid_time(t: f64) -> bool {
    (-MAX_TIME..=MAX_TIME).contains(&t)
}

impl Project {
    pub fn playback_warp(&self) -> Option<&crate::timewarp::TimeWarp> {
        self.time_warp.as_ref().filter(|w| !w.bypassed())
    }

    pub fn new(title: impl Into<String>, rate: u32) -> Self {
        Self {
            title: title.into(),
            rate,
            clock: Clock::default(),
            time_warp: None,
            tracks: vec![],
            labels: vec![],
            label_tracks: vec![],
            master: 1.,
            master_effects: Default::default(),
            warnings: vec![],
            tags: Default::default(),
            offline_effects: vec![],
            renders: Default::default(),
            next: 1,
        }
    }
    pub fn allocate(&mut self) -> Id {
        let id = self.next;
        self.next += 1;
        id
    }
    pub fn allocated(&self, id: Id) -> bool {
        id != 0 && id < self.next
    }
    pub fn add_label_track(&mut self, name: impl Into<String>) -> LabelLane {
        let id = self.allocate();
        self.label_tracks.push(LabelTrack {
            id,
            name: name.into(),
            after: self.tracks.len(),
        });
        LabelLane::Track(id)
    }
    pub fn lane_name<'a>(&'a self, lane: &'a LabelLane) -> &'a str {
        match lane {
            LabelLane::Named(name) => name,
            LabelLane::Track(id) => self
                .label_tracks
                .iter()
                .find(|t| t.id == *id)
                .map_or("Labels", |t| t.name.as_str()),
        }
    }
    pub fn add_track(&mut self, kind: Kind, name: impl Into<String>) -> Id {
        let id = self.allocate();
        self.tracks.push(Track::new(id, kind, name));
        id
    }
    pub fn track(&self, id: Id) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }
    pub fn track_mut(&mut self, id: Id) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }
    pub fn clip(&self, id: Id) -> Option<&Clip> {
        self.tracks
            .iter()
            .flat_map(|t| &t.clips)
            .find(|c| c.id == id)
    }
    pub fn clip_mut(&mut self, id: Id) -> Option<&mut Clip> {
        self.tracks
            .iter_mut()
            .flat_map(|t| &mut t.clips)
            .find(|c| c.id == id)
    }
    pub fn start(&self) -> f64 {
        self.tracks
            .iter()
            .flat_map(|t| t.clips.iter().map(|c| c.start))
            .chain(
                self.tracks
                    .iter()
                    .map(|t| self.clock.seconds(t.sequence.start())),
            )
            .chain(self.labels.iter().map(|l| l.start))
            .fold(0., f64::min)
    }
    pub fn end(&self) -> f64 {
        self.tracks
            .iter()
            .map(|t| t.end().max(self.clock.seconds(t.sequence.end())))
            .chain(self.labels.iter().map(|l| l.end))
            .fold(0., f64::max)
    }
    pub fn warn(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.warnings.len() < 64 && !self.warnings.contains(&text) {
            self.warnings.push(text);
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !(1000..=768000).contains(&self.rate)
            || !self.clock.valid()
            || !(0.0..=64.).contains(&self.master)
        {
            return Err("Invalid sample rate, meter, tempo or master level".into());
        }
        if !(1..=1 << 60).contains(&self.next)
            || self.tracks.len() > MAX_TRACKS
            || self.labels.len() > 200_000
            || self.label_tracks.len() > MAX_TRACKS
        {
            return Err("Timeline exceeds project limits".into());
        }
        if !self.master_effects.valid() {
            return Err("Invalid master effect chain".into());
        }
        if let Some(warp) = &self.time_warp
            && warp.points().iter().any(|point| !valid_time(point.time))
        {
            return Err("Time-track points exceed timeline limits".into());
        }
        self.validate_renders()?;
        self.validate_tracks()?;
        self.render_order().map(drop)
    }

    fn label_ids(&self) -> Result<HashSet<Id>, String> {
        let mut ids = HashSet::new();
        for track in &self.label_tracks {
            if !self.allocated(track.id) || !ids.insert(track.id) {
                return Err("Duplicate or invalid label track".into());
            }
        }
        if self.labels.iter().any(|l| !l.valid(&ids)) {
            return Err("Invalid label range, frequency or lane".into());
        }
        Ok(ids)
    }

    fn validate_tracks(&self) -> Result<(), String> {
        let mut ids = self.label_ids()?;
        let mut remaining_cuts = 200_000;
        let mut claim = |id| {
            if self.allocated(id) && ids.insert(id) && ids.len() <= 200_000 {
                Ok(())
            } else {
                Err("Duplicate or invalid timeline object identifier")
            }
        };
        for track in &self.tracks {
            claim(track.id)?;
            track.validate()?;
            if !valid_time(self.clock.seconds(track.sequence.end())) {
                return Err("Sequence exceeds timeline limits".into());
            }
            for id in track
                .sequence
                .notes
                .iter()
                .map(|n| n.id)
                .chain(track.sequence.layers.iter().map(|l| l.id))
                .chain(track.rack.iter().map(|s| s.id))
            {
                claim(id)?;
            }
            for clip in &track.clips {
                claim(clip.id)?;
                clip.validate_tree(self, 0, &mut remaining_cuts)?;
            }
        }
        Ok(())
    }

    /// Topological order for summing both direct outputs and auxiliary sends.
    /// No implicit feedback or reliance on the order of visual track rows.
    pub fn render_order(&self) -> Result<Vec<usize>, String> {
        let indices: HashMap<_, _> = self
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (t.id, i))
            .collect();
        let mut edges = vec![vec![]; self.tracks.len()];
        let mut incoming = vec![0usize; self.tracks.len()];
        let mut edge = |a: usize, b: usize| {
            edges[a].push(b);
            incoming[b] += 1;
        };
        let index = |id: &Id| {
            indices
                .get(id)
                .copied()
                .ok_or("Missing routing source or destination")
        };
        for (i, track) in self.tracks.iter().enumerate() {
            for id in track.destinations() {
                let bus = index(&id)?;
                if self.tracks[bus].kind != Kind::Bus {
                    return Err("Output must refer to a bus".into());
                }
                edge(i, bus);
            }
            if let Some(source) = track.effects.key {
                edge(index(&source)?, i);
            }
        }
        if let Some(source) = self.master_effects.key {
            index(&source)?;
        }
        let mut order: Vec<_> = incoming
            .iter()
            .enumerate()
            .filter_map(|(i, &n)| (n == 0).then_some(i))
            .collect();
        let mut cursor = 0;
        while cursor < order.len() {
            for &i in &edges[order[cursor]] {
                incoming[i] -= 1;
                if incoming[i] == 0 {
                    order.push(i);
                }
            }
            cursor += 1;
        }
        if order.len() != self.tracks.len() {
            return Err("This routing would create a feedback loop".into());
        }
        Ok(order)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_time_warp_survives_project_storage_and_obeys_time_limits() {
        use crate::timewarp::{Interpolation, RatePoint, TimeWarp};

        let mut project = Project::new("", 48_000);
        let old = serde_json::to_value(&project).unwrap();
        assert!(old.get("time_warp").is_none());
        assert_eq!(
            serde_json::from_value::<Project>(old).unwrap().time_warp,
            None
        );
        project.time_warp = Some(
            TimeWarp::new(
                Interpolation::Log,
                &[RatePoint {
                    time: -1.,
                    rate: 1.4,
                }],
            )
            .unwrap(),
        );
        let json = serde_json::to_string(&project).unwrap();
        assert_eq!(serde_json::from_str::<Project>(&json).unwrap(), project);
        project.time_warp = Some(
            TimeWarp::new(
                Interpolation::Linear,
                &[RatePoint {
                    time: MAX_TIME + 1.,
                    rate: 1.,
                }],
            )
            .unwrap(),
        );
        assert!(project.validate().unwrap_err().contains("time"));
    }

    #[test]
    fn auxiliary_routing_must_be_acyclic() {
        let mut p = Project::new("", 48000);
        let a = p.add_track(Kind::Bus, "A");
        let b = p.add_track(Kind::Bus, "B");
        let track = p.add_track(Kind::Audio, "In");
        p.track_mut(track).unwrap().output = Some(b);
        p.track_mut(b).unwrap().sends.push(Send {
            bus: a,
            gain: 1.,
            pre_fader: true,
        });
        assert_eq!(p.render_order().unwrap(), vec![2, 1, 0]);
        assert!(p.validate().is_ok());
        p.track_mut(a).unwrap().output = Some(b);
        assert!(p.validate().is_err());
        p.track_mut(a).unwrap().output = Some(track);
        assert!(p.validate().is_err());
    }
}
