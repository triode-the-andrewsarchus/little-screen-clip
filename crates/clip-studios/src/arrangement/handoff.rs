//! Keep the source editor and the timeline independent. Closing a lifted
//! timeline returns to the original view without replacing either history.
use super::Studio;
use clip_timeline::{Audio, Kind, Project, Session};
use egui::{Context, Ui};
use little_clip_core::{BackgroundJobs, jobs::task::Task, palette::AppPalette};
use std::{path::PathBuf, sync::atomic::AtomicBool, time::Duration};

pub(crate) struct Take {
    pub audio: Audio,
    pub name: String,
    pub gain: f32,
    pub mute: bool,
}

pub(crate) enum Source {
    Audio(Vec<Take>),
    Midi(Box<Project>),
}
pub(crate) struct Position {
    pub directory: PathBuf,
    pub name: String,
    pub cursor: f32,
    pub range: Option<(f32, f32)>,
}

#[derive(Default)]
pub(crate) struct Handoff {
    active: bool,
    studio: Option<Box<Studio>>,
    loading: Option<(Position, Task<Result<Source, String>>)>,
    error: Option<String>,
}

impl Handoff {
    pub fn exists(&self) -> bool {
        self.studio.is_some()
    }
    pub fn dirty(&self) -> bool {
        self.studio
            .as_ref()
            .is_some_and(|s| s.has_unsaved_changes())
    }
    pub fn pending(&self) -> bool {
        self.studio.as_ref().is_some_and(|s| s.writes_pending())
    }
    pub fn stop(&mut self) {
        if let Some(studio) = self.studio.as_mut() {
            studio.stop();
        }
    }
    pub fn resume(&mut self) {
        self.active = self.exists();
    }
    pub fn start(
        &mut self,
        pos: Position,
        load: impl FnOnce(&AtomicBool) -> Result<Source, String> + Send + 'static,
    ) {
        self.loading = Some((pos, Task::start_unbounded(BackgroundJobs::global(), load)));
        self.error = None;
    }
    pub fn tick(&mut self, ctx: &Context) {
        if let Some((_, job)) = &self.loading {
            if let Some(result) = job.poll() {
                let (position, _) = self.loading.take().unwrap();
                let loaded = result
                    .map_err(|e| e.to_string())
                    .and_then(|r| r)
                    .and_then(|source| self.install(position, source));
                self.error = loaded.err();
            }
            ctx.request_repaint_after(Duration::from_millis(20));
        }
        if let Some(studio) = self.studio.as_mut()
            && (self.active || studio.writes_pending())
        {
            studio.tick(ctx);
        }
    }
    pub fn show(&mut self, ui: &mut Ui, palette: &AppPalette) -> bool {
        if self.active
            && let Some(studio) = self.studio.as_mut()
        {
            let mut back = false;
            studio.render(ui, palette, &mut back);
            if back && !studio.writes_pending() {
                studio.stop();
                self.active = false;
            }
            return true;
        }
        if self.loading.is_some() || self.error.is_some() {
            let response =
                egui::Modal::new(ui.make_persistent_id("prepare-timeline")).show(ui.ctx(), |ui| {
                    if let Some(e) = &self.error {
                        ui.heading("Couldn’t open timeline");
                        ui.label(e);
                        if ui.button("Return").clicked() {
                            ui.close();
                        }
                    } else {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Preparing tracks…");
                        });
                        if ui.button("Cancel").clicked() {
                            ui.close();
                        }
                    }
                });
            if response.should_close() {
                self.loading = None;
                self.error = None;
            }
            return true;
        }
        false
    }
    fn install(&mut self, pos: Position, source: Source) -> Result<(), String> {
        if let Some(studio) = &mut self.studio {
            let Source::Audio(takes) = source else {
                return Err("Already editing this MIDI project".into());
            };
            insert_takes(studio.doc.edit(), takes);
            studio.doc.finish()?;
            studio.track = studio.doc.project().tracks.last().map(|t| t.id);
            studio.clip = None;
            studio.view.fit = true;
            studio.status = "Added new take at the start of the timeline".into();
        } else {
            self.studio = Some(Box::new(first_session(pos, source)?));
        }
        self.active = true;
        Ok(())
    }
}

fn first_session(pos: Position, source: Source) -> Result<Studio, String> {
    let (s, back) = match source {
        Source::Audio(takes) => {
            let rate = takes.first().ok_or("No audio tracks")?.audio.rate;
            let mut s = Session::new(&pos.name, rate);
            insert_takes(&mut s, takes);
            (s, "‹ Audio")
        }
        Source::Midi(project) => (
            Session {
                project: *project,
                media: Default::default(),
            },
            "‹ MIDI",
        ),
    };
    s.validate()?;
    let mut studio = Studio::new(s, None, Some(pos.directory));
    studio.return_to = Some(back);
    if let Some(id) = studio
        .doc
        .project()
        .tracks
        .iter()
        .find(|t| t.kind == Kind::Instrument && !t.sequence.notes.is_empty())
        .map(|t| t.id)
    {
        studio.open_roll(id);
    }
    let end = studio.doc.project().end();
    studio.selection = pos
        .range
        .map(|(x, y)| (x.min(y).max(0.) as f64, (x.max(y) as f64).min(end)))
        .filter(|(a, b)| a < b);
    studio.seek((pos.cursor as f64).clamp(0., end));
    Ok(studio)
}

fn insert_takes(session: &mut Session, takes: Vec<Take>) {
    for t in takes {
        session.append(t.audio, &t.name, 0., None);
        if let Some(row) = session.project.tracks.last_mut() {
            row.gain = t.gain;
            row.mute = t.mute;
            row.pan_law = clip_timeline::PanLaw::Balance;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn take() -> Source {
        Source::Audio(vec![Take {
            audio: Audio::planar(1000, vec![vec![0.1; 5000]]).unwrap(),
            name: "take".into(),
            gain: 0.8,
            mute: false,
        }])
    }
    #[test]
    fn retains_view_and_history_across_a_second_handoff() {
        let mut origin = Handoff::default();
        let pos = || Position {
            directory: "/tmp".into(),
            name: "session".into(),
            cursor: 0.25,
            range: Some((1.5, 0.1)),
        };
        origin.install(pos(), take()).unwrap();
        let s = origin.studio.as_mut().unwrap();
        assert_eq!(s.cursor, 0.25);
        assert_eq!(s.selection, Some((0.1f32 as f64, 1.5)));
        s.doc.edit().project.tracks[0].name = "original".into();
        s.doc.finish().unwrap();
        origin.install(pos(), take()).unwrap();
        assert!(origin.dirty());
        let s = origin.studio.as_mut().unwrap();
        assert_eq!(s.doc.session().media.len(), 2);
        s.doc.undo();
        assert_eq!(s.doc.project().tracks.len(), 1);
        assert_eq!(s.doc.project().tracks[0].name, "original");
        s.doc.undo();
        assert!(!origin.dirty());
    }
}
