//! One owner interprets each packet, including pedal and pressure changes.
//! Only the drum producer polls it. The desktop mixer never touches this link.
use super::*;
use crate::tools::midi_monitor::input::{Inventory, Packet};
use std::sync::Mutex;

#[derive(Default)]
struct Contacts {
    pads: Pads,
    present: Option<u32>,
    hold: bool,
    open: f32,
    pedal_open: Option<f32>,
    pedal_source: Option<(Arc<str>, u8, bool)>,
    pressure: [u8; N],
    grips: std::collections::BTreeMap<(Arc<str>, u8, u8), (usize, u8)>,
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

    fn release_inputs(&mut self, keep: impl Fn(&str, u8) -> bool) {
        if self
            .pedal_source
            .as_ref()
            .is_some_and(|(d, ch, _)| !keep(d, *ch))
        {
            self.pedal_source = None;
            self.pedal_open = None;
        }
        self.grips.retain(|(d, ch, _), _| keep(d, *ch));
        self.update_pressure();
    }

    fn update_pressure(&mut self) {
        self.pressure.fill(0);
        for &(id, value) in self.grips.values() {
            self.pressure[id] = self.pressure[id].max(value);
        }
    }

    fn packet(&mut self, event: Packet) -> Option<Action> {
        match *event.bytes {
            [status, key, value] => self.midi_message(event.device, status, key, value),
            [0xff] => {
                self.release_inputs(|d, _| d != event.device.as_ref());
                None
            }
            _ => None,
        }
    }

    fn midi_message(&mut self, device: Arc<str>, status: u8, key: u8, value: u8) -> Option<Action> {
        let channel = status & 15;
        match (status & 0xf0, key, value) {
            (0xb0, 4, _) => {
                let v = f32::from(value) / 127.;
                self.pedal_source = Some((device, channel, true));
                self.pedal_open = Some(if self.pads.reversed { v } else { 1. - v });
            }
            (0xa0, _, _) => {
                let source = (device, channel, key);
                self.grips.remove(&source);
                if value > 0
                    && let Some(i) = self.pads.notes.iter().position(|n| *n == key)
                {
                    let (id, _) = self.target(i)?;
                    if !metal(id) {
                        self.update_pressure();
                        return Some(Action::Choke(id));
                    }
                    self.grips.insert(source, (id, value));
                }
                self.update_pressure();
            }
            (0xb0, 120 | 121 | 123, _) => {
                self.release_inputs(|d, ch| d != device.as_ref() || ch != channel)
            }
            (0x90, _, 1..) => return self.note_on(device, channel, key, value),
            _ => {}
        }
        None
    }

    fn note_on(&mut self, device: Arc<str>, channel: u8, key: u8, value: u8) -> Option<Action> {
        if let Some(i) = self.learning.take() {
            self.pads.assign(i, key);
            self.learned = Some((i, key));
        }
        let hit = self.pads.notes.iter().position(|&n| n == key);
        self.last = Some((key, value, hit));
        let i = hit.filter(|_| value >= self.pads.threshold)?;
        let v = (f32::from(value) / 127.).powf(self.pads.curve);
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
        Some(pad_action(i, target, v, controlled, &mut self.pedal_open))
    }
}

