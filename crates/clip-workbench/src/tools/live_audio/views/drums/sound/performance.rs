//! A take keeps the player's input separately from the stereo result.
//! Only strike frames and changes to continuous controls need storage.
use super::*;
use std::{ops::Range, sync::atomic::AtomicUsize};

// The sequencer alone can deliver three contacts on the same sample.
// Reserve space for a burst of paired controller and pad updates too.
// Keep one ordered log, without copying a whole Play for each event.
pub(super) const INPUT_BURST: usize = 32;
const FRAME_CAPACITY: usize = 2 * INPUT_BURST + 8;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct PlayingControls {
    pub opening: f32,
    pub foot_pressure: f32,
    pub grips: [u8; N],
}

impl PlayingControls {
    pub(super) fn of(state: &Setup) -> Self {
        Self {
            opening: state.kit.pieces[HAT].open,
            foot_pressure: state.kit.pieces[HAT].foot_pressure,
            grips: state.play.grips,
        }
    }

    fn restore(self, setup: &mut Setup) {
        setup.kit.pieces[HAT].open = self.opening;
        setup.kit.pieces[HAT].foot_pressure = self.foot_pressure;
        setup.play.grips = self.grips;
    }
}

#[derive(Clone, Copy)]
pub(super) struct PedalMotion {
    pub from: f32,
    pub speed: f32,
}

#[derive(Clone, Copy)]
pub(in super::super) struct Gesture {
    pub frame: usize,
    touch: PlayingControls,
    motion: Option<PedalMotion>,
    contact: Option<Contact>,
}

pub(in super::super) struct Contacts {
    pub initial: Gesture,
    pub events: Vec<Gesture>,
    pub incomplete: bool,
}

impl Contacts {
    pub(super) fn new(state: &Setup) -> Self {
        Self {
            initial: Gesture::rest(PlayingControls::of(state)),
            events: Vec::with_capacity(FRAME_CAPACITY),
            incomplete: false,
        }
    }

    pub(super) fn begin(&mut self, state: &Setup) {
        self.events.clear();
        self.incomplete = false;
        self.initial.touch = PlayingControls::of(state);
    }

    fn push(&mut self, event: Gesture) {
        if self.events.len() < FRAME_CAPACITY {
            self.events.push(event);
        } else {
            self.incomplete = true;
        }
    }

    pub(super) fn add(&mut self, contact: Contact, state: &Setup) {
        if !matches!(contact.action, Action::Pedal { .. }) {
            self.push(Gesture {
                contact: Some(contact),
                ..Gesture::rest(PlayingControls::of(state))
            });
        }
    }

    pub(super) fn control(&mut self, touch: PlayingControls, motion: Option<PedalMotion>) {
        self.push(Gesture {
            motion,
            ..Gesture::rest(touch)
        });
    }
}

impl Gesture {
    fn rest(touch: PlayingControls) -> Self {
        Self {
            frame: 0,
            touch,
            contact: None,
            motion: None,
        }
    }

    pub fn struck(&self) -> bool {
        self.motion.is_some() || self.contact.is_some()
    }
}

// A fresh renderer owns the playback. Kit edits stay live. The recorded
// direction and touch are local to each strike, never changes to the UI.
pub(in super::super) struct Replay {
    events: Vec<Gesture>,
    cursor: usize,
    frames: Range<usize>,
    position: Arc<AtomicUsize>,
    live: Option<PlayingControls>,
}

impl Replay {
    pub fn new(events: &[Gesture], frames: Range<usize>, position: Arc<AtomicUsize>) -> Self {
        let start = events.partition_point(|g| g.frame < frames.start);
        let end = events.partition_point(|g| g.frame < frames.end);
        // Trimming in a sustained grip or between pedal events must
        // retain the last control state without replaying its impulse.
        let prior = if start > 0 {
            Some(Gesture {
                frame: frames.start,
                ..Gesture::rest(events[start - 1].touch)
            })
        } else {
            None
        };
        Self {
            events: prior
                .into_iter()
                .chain(events[start..end].iter().copied())
                .collect(),
            cursor: 0,
            frames,
            position,
            live: None,
        }
    }

    pub(super) fn dispatch(&mut self, engine: &mut Engine, mut msg: Message) {
        // A live strike takes over. Mixer and tuning edits keep the
        // recorded gestures running under the new settings.
        if msg.action.is_some() || msg.setup.play.looping {
            self.frames.start = self.frames.end;
            self.live = None;
            self.position.store(usize::MAX, Relaxed);
        } else if !self.frames.is_empty() {
            self.live = Some(PlayingControls::of(&msg.setup));
            if self.cursor > 0 {
                PlayingControls::of(&engine.state).restore(&mut msg.setup);
            }
        }
        engine.change(msg);
    }

