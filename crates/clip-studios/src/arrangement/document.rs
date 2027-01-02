//! Snapshot only on the first mutation in a gesture. Audio pages and frozen
//! device state are shared between revisions, playback, undo and exports.
use clip_timeline::{Id, Project, Session};
use std::{collections::VecDeque, sync::Arc};

#[derive(Clone)]
struct Revision {
    id: u64,
    data: Arc<Session>,
}

pub(super) struct Document {
    current: Revision,
    undo: VecDeque<Revision>,
    redo: Vec<Revision>,
    gesture: Option<Revision>,
    next: u64,
    pub saved: u64,
}

impl Document {
    pub fn new(session: Session) -> Self {
        Self {
            current: Revision {
                id: 1,
                data: Arc::new(session),
            },
            undo: VecDeque::new(),
            redo: vec![],
            gesture: None,
            next: 2,
            saved: 1,
        }
    }
    pub fn session(&self) -> &Session {
        &self.current.data
    }
    pub fn snapshot(&self) -> Arc<Session> {
        self.current.data.clone()
    }
    pub fn project(&self) -> &Project {
        &self.session().project
    }
    pub fn id(&self) -> u64 {
        self.current.id
    }
    pub fn editing(&self) -> bool {
        self.gesture.is_some()
    }
    pub fn dirty(&self) -> bool {
        self.id() != self.saved
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn begin(&mut self) {
        self.gesture.get_or_insert_with(|| self.current.clone());
        self.current.id = self.next;
        self.next += 1;
    }
    /// A whole gesture is one undo step. Prepared revisions can be moved
    /// in without a second copy of all the prior note and clip metadata.
    pub fn replace(&mut self, next: Session) {
        self.begin();
        self.current.data = Arc::new(next);
    }
    pub fn edit(&mut self) -> &mut Session {
        self.begin();
        Arc::make_mut(&mut self.current.data)
    }
    pub fn track(&mut self, id: Id) -> Option<&mut clip_timeline::Track> {
        self.edit().project.track_mut(id)
    }
    pub fn cancel(&mut self) {
        if let Some(old) = self.gesture.take() {
            self.current = old;
        }
    }
    pub fn finish(&mut self) -> Result<(), String> {
        let Some(old) = self.gesture.take() else {
            return Ok(());
        };
        if self.project() == &old.data.project {
            self.current = old;
            return Ok(());
        }
        let session = Arc::make_mut(&mut self.current.data);
        let used = session.project.media_ids();
        session.media.retain(|id, _| used.contains(id));
        if let Err(e) = session.validate() {
            self.current = old;
            return Err(e);
        }
        self.redo.clear();
        self.undo.push_back(old);
        // Keep small edits cheap and cap the amount of metadata retained for
        // high-density sessions. Large media are held once and released with
        // the last revision that still references them.
        let p = self.project();
        let items = p
            .tracks
            .iter()
            .map(|t| t.clips.len() + t.sequence.notes.len() + t.volume.points.len())
            .sum::<usize>()
            + p.labels.len();
        let limit = (300_000 / items.max(1)).clamp(3, 96);
        self.undo.drain(..self.undo.len().saturating_sub(limit));
        Ok(())
    }
    pub fn undo(&mut self) {
        if self.gesture.is_some() {
            self.cancel();
        } else if let Some(old) = self.undo.pop_back() {
            self.redo.push(std::mem::replace(&mut self.current, old));
        }
    }
    pub fn redo(&mut self) {
        if self.gesture.is_none()
            && let Some(next) = self.redo.pop()
        {
            self.undo
                .push_back(std::mem::replace(&mut self.current, next));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clip_timeline::Kind;
    #[test]
    fn grouping_undo_save_during_edit_and_validation() {
        let mut s = Session::new("New", 48000);
        let bus = s.project.add_track(Kind::Bus, "Room");
        let mut doc = Document::new(s);
        let initial = doc.snapshot();
        for i in 0..5 {
            doc.track(bus).unwrap().gain = i as f32;
        }
        doc.finish().unwrap();
        assert_ne!(initial.project.tracks[0].gain, 4.);
        doc.saved = doc.id();
        doc.undo();
        assert!(!doc.can_undo() && doc.dirty());
        doc.redo();
        assert!(!doc.dirty());
        doc.track(bus).unwrap().output = Some(bus);
        assert!(doc.finish().is_err());
        assert_eq!(doc.project().track(bus).unwrap().output, None);
        assert!(!doc.dirty());
    }
}
