//! A take keeps the player's input separately from the stereo result.
//! Only strike frames and changes to continuous controls need storage.
use super::*;
use std::{ops::Range, sync::atomic::AtomicUsize};

#[derive(Clone, Copy)]
struct Contact {
    action: Action,
    offset: f32,
    duplicate: bool,
}

// The scheduler can issue at most two hits alongside one live message.
#[derive(Default)]
pub(super) struct Contacts {
    hits: [Option<Contact>; 3],
    count: usize,
}

impl Contacts {
    pub(super) fn add(&mut self, action: Action, offset: f32, duplicate: bool) {
        if let Some(slot) = self.hits.get_mut(self.count) {
            *slot = Some(Contact {
                action,
                offset,
                duplicate,
            });
            self.count += 1;
        }
    }
}

#[derive(Clone, Copy)]
pub(in super::super) struct Gesture {
    pub frame: usize,
    play: Play,
    opening: f32,
    hits: [Option<Contact>; 3],
}

impl Engine {
    pub(super) fn gesture(&self) -> Gesture {
        Gesture {
            frame: 0,
            play: self.state.play,
            opening: self.state.kit.pieces[HAT].open,
            hits: self.contacts.hits,
        }
    }
}

impl Gesture {
    pub fn active(&self, previous: Option<&Self>) -> bool {
        self.hits[0].is_some()
            || previous.is_none_or(|g| g.opening != self.opening || g.play.grips != self.play.grips)
    }

    pub fn struck(&self) -> bool {
        self.hits[0].is_some()
    }
}

// A fresh renderer owns the playback. Kit edits stay live. The recorded
// direction and touch are local to each strike, never changes to the UI.
pub(in super::super) struct Replay {
    events: Vec<Gesture>,
    cursor: usize,
    frames: Range<usize>,
    position: Arc<AtomicUsize>,
    live: Option<(f32, [u8; N])>,
}

impl Replay {
    pub fn new(events: &[Gesture], frames: Range<usize>, position: Arc<AtomicUsize>) -> Self {
        let start = events.partition_point(|g| g.frame < frames.start);
        let end = events.partition_point(|g| g.frame < frames.end);
        Self {
            events: events[start..end].to_vec(),
            cursor: 0,
            frames,
            position,
            live: None,
        }
    }

    fn dispatch(&mut self, engine: &mut Engine, mut msg: Message) {
        // A live strike takes over. Mixer and tuning edits keep the
        // recorded gestures running under the new settings.
        if msg.action.is_some() || msg.setup.play.looping {
            self.frames.start = self.frames.end;
            self.live = None;
        } else if !self.frames.is_empty() {
            self.live = Some((msg.setup.kit.pieces[HAT].open, msg.setup.play.grips));
            if self.cursor > 0 {
                msg.setup.kit.pieces[HAT].open = engine.state.kit.pieces[HAT].open;
                msg.setup.play.grips = engine.state.play.grips;
            }
        }
        engine.change(msg);
    }

    fn finish(&mut self, engine: &mut Engine) {
        if let Some((opening, grips)) = self.live.take() {
            let mut setup = engine.state;
            setup.kit.pieces[HAT].open = opening;
            setup.play.grips = grips;
            engine.apply(setup, false);
        }
        self.frames.start = self.frames.end;
        self.position.store(usize::MAX, Relaxed);
    }

    pub(super) fn advance(&mut self, engine: &mut Engine, message: Option<Message>) {
        if self.frames.is_empty() && self.live.is_none() {
            if let Some(msg) = message {
                engine.change(msg);
            }
            return;
        }
        if let Some(msg) = message {
            self.dispatch(engine, msg);
        }
        if self.frames.is_empty() || Arc::strong_count(&self.position) == 1 {
            self.finish(engine);
            return;
        }
        self.live
            .get_or_insert((engine.state.kit.pieces[HAT].open, engine.state.play.grips));
        let frame = self.frames.start;
        self.frames.start += 1;
        self.position.store(self.frames.start, Relaxed);
        while let Some(&g) = self.events.get(self.cursor).filter(|e| e.frame == frame) {
            self.cursor += 1;
            g.play_on(engine, self.cursor == 1);
        }
    }
}

