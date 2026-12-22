//! One owner interprets each packet, including pedal and pressure changes.
//! Only the drum producer polls it. The desktop mixer never touches this link.
use super::*;
use crate::tools::midi_monitor::input::InputEvent;
use std::sync::Mutex;

#[derive(Clone, Copy)]
struct Packet {
    device: u64,
    elapsed: f64,
    bytes: [u8; 3],
}

impl InputEvent for Packet {
    fn receive(device: u64, _: &Arc<str>, elapsed: f64, _: u64, bytes: &[u8]) -> Self {
        Self {
            device,
            elapsed,
            bytes: bytes.try_into().unwrap_or([0xff, 0, 0]),
        }
    }

    fn disconnected(device: u64, elapsed: f64) -> Option<Self> {
        Some(Self {
            device,
            elapsed,
            bytes: [0xff, 0, 0],
        })
    }
}

struct Pressure {
    source: (u64, u8, u8),
    id: usize,
    value: u8,
}

// A MIDI choke is tracked per device, channel and pad, not per note
// event. Never allocate a tree node on the render thread.
struct Grips(Vec<Pressure>);

impl Default for Grips {
    fn default() -> Self {
        Self(Vec::with_capacity(128))
    }
}

#[derive(Default)]
struct Contacts {
    pads: Pads,
    present: Option<u32>,
    extra: [Option<(u8, Option<Build>)>; N],
    hold: bool,
    open: f32,
    pedal_open: Option<f32>,
    pedal_source: Option<(u64, u8, bool)>,
    pressure: [u8; N],
    grips: Grips,
    overflow: bool,
    learning: Option<usize>,
    learned: Option<(usize, u8)>,
    last: Option<(u8, u8, Option<usize>)>,
    follow: bool,
    focus: Option<usize>,
}

impl Contacts {
    fn target(&self, index: usize) -> Option<(usize, f32)> {
        self.present.map_or_else(
            || Some(pad_target(PAD_KEYS[index])),
            |mask| assignment(mask, index),
        )
    }
    fn gap(&self) -> f32 {
        if self.hold {
            0.
        } else {
            self.pedal_open.unwrap_or(self.open)
        }
    }

    fn release_inputs(&mut self, keep: impl Fn(u64, u8) -> bool) {
        if self
            .pedal_source
            .as_ref()
            .is_some_and(|(d, ch, _)| !keep(*d, *ch))
        {
            self.pedal_source = None;
            self.pedal_open = None;
        }
        self.grips.0.retain(|g| keep(g.source.0, g.source.1));
        self.update_pressure();
    }

    fn update_pressure(&mut self) {
        self.pressure.fill(0);
        for &Pressure { id, value, .. } in &self.grips.0 {
            self.pressure[id] = self.pressure[id].max(value);
        }
    }

    fn packet(&mut self, event: Packet) -> Option<Action> {
        let [status, key, value] = event.bytes;
        if status == 0xff {
            self.release_inputs(|d, _| d != event.device);
            None
        } else {
            self.midi_message(event.device, status, key, value)
        }
    }

    fn midi_message(&mut self, device: u64, status: u8, key: u8, value: u8) -> Option<Action> {
        let channel = status & 15;
        match (status & 0xf0, key, value) {
            (0xb0, 4, _) => {
                let v = f32::from(value) / 127.;
                self.pedal_source = Some((device, channel, true));
                self.pedal_open = Some(if self.pads.reversed { v } else { 1. - v });
            }
            (0xa0, _, _) => {
                let source = (device, channel, key);
                self.grips.0.retain(|g| g.source != source);
                if value > 0
                    && let Some(i) = self.pads.notes.iter().position(|n| *n == key)
                {
                    let (id, _) = self.target(i)?;
                    if !metal(id) {
                        self.update_pressure();
                        return Some(Action::Choke(id));
                    }
                    if self.grips.0.len() < self.grips.0.capacity() {
                        self.grips.0.push(Pressure { source, id, value });
                    } else {
                        self.overflow = true;
                    }
                }
                self.update_pressure();
            }
            (0xb0, 120 | 121 | 123, _) => self.release_inputs(|d, ch| d != device || ch != channel),
            (0x90, _, 1..) => return self.note_on(device, channel, key, value),
            _ => {}
        }
        None
    }

