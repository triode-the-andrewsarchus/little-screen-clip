//! All admission, decoding and sampling belongs to loading workers. Imports
//! become part of the portable project. No file references from a project
//! are resolved when an instrument or effect is missing.
use crate::file_source::{FileSource, ReadCheck};
use clip_timeline::{Audio, Id, Kind, Layer, Project, Session, midi, native};
use rodio::Source;
use std::{
    fs::File,
    io::Read,
    os::unix::fs::FileExt,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub fn project_path(path: &Path) -> bool {
    path.extension().is_some_and(|e| {
        ["aup", "aup3", "aup4", native::EXT]
            .iter()
            .any(|ext| e.eq_ignore_ascii_case(ext))
    })
}

pub struct Opened {
    pub session: Session,
    pub source: FileSource,
}

pub fn open(
    path: &Path,
    check: &ReadCheck,
    scope: little_clip_core::eda::CompanionScope,
    cancel: &AtomicBool,
) -> Result<Opened, String> {
    if scope == little_clip_core::eda::CompanionScope::SourceOnly
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("aup"))
    {
        return Err(
            "Extract the legacy project and its data directory before opening the timeline.".into(),
        );
    }
    let (file, source) = check.open(path, None, cancel)?;
    let session = if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(native::EXT))
    {
        let pinned = file.try_clone().map_err(|e| e.to_string())?;
        native::load(
            source.observed_size(),
            move |at, dst| pinned.read_exact_at(dst, at).map_err(|e| e.to_string()),
            cancel,
        )?
    } else {
        clip_file_formats::audacity::open_checked(path, Some(&source), check, cancel)?
    };
    source.check_file(&file)?;
    check.validate(cancel)?;
    Ok(Opened { session, source })
}

pub(super) enum Import {
    Recording(String, Audio),
    Midi(Box<Project>),
    Tuning(String, Vec<f64>),
}

#[derive(Clone, Copy)]
pub(super) enum Target {
    Tracks { time: f64, row: Option<Id> },
    Pad { track: Id, key: u8 },
}

impl Import {
    pub fn read(path: &Path, cancel: &AtomicBool) -> Result<Self, String> {
        let (file, source) = ReadCheck::default().open(path, None, cancel)?;
        let name = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let mut signature = [0; 4];
        let imported = if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("scl"))
        {
            if source.observed_size() > 1024 * 1024 {
                return Err("Scala file exceeds 1 MiB".into());
            }
            let mut bytes = vec![];
            (&file)
                .take(1024 * 1024)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            let (name, scale) = clip_file_formats::inspection::visual::intervals(&bytes, cancel)?;
            Self::Tuning(name, scale.cents)
        } else if file.read_exact_at(&mut signature, 0).is_ok() && &signature == b"MThd" {
            let mut data = vec![];
            (&file)
                .take(32 * 1024 * 1024 + 1)
                .read_to_end(&mut data)
                .map_err(|e| e.to_string())?;
            if data.len() > 32 * 1024 * 1024 {
                return Err("MIDI import exceeds 32 MiB".into());
            }
            Self::Midi(Box::new(midi::import(&data, &name, cancel)?))
        } else {
            Self::Recording(name, decode(&file, cancel)?)
        };
        source.check_file(&file)?;
        Ok(imported)
    }

    pub fn install(self, s: &mut Session, target: Target) -> Result<Id, String> {
        match (self, target) {
            (Self::Tuning(name, cents), Target::Tracks { row: Some(id), .. }) => {
                let t = s
                    .project
                    .track_mut(id)
                    .filter(|t| t.kind == Kind::Instrument)
                    .ok_or("Select an instrument track before loading a tuning")?;
                let tuning = clip_timeline::Tuning {
                    name,
                    cents,
                    ..t.sequence.tuning.clone()
                };
                if !tuning.valid() {
                    return Err("This tuning needs a positive period and playable intervals".into());
                }
                t.sequence.scale.root = tuning.root;
                t.sequence.scale.degrees.clear();
                t.sequence.tuning = tuning;
                Ok(id)
            }
            (Self::Tuning(..), _) => {
                Err("Select an instrument track before loading a tuning".into())
            }
            (Self::Recording(name, audio), Target::Pad { track, key }) => {
                let source = s.project.allocate();
                let layer = Layer::pad(s.project.allocate(), source, name, key);
                let t = s
                    .project
                    .track_mut(track)
                    .filter(|t| t.kind == Kind::Instrument)
                    .ok_or("Select an instrument first")?;
                t.sequence.layers.push(layer);
                s.media.insert(source, Arc::new(audio));
                Ok(track)
            }
            (Self::Recording(name, audio), Target::Tracks { time, row }) => {
                let clip = s.append(audio, &name, time, row);
                s.project
                    .tracks
                    .iter()
                    .find(|t| t.clips.last().is_some_and(|c| c.id == clip))
                    .map(|t| t.id)
                    .ok_or_else(|| "Missing audio destination".into())
            }
            (Self::Midi(p), Target::Tracks { time, .. }) => insert_notes(&mut s.project, *p, time),
            (Self::Midi(_), _) => {
                Err("Drop audio onto a pad. Import MIDI into the arrangement.".into())
            }
        }
    }
}

