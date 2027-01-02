use super::{Block, ClockedRender, Reader};
use crate::arrangement::ports::{OutputLease, Packets};
use clip_timeline::{Id, Session, performance::Output};
use rtrb::Producer;
use std::sync::{Arc, Weak};

pub(super) struct Send {
    track: Id,
    lease: OutputLease,
    queued: Producer<Packets>,
    session: Weak<Session>,
    output: Output,
}
impl Send {
    pub fn open(
        track: Id,
        lease: OutputLease,
        rate: u32,
        reader: &mut Reader,
    ) -> Result<Self, String> {
        let (stamps, queued) = lease.attach(rate)?;
        reader.stamps = Some(stamps);
        Ok(Self {
            track,
            lease,
            queued,
            session: Weak::new(),
            output: Output::default(),
        })
    }
    pub fn prepare(&mut self, playback: &ClockedRender, block: &Block) -> Result<(), String> {
        if self.queued.is_abandoned() {
            return Ok(());
        }
        let session = &playback.plan.session;
        if self.session.as_ptr() != Arc::as_ptr(session) {
            let p = &session.project;
            let mut next = match p
                .track(self.track)
                .filter(|_| playback.renderer.audible(self.track))
            {
                Some(t) => Output::timed(t, &p.clock, playback.rate, p.playback_warp())?,
                None => Output::default(),
            };
            next.resume(&self.output);
            self.output = next;
            self.session = Arc::downgrade(session);
        }
        let events = self
            .output
            .block(block.wall, block.count, self.lease.sysex_allowed())?;
        self.queued.push(events).map_err(|_| {
            "MIDI output cannot keep up. Playback stopped to release held notes.".into()
        })
    }
}
