//! Canvas and cue-sheet playback. A seek replaces the output with a bounded
//! read, so dragging or closing the viewer never waits for the audio device.
use super::*;
use audio_preview::AudioDecoder;
use rodio::Player;

enum Output {
    Playing(Player),
    Seeking(Task<Result<Box<AudioDecoder>, String>>),
}

pub(super) struct Track {
    output: Output,
    timeline: Option<(Duration, FileSource)>,
    offset: Duration,
    pub paused: bool,
}

pub(super) fn decode(file: File, token: &AtomicBool) -> Result<AudioDecoder, String> {
    let input = little_clip_core::audio::audio_input_from_file(file, token)?;
    audio_preview::decode_audio_source(input.stream).map_err(|e| e.to_string())
}

impl Track {
    pub fn new(player: Player, decoder: AudioDecoder, selection: AudioSelection) -> Self {
        let timeline = match selection {
            AudioSelection::Whole(source) => {
                let duration = decoder.total_duration();
                player.append(decoder);
                duration.map(|length| (length, source))
            }
            AudioSelection::Chapter(limit) => {
                if let Some(length) = limit {
                    player.append(decoder.take_duration(length));
                } else {
                    player.append(decoder);
                }
                None
            }
        };
        Self {
            output: Output::Playing(player),
            timeline,
            offset: Duration::ZERO,
            paused: false,
        }
    }

    pub fn duration(&self) -> Option<Duration> {
        self.timeline.as_ref().map(|(duration, _)| *duration)
    }

    pub fn position(&self) -> Duration {
        match &self.output {
            Output::Playing(player) => self.offset.saturating_add(player.get_pos()),
            Output::Seeking(_) => self.offset,
        }
    }

    pub fn toggle_pause(&mut self) {
        self.paused = !self.paused;
        if let Output::Playing(player) = &self.output {
            if self.paused {
                player.pause();
            } else {
                player.play();
            }
        }
    }

    pub fn seek(&mut self, root: &Arc<DocumentResources>, name: &str, position: Duration) {
        let Some((length, expected)) = &self.timeline else {
            return;
        };
        let position = position.min(*length);
        self.offset = position;
        let expected = expected.clone();
        let root = root.clone();
        let name = name.to_owned();
        self.output = Output::Seeking(Task::start(
            &VIDEOS,
            Duration::from_secs(15),
            move |token| {
                let file = root.open_reference(&name).map_err(|e| e.to_string())?;
                if FileSource::capture_file(&file)? != expected {
                    return Err("Audio changed. Reopen it before seeking.".into());
                }
                let mut decoder = decode(file, token)?;
                if !position.is_zero() {
                    decoder.try_seek(position).map_err(|e| e.to_string())?;
                }
                let current = root.open_reference(&name).map_err(|e| e.to_string())?;
                if FileSource::capture_file(&current)? != expected {
                    return Err("Audio changed while seeking.".into());
                }
                Ok(Box::new(decoder))
            },
        ));
    }

    pub fn poll(
        &mut self,
        ctx: &egui::Context,
        create: fn() -> Option<Player>,
    ) -> Result<bool, String> {
        match &self.output {
            Output::Seeking(task) => {
                let Some(result) = task.poll() else {
                    ctx.request_repaint_after(Duration::from_millis(16));
                    return Ok(true);
                };
                let decoder = result.map_err(|e| e.to_string())??;
                let player = create().ok_or("No audio output device available")?;
                if self.paused {
                    player.pause();
                }
                player.append(*decoder);
                self.output = Output::Playing(player);
            }
            Output::Playing(player) if player.empty() => return Ok(false),
            Output::Playing(_) => {}
        }
        if !self.paused {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::atomic::Ordering, time::Instant};

    #[test]
    fn scrubbing_replaces_pending_reads_and_preserves_pause_and_identity() {
        let (dir, path) = little_clip_core::audio::test_support::generate_fixture_wav("seek", 0.5);
        let root = Arc::new(DocumentResources::in_directory(dir.path()).unwrap());
        let name = "seek.wav";
        let Input::Audio(decoder, selection) =
            open(&root, name, None, &AtomicBool::new(false)).unwrap()
        else {
            panic!("expected audio")
        };
        let (player, _undrained) = Player::new();
        let mut track = Track::new(player, *decoder, selection);
        track.toggle_pause();
        track.seek(&root, name, Duration::from_millis(50));
        let Output::Seeking(first) = &track.output else {
            panic!("expected a pending seek")
        };
        let cancelled = first.token.clone();
        track.seek(&root, name, Duration::from_millis(250));
        assert!(cancelled.load(Ordering::Acquire));
        let ctx = egui::Context::default();
        let wait = |track: &mut Track| -> Result<(), String> {
            let deadline = Instant::now() + Duration::from_secs(5);
            while matches!(track.output, Output::Seeking(_)) {
                assert!(track.poll(&ctx, || Some(Player::new().0))?);
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(1));
            }
            Ok(())
        };
        wait(&mut track).unwrap();
        assert_eq!(track.position(), Duration::from_millis(250));
        assert!(matches!(&track.output, Output::Playing(p) if p.is_paused() && !p.empty()));
        track.toggle_pause();
        assert!(matches!(&track.output, Output::Playing(p) if !p.is_paused()));

        let replacement = dir.path().join("new.wav");
        std::fs::copy(&path, &replacement).unwrap();
        std::fs::rename(replacement, path).unwrap();
        track.seek(&root, name, Duration::ZERO);
        assert!(wait(&mut track).unwrap_err().contains("Audio changed"));
    }
}
