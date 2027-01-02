//! Never update an Audacity database in place. Build an independent database
//! in a private staging directory, then install it like any other new export.
use super::signal::{Mode, Runtime};
use crate::file_source::{self, FileSource};
use clip_timeline::{
    Session,
    audacity::write,
    midi, native,
    wave::{self, Depth},
};
use little_clip_core::{jobs::task::AcceptedWrite, kernel_interface::pin_content_directory};
use std::{
    fs::File,
    io::{self, Write},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Format {
    #[default]
    Project,
    Audacity(u8),
    Wav(Depth),
    Midi,
}

impl Format {
    pub const CHOICES: [Self; 7] = [
        Self::Project,
        Self::Audacity(4),
        Self::Audacity(3),
        Self::Wav(Depth::Pcm24),
        Self::Wav(Depth::Float32),
        Self::Wav(Depth::Pcm16),
        Self::Midi,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Project => "Timeline project",
            Self::Audacity(4) => "Audacity 4",
            Self::Audacity(_) => "Audacity 3",
            Self::Wav(Depth::Pcm24) => "WAV · 24 bit",
            Self::Wav(Depth::Float32) => "WAV · float",
            Self::Wav(Depth::Pcm16) => "WAV · 16 bit",
            Self::Midi => "Standard MIDI",
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            Self::Project => native::EXT,
            Self::Audacity(4) => "aup4",
            Self::Audacity(_) => "aup3",
            Self::Wav(_) => "wav",
            Self::Midi => "mid",
        }
    }
}

pub(super) struct Destination {
    pub path: PathBuf,
    pub format: Format,
    pub replace: Option<FileSource>,
    pub range: Option<(f64, f64)>,
    pub rate: u32,
}
pub(super) struct Saved {
    pub source: FileSource,
    pub status: String,
}
pub(super) struct Pending {
    pub job: AcceptedWrite<Result<Saved, String>>,
    pub project_revision: Option<u64>,
    pub progress: Arc<AtomicU64>,
}

impl Destination {
    pub fn start(self, session: Arc<Session>, revision: u64, runtime: Runtime) -> Pending {
        let project_revision = (self.format == Format::Project).then_some(revision);
        let progress = Arc::new(AtomicU64::default());
        let worker = progress.clone();
        let job = AcceptedWrite::start(crate::desktop_ipc::mutation_jobs(), move || {
            self.save(&session, &worker, &runtime)
        });
        Pending {
            job,
            project_revision,
            progress,
        }
    }

