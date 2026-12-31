//! Files previews one explicitly chosen track; playback never advances or repeats.
pub(super) mod preview;
mod selection;
mod spectrum;
use super::ui::music::MusicRange;
use little_clip_core::{BackgroundJobs, JobError, JobTicket};
use rodio::{Player, Source};
use std::{path::PathBuf, sync::mpsc, time::Duration};

type AudioDecoder = crate::audio_preview::AudioDecoder;
fn audio_file(path: &std::path::Path) -> Result<std::fs::File, String> {
    crate::file_source::open_regular_file(path, true).map_err(|e| e.to_string())
}
fn decode_file(path: &std::path::Path) -> Result<AudioDecoder, String> {
    let source = little_clip_core::audio::open_audio_input(
        path,
        &std::sync::atomic::AtomicBool::new(false),
    )?
    .stream;
    crate::audio_preview::decode_audio_source(source).map_err(|e| e.to_string())
}
// Seek the pinned decoder on the loader. Player::try_seek waits on the
// device callback, which might never run again after a backend error.
fn prepare(
    path: &std::path::Path,
    position: f32,
    range: Option<MusicRange>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Prepared, String> {
    let (file, source) = crate::file_source::ReadCheck::default().open(path, None, cancel)?;
    let input = little_clip_core::audio::audio_input_from_file(file, cancel)?;
    let mut decoder =
        crate::audio_preview::decode_audio_source(input.stream).map_err(|e| e.to_string())?;
    let (offset, limit) = if let Some(range) = range {
        let range = selection::snap(range)?;
        if source != range.source {
            return Err("Audio changed while opening the selection".into());
        }
        let start = range.start.min(range.end);
        let end = range.start.max(range.end);
        if end <= start {
            return Err("Select a non-empty audio range.".into());
        }
        (start, Some(Duration::from_secs_f32(end - start)))
    } else {
        let offset = decoder
            .total_duration()
            .map_or(position, |d| position.min(d.as_secs_f32()));
        (offset, None)
    };
    if offset > 0.0 {
        decoder
            .try_seek(Duration::try_from_secs_f32(offset).map_err(|e| e.to_string())?)
            .map_err(|e| format!("Cannot seek: {e}"))?;
    }
    source.check()?;
    if crate::file_source::FileSource::capture(path)? != source {
        return Err("Audio path changed while opening".into());
    }
    Ok(Prepared {
        audio: match limit {
            Some(length) => Box::new(decoder.take_duration(length)),
            None => Box::new(decoder),
        },
        offset,
    })
}
struct Prepared {
    audio: Box<dyn Source<Item = f32> + Send>,
    offset: f32,
}

struct CopyJob {
    ticket: JobTicket,
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    receiver: mpsc::Receiver<Result<Result<String, String>, JobError>>,
}
impl Drop for CopyJob {
    fn drop(&mut self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.ticket.cancel();
    }
}

#[derive(Default)]
pub(super) struct Music {
    current: Option<PathBuf>,
    player: Option<Player>,
    loading: Option<super::preview_job::Task<Result<Prepared, String>>>,
    source_guard: Option<super::search::SourceGuard>,
    pub error: Option<String>,
    copy_job: Option<CopyJob>,
    offset: f32,
    snapping: Option<selection::Snapping>,
}
impl Music {
    pub fn current(&self) -> Option<&PathBuf> {
        self.current.as_ref()
    }
    pub fn play(&mut self, path: &std::path::Path, guard: Option<super::search::SourceGuard>) {
        let same_source = match (&self.source_guard, &guard) {
            (Some(old), Some(new)) => old.same_observation(new),
            (None, None) => true,
            _ => false,
        };
        if self.current.as_deref() == Some(path) && same_source {
            return;
        }
        self.play_from(path.to_path_buf(), guard, 0.);
    }
    pub fn play_from(
        &mut self,
        path: PathBuf,
        guard: Option<super::search::SourceGuard>,
        time: f32,
    ) {
        if time.is_finite() {
            self.load(path, guard, time.max(0.), None);
        }
    }
    pub fn play_range(&mut self, range: MusicRange, guard: Option<super::search::SourceGuard>) {
        self.load(
            range.path.clone(),
            guard,
            range.start.min(range.end),
            Some(range),
        );
    }
    fn load(
        &mut self,
        path: PathBuf,
        guard: Option<super::search::SourceGuard>,
        offset: f32,
        range: Option<MusicRange>,
    ) {
        self.stop();
        self.error = None;
        self.offset = offset;
        self.current = Some(path.clone());
        self.source_guard = guard.clone();
        self.loading = Some(super::preview_job::Task::start(
            BackgroundJobs::global(),
            Duration::from_secs(30),
            move |cancel| {
                super::search::SourceGuard::read_checked(guard.as_ref(), cancel, || {
                    prepare(&path, offset, range, cancel)
                })
            },
        ));
    }

    pub fn tick(&mut self, ctx: &egui::Context, selection: &mut Option<MusicRange>) {
        self.tick_with_output(ctx, selection, |source| {
            let (player, queued) = Player::new();
            player.append(source);
            crate::ui_ext::connect_shared_audio_source(queued)?;
            Some(player)
        });
    }
    /// Uses the existing guarded streaming loader with the caller's output bus.
    pub(super) fn tick_with_output(
        &mut self,
        ctx: &egui::Context,
        selection: &mut Option<MusicRange>,
        mut output: impl FnMut(Box<dyn Source<Item = f32> + Send>) -> Option<Player>,
    ) {
        self.poll_selection(selection);
        if ctx.input(|input| input.pointer.any_released())
            && let Some(range) = selection.as_ref().filter(|range| !range.snapped).cloned()
        {
            self.snap_selection(range);
        }
        if let Some(result) = self
            .copy_job
            .as_ref()
            .and_then(|job| super::poll_job(&job.receiver))
        {
            self.copy_job = None;
            if let Err(error) = result {
                self.error = Some(error);
            }
        }
        if let Some(result) = self
            .loading
            .as_ref()
            .and_then(|loading| loading.poll())
            .map(|result| {
                result
                    .map_err(|error| error.to_string())
                    .and_then(|result| result)
            })
        {
            self.loading = None;
            match result {
                Ok(prepared) => {
                    self.offset = prepared.offset;
                    if let Some(player) = output(prepared.audio) {
                        player.play();
                        self.player = Some(player);
                    } else {
                        self.error = Some("No audio output device is available.".into());
                    }
                }
                Err(error) => {
                    self.error = Some(format!("Cannot play this track: {error}"));
                }
            }
        }
        if self.player.as_ref().is_some_and(|p| p.empty()) {
            self.stop();
        }
        if self.loading.is_some()
            || self.copy_job.is_some()
            || self.snapping.is_some()
            || self.playing()
        {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }
    pub fn playing(&self) -> bool {
        self.player
            .as_ref()
            .is_some_and(|p| !p.is_paused() && !p.empty())
    }
    pub fn busy(&self) -> bool {
        self.loading.is_some()
    }
    pub fn position(&self) -> f32 {
        self.offset
            + self
                .player
                .as_ref()
                .map_or(0., |p| p.get_pos().as_secs_f32())
    }
    pub fn stop(&mut self) {
        self.player = None;
        self.loading = None;
        self.current = None;
        self.source_guard = None;
        self.offset = 0.0;
    }

    pub fn copying(&self) -> bool {
        self.copy_job.is_some()
    }
    pub fn copy_range(&mut self, range: super::ui::music::MusicRange) {
        if self.copy_job.is_some() {
            return;
        }
        let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let token = cancelled.clone();
        let (ticket, receiver) =
            BackgroundJobs::global().submit(Duration::from_secs(120), move || {
                let range = selection::snap(range)?;
                crate::audio_preview::copy_file_audio_segment(
                    &range.path,
                    &range.source,
                    range.start,
                    range.end,
                    &token,
                )
            });
        self.copy_job = Some(CopyJob {
            ticket,
            cancelled,
            receiver,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_preview::test_support::generate_fixture_wav;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn waveform_seek_prepares_the_clicked_frame_and_keeps_ranges_bounded() {
        let (_dir, path) = generate_fixture_wav("seek", 0.5);
        let cancel = AtomicBool::new(false);
        let mut positioned = prepare(&path, 0.25, None, &cancel).unwrap();
        assert_eq!(positioned.offset, 0.25);
        let tail = positioned.audio.by_ref().count();
        assert!(
            tail.abs_diff(22_050) <= 2,
            "remaining stereo samples: {tail}"
        );
        let range = MusicRange {
            path: path.clone(),
            source: crate::file_source::FileSource::capture(&path).unwrap(),
            start: 0.375,
            end: 0.25,
            snapped: true,
            revision: 0,
        };
        let bounded = prepare(&path, 0., Some(range), &cancel).unwrap();
        assert_eq!(bounded.offset, 0.25);
        let samples = bounded.audio.count();
        assert!(samples.abs_diff(11_025) <= 3, "range samples: {samples}");
        assert!(prepare(&path, 0., None, &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn waveform_clicks_and_stop_never_wait_for_an_audio_callback() {
        let (finished, received) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let (_dir, path) = generate_fixture_wav("no-device-callback", 0.5);
            let ctx = egui::Context::default();
            let mut music = Music::default();
            let mut outputs = Vec::new();
            // Hold the mixer ends open without ever requesting a sample.
            // A synchronous Player seek would wait forever on this output.
            for position in [0.125, 0.25] {
                music.play_from(path.clone(), None, position);
                assert_eq!(music.position(), position);
                while music.busy() {
                    music.tick_with_output(&ctx, &mut None, |source| {
                        let (player, queue) = Player::new();
                        player.pause();
                        player.append(source);
                        outputs.push(queue);
                        Some(player)
                    });
                    std::thread::sleep(Duration::from_millis(1));
                }
                assert!(music.playing(), "{:?}", music.error);
                assert_eq!(music.position(), position);
            }
            assert_eq!(outputs.len(), 2);
            music.stop();
            assert!(music.current().is_none());
            assert!(!music.playing());
            finished.send(()).unwrap();
        });
        assert_eq!(received.recv_timeout(Duration::from_secs(5)), Ok(()));
        thread.join().unwrap();
    }
}
