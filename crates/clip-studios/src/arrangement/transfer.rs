//! Local timeline clipboard. Never replace the user's system clipboard with
//! a private project payload, and never interpret external paste data as one.
use super::Studio;
use clip_timeline::Section;
use egui::{Context, Event, Key, Modifiers, Ui};

#[derive(Clone, Copy)]
pub(super) enum Transfer {
    Copy,
    Cut,
    Paste(bool),
    Duplicate(bool),
    Delete,
}
impl Transfer {
    pub fn shortcut(ctx: &Context) -> Option<Self> {
        ctx.input_mut(|i| {
            let linked = i.modifiers.shift;
            let cmd = Modifiers::COMMAND;
            let mods = if linked { cmd | Modifiers::SHIFT } else { cmd };
            let keys = [
                (mods, Key::D, Self::Duplicate(linked)),
                (mods, Key::V, Self::Paste(linked)),
                (cmd, Key::C, Self::Copy),
                (cmd, Key::X, Self::Cut),
                (Modifiers::NONE, Key::Delete, Self::Delete),
                (Modifiers::NONE, Key::Backspace, Self::Delete),
            ];
            keys.into_iter()
                .find_map(|(m, k, cmd)| i.consume_key(m, k).then_some(cmd))
                .or_else(|| {
                    i.events.iter().find_map(|event| match event {
                        Event::Copy => Some(Self::Copy),
                        Event::Cut => Some(Self::Cut),
                        Event::Paste(_) => Some(Self::Paste(linked)),
                        _ => None,
                    })
                })
        })
    }
}

impl Studio {
    pub(super) fn transfer_menu(&mut self, ui: &mut Ui) {
        for (name, shortcut, action) in [
            ("Copy", "Ctrl+C", Transfer::Copy),
            ("Cut", "Ctrl+X", Transfer::Cut),
            ("Paste at playhead", "Ctrl+V", Transfer::Paste(false)),
            (
                "Paste with linked audio",
                "Ctrl+Shift+V",
                Transfer::Paste(true),
            ),
            ("Duplicate", "Ctrl+D", Transfer::Duplicate(false)),
            (
                "Duplicate with linked audio",
                "Ctrl+Shift+D",
                Transfer::Duplicate(true),
            ),
            ("Delete", "Del", Transfer::Delete),
        ] {
            let available = if matches!(action, Transfer::Paste(_)) {
                self.clipboard.is_some()
            } else {
                self.selection.is_some() || self.clip.is_some()
            };
            if ui
                .add_enabled(available, egui::Button::new(name).shortcut_text(shortcut))
                .clicked()
            {
                self.transfer(action);
                ui.close();
            }
        }
        ui.small("Drag the ruler to include every track. Linked regions share gain, pitch and source envelope. Notes remain independent.");
    }
    fn section(&self) -> Option<Section> {
        if let Some((a, b)) = self.selection {
            Section::range(self.doc.snapshot(), a..b)
        } else {
            Section::clip(self.doc.snapshot(), self.clip?)
        }
    }
    pub(super) fn transfer(&mut self, action: Transfer) {
        if self.drag.is_some() {
            return;
        }
        match action {
            Transfer::Duplicate(linked) => self.duplicate(linked),
            Transfer::Paste(linked) => {
                if let Some(section) = self.clipboard.clone() {
                    let dest = self.track.filter(|&id| {
                        self.doc
                            .project()
                            .track(id)
                            .is_some_and(|t| t.kind == clip_timeline::Kind::Audio)
                    });
                    self.paste(&section, self.cursor, linked, dest);
                }
            }
            Transfer::Cut | Transfer::Copy | Transfer::Delete => {
                let Some(section) = self.section() else {
                    return;
                };
                if !matches!(action, Transfer::Copy) {
                    match section.cut() {
                        Ok(session) => self.doc.replace(session),
                        Err(e) => {
                            self.warning = Some(e);
                            return;
                        }
                    }
                    self.clip = None;
                    if let Some((start, _)) = self.selection.take() {
                        self.seek(start);
                    }
                }
                if !matches!(action, Transfer::Delete) {
                    self.status = format!(
                        "Copied {:.3} s to the timeline clipboard",
                        section.duration()
                    );
                    self.clipboard = Some(section);
                }
            }
        }
    }
    pub(super) fn duplicate(&mut self, linked: bool) {
        if let Some((_, at)) = self.selection
            && let Some(section) = self.section()
        {
            self.paste(&section, at, linked, None);
        } else if let Some(id) = self.clip
            && let Some(c) = self.doc.project().clip(id)
        {
            let to = c.end();
            self.clip = self.doc.edit().project.duplicate(id, to, linked);
        }
    }
    fn paste(&mut self, section: &Section, at: f64, linked: bool, target: Option<u64>) {
        match section.paste(self.doc.session(), at, linked, target) {
            Ok(paste) => {
                self.doc.replace(paste.session);
                if section.is_region() {
                    self.clip = paste.clips.first().copied();
                    self.selection = None;
                } else {
                    self.clip = None;
                    self.selection = Some((at, at + section.duration()));
                }
                self.warning = None;
                self.status = format!("Pasted {:.3} s", section.duration());
            }
            Err(e) => self.warning = Some(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clip_timeline::{Kind, Note};
    fn arrange() -> Studio {
        let mut s = Studio::blank(".".into());
        let p = &mut s.doc.edit().project;
        let id = p
            .tracks
            .iter()
            .find(|t| t.kind == Kind::Instrument)
            .unwrap()
            .id;
        let n = Note::new(p.allocate(), 0., 2., 62, 0.75);
        p.track_mut(id).unwrap().sequence.notes.push(n);
        s.doc.finish().unwrap();
        s.selection = Some((0.5, 1.));
        s
    }
    #[test]
    fn a_cut_and_two_pastes_form_three_independent_history_steps() {
        let mut s = arrange();
        s.transfer(Transfer::Cut);
        assert_eq!(s.cursor, 0.5);
        assert_eq!(s.doc.project().tracks[1].sequence.notes[0].end(), 1.);
        s.doc.finish().unwrap();
        for at in [2., 3.] {
            s.seek(at);
            s.transfer(Transfer::Paste(false));
            assert_eq!(s.selection, Some((at, at + 0.5)));
            s.doc.finish().unwrap();
        }
        assert_eq!(s.doc.project().tracks[1].sequence.notes.len(), 3);
        s.doc.undo();
        assert_eq!(s.doc.project().tracks[1].sequence.notes.len(), 2);
        s.doc.undo();
        assert_eq!(s.doc.project().tracks[1].sequence.notes.len(), 1);
        s.doc.undo();
        assert_eq!(s.doc.project().tracks[1].sequence.notes[0].end(), 2.);
    }

    #[test]
    fn duplicate_rotates_the_range_to_continue_the_pattern() {
        let mut s = arrange();
        for _ in 0..3 {
            s.duplicate(false);
            s.doc.finish().unwrap();
        }
        assert_eq!(s.selection, Some((2., 2.5)));
        let notes = &s.doc.project().tracks[1].sequence.notes;
        assert_eq!(notes.len(), 4);
        assert_eq!(notes[3].end(), 5.);
    }
}