    fn note_on(&mut self, device: u64, channel: u8, key: u8, value: u8) -> Option<Action> {
        if let Some(i) = self.learning.take() {
            self.pads.assign(i, key);
            self.learned = Some((i, key));
        }
        let hit = self.pads.notes.iter().position(|&n| n == key);
        self.last = Some((key, value, hit));
        if value < self.pads.threshold {
            return None;
        }
        let v = (f32::from(value) / 127.).powf(self.pads.curve);
        let Some(i) = hit else {
            let (id, zone, build) = self.extra.iter().enumerate().find_map(|(id, entry)| {
                let (first, b) = (*entry)?;
                let zone = usize::from(key.checked_sub(first)?);
                (zone < b.map_or(1, |b| b.family.zones())).then_some((id, zone, b))
            })?;
            self.last = Some((key, value, Some(PAD_KEYS.len() + id)));
            if self.follow {
                self.focus = Some(PAD_KEYS.len() + id);
            }
            return Some(match build {
                Some(b) if b.family.zones() > 1 => {
                    let (r, a) = b.point(zone);
                    Action::Region(id, r, a, v)
                }
                _ => Action::Hit(id, 0.37, v),
            });
        };
        let target = self.target(i)?;
        let controlled = self
            .pedal_source
            .as_ref()
            .is_some_and(|(d, c, cc)| *cc && *d == device && *c == channel);
        if !controlled && target.0 == HAT {
            self.pedal_source = Some((device, channel, false));
        }
        if self.follow {
            self.focus = Some(i);
        }
        let note_gap = (!controlled).then_some(self.pads.open_hat_gap);
        Some(pad_action(i, target, v, note_gap, &mut self.pedal_open))
    }
}

pub(super) fn pad_action(
    i: usize,
    (id, r): (usize, f32),
    velocity: f32,
    note_gap: Option<u8>,
    pedal: &mut Option<f32>,
) -> Action {
    let key = PAD_KEYS[i];

    if id == HAT
        && let Some(percent) = note_gap
    {
        *pedal = Some(if key == 46 {
            f32::from(percent) / 100.
        } else {
            0.
        });
    }
    match key {
        35 if id == KICK => Action::SecondPedal(r, velocity),
        37 | 40 => Action::Rim {
            side: key == 37,
            velocity,
        },
        44 => Action::Foot(velocity),
        26 => Action::Shoulder(r, velocity),
        _ => Action::Hit(id, r, velocity),
    }
}

// Device callbacks share a monotonic clock. The audio worker renders in
// bursts, so packets arriving during a sleep can be several ms apart even
// when read together. Retain these intervals, but never build up a backlog.
#[derive(Default)]
struct Timing {
    previous: Option<(f64, u64)>,
    fraction: f64,
    last_rendered: u64,
    pending: Option<Packet>,
}
impl Timing {
    fn schedule(&mut self, elapsed: f64, now: u64) -> u64 {
        let rate = f64::from(voice::RATE);
        let mut due = now;
        let residual = std::mem::take(&mut self.fraction);
        if let Some((then, frame)) = self.previous {
            let gap = elapsed - then;
            if (0.0..0.050).contains(&gap) {
                let frames = gap * rate + residual;
                let requested = frame.saturating_add(frames.round() as u64);
                due = requested.clamp(now, now + (0.016 * rate) as u64);
                if requested == due {
                    self.fraction = frames - frames.round();
                }
            }
        }
        self.previous = Some((elapsed, due));
        due
    }
    fn ready(&mut self, worker: &Worker<Packet>, frame: u64) -> Option<Packet> {
        // A renderer restart creates a new sample clock. An already
        // accepted packet must not wait for the old clock to catch up.
        if frame < self.last_rendered {
            self.previous = self.pending.map(|event| (event.elapsed, frame));
            self.fraction = 0.;
        }
        self.last_rendered = frame;
        if self.pending.is_none() {
            let packet = worker.events.try_recv().ok()?;
            self.schedule(packet.elapsed, frame);
            self.pending = Some(packet);
        }
        if self.previous.is_some_and(|(_, due)| frame < due) {
            return None;
        }
        self.pending.take()
    }
}

struct Session {
    worker: Worker<Packet>,
    contacts: Contacts,
    timing: Timing,
    displayed_pedal: Option<f32>,
}
impl Session {
    // Learning remains useful even without a desktop audio output.
    fn read_offline(&mut self) {
        if let Some(packet) = self.timing.pending.take() {
            self.contacts.packet(packet);
        }
        self.timing = Timing::default();
        for packet in self.worker.events.try_iter().take(64) {
            self.contacts.packet(packet);
        }
    }

    fn next(&mut self, frame: u64) -> Option<Update> {
        let packet = self.timing.ready(&self.worker, frame)?;
        let action = self.contacts.packet(packet);
        Some(self.contacts.snapshot(action))
    }
}