impl Gesture {
    fn play_on(self, engine: &mut Engine, first: bool) {
        let foot = self
            .hits
            .iter()
            .flatten()
            .any(|c| matches!(c.action, Action::Foot(_)));
        let pedal = self.hits.iter().flatten().find_map(|c| match c.action {
            Action::Pedal { from } => Some(from),
            _ => None,
        });
        if first && let Some(from) = pedal {
            let mut before = engine.state;
            before.kit.pieces[HAT].open = from;
            engine.apply(before, false);
        }
        let mut setup = engine.state;
        setup.kit.pieces[HAT].open = self.opening;
        setup.play.grips = self.play.grips;
        engine.apply(setup, (!first || pedal.is_some()) && !foot);
        let play = engine.state.play;
        engine.state.play = self.play;
        for c in self.hits.into_iter().flatten() {
            engine.articulate(c.action, c.offset, c.duplicate);
        }
        engine.state.play = play;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(engine: &mut Engine, count: usize) -> (Vec<Gesture>, Vec<[f32; 2]>) {
        let mut events = Vec::new();
        let mut samples = Vec::new();
        for frame in 0..count {
            engine.contacts = Contacts::default();
            samples.push(engine.frame());
            let mut event = engine.gesture();
            if event.active(events.last()) {
                event.frame = frame;
                events.push(event);
            }
        }
        (events, samples)
    }

    #[test]
    fn simultaneous_hits_and_brush_motion_replay_without_restarting_the_pattern() {
        for (groove, feel, last_frame) in [
            (Pattern::Backbeat, 0., 24000),
            (Pattern::Backbeat, 100., 24000 + 11 * 48),
            (Pattern::Ballad, 0., 25500),
        ] {
            let mut state = Setup::default();
            state.play.groove = groove;
            state.play.feel = feel;
            state.play.looping = true;
            state.play.bpm = 120.;
            let (events, samples) = record(&mut Engine::new(state, Default::default()), 26000);
            assert_eq!(events[0].hits[1].is_some(), feel == 0.);
            assert_eq!(events.last().unwrap().frame, last_frame);
            let position = Arc::new(AtomicUsize::new(0));
            let mut replay = Replay::new(&events, 0..samples.len(), position.clone());
            let mut engine = Engine::new(Setup::default(), Default::default());
            for expected in samples {
                replay.advance(&mut engine, None);
                assert_eq!(engine.frame(), expected);
            }
            assert_eq!(position.load(Relaxed), 26000);
            assert!(!engine.state.play.looping);
        }
    }

    #[test]
    fn initial_pedal_replays_from_the_recorded_gap_and_a_live_hit_takes_over() {
        let mut state = Setup::default();
        state.kit.pieces[HAT].open = 0.8;
        let mut source = Engine::new(state, Default::default());
        state.kit.pieces[HAT].open = 0.;
        source.change(Message {
            setup: state,
            action: Some(Action::Pedal { from: 0.8 }),
        });
        let g = source.gesture();
        let position = Arc::new(AtomicUsize::new(0));
        let mut target = Engine::new(Setup::default(), Default::default());
        let mut replay = Replay::new(&[g, Gesture { frame: 201, ..g }], 0..300, position.clone());
        for _ in 0..200 {
            replay.advance(&mut target, None);
            assert_eq!(source.frame(), target.frame());
        }
        replay.advance(
            &mut target,
            Some(Message {
                setup: state,
                action: Some(Action::Hit(KICK, 0.2, 0.8)),
            }),
        );
        assert_eq!(position.load(Relaxed), usize::MAX);
        assert_eq!(target.voices[KICK].serial, 1);
    }

    #[test]
    fn selection_keeps_hit_coordinates_and_releases_recorded_controls() {
        let mut state = Setup::default();
        state.kit.pieces[HAT].open = 0.7;
        state.play.angle[SNARE] = 1.2;
        state.play.grips[RIDE] = 91;
        let mut src = Engine::new(state, Default::default());
        src.strike(SNARE, 0.23, 0.8);
        let mut g = src.gesture();
        g.frame = 12;
        let position = Arc::new(AtomicUsize::new(11));
        let mut replay = Replay::new(
            &[Gesture { frame: 10, ..g }, g, Gesture { frame: 14, ..g }],
            11..14,
            position.clone(),
        );
        let mut engine = Engine::new(Setup::default(), Default::default());
        let mut live = engine.state;
        live.kit.pieces[HAT].open = 0.25;
        replay.advance(
            &mut engine,
            Some(Message {
                setup: live,
                action: None,
            }),
        );
        assert_eq!(engine.voices[SNARE].serial, 0);
        replay.advance(&mut engine, None);
        assert_eq!(engine.voices[SNARE].strike, src.voices[SNARE].strike);
        assert_eq!(engine.state.play.grips[RIDE], 91);
        assert_eq!(engine.state.kit.pieces[HAT].open, 0.7);
        live.kit.pieces[HAT].open = 0.41;
        live.kit.pieces[SNARE].damping = 0.9;
        replay.advance(
            &mut engine,
            Some(Message {
                setup: live,
                action: None,
            }),
        );
        assert_eq!(engine.state.kit.pieces[SNARE].damping, 0.9);
        assert_eq!(engine.state.kit.pieces[HAT].open, 0.7);
        replay.advance(&mut engine, None);
        assert_eq!(engine.voices[SNARE].serial, 1);
        assert!(engine.state == live);
        assert_eq!(position.load(Relaxed), usize::MAX);
    }
}