fn insert_notes(p: &mut Project, incoming: Project, at: f64) -> Result<Id, String> {
    let empty = p
        .tracks
        .iter()
        .all(|t| t.sequence.is_empty() && t.clips.is_empty());
    if incoming.tracks.is_empty() {
        return Err("File contains no MIDI tracks".into());
    }
    if empty && at == 0. {
        p.clock = incoming.clock.clone();
    } else if p.clock != incoming.clock {
        p.warn("MIDI was placed by beat at this project's tempo.");
    }
    let origin = p.clock.beat(at);
    for mut l in incoming.labels {
        l.start = p.clock.seconds(origin + incoming.clock.beat(l.start));
        l.end = p.clock.seconds(origin + incoming.clock.beat(l.end));
        p.labels.push(l);
    }
    let index = p.tracks.len();
    for w in incoming.warnings {
        p.warn(w);
    }
    for mut track in incoming.tracks {
        track.id = p.allocate();
        for note in &mut track.sequence.notes {
            note.id = p.allocate();
            note.beat += origin;
        }
        for event in &mut track.sequence.events {
            event.beat += origin;
        }
        p.tracks.push(track);
    }
    Ok(p.tracks[index].id)
}

pub(crate) fn decode(file: &File, cancel: &AtomicBool) -> Result<Audio, String> {
    let reader = file.try_clone().map_err(|e| e.to_string())?;
    let mut decoder = crate::audio_preview::decode_audio_source(Box::new(reader))
        .map_err(|e| format!("Couldn't decode audio: {e}"))?;
    let rate = decoder.sample_rate().get();
    let channels = usize::from(decoder.channels().get());
    if channels > clip_timeline::MAX_CHANNELS {
        return Err("Too many input channels".into());
    }
    let mut planes = vec![Vec::new(); channels];
    let mut chunk = Vec::with_capacity(8192 * channels);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Import cancelled".into());
        }
        if decoder.sample_rate().get() != rate || usize::from(decoder.channels().get()) != channels
        {
            return Err("The stream changed format during import".into());
        }
        chunk.clear();
        chunk.extend(decoder.by_ref().take(8192 * channels));
        if chunk.is_empty() {
            break;
        }
        if !chunk.len().is_multiple_of(channels) {
            return Err("Incomplete interleaved sample frame".into());
        }
        if (planes[0].len() * channels + chunk.len()) > 128 * 1024 * 1024 {
            return Err("Audio import is limited to 512 MiB of decoded samples. Open a paged Audacity project for longer recordings.".into());
        }
        for (i, plane) in planes.iter_mut().enumerate() {
            plane.extend(chunk[i..].iter().copied().step_by(channels));
        }
    }
    Audio::planar(rate, planes)
}

#[cfg(test)]
mod tests {
    #[test]
    fn standalone_legacy_projects_never_consult_the_neighborhood() {
        let result = super::open(
            std::path::Path::new("absent.AUP"),
            &Default::default(),
            little_clip_core::eda::CompanionScope::SourceOnly,
            &Default::default(),
        );
        assert!(matches!(result,Err(error) if error.contains("data directory")));
    }
}
