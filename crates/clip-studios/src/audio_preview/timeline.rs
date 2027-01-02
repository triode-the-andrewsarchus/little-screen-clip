//! The small editor retains its selection, undo history and source lifetime.
//! Only a snapshot of the audible edits crosses into the timeline.
use super::{AudioEditSnapshot, AudioPreviewState, export::AudioRenderMode, session_edit};
use crate::arrangement::{
    handoff::{Position, Source, Take},
    input::decode,
};
use crate::file_source::FileSource;
use egui::Ui;
use std::{io::Seek, path::PathBuf, sync::atomic::AtomicBool};

pub(super) fn action(ui: &mut Ui, ready: bool, exists: bool, stems: bool) -> Option<bool> {
    let hint = if stems {
        "Open each separated stem on its own track"
    } else {
        "Arrange a copy of the current audio and edits on a timeline"
    };
    if exists {
        ui.add_enabled_ui(ready, |ui| {
            ui.menu_button("Timeline", |ui| {
                if ui.button("Resume timeline").clicked() {
                    ui.close();
                    return Some(false);
                }
                if ui.button("Add as new take").on_hover_text(hint).clicked() {
                    ui.close();
                    return Some(true);
                }
                None
            })
            .inner
            .flatten()
        })
        .inner
    } else {
        ui.add_enabled(ready, egui::Button::new("Timeline"))
            .on_hover_text(hint)
            .clicked()
            .then_some(true)
    }
}

struct Input {
    name: String,
    source: AudioEditSnapshot,
    bake: Option<(String, AudioRenderMode)>,
    mute: bool,
}

impl Input {
    fn capture(editor: &AudioPreviewState, name: String, mute: bool) -> Self {
        let bake = (!editor.region_edits().is_empty()).then(|| editor.editor_render_filter());
        Self {
            name,
            source: editor.edit_snapshot(),
            bake,
            mute,
        }
    }
    fn read(&self, cancel: &AtomicBool) -> Result<(Take, FileSource), String> {
        let check = &self.source.read_check;
        let path = &self.source.path;
        let expected = self.source.file_source.as_ref();
        let (audio, gain, observed) = if let Some((filter, mode)) = &self.bake {
            let mut copy = session_edit::render_session_file(
                path,
                expected,
                check,
                filter.clone(),
                *mode,
                cancel,
            )?;
            copy.staging
                .as_file_mut()
                .rewind()
                .map_err(|e| e.to_string())?;
            (decode(copy.staging.as_file(), cancel)?, 1., copy.observed)
        } else {
            let (file, observed) = check.open(path, expected, cancel)?;
            let audio = decode(&file, cancel)?;
            observed.check_file(&file)?;
            let gain = 10f32.powf(self.source.track_gain_db / 20.);
            (audio, gain, observed)
        };
        Ok((
            Take {
                name: self.name.clone(),
                audio,
                mute: self.mute,
                gain,
            },
            observed,
        ))
    }
}

fn prepare(inputs: Vec<Input>, cancel: &AtomicBool) -> Result<Source, String> {
    let mut takes = Vec::with_capacity(inputs.len());
    let mut originals = vec![];
    for input in inputs {
        let (take, observed) = input.read(cancel)?;
        originals.push((input.source.read_check, observed));
        takes.push(take);
    }
    for (check, file) in originals {
        check.validate(cancel)?;
        file.check()?;
    }
    Ok(Source::Audio(takes))
}

impl AudioPreviewState {
    pub(super) fn open_timeline(&mut self, stems: bool, add: bool, cursor: f32) {
        self.pause();
        self.pause_group_playback();
        if !add {
            self.timeline.resume();
            return;
        }
        let name = std::path::Path::new(&self.title)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&self.title);
        let pos = Position {
            directory: PathBuf::from(&self.save_destination_dir),
            name: name.to_owned(),
            cursor,
            range: self.active_selection_range(),
        };
        let inputs = if stems {
            self.stem_separation
                .stems
                .iter()
                .map(|stem| Input::capture(&stem.preview, stem.name.clone(), stem.muted))
                .collect()
        } else {
            vec![Input::capture(self, name.to_owned(), false)]
        };
        self.timeline
            .start(pos, move |cancel| prepare(inputs, cancel));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_preview::tests::write_stereo_pcm_fixture;
    #[test]
    fn transfers_stems_at_source_rates_with_individual_gains_and_rechecks_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let make = |name: &str, rate, mute| {
            let file = dir.path().join(format!("{name}.wav"));
            write_stereo_pcm_fixture(&file, &[4096; 512], &[-8192; 512], rate);
            let mut s = AudioPreviewState::new(file.clone(), name.into())
                .with_file_source(FileSource::capture(&file).unwrap());
            s.track_gain_db = -6.;
            Input::capture(&s, name.into(), mute)
        };
        let a = make("Left", 44100, false);
        let b = make("Right", 48000, true);
        let old = b.source.clone();
        let Source::Audio(takes) = prepare(vec![a, b], &false.into()).unwrap() else {
            panic!()
        };
        assert_eq!(takes.len(), 2);
        assert_eq!((takes[0].audio.rate, takes[1].audio.rate), (44100, 48000));
        assert!(takes[1].mute);
        assert!((takes[0].gain - 0.5011872).abs() < 1e-5);
        let mut frames = [0.; 3];
        takes[0].audio.read(1, 0, &mut frames).unwrap();
        assert_eq!(frames, [-0.25; 3]);
        let mut stale = make("Right", 16000, false);
        stale.source = old;
        assert!(stale.read(&false.into()).is_err());
    }
    #[test]
    fn region_gain_is_applied_once_and_never_changes_original_media() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.wav");
        write_stereo_pcm_fixture(&path, &[8192; 8000], &[8192; 8000], 8000);
        let original = std::fs::read(&path).unwrap();
        let mut s = AudioPreviewState::new(path.clone(), "A".into());
        s.duration_sec = 1.;
        s.track_gain_db = -3.;
        s.selection = Some((0., 1.));
        s.single_region_gain_db = -3.;
        let input = Input::capture(&s, "A".into(), false);
        let (take, _) = input.read(&false.into()).unwrap();
        let mut sample = [0.];
        take.audio.read(0, 4096, &mut sample).unwrap();
        assert_eq!(take.gain, 1.);
        assert!((sample[0] - 0.125297).abs() < 0.0005, "{sample:?}");
        assert_eq!(original, std::fs::read(path).unwrap());
    }
}