#[derive(Clone, Default)]
pub(in super::super) struct Link(Arc<Mutex<Option<Session>>>);

#[derive(Clone, Copy)]
pub(in super::super) struct Update {
    pub action: Option<Action>,
    pub gap: f32,
    pub pressure: [u8; N],
    focus: Option<usize>,
}
impl Update {
    pub fn selected(&self, present: u32) -> Option<usize> {
        let index = self.focus?;
        if index >= PAD_KEYS.len() {
            return Some(index - PAD_KEYS.len());
        }
        assignment(present, index).map(|(id, _)| id)
    }
    pub fn apply(&self, kit: &mut Kit, play: &mut Play) {
        kit.pieces[HAT].open = self.gap;
        play.grips = self.pressure;
        if let Some(id) = self.selected(kit.gm_mask()) {
            play.selected = id;
        }
    }
}

impl Contacts {
    fn snapshot(&self, action: Option<Action>) -> Update {
        Update {
            action,
            gap: self.gap(),
            pressure: self.pressure,
            focus: self.focus,
        }
    }
}

impl Link {
    #[cfg(test)]
    pub fn inject(&self) -> impl Fn(u64, [u8; 3]) + use<> {
        let (worker, tx) = Worker::injected();
        *self.0.lock().unwrap() = Some(Session {
            worker,
            contacts: Contacts::default(),
            timing: Timing::default(),
            displayed_pedal: None,
        });
        move |frame, bytes| {
            assert!(
                tx.try_send(Packet {
                    device: 1,
                    elapsed: frame as f64 / f64::from(voice::RATE),
                    bytes,
                })
                .is_ok()
            );
        }
    }

    pub fn enabled(&self) -> bool {
        self.0.lock().unwrap().is_some()
    }
    pub fn disconnect(&self) {
        self.0.lock().unwrap().take();
    }
    // If the UI is publishing, leave the command in its queue for the
    // next sample. A stale UI command must never lift a new choke.
    pub fn controls(&self) -> Result<Option<Update>, ()> {
        let guard = self.0.try_lock().map_err(|_| ())?;
        Ok(guard.as_ref().map(|s| s.contacts.snapshot(None)))
    }
    // The deadline applies to each sample, never to a complete MIDI
    // buffer. Leave later events queued. Release the UI guard before
    // applying anything to the vibrating kit.
    pub fn drain<const B: usize>(&self, frame: u64, mut apply: impl FnMut(Update)) {
        let Ok(mut guard) = self.0.try_lock() else {
            return;
        };
        let Some(session) = guard.as_mut() else {
            return;
        };
        let Some(first) = session.next(frame) else {
            return;
        };
        let mut batch = [first; B];
        let mut n = 1;
        while n < B {
            let Some(event) = session.next(frame) else {
                break;
            };
            batch[n] = event;
            n += 1;
        }
        drop(guard);
        for &update in &batch[..n] {
            apply(update);
        }
    }
}

impl Drums {
    fn release_pads(&mut self) {
        self.audio.release_midi();
        self.ports = 0;
        self.play.grips = [0; N];
        self.pedal_open = None;
    }

    pub(in super::super) fn midi(&mut self, ui: &Ui) {
        if !self.midi_on {
            self.pad_view.follow = false;
            self.pad_view.learning = None;
            if self.audio.midi.enabled() {
                self.release_pads();
                self.error.clear();
            }
            return;
        }
        if !self.audio.midi.enabled() {
            match Worker::instrument(ui.ctx(), Filter::Drums) {
                Ok(worker) => {
                    *self.audio.midi.0.lock().unwrap() = Some(Session {
                        worker,
                        contacts: Contacts::default(),
                        timing: Timing::default(),
                        displayed_pedal: None,
                    });
                    self.publish_pads();
                }
                Err(e) => {
                    self.error = e;
                    self.midi_on = false;
                    return;
                }
            }
        }
        let link = self.audio.midi.clone();
        let mut guard = link.0.lock().unwrap();
        let Some(live) = guard.as_mut() else { return };
        if live.contacts.overflow || live.worker.dropped.swap(0, Relaxed) > 0 {
            drop(guard);
            self.release_pads();
            self.error = "MIDI overflow · reconnecting".into();
            ui.ctx().request_repaint();
            return;
        }
        if self.audio.output_failed() {
            live.read_offline();
        }
        // Inventory updates own strings and maps. Consume and retire
        // them on the UI thread. Device releases travel in the MIDI FIFO.
        if let Some(ports) = live.worker.ports.try_iter().last() {
            self.error = ports.errors.join(" · ");
            self.ports = ports.active.len();
        }
        let c = &mut live.contacts;
        self.play.grips = c.pressure;
        self.pedal_open = c.pedal_open;
        live.displayed_pedal = c.pedal_open;
        self.pad_view.last = c.last;
        if let Some((i, key)) = c.learned.take() {
            self.kit.pads.assign(i, key);
            self.pad_view.learning = None;
        }
        let focus = c.focus.take();
        drop(guard);
        if let Some(i) = focus {
            self.select_pad(i);
        }
    }

