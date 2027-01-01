//! Canvas owns one explicitly requested player. Closing it or changing the
//! selection drops the loader, the audio output or the GStreamer session.
mod audio;
use super::*;
use crate::{
    audio_preview,
    file_manager::{
        media,
        video_playback::{AudioMode, Session, Span},
    },
};
use clip_file_formats::reference::TrackSpan;
use rodio::Source;

enum AudioSelection {
    Whole(FileSource),
    Chapter(Option<Duration>),
}

enum Input {
    Audio(Box<audio_preview::AudioDecoder>, AudioSelection),
    Video(Box<media::VideoMetadata>),
}

enum State {
    Opening(Task<Result<Input, String>>),
    Audio(Box<audio::Track>),
    Video(Box<Session>),
    Error(String),
}

pub(in crate::file_manager) struct Playback {
    pub name: String,
    sources: Arc<DocumentResources>,
    state: State,
}

fn open(
    sources: &DocumentResources,
    name: &str,
    span: Option<TrackSpan>,
    token: &AtomicBool,
) -> Result<Input, String> {
    let file = sources.open_reference(name).map_err(|e| e.to_string())?;
    if little_clip_core::audio::is_audio_input(Path::new(name), &file) {
        let source = FileSource::capture_file(&file)?;
        let mut decoder = audio::decode(file, token)?;
        let selection = if let Some(span) = span {
            let duration = decoder.total_duration();
            let end = match (span.end, duration) {
                (Some(end), Some(duration)) => Some(end.min(duration)),
                (end, duration) => end.or(duration),
            };
            if end.is_some_and(|end| end <= span.start) {
                return Err("Cue track starts outside its audio file".into());
            }
            if !span.start.is_zero() {
                decoder.try_seek(span.start).map_err(|e| e.to_string())?;
            }
            AudioSelection::Chapter(end.map(|end| end - span.start))
        } else {
            AudioSelection::Whole(source)
        };
        return Ok(Input::Audio(Box::new(decoder), selection));
    }
    if span.is_some() {
        return Err("Cue track requires a supported audio file".into());
    }
    let path = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
    let metadata = media::inspect_video_header(&path, token)?;
    media::validate_video_dimensions(metadata.dimensions)?;
    metadata.source.check_file(&file)?;
    Ok(Input::Video(Box::new(metadata)))
}

impl Input {
    fn play(self, ctx: &egui::Context) -> State {
        match self {
            Self::Audio(decoder, selection) => {
                let Some(player) = crate::ui_ext::new_shared_audio_player() else {
                    return State::Error("No audio output device available".into());
                };
                State::Audio(Box::new(audio::Track::new(player, *decoder, selection)))
            }
            Self::Video(meta) => State::Video(Box::new(Session::new(
                &meta,
                Span::From(0),
                AudioMode::Audible,
                1280,
                ctx.clone(),
                Default::default(),
                Default::default(),
            ))),
        }
    }
}

impl Playback {
    pub fn start(name: &str, sources: Arc<DocumentResources>) -> Self {
        Self::start_span(name, sources, None)
    }
    pub fn start_span(
        name: &str,
        sources: Arc<DocumentResources>,
        span: Option<TrackSpan>,
    ) -> Self {
        let key = name.to_owned();
        let root = sources.clone();
        let task = Task::start(&VIDEOS, Duration::from_secs(15), move |token| {
            open(&root, &key, span, token)
        });
        Self {
            name: name.to_owned(),
            sources,
            state: State::Opening(task),
        }
    }
    pub fn texture(&self) -> Option<&TextureHandle> {
        if let State::Video(session) = &self.state {
            session.texture.as_ref()
        } else {
            None
        }
    }
    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        match &mut self.state {
            State::Opening(task) => {
                if let Some(result) = task.poll() {
                    self.state = match result {
                        Ok(Ok(input)) => input.play(ctx),
                        Ok(Err(error)) => State::Error(error),
                        Err(error) => State::Error(error.to_string()),
                    };
                }
                ctx.request_repaint_after(Duration::from_millis(16));
            }
            State::Video(video) => {
                video.poll(ctx);
                if let Some(error) = video.error.take() {
                    self.state = State::Error(error);
                } else if video.ended {
                    return false;
                }
            }
            State::Audio(track) => match track.poll(ctx, crate::ui_ext::new_shared_audio_player) {
                Ok(active) => return active,
                Err(error) => self.state = State::Error(error),
            },
            State::Error(_) => {}
        }
        true
    }
    pub(in crate::file_manager::canvas) fn scrub(&mut self, ui: &mut Ui, rect: Rect) {
        let State::Audio(track) = &mut self.state else {
            return;
        };
        let Some(duration) = track.duration() else {
            return;
        };
        let response = ui.interact(
            rect,
            ui.scope_id().with("seek"),
            egui::Sense::click_and_drag(),
        );
        if (response.clicked() || response.dragged())
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let t = ((pointer.x - rect.left()) / rect.width()).clamp(0., 1.);
            if t.is_finite() {
                track.seek(&self.sources, &self.name, duration.mul_f32(t));
                ui.ctx().request_repaint();
            }
        }
        let ratio =
            (track.position().as_secs_f32() / duration.as_secs_f32().max(0.001)).clamp(0., 1.);
        ui.painter_at(rect).vline(
            rect.left() + rect.width() * ratio,
            rect.y_range(),
            egui::Stroke::new(2., ui.visuals().text_color()),
        );
    }
    pub fn controls(&mut self, ui: &mut Ui) {
        match &mut self.state {
            State::Opening(_) => {
                ui.spinner();
            }
            State::Audio(track) => {
                if ui
                    .button(if track.paused { "Resume" } else { "Pause" })
                    .clicked()
                {
                    track.toggle_pause();
                }
                if let Some(length) = track.duration() {
                    let mut position = track.position().as_secs_f32();
                    if ui
                        .add(
                            egui::Slider::new(&mut position, 0.0..=length.as_secs_f32())
                                .suffix(" s"),
                        )
                        .changed()
                        && let Ok(position) = Duration::try_from_secs_f32(position)
                    {
                        track.seek(&self.sources, &self.name, position);
                        ui.ctx().request_repaint();
                    }
                }
            }
            State::Video(video) => {
                if ui
                    .button(if video.playing() { "Pause" } else { "Resume" })
                    .clicked()
                {
                    video.set_playing(!video.playing());
                }
                let mut position = video.position_ms;
                if ui
                    .add(egui::Slider::new(&mut position, 0..=video.duration_ms).show_value(false))
                    .changed()
                {
                    video.seek(position);
                }
            }
            State::Error(error) => {
                ui.weak(error.as_str());
            }
        }
    }
}