    fn destination(
        &self,
    ) -> Result<
        (
            PathBuf,
            little_clip_core::kernel_interface::PinnedContentDir,
        ),
        String,
    > {
        let filename = self.path.file_name().ok_or("Enter a filename")?;
        if !self
            .path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(self.format.ext()))
        {
            return Err(format!("Use a .{} filename", self.format.ext()));
        }
        let parent = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| std::path::Path::new("."));
        let held = pin_content_directory(parent).map_err(io_error)?;
        let path = std::fs::read_link(held.anchor())
            .map_err(io_error)?
            .join(filename);
        Ok((path, held))
    }
    fn save(
        &self,
        session: &Session,
        progress: &AtomicU64,
        runtime: &Runtime,
    ) -> Result<Saved, String> {
        let (path, held) = self.destination()?;
        let cancel = AtomicBool::new(false);
        let mut detail = String::new();
        let encode = |file: &mut File| match self.format {
            Format::Project => native::save(session, file, &cancel),
            Format::Midi => file
                .write_all(&midi::export(&session.project, &cancel)?)
                .map_err(io_error),
            Format::Audacity(version) => database(file, session, version, &cancel),
            Format::Wav(depth) => {
                detail = self.bounce(session, runtime, depth, file, progress)?;
                Ok(())
            }
        };
        let source = if let Some(previous) = &self.replace {
            if previous.path() != path || self.format != Format::Project {
                return Err("Use Save As for a new destination".into());
            }
            previous.write_stream_in(&path, &held, encode)?
        } else {
            let installed = file_source::write_new_file_in(&path, &held, encode)?;
            FileSource::capture_file(&installed)?
        };
        let notices =
            !session.project.warnings.is_empty() || !session.project.offline_effects.is_empty();
        let status = match self.format {
            Format::Audacity(_) if notices => "Saved copy with source notices · See Timeline",
            _ => "Saved",
        };
        Ok(Saved {
            status: format!("{status} {}{detail}", source.path().display()),
            source,
        })
    }
    fn bounce(
        &self,
        session: &Session,
        runtime: &Runtime,
        depth: Depth,
        file: &mut File,
        progress: &AtomicU64,
    ) -> Result<String, String> {
        let cancel = AtomicBool::new(false);
        let a = self.range.map_or_else(|| session.project.start(), |r| r.0);
        let mut mix = runtime.renderer(
            session.clone(),
            self.rate,
            a,
            Mode::Bounce,
            Default::default(),
        )?;
        let end = self.range.map_or_else(
            || mix.end_frame(),
            |(_, b)| (b * self.rate as f64).round() as i64,
        );
        let frames = end.saturating_sub(mix.frame()).max(0) as u64;
        if frames == 0 {
            return Err("Select a nonempty range or add audio or notes".into());
        }
        let levels = wave::export(&mut mix, frames, depth, file, &cancel, |done| {
            progress.store(done * 100 / frames, Ordering::Relaxed)
        })?;
        mix.finish(&cancel)?;
        let peak = 20. * levels.peak.max(1e-6).log10();
        Ok(format!(
            " · {peak:.1} dBFS peak · {} samples over full scale",
            levels.over
        ))
    }
}

fn database(
    out: &mut File,
    session: &Session,
    version: u8,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(io_error)?;
    let file = tempfile::NamedTempFile::new_in(dir.path()).map_err(io_error)?;
    let mut db = rusqlite::Connection::open(file.path()).map_err(|e| e.to_string())?;
    write::write_copy(&mut db, session, version, cancel)?;
    db.close().map_err(|(_, e)| e.to_string())?;
    io::copy(&mut file.as_file(), out).map_err(io_error)?;
    Ok(())
}

fn io_error(e: io::Error) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrangement::input;
    #[test]
    fn saves_copies_and_bounces_without_clobbering_the_original() {
        let mut s = Session::new("Edits", 48000);
        s.append(
            clip_timeline::Audio::planar(44100, vec![vec![0.1; 4410]]).unwrap(),
            "Mono",
            0.,
            None,
        );
        s.project
            .warn("Hidden Audacity cut lines stay in the original project.");
        let scratch = tempfile::tempdir().unwrap();
        let progress = AtomicU64::default();
        for format in Format::CHOICES {
            let path = scratch
                .path()
                .join(format.name())
                .with_extension(format.ext());
            let dest = Destination {
                path: path.clone(),
                format,
                replace: None,
                rate: 48000,
                range: None,
            };
            let save = || dest.save(&s, &progress, &Runtime::default());
            let outcome = save().unwrap();
            assert_eq!(
                outcome.status.contains("source notices"),
                matches!(format, Format::Audacity(_))
            );
            let original = outcome.source;
            assert!(save().is_err());
            original.check().unwrap();
            if input::project_path(&path) {
                let read = input::open(
                    &path,
                    &Default::default(),
                    little_clip_core::eda::CompanionScope::Local,
                    &false.into(),
                )
                .unwrap();
                let project = &read.session.project;
                assert_eq!(project.tracks[0].clips[0].name, "Mono");
                assert!((project.end() - 0.1).abs() < 1e-6);
            } else if matches!(format, Format::Wav(_)) {
                let f = hound::WavReader::open(path).unwrap();
                assert_eq!(f.duration(), 4800);
            }
        }
    }
}