    pub(in super::super) fn publish_pads(&self) {
        let mut guard = self.audio.midi.0.lock().unwrap();
        let Some(live) = guard.as_mut() else { return };
        let c = &mut live.contacts;
        if live.displayed_pedal != self.pedal_open {
            c.pedal_open = self.pedal_open;
            live.displayed_pedal = self.pedal_open;
        }
        let mask = self.kit.gm_mask();
        c.extra = std::array::from_fn(|i| {
            let p = self.kit.pieces[i];
            p.midi_note
                .filter(|_| self.kit.has(i))
                .map(|n| (n, p.build))
        });
        if c.present != Some(mask) {
            c.present = Some(mask);
            c.last = None;
            c.grips.0.clear();
            c.update_pressure();
            c.focus = None;
        }
        c.hold = self.hold;
        c.open = self.kit.pieces[HAT].open;
        c.follow = self.desk == Desk::Focus && self.pad_view.follow && !self.pad_view.visible;
        if c.learned.is_none() {
            c.pads = self.kit.pads;
            c.learning = self.pad_view.learning;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bursts_keep_flam_spacing_without_delaying_the_next_phrase() {
        let mut timing = Timing::default();
        assert_eq!(timing.schedule(1., 1000), 1000);
        assert_eq!(timing.schedule(1.006, 1016), 1288);
        assert_eq!(timing.schedule(1.012, 1296), 1576);
        assert_eq!(timing.schedule(1.05, 1584), 1584 + 768);
        assert_eq!(timing.schedule(3., 3000), 3000);
        assert_eq!(timing.schedule(2.99, 3016), 3016);
    }

    #[test]
    fn fractional_sample_intervals_do_not_accumulate_rounding_error() {
        let mut timing = Timing::default();
        for i in 0..4000 {
            let t = f64::from(i) * 0.0002379;
            let frame = t * f64::from(voice::RATE);
            let due = timing.schedule(t, (frame - 10.).floor().max(0.) as u64);
            assert_eq!(due, frame.round() as u64);
        }
    }

    #[test]
    fn equal_timestamps_share_a_sample_and_restarting_delivers_a_pending_hit() {
        let link = Link::default();
        let send = link.inject();
        for note in [36, 38, 42, 49, 51] {
            send(0, [0x99, note, 100]);
        }
        send(7, [0x99, 38, 120]);
        send(51, [0x99, 36, 100]);
        let mut hits = Vec::new();
        for frame in [812, 813, 818, 819, 0] {
            link.drain::<32>(frame, |u| {
                if let Some(Action::Hit(id, ..)) = u.action {
                    hits.push((frame, id));
                }
            });
        }
        assert_eq!(
            hits,
            [
                (812, KICK),
                (812, SNARE),
                (812, HAT),
                (812, CRASH),
                (812, RIDE),
                (819, SNARE),
                (0, KICK)
            ]
        );
    }

    #[test]
    fn consecutive_midi_notes_address_individual_bars_and_follow_the_right_piece() {
        let b = Build::new(Family::Xylophone);
        let mut c = Contacts {
            follow: true,
            ..Default::default()
        };
        c.extra[FIXED] = Some((80, Some(b)));
        for zone in 0..b.family.zones() {
            let note = 80 + zone as u8;
            let Some(Action::Region(id, r, a, _)) = c.midi_message(1, 0x99, note, 110) else {
                panic!("missed bar {zone}")
            };
            assert_eq!((id, b.zone(r, a)), (FIXED, zone));
            assert_eq!(c.snapshot(None).selected(0), Some(id));
            assert_eq!(c.last, Some((note, 110, Some(PAD_KEYS.len() + id))));
        }
        assert!(c.midi_message(1, 0x99, 93, 110).is_none());
    }

    #[test]
    fn learned_open_note_uses_kit_travel_until_its_own_channel_sends_cc4() {
        let mut c = Contacts::default();
        c.midi_message(1, 0x99, 46, 100);
        assert_eq!(c.gap(), 0.30);
        c.midi_message(1, 0x99, 42, 100);
        assert_eq!(c.gap(), 0.);
        c.pads.open_hat_gap = 27;
        let index = PAD_KEYS.iter().position(|&n| n == 46).unwrap();
        c.pads.assign(index, 90);
        c.midi_message(1, 0xb8, 4, 127);
        c.midi_message(1, 0x99, 90, 110);
        assert_eq!(c.gap(), 0.27);
        c.midi_message(1, 0x99, 42, 110);
        assert_eq!(c.gap(), 0.);
        c.midi_message(1, 0xb9, 4, 32);
        c.midi_message(1, 0x99, 90, 110);
        assert_eq!(c.gap(), 1. - 32. / 127.);
        c.release_inputs(|_, _| false);
        c.midi_message(1, 0x99, 90, 110);
        assert_eq!(c.gap(), 0.27);
    }

    #[test]
    fn removing_a_device_releases_its_pressure_without_touching_a_replacement() {
        let mut c = Contacts::default();
        c.midi_message(41, 0xa9, 49, 121);
        c.midi_message(42, 0xa9, 49, 56);
        c.midi_message(41, 0xb9, 4, 121);
        c.packet(Packet::disconnected(41, 0.).unwrap());
        assert_eq!(c.pressure[CRASH], 56);
        assert!(c.pedal_open.is_none());
    }

    #[test]
    fn controller_snapshot_preserves_a_choke_and_pedal_across_mixer_edits() {
        let mut c = Contacts {
            follow: true,
            open: 0.8,
            ..Default::default()
        };
        c.midi_message(1, 0xa9, 49, 97);
        c.midi_message(1, 0xb9, 4, 127);
        let hit = c.midi_message(1, 0x99, 38, 127);
        assert!(matches!(hit, Some(Action::Hit(SNARE, _, 1.))));
        let (mut kit, mut play) = (Kit::default(), Play::default());
        play.selected = KICK;
        let overlay = c.snapshot(None);
        assert!(overlay.action.is_none());
        overlay.apply(&mut kit, &mut play);
        assert_eq!(play.selected, SNARE);
        assert_eq!(kit.pieces[HAT].open, 0.);
        assert_eq!(play.grips[CRASH], 97);
        c.release_inputs(|_, _| false);
        c.snapshot(None).apply(&mut kit, &mut play);
        assert_eq!(kit.pieces[HAT].open, 0.8);
        assert_eq!(play.grips[CRASH], 0);
    }

    #[test]
    fn pressure_follows_the_strongest_active_zone_and_releases_by_device() {
        let mut drums = Contacts::default();
        let one = 1;
        drums.midi_message(one, 0xa9, 49, 127);
        drums.midi_message(one, 0xa9, 57, 80);
        drums.midi_message(2, 0xa9, 49, 43);
        assert_eq!(drums.pressure[CRASH], 127);
        drums.midi_message(one, 0xa9, 49, 0);
        assert_eq!(drums.pressure[CRASH], 80);
        drums.midi_message(one, 0xb9, 121, 0);
        assert_eq!(drums.pressure[CRASH], 43);
        drums.release_inputs(|_, _| false);
        assert_eq!(drums.pressure, [0; N]);
    }

    #[test]
    fn learn_only_consumes_nonzero_note_on_and_reversal_uses_the_same_pedal() {
        let mut drums = Contacts::default();
        drums.pads.threshold = 90;
        drums.learning = Some(0);
        let device = 1;
        drums.midi_message(device, 0x99, 38, 0);
        drums.midi_message(device, 0x89, 38, 92);
        assert_eq!(drums.learning, Some(0));
        drums.midi_message(device, 0x99, 38, 30);
        assert_eq!(drums.learning, None);
        assert_eq!(drums.pads.notes[0], 38);
        assert_eq!(drums.pads.notes[2], 36);
        assert_eq!(drums.last, Some((38, 30, Some(0))));
        drums.hold = true;
        drums.midi_message(device, 0xb9, 4, 127);
        assert_eq!(drums.pedal_open, Some(0.));
        drums.pads.reversed = true;
        drums.midi_message(device, 0xb9, 4, 127);
        assert_eq!(drums.gap(), 0.);
        drums.hold = false;
        assert_eq!(drums.gap(), 1.);

        assert!(PAD_KEYS.iter().all(|&n| pad_target(n).0 < N));
    }
}