impl Assets {
    pub(in crate::file_manager::canvas) fn tick_player(
        &mut self,
        ctx: &egui::Context,
        selected: Option<&str>,
    ) {
        if let Some(player) = &mut self.player
            && (selected != Some(&player.name) || !player.poll(ctx))
        {
            self.player = None;
        }
    }

    pub(in crate::file_manager::canvas) fn play_button(
        &mut self,
        ui: &mut Ui,
        name: &str,
        overlay: Option<Rect>,
    ) {
        let Some(sources) = self.sources.as_ref() else {
            return;
        };
        match Kind::of(name) {
            Some(Kind::Video) if !self.cards.contains_key(name) => {}
            Some(Kind::Card)
                if little_clip_core::audio::is_audio_path(Path::new(name))
                    || matches!(self.cards.get(name), Some(cards::Card::Wave(..))) => {}
            _ => return,
        }
        let active = self.player.as_ref().is_some_and(|p| p.name == name);
        let text = if active { "Stop" } else { "Play" };
        let button = match overlay {
            Some(rect) => ui.put(rect, egui::Button::new(text)),
            None => ui.button(text),
        };
        if button.clicked() {
            self.player = (!active).then(|| Playback::start(name, sources.root.clone()));
        }
        if overlay.is_none()
            && let Some(player) = self.player.as_mut().filter(|p| p.name == name)
        {
            player.controls(ui);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_playback_opens_confined_video_and_decodes_audio() {
        let (dir, _) = little_clip_core::audio::test_support::generate_fixture_wav("sound", 0.25);
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../little-clip-core/tests/fixtures/video/playback-colors.mp4"),
            dir.path().join("movie.mp4"),
        )
        .unwrap();
        let sources = DocumentResources::in_directory(dir.path()).unwrap();
        let token = AtomicBool::new(false);
        let Input::Video(video) = open(&sources, "movie.mp4", None, &token).unwrap() else {
            panic!("wrong media type")
        };
        assert!(video.duration_ms > 0);
        let Input::Audio(mut decoder, _) = open(&sources, "sound.wav", None, &token).unwrap()
        else {
            panic!("wrong media type")
        };
        assert!(decoder.next().is_some());
        assert!(open(&sources, "../sound.wav", None, &token).is_err());
        assert!(open(&sources, "movie.mp4", None, &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn prepared_audio_projects_a_canvas_waveform_and_plays_confined_pcm() {
        use crate::file_manager::canvas::cards::{self, Card, Output};

        let dir = tempfile::tempdir().unwrap();
        let sources = DocumentResources::in_directory(dir.path()).unwrap();
        let token = AtomicBool::new(false);
        for (fixture, name, rate) in [
            ("tones.dff", "tones.dff", 352_800),
            ("tones.au", "tones.snd", 22_050),
            ("tones.amr", "tones.amr", 8_000),
            ("tones.dts", "tones.dts", 48_000),
        ] {
            std::fs::copy(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../little-clip-core/tests/fixtures/audio")
                    .join(fixture),
                dir.path().join(name),
            )
            .unwrap();
            let mut file = sources.open_reference(name).unwrap();
            assert!(cards::accepts(Path::new(name)));
            assert!(
                matches!(
                    cards::load(&mut file, name, 128, &token, None),
                    Some(Output::Card(Card::Wave(peaks, _))) if peaks.iter().any(|peak| *peak > 0.05)
                ),
                "{name}"
            );
            let Input::Audio(mut decoder, _) = open(&sources, name, None, &token).unwrap() else {
                panic!("{name}: wrong media type")
            };
            assert_eq!(decoder.sample_rate().get(), rate);
            decoder.try_seek(Duration::from_millis(20)).unwrap();
            assert!(
                decoder.take(1000).any(|sample| sample.abs() > 0.05),
                "{name}"
            );
        }
    }

    #[test]
    fn cue_playback_uses_the_selected_chapter_and_its_confined_source() {
        let (dir, _) = little_clip_core::audio::test_support::generate_fixture_wav("sound", 1.0);
        let sources = DocumentResources::in_directory(dir.path()).unwrap();
        let token = AtomicBool::new(false);
        let span = TrackSpan {
            start: Duration::from_millis(200),
            end: Some(Duration::from_millis(400)),
        };
        let Input::Audio(decoder, AudioSelection::Chapter(Some(duration))) =
            open(&sources, "sound.wav", Some(span), &token).unwrap()
        else {
            panic!("expected a bounded audio chapter")
        };
        assert_eq!(duration, Duration::from_millis(200));
        let samples = duration.as_secs_f32()
            * decoder.sample_rate().get() as f32
            * f32::from(decoder.channels().get());
        assert!(((*decoder).take_duration(duration).count() as f32 - samples).abs() < 10.0);
        assert!(open(&sources, "../sound.wav", Some(span), &token).is_err());
    }
}
