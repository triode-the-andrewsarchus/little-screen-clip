//! ARA output is ordinary timeline audio. The separate original and opaque
//! document remain inert across save/load. Splits share the same render.
use crate::{Audio, Id, Project, Session};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RegionRender {
    pub original: Id,
    pub name: String,
    pub fingerprint: String,
    pub archive: Arc<str>,
    pub first: u32,
    pub frames: u32,
    pub position: i64,
    pub tempo: f64,
}

impl Project {
    pub fn render_for(&self, source: Id) -> Option<&RegionRender> {
        self.renders.get(&source)
    }

    pub(crate) fn validate_renders(&self) -> Result<(), String> {
        for (&id, info) in &self.renders {
            if !self.allocated(id)
                || !self.allocated(info.original)
                || self.renders.contains_key(&info.original)
                || info.frames == 0
                || info.name.len() > 1024
                || info.fingerprint.len() != 64
                || !info.fingerprint.bytes().all(|v| v.is_ascii_hexdigit())
                || info.archive.is_empty()
                || info.archive.len() > 5_592_408
                || !(1.0..=1000.).contains(&info.tempo)
            {
                return Err("Invalid ARA render metadata".into());
            }
        }
        Ok(())
    }
    pub(crate) fn retain_renders(&mut self) {
        if !self.renders.is_empty() {
            let used = self.media_ids();
            self.renders.retain(|id, _| used.contains(id));
        }
    }
    pub fn remove_render(&mut self, clip: Id) -> Result<(), String> {
        let source = self.clip(clip).ok_or("Missing region")?.source;
        let dry = self
            .render_for(source)
            .ok_or("This region has no ARA processing")?
            .original;
        let c = self.clip_mut(clip).unwrap();
        c.source = dry;
        c.link = None;
        Ok(())
    }
}

impl Session {
    pub fn release_unused_media(&mut self) {
        let used = self.project.media_ids();
        self.project.renders.retain(|id, _| used.contains(id));
        self.media.retain(|id, _| used.contains(id));
    }
    pub(crate) fn validate_render_media(&self) -> Result<(), String> {
        for (key, render) in &self.project.renders {
            let source = self
                .media
                .get(&render.original)
                .ok_or("Missing ARA original audio")?;
            let audio = self.media.get(key).ok_or("Missing ARA rendered audio")?;
            if source.rate != audio.rate
                || source.frames() != audio.frames()
                || source.channels() != audio.channels()
                || u64::from(render.first) + u64::from(render.frames) > audio.frames()
            {
                return Err("ARA render does not match its original".into());
            }
        }
        Ok(())
    }
    /// Both sources use the original sample coordinates, so all existing
    /// fades, source envelopes and edits remain valid after a substitution.
    pub fn apply_render(
        &mut self,
        clip: Id,
        info: RegionRender,
        output: Audio,
    ) -> Result<(), String> {
        let mut staged = self.clone();
        let p = &mut staged.project;
        let source = p.clip(clip).ok_or("Missing region")?.source;
        if p.render_for(source).map_or(source, |r| r.original) != info.original {
            return Err("The region source changed".into());
        }
        let new = p.allocate();
        let c = p.clip_mut(clip).unwrap();
        c.source = new;
        c.link = None;
        p.renders.insert(new, info);
        staged.media.insert(new, Arc::new(output));
        staged.release_unused_media();
        staged.validate()?;
        *self = staged;
        Ok(())
    }
}
