//! Only homogeneous, single-insert gestures qualify for an incremental
//! update. Undo, cancellation and concurrent edits restore a validated plan.
use super::{Edit, Focus, Source, SourceChange, Studio, find};
use crate::arrangement::Plan;
use clip_timeline::mix::Adjustment;

pub(super) struct Live {
    base: u64,
    latest: u64,
    change: Adjustment,
}

impl Live {
    fn same_control(&self, v: &Adjustment) -> bool {
        self.change.track == v.track
            && self.change.slot == v.slot
            && self.change.source.as_ref().map(|v| v.0) == v.source.as_ref().map(|v| v.0)
    }
    fn can_monitor(&self) -> bool {
        !matches!(self.change.source, Some((_, Source::Envelope(_))))
    }
}

impl Studio {
    fn incremental(&self, (track, slot): Focus, edit: &Edit) -> Option<Live> {
        if self.player.is_none() && self.live.monitoring().is_none() {
            return None;
        }
        let rack = find(self.doc.project(), track)?;
        if edit.key != rack.key {
            return None;
        }
        let source = match &edit.source {
            None => None,
            Some(SourceChange::Edit(i, s)) => Some((*i, s.clone())),
            _ => return None,
        };
        let change = Adjustment {
            track,
            slot,
            source,
            item: edit.item.clone(),
        };
        let before = self.doc.id();
        let base = if self.doc.editing() {
            let prev = self.fx.drag.as_ref()?;
            if prev.latest != before || !prev.same_control(&change) {
                return None;
            }
            prev.base
        } else {
            before
        };
        Some(Live {
            base,
            latest: before,
            change,
        })
    }
    pub(super) fn edit_live(&mut self, focus: Focus, edit: Edit) {
        let live = self.incremental(focus, &edit);
        self.apply_fx(focus, edit);
        let Some(mut gesture) = live else {
            return;
        };
        gesture.latest = self.doc.id();
        if gesture.base == self.playing_revision
            && let Some(player) = &self.player
        {
            player.adjust(None, gesture.change.clone());
        }
        if gesture.can_monitor()
            && let Some(m) = self.live.monitor_at(gesture.base)
        {
            m.adjust(None, gesture.change.clone());
        }
        self.fx.drag = Some(gesture);
    }

    pub(in crate::arrangement) fn finish_effects(&mut self) {
        let Some(gesture) = self.fx.drag.take() else {
            return;
        };
        // A rejected gesture, or one returning to its exact start value,
        // can leave the last preview audible despite an unchanged revision.
        let revision = self.doc.id();
        if revision != gesture.latest {
            if revision == gesture.base {
                self.refresh_playback();
            }
            return;
        }
        if self.playing_revision == gesture.base
            && let Some(p) = &self.player
        {
            self.playing_revision = revision;
            p.adjust(Some(self.plan()), gesture.change.clone());
        }
        if gesture.can_monitor() && self.live.monitor_at(gesture.base).is_some() {
            let plan = Plan::input(self.doc.snapshot(), self.runtime.clone(), self.cursor);
            self.live
                .commit_insert(gesture.base, revision, plan, gesture.change);
        }
    }
}