pub(super) fn pad_action(
    i: usize,
    (id, r): (usize, f32),
    velocity: f32,
    controlled: bool,
    pedal: &mut Option<f32>,
) -> Action {
    let key = PAD_KEYS[i];

    if id == HAT && !controlled {
        *pedal = Some(if key == 46 { 1. } else { 0. });
    }
    match key {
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
    pending: Option<Packet>,
}
impl Timing {
    fn schedule(&mut self, elapsed: f64, now: u64) -> u64 {
        let rate = f64::from(voice::RATE);
        let mut due = now;
        if let Some((then, frame)) = self.previous {
            let gap = elapsed - then;
            if (0.0..0.050).contains(&gap) {
                due = (frame + (gap * rate).round() as u64).clamp(now, now + (0.016 * rate) as u64);
            }
        }
        self.previous = Some((elapsed, due));
        due
    }
    fn ready(&mut self, worker: &Worker, frame: u64) -> Option<Packet> {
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
    worker: Worker,
    contacts: Contacts,
    inventory: Option<Inventory>,
    changed: bool,
    timing: Timing,
    displayed_pedal: Option<f32>,
}
impl Session {
    fn refresh(&mut self) -> bool {
        let Some(ports) = self.worker.ports.try_iter().last() else {
            return false;
        };
        self.contacts
            .release_inputs(|d, _| ports.active.contains(d));
        self.inventory = Some(ports);
        self.changed = true;
        true
    }
    // Learning remains useful even without a desktop audio output.
    fn read_offline(&mut self) {
        self.refresh();
        let Some(ports) = &self.inventory else { return };
        for packet in self.worker.events.try_iter().take(64) {
            if ports.active.contains(packet.device.as_ref()) {
                self.contacts.packet(packet);
            }
        }
    }
    fn next(&mut self, frame: u64) -> Option<Update> {
        if self.refresh() {
            return Some(self.contacts.snapshot(None));
        }
        let ports = self.inventory.as_ref()?;
        let packet = self.timing.ready(&self.worker, frame)?;
        if !ports.active.contains(packet.device.as_ref()) {
            return None;
        }
        let action = self.contacts.packet(packet);
        Some(self.contacts.snapshot(action))
    }
}

#[derive(Clone, Default)]
pub(in super::super) struct Link(Arc<Mutex<Option<Session>>>);

pub(in super::super) struct Update {
    pub action: Option<Action>,
    gap: f32,
    pressure: [u8; N],
    focus: Option<usize>,
}
impl Update {
    pub fn apply(&self, kit: &mut Kit, play: &mut Play) {
        kit.pieces[HAT].open = self.gap;
        play.grips = self.pressure;
        if let Some(i) = self.focus
            && let Some((id, _)) = assignment(kit.present, i)
        {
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
        let device: Arc<str> = "drum test".into();
        *self.0.lock().unwrap() = Some(Session {
            worker,
            contacts: Contacts::default(),
            inventory: Some(Inventory {
                names: Default::default(),
                active: [device.to_string()].into(),
                errors: Vec::new(),
            }),
            changed: false,
            timing: Timing::default(),
            displayed_pedal: None,
        });
        move |frame, bytes| {
            assert!(
                tx.try_send(Packet {
                    device: device.clone(),
                    elapsed: frame as f64 / f64::from(voice::RATE),
                    timestamp: frame,
                    size: 3,
                    bytes: Box::new(bytes),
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
    pub fn poll(&self, frame: u64) -> Option<Update> {
        self.0.try_lock().ok()?.as_mut()?.next(frame)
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
                        inventory: None,
                        changed: false,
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
        if live.worker.dropped.swap(0, Relaxed) > 0 {
            drop(guard);
            self.release_pads();
            self.error = "MIDI overflow · reconnecting".into();
            ui.ctx().request_repaint();
            return;
        }
        if self.audio.output_failed() {
            live.read_offline();
        }
        if live.changed
            && let Some(ports) = &live.inventory
        {
            self.error = ports.errors.join(" · ");
            self.ports = ports.active.len();
            live.changed = false;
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
        if c.present != Some(self.kit.present) {
            c.present = Some(self.kit.present);
            c.last = None;
            c.grips.clear();
            c.update_pressure();
            c.focus = None;
        }
        c.hold = self.hold;
        c.open = self.kit.pieces[HAT].open;
        c.follow =
            self.motion.focused && self.pad_view.follow && !self.mix_mode && !self.pad_view.visible;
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
    fn controller_snapshot_preserves_a_choke_and_pedal_across_mixer_edits() {
        let mut c = Contacts {
            follow: true,
            open: 0.8,
            ..Default::default()
        };
        c.midi_message("kit".into(), 0xa9, 49, 97);
        c.midi_message("kit".into(), 0xb9, 4, 127);
        let hit = c.midi_message("kit".into(), 0x99, 38, 127);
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
        let one: Arc<str> = "kit".into();
        drums.midi_message(one.clone(), 0xa9, 49, 127);
        drums.midi_message(one.clone(), 0xa9, 57, 80);
        drums.midi_message("pad".into(), 0xa9, 49, 43);
        assert_eq!(drums.pressure[CRASH], 127);
        drums.midi_message(one.clone(), 0xa9, 49, 0);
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
        let device: Arc<str> = "kit".into();
        drums.midi_message(device.clone(), 0x99, 38, 0);
        drums.midi_message(device.clone(), 0x89, 38, 92);
        assert_eq!(drums.learning, Some(0));
        drums.midi_message(device.clone(), 0x99, 38, 30);
        assert_eq!(drums.learning, None);
        assert_eq!(drums.pads.notes[0], 38);
        assert_eq!(drums.pads.notes[2], 36);
        assert_eq!(drums.last, Some((38, 30, Some(0))));
        drums.hold = true;
        drums.midi_message(device.clone(), 0xb9, 4, 127);
        assert_eq!(drums.pedal_open, Some(0.));
        drums.pads.reversed = true;
        drums.midi_message(device, 0xb9, 4, 127);
        assert_eq!(drums.gap(), 0.);
        drums.hold = false;
        assert_eq!(drums.gap(), 1.);

        assert!(PAD_KEYS.iter().all(|&n| pad_target(n).0 < N));
    }
}