    fn finish(&mut self, engine: &mut Engine) {
        if let Some(live) = self.live.take() {
            let mut setup = engine.state;
            live.restore(&mut setup);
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
            .get_or_insert_with(|| PlayingControls::of(&engine.state));
        let frame = self.frames.start;
        self.frames.start += 1;
        self.position.store(self.frames.start, Relaxed);
        while let Some(&g) = self.events.get(self.cursor).filter(|e| e.frame == frame) {
            self.cursor += 1;
            g.play_on(engine);
        }
    }
}

impl Gesture {
    fn play_on(self, engine: &mut Engine) {
        if let Some(motion) = self.motion {
            // Even if the take starts with CC4, reconstruct the original
            // gap *and* speed. A trimmed take starts from mechanical rest.
            let before = PlayingControls {
                opening: motion.from,
                ..self.touch
            };
            engine.touch(before, None);
        }
        engine.touch(self.touch, self.motion);
        if let Some(c) = self.contact {
            engine.perform(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(engine: &mut Engine, count: usize) -> (Vec<Gesture>, Vec<[f32; 2]>) {
        let mut events = Vec::new();
        let mut samples = Vec::new();
        for frame in 0..count {
            engine.contacts.begin(&engine.state);
            samples.push(engine.frame());
            if frame == 0 {
                events.push(engine.contacts.initial);
            }
            events.extend(
                engine
                    .contacts
                    .events
                    .iter()
                    .map(|e| Gesture { frame, ..*e }),
            );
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
            assert_eq!(
                events.iter().filter(|e| e.frame == 0 && e.struck()).count() == 2,
                feel == 0.
            );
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
    fn moving_friction_mallet_replays_the_same_contact_and_release() {
        let mut setup = Setup::default();
        let mut p = setup.kit.pieces[ROTO];
        p.set_build(Build::new(Family::Gong));
        setup.kit.install(FIXED, p, ROTO);
        setup.play.selected = FIXED;
        setup.play.percussion = true;
        let mut live = Engine::new(setup, Default::default());
        let mut replay = Engine::new(setup, Default::default());
        let mut energy = 0.;
        for frame in 0..18000 {
            live.contacts.begin(&live.state);
            if frame < 12000 && frame % 800 == 0 {
                live.state.play.radius[FIXED] = 0.28 + frame as f32 / 48000.;
                live.articulate(Action::Sweep { speed: 0.26 }, frame as f32 / 18000., false);
            }
            for g in &live.contacts.events {
                g.play_on(&mut replay);
            }
            let sample = live.frame();
            assert_eq!(sample, replay.frame());
            energy += sample[0].abs();
        }
        assert!(energy > 0.01);
        assert_eq!(live.voices[FIXED].force, 0.);
    }
    #[test]
    fn pad_gap_changes_do_not_play_a_second_pedal_impact() {
        let mut setup = Setup::default();
        setup.kit.pieces[HAT].open = 0.;
        let mut live = Engine::new(setup, Default::default());
        let mut replay = Engine::new(setup, Default::default());
        for (gap, action) in [
            (1., Action::Hit(HAT, 0.72, 0.75)),
            (0., Action::Hit(HAT, 0.72, 0.45)),
            (1., Action::Hit(HAT, 0.72, 0.6)),
            (0., Action::Shoulder(0.8, 0.6)),
        ] {
            setup.kit.pieces[HAT].open = gap;
            live.contacts.begin(&live.state);
            live.change(Message {
                setup,
                action: Some(action),
            });
            let events = &live.contacts.events;
            assert_eq!(events.len(), 2);
            assert_eq!(events[0].touch.opening, gap);
            assert!(events[0].contact.is_none());
            assert!(events[1].contact.is_some());
            for &event in events {
                assert!(event.motion.is_none());
                event.play_on(&mut replay);
            }
            for _ in 0..2400 {
                assert_eq!(live.frame(), replay.frame());
            }
        }

        // Controller-only updates can occur on the same sample as a
        // strike. Preserve their order and the resulting foot pressure.
        live.contacts.begin(&live.state);
        for gap in [0.85, 0.] {
            setup.kit.pieces[HAT].open = gap;
            live.change(Message {
                setup,
                action: None,
            });
        }
        live.change(Message {
            setup,
            action: Some(Action::Hit(HAT, 0.72, 0.6)),
        });
        let events = &live.contacts.events;
        assert_eq!(events.len(), 3);
        assert!(events[0].motion.is_some() && events[1].motion.is_some());
        assert!(events[2].motion.is_none() && events[2].contact.is_some());
        for &event in events {
            event.play_on(&mut replay);
        }
        for _ in 0..2400 {
            assert_eq!(live.frame(), replay.frame());
        }
        // Changing the load on this ringing pair must not add a foot hit.
        for load in [0., 1., 0.42] {
            live.contacts.begin(&live.state);
            setup.kit.pieces[HAT].foot_pressure = load;
            live.change(Message {
                setup,
                action: None,
            });
            let [event] = live.contacts.events.as_slice() else {
                panic!("expected just pressure")
            };
            assert_eq!(event.touch.foot_pressure, load);
            assert!(event.motion.is_none() && event.contact.is_none());
            event.play_on(&mut replay);
            for _ in 0..800 {
                assert_eq!(live.frame(), replay.frame());
            }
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
        let g = source.contacts.events[0];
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
        state.kit.pieces[HAT].foot_pressure = 0.23;
        state.play.angle[SNARE] = 1.2;
        state.play.grips[RIDE] = 91;
        let mut src = Engine::new(state, Default::default());
        src.strike(SNARE, 0.23, 0.8);
        let mut g = src.contacts.events[0];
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
        assert_eq!(engine.state.kit.pieces[HAT].foot_pressure, 0.23);
        live.kit.pieces[HAT].open = 0.41;
        live.kit.pieces[HAT].foot_pressure = 0.35;
        live.kit.pieces[SNARE].damping = 0.9;
        // Damping changes the voice. As in dispatch_inputs, mount the
        // prepared retune before replay overlays the recorded controls.
        let plates = Plates::default();
        let mut banks = scene::Cache::new(&engine.state)
            .update(&live, &plates, &plates)
            .expect("snare retune");
        engine.mount(&mut banks, &live.kit);
        replay.advance(
            &mut engine,
            Some(Message {
                setup: live,
                action: None,
            }),
        );
        assert_eq!(engine.state.kit.pieces[SNARE].damping, 0.9);
        assert_eq!(engine.state.kit.pieces[HAT].open, 0.7);
        assert_eq!(engine.state.kit.pieces[HAT].foot_pressure, 0.23);
        replay.advance(&mut engine, None);
        assert_eq!(engine.voices[SNARE].serial, 1);
        assert!(engine.state == live);
        assert_eq!(position.load(Relaxed), usize::MAX);
    }
}

#[cfg(test)]
mod burst_tests {
    use super::*;

    #[test]
    fn live_hit_on_three_limb_step_preserves_every_contact_and_interleaved_controls() {
        let mut state = Setup::default();
        state.play.looping = true;
        state.play.groove = Pattern::TwinKicks;
        let mut live = Engine::new(state, Default::default());
        live.step = 8;
        live.strike(CRASH, 0.84, 0.78);
        for gap in [0.05, 0.62] {
            state.kit.pieces[HAT].open = gap;
            state.play.grips[CRASH] = (gap * 127.) as u8;
            live.apply(state, true);
        }
        let mut frame = live.frame();
        let recorded = &live.contacts.events;
        assert!(!live.contacts.incomplete);
        let order: Vec<_> = recorded.iter().map(|e| e.contact.map(|c| c.id)).collect();
        assert_eq!(
            order,
            [Some(CRASH), None, None, Some(KICK), Some(SNARE), Some(HAT)]
        );
        let mut restored = Engine::new(Setup::default(), Default::default());
        let pos = Arc::new(AtomicUsize::default());
        let mut replay = Replay::new(recorded, 0..4000, pos.clone());
        for _ in 0..4000 {
            replay.advance(&mut restored, None);
            assert_eq!(restored.frame(), frame);
            frame = live.frame();
        }
    }

    #[test]
    fn beyond_the_fixed_frame_budget_a_take_is_explicitly_audio_only() {
        let state = Setup::default();
        let mut events = Contacts::new(&state);
        let capacity = events.events.capacity();
        for _ in 0..FRAME_CAPACITY {
            events.control(PlayingControls::of(&state), None);
        }
        assert!(!events.incomplete);
        events.control(PlayingControls::of(&state), None);
        assert!(events.incomplete);
        assert_eq!(capacity, events.events.capacity());
        events.begin(&state);
        assert!(!events.incomplete && events.events.is_empty());
    }
}
