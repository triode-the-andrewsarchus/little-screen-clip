// Binary XML field numbers and widths follow Audacity's ProjectSerializer.cpp.
// WaveTrack.cpp, WaveClip.cpp and Sequence.cpp describe the project tags.
use std::{collections::HashMap, sync::atomic::AtomicBool};

use crate::{
    Audio, Clip, Label, LabelLane, Project, Session, Track,
    timewarp::{Interpolation, TimeWarp},
};

use super::{
    Result,
    blocks::{BLOCK_FRAMES, BlockRef, FLOAT32, SampleBlocks},
    check_cancel,
    validation::{AudioPlan, TrackPlan, source},
};

use Field::{Bool, Int, Long, LongLong, Number, Size, Text};

pub(super) fn encode(
    session: &Session,
    tracks: &[TrackPlan<'_>],
    format: u8,
    blocks: &mut SampleBlocks<'_>,
    cancel: &AtomicBool,
) -> Result<(Vec<u8>, Vec<u8>)> {
    let mut writer = Document::new();
    writer.element("project", |writer| {
        project_header(writer, &session.project, format, cancel)?;
        let mut lanes = label_lanes(&session.project, cancel)?
            .into_iter()
            .peekable();
        for (index, track) in tracks.iter().enumerate() {
            check_cancel(cancel)?;
            while let Some(lane) = lanes.next_if(|l| l.after <= index) {
                label_track(writer, lane, cancel)?;
            }
            match track {
                TrackPlan::Audio(plan) => {
                    audio_track(writer, session, plan, format, blocks, cancel)?
                }
                TrackPlan::Notes {
                    track,
                    offset,
                    data,
                } => note_track(writer, track, *offset, data)?,
            }
        }
        for lane in lanes {
            label_track(writer, lane, cancel)?;
        }
        Ok(())
    })?;
    Ok((writer.dictionary, writer.body))
}

fn effects(writer: &mut Document, chain: &crate::audacity::EffectChain, format: u8) -> Result<()> {
    if chain.entries.is_empty() {
        return Ok(());
    }
    writer.element("effects", |writer| {
        writer.attrs([("active", Bool(chain.active))])?;
        for fx in &chain.entries {
            writer.element("effect", |writer| {
                writer.attrs([
                    ("active", Bool(fx.active)),
                    ("id", Text(&fx.kind.identifier())),
                ])?;
                if format == 3 {
                    writer.attrs([("version", Text("3.7.9"))])?;
                }
                writer.element("parameters", |writer| {
                    for (key, value) in &fx.parameters {
                        writer.element("parameter", |writer| {
                            writer.attrs([("name", Text(key)), ("value", Text(value))])
                        })?;
                    }
                    Ok(())
                })
            })?;
        }
        Ok(())
    })
}

fn audio_track(
    writer: &mut Document,
    session: &Session,
    track: &AudioPlan<'_>,
    format: u8,
    blocks: &mut SampleBlocks<'_>,
    cancel: &AtomicBool,
) -> Result<()> {
    for channel in 0..track.channels {
        check_cancel(cancel)?;
        writer.element("wavetrack", |writer| {
            track_attributes(writer, track, channel)?;
            if channel == 0 {
                effects(
                    writer,
                    &track.track.effects.audacity(session.project.rate)?,
                    format,
                )?;
            }
            for clip in &track.clips {
                clip_element(writer, clip, session, blocks, channel, format, cancel)?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

fn note_track(writer: &mut Document, track: &Track, offset: f64, data: &str) -> Result<()> {
    writer.element("notetrack", |writer| {
        writer.attrs([
            ("name", Text(&track.name)),
            ("mute", Bool(track.mute)),
            ("solo", Bool(track.solo)),
            ("offset", Number(offset)),
            ("visiblechannels", Int(i32::from(u16::MAX))),
            ("velocity", Number(0.0)),
            ("data", Text(data)),
        ])
    })
}

fn time_track(writer: &mut Document, warp: &TimeWarp, cancel: &AtomicBool) -> Result<()> {
    let display = warp.display();
    writer.element("timetrack", |writer| {
        writer.attrs([
            ("name", Text(&display.name)),
            ("height", Int(100)),
            ("rangelower", Number(display.range_lower)),
            ("rangeupper", Number(display.range_upper)),
            ("displaylog", Bool(display.log)),
            (
                "interpolatelog",
                Bool(warp.interpolation() == Interpolation::Log),
            ),
        ])?;
        writer.element("envelope", |writer| {
            writer.attrs([("numpoints", Size(warp.points().len() as u32))])?;
            for point in warp.points() {
                check_cancel(cancel)?;
                control_point(writer, point.time, point.rate)?;
            }
            Ok(())
        })
    })
}

fn project_header(
    writer: &mut Document,
    project: &Project,
    format: u8,
    cancel: &AtomicBool,
) -> Result<()> {
    let (version, app) = if format == 3 {
        ("1.3.0", "3.7.9")
    } else {
        ("2.0.0", "4.0.2")
    };
    let zoom = (900. / project.end().max(1.)).clamp(0.001, 4000.);
    writer.attrs([
        ("xmlns", Text("http://audacity.sourceforge.net/xml/")),
        ("version", Text(version)),
        ("audacityversion", Text(app)),
        ("rate", Number(f64::from(project.rate))),
        ("time_signature_tempo", Number(project.clock.bpm)),
        ("time_signature_upper", Int(project.clock.meter[0].into())),
        ("time_signature_lower", Int(project.clock.meter[1].into())),
        ("zoom", Number(zoom)),
        ("selectionformat", Text("hh:mm:ss + milliseconds")),
    ])?;
    if format == 4 {
        writer.attrs([("viewstate_zoom", Number(zoom))])?;
    }
    if !project.title.is_empty() || !project.tags.is_empty() {
        let mut tags = project.tags.clone();
        if !project.title.is_empty() {
            tags.insert("TITLE".into(), project.title.clone());
        }
        writer.element("tags", |writer| {
            for (key, value) in &tags {
                writer.element("tag", |writer| {
                    writer.attrs([("name", Text(key)), ("value", Text(value))])
                })?;
            }
            Ok(())
        })?;
    }
    effects(
        writer,
        &project.master_effects.audacity(project.rate)?,
        format,
    )?;
    if let Some(warp) = &project.time_warp {
        time_track(writer, warp, cancel)?;
    }
    Ok(())
}

fn track_attributes(writer: &mut Document, plan: &AudioPlan<'_>, channel: usize) -> Result<()> {
    let track = plan.track;
    writer.attrs([
        ("name", Text(&track.name)),
        ("channel", Int(channel as i32)),
        (
            "linked",
            Int(if plan.channels == 2 && channel == 0 {
                3
            } else {
                0
            }),
        ),
        ("height", Int(150)),
        ("rate", Number(f64::from(plan.rate))),
        ("sampleformat", Long(FLOAT32)),
        ("mute", Bool(track.mute)),
        ("solo", Bool(track.solo)),
        ("gain", Number(plan.gain)),
        ("pan", Number(plan.pan)),
    ])?;
    writer.color(track.color)
}

fn clip_element(
    writer: &mut Document,
    clip: &Clip,
    session: &Session,
    blocks: &mut SampleBlocks<'_>,
    channel: usize,
    format: u8,
    cancel: &AtomicBool,
) -> Result<()> {
    check_cancel(cancel)?;
    let audio = source(session, clip.source)?;
    writer.element("waveclip", |writer| {
        clip_attributes(writer, clip, audio, session.project.clock.bpm, format)?;
        sequence(
            writer,
            audio,
            blocks.channel(clip.source, audio, channel)?,
            cancel,
        )?;
        envelope(writer, clip, cancel)?;
        for cut in &*clip.cuts {
            clip_element(
                writer,
                &cut.nested(clip)?,
                session,
                blocks,
                channel,
                format,
                cancel,
            )?;
        }
        Ok(())
    })
}

fn clip_attributes(
    writer: &mut Document,
    clip: &Clip,
    audio: &Audio,
    bpm: f64,
    format: u8,
) -> Result<()> {
    let mut timing = clip.tempo;
    if format == 3 {
        timing.anchor = crate::Anchor::Stretch;
        timing.playback = None;
    }
    let manual = clip.stretch / timing.factor(bpm);
    if !manual.is_finite() || manual <= 0. {
        return Err("Clip tempo is outside the range Audacity can represent".into());
    }
    let trim_left = clip.offset * clip.stretch;
    let full_duration = audio.frames() as f64 / f64::from(audio.rate) * clip.stretch;
    let trim_right = (full_duration - trim_left - clip.duration).max(0.);
    writer.attrs([
        ("name", Text(&clip.name)),
        ("offset", Number(clip.start - trim_left)),
        ("trimLeft", Number(trim_left)),
        ("trimRight", Number(trim_right)),
        ("centShift", Int(clip.cents as i32)),
        (
            "pitchAndSpeedPreset",
            Long((clip.pitch_mode == crate::PitchMode::Voice).into()),
        ),
        ("clipStretchRatio", Number(manual)),
    ])?;
    if let Some(raw) = timing.source {
        writer.attrs([("rawAudioTempo", Number(raw))])?;
    } else if format == 3 {
        writer.attrs([("rawAudioTempo", Number(0.))])?;
    }
    if format == 4 {
        if let Some(playback) = timing.playback {
            writer.attrs([("clipTempo", Number(playback))])?;
        }
        writer.attrs([
            (
                "clipStretchToMatchTempo",
                Bool(timing.anchor == crate::Anchor::Stretch),
            ),
            ("groupId", Long(clip.group.map_or(-1, |id| id as i32))),
        ])?;
    }
    writer.color(clip.color)
}

fn sequence(
    writer: &mut Document,
    audio: &Audio,
    blocks: &[BlockRef],
    cancel: &AtomicBool,
) -> Result<()> {
    writer.element("sequence", |writer| {
        writer.attrs([
            ("maxsamples", Size(BLOCK_FRAMES as u32)),
            ("sampleformat", Size(FLOAT32 as u32)),
            ("effectivesampleformat", Size(FLOAT32 as u32)),
            ("numsamples", LongLong(audio.frames() as i64)),
        ])?;
        for block in blocks {
            check_cancel(cancel)?;
            writer.element("waveblock", |writer| {
                writer.attrs([
                    ("start", LongLong(block.start as i64)),
                    ("length", LongLong(block.frames as i64)),
                    ("blockid", LongLong(block.row)),
                ])
            })?;
        }
        Ok(())
    })
}

fn envelope(writer: &mut Document, clip: &Clip, cancel: &AtomicBool) -> Result<()> {
    let curve = &clip.envelope.points;
    let constant = curve.is_empty() && clip.gain != 1.;
    writer.element("envelope", |writer| {
        writer.attrs([("numpoints", Size(curve.len() as u32 + u32::from(constant)))])?;
        let gain = f64::from(clip.gain);
        if constant {
            control_point(writer, 0., gain)?;
        }
        for point in curve {
            check_cancel(cancel)?;
            control_point(
                writer,
                point.time * clip.stretch,
                f64::from(point.value) * gain,
            )?;
        }
        Ok(())
    })
}

fn control_point(writer: &mut Document, time: f64, gain: f64) -> Result<()> {
    writer.element("controlpoint", |writer| {
        writer.attrs([("t", Number(time)), ("val", Number(gain))])
    })
}

struct Lane<'a> {
    name: &'a str,
    after: usize,
    labels: Vec<&'a Label>,
}

fn label_lanes<'a>(project: &'a Project, cancel: &AtomicBool) -> Result<Vec<Lane<'a>>> {
    let mut indices = HashMap::new();
    let mut lanes = Vec::new();
    for track in &project.label_tracks {
        indices.insert(LabelLane::Track(track.id), lanes.len());
        lanes.push(Lane {
            name: &track.name,
            after: track.after,
            labels: vec![],
        });
    }
    for label in &project.labels {
        check_cancel(cancel)?;
        let index = match indices.get(&label.lane) {
            Some(&i) => i,
            None => {
                let i = lanes.len();
                indices.insert(label.lane.clone(), i);
                lanes.push(Lane {
                    name: project.lane_name(&label.lane),
                    after: project.tracks.len(),
                    labels: vec![],
                });
                i
            }
        };
        lanes[index].labels.push(label);
    }
    if lanes.len() > crate::MAX_TRACKS {
        return Err("Too many label tracks for an Audacity copy".into());
    }
    lanes.sort_by_key(|l| l.after);
    Ok(lanes)
}

fn label_track(writer: &mut Document, mut lane: Lane<'_>, cancel: &AtomicBool) -> Result<()> {
    lane.labels.sort_by(|a, b| a.start.total_cmp(&b.start));
    writer.element("labeltrack", |writer| {
        writer.attrs([
            ("name", Text(lane.name)),
            ("height", Int(73)),
            ("numlabels", Int(lane.labels.len() as i32)),
        ])?;
        for label in lane.labels {
            check_cancel(cancel)?;
            writer.element("label", |writer| {
                writer.attrs([
                    ("t", Number(label.start)),
                    ("t1", Number(label.end)),
                    ("title", Text(&label.title)),
                ])?;
                for (name, value) in ["selLow", "selHigh"].into_iter().zip(label.band) {
                    if let Some(hz) = value {
                        writer.attrs([(name, Number(hz))])?;
                    }
                }
                Ok(())
            })?;
        }
        Ok(())
    })
}

enum Field<'a> {
    Text(&'a str),
    Int(i32),
    Bool(bool),
    Long(i32),
    LongLong(i64),
    Size(u32),
    Number(f64),
}

impl Field<'_> {
    fn tag(&self) -> u8 {
        match self {
            Text(_) => 3,
            Int(_) => 4,
            Bool(_) => 5,
            Long(_) => 6,
            LongLong(_) => 7,
            Size(_) => 8,
            Number(_) => 10,
        }
    }

    fn len(&self) -> usize {
        match self {
            Text(value) => 4 + value.len(),
            Int(_) | Long(_) | Size(_) => 4,
            Bool(_) => 1,
            LongLong(_) => 8,
            Number(_) => 12,
        }
    }

    fn append(self, output: &mut Vec<u8>) {
        match self {
            Text(value) => {
                output.extend_from_slice(&(value.len() as u32).to_le_bytes());
                output.extend_from_slice(value.as_bytes());
            }
            Int(value) | Long(value) => output.extend_from_slice(&value.to_le_bytes()),
            Bool(value) => output.push(u8::from(value)),
            LongLong(value) => output.extend_from_slice(&value.to_le_bytes()),
            Size(value) => output.extend_from_slice(&value.to_le_bytes()),
            Number(value) => {
                output.extend_from_slice(&value.to_le_bytes());
                output.extend_from_slice(&12_i32.to_le_bytes());
            }
        }
    }
}

struct Document {
    names: HashMap<&'static str, u16>,
    dictionary: Vec<u8>,
    body: Vec<u8>,
    nodes: usize,
}

impl Document {
    fn new() -> Self {
        Self {
            names: HashMap::new(),
            dictionary: vec![0, 1], // Character-size record, UTF-8.
            body: Vec::new(),
            nodes: 0,
        }
    }

    fn name(&mut self, name: &'static str) -> u16 {
        let next = self.names.len() as u16;
        *self.names.entry(name).or_insert_with(|| {
            self.dictionary.push(15);
            self.dictionary.extend_from_slice(&next.to_le_bytes());
            self.dictionary
                .extend_from_slice(&(name.len() as u16).to_le_bytes());
            self.dictionary.extend_from_slice(name.as_bytes());
            next
        })
    }

    fn reserve(&self, bytes: usize) -> Result<()> {
        if self
            .body
            .len()
            .saturating_add(self.dictionary.len())
            .saturating_add(bytes)
            > crate::audacity::DOCUMENT_LIMIT
        {
            return Err("Audacity copy document exceeds the 24 MiB limit".into());
        }
        Ok(())
    }

    fn element(
        &mut self,
        name: &'static str,
        f: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        self.nodes += 1;
        if self.nodes > crate::audacity::MAX_NODES {
            return Err("Audacity copy has too many document nodes".into());
        }
        let id = self.name(name).to_le_bytes();
        self.reserve(3)?;
        self.body.push(1);
        self.body.extend_from_slice(&id);
        f(self)?;
        self.reserve(3)?;
        self.body.push(2);
        self.body.extend_from_slice(&id);
        Ok(())
    }

    fn attrs<'a>(
        &mut self,
        pairs: impl IntoIterator<Item = (&'static str, Field<'a>)>,
    ) -> Result<()> {
        for (name, value) in pairs {
            let id = self.name(name).to_le_bytes();
            self.reserve(3 + value.len())?;
            self.body.push(value.tag());
            self.body.extend_from_slice(&id);
            value.append(&mut self.body);
        }
        Ok(())
    }

    fn color(&mut self, color: Option<[u8; 3]>) -> Result<()> {
        if let Some([r, g, b]) = color {
            self.attrs([("color", Text(&format!("#{r:02x}{g:02x}{b:02x}")))])?;
        }
        Ok(())
    }
}
