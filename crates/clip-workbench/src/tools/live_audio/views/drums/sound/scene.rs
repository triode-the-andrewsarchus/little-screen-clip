//! Cached, unscaled acoustic paths live on the producer. A command contains
//! only the changed listeners. The renderer never needs the path builder.
use super::*;
#[cfg(test)]
mod tests;

use sympathy::{Network, Transfer};

pub(super) struct Edit {
    pickups: [Option<Box<Pickup>>; N],
    cleared: Vec<(usize, History)>,
    transfer: Option<Box<Transfer>>,
    compatible: bool,
    room: Option<Box<room::Plan>>,
}
impl Edit {
    pub(super) fn install(&mut self, engine: &mut Engine) {
        if let Some(transfer) = self.transfer.take() {
            self.transfer = engine.propagation(transfer, self.compatible);
        }
        if let Some(plan) = self.room.take() {
            self.room = engine.room.offer(plan);
        }
        for (mic, slot) in engine.mics.iter_mut().zip(&mut self.pickups) {
            if let Some(next) = slot.take() {
                *slot = mic.offer(next);
            }
        }
        // Only removed instruments need silent delay lines. Return the
        // used storage in this same edit for disposal by the producer.
        for (id, blank) in &mut self.cleared {
            engine.mics[*id].retire(blank);
        }
    }
}

pub(super) struct Source {
    main: Box<Pickup>,
    spill: Vec<(usize, bool, Spill)>,
}
impl Source {
    pub(super) fn new(i: usize, kit: &Kit, geometry: &Geometry) -> Self {
        let mut source = Self {
            main: Pickup::prepare(i, kit, geometry),
            spill: Vec::with_capacity(N * 2),
        };
        for dest in 0..N {
            source.spill_to(i, dest, kit, geometry);
        }
        source
    }

    fn spill_to(&mut self, i: usize, dest: usize, kit: &Kit, geometry: &Geometry) {
        for bottom in [false, true] {
            if let Some(path) = Spill::between(i, dest, kit, bottom, geometry) {
                self.spill.push((dest, bottom, path));
            }
        }
    }

    pub(super) fn listen(&self, i: usize, kit: &Kit, solo: usize) -> Box<Pickup> {
        let mut pickup = self.main.clone();
        pickup.listen(i, kit, solo, &self.spill);
        pickup
    }

    fn refresh(&mut self, i: usize, delta: &Change, g: &Geometry) -> Option<Box<Pickup>> {
        let k = &delta.next.kit;
        let outgoing = delta.outgoing(i);
        let own = delta.own(i);
        if outgoing {
            *self = Self::new(i, k, g);
        } else {
            if own {
                self.main = Pickup::prepare(i, k, g);
            }
            if delta.receivers != 0 {
                self.spill
                    .retain(|&(dest, _, _)| delta.receivers & (1 << dest) == 0);
                for dest in (0..N).filter(|&id| delta.receivers & (1 << id) != 0) {
                    self.spill_to(i, dest, k, g);
                }
                self.spill.sort_unstable_by_key(|&(id, b, _)| (id, b));
            }
        }
        (outgoing || own || delta.mixed(i)).then(|| self.listen(i, k, delta.next.play.solo))
    }
}

// Keep signatures local to the stage that consumes them. In particular
// opening the hats, changing a stick or EQ and tuning a lug cannot move
// a source or any of the receivers.
fn dimensions(p: &Piece) -> [f32; 3] {
    [p.size, p.depth, p.thickness]
}

fn microphones(p: &Piece) -> (f32, Option<f32>, f32, f32, f32, Polar, bool, UnderMic) {
    (
        p.close,
        p.inside,
        p.radial,
        p.azimuth,
        p.angle,
        p.polar,
        p.proximity,
        p.under,
    )
}
fn levels(p: &Piece) -> (f32, f32, bool) {
    (p.level, p.bottom, p.invert)
}

fn geometry_changed(a: &Kit, b: &Kit) -> bool {
    let scene = |k: &Kit| {
        let s = k.space;
        (
            k.placement,
            k.positions,
            s.size(),
            [s.distance, s.spacing, s.height],
            k.bar,
            k.height,
            k.spread,
        )
    };
    scene(a) != scene(b)
        || a.pieces.iter().zip(&b.pieces).any(|(p, q)| {
            p.copy_of != q.copy_of
                || p.build.is_some() != q.build.is_some()
                || dimensions(p) != dimensions(q)
                || microphones(p) != microphones(q)
        })
}

struct Change<'a> {
    old: &'a Setup,
    next: &'a Setup,
    moved: u32,
    receivers: u32,
    boundaries: bool,
    common: bool,
    master: bool,
}

impl<'a> Change<'a> {
    fn new(old: &'a Setup, next: &'a Setup, g: &Geometry, h: &Geometry) -> Self {
        let (a, b) = (&old.kit, &next.kit);
        let mut moved = a.present ^ b.present;
        let mut receivers = moved;
        for i in 0..N {
            if g.instruments[i] != h.instruments[i] || a.pieces[i].role(i) != b.pieces[i].role(i) {
                moved |= 1 << i;
            }
            // A head can change the reflected spill reaching stationary
            // capsules, including when a tom loses its resonant head.
            let screened = |k: &Kit, geometry: &Geometry| {
                k.pieces[i].two_heads(i).then_some(geometry.instruments[i])
            };
            if g.close[i] != h.close[i] || screened(a, g) != screened(b, h) {
                receivers |= 1 << i;
            }
        }
        let boundaries = g.bounds.size != h.bounds.size
            || a.space.treatment.surfaces() != b.space.treatment.surfaces();
        Self {
            old,
            next,
            moved,
            receivers,
            boundaries,
            common: g.overhead != h.overhead
                || g.room != h.room
                || boundaries
                || a.align != b.align,
            master: a.overhead != b.overhead
                || a.reflections != b.reflections
                || a.bleed != b.bleed
                || old.play.solo != next.play.solo,
        }
    }
    fn field_changed(&self) -> bool {
        let (a, b) = (&self.old.kit.space, &self.next.kit.space);
        self.boundaries
            || a.treatment.modes != b.treatment.modes
            || a.treatment.physical != b.treatment.physical
            || (!b.treatment.physical && (a.rt60, a.damping) != (b.rt60, b.damping))
    }

    fn room_changed(&self) -> bool {
        let (a, b) = (&self.old.kit, &self.next.kit);
        let listen = |k: &Kit, i: usize| {
            let c = &k.channels[i];
            (levels(&k.pieces[i]), c.overhead, c.room, c.spill)
        };
        self.common
            || self.master
            || self.moved | self.receivers != 0
            || self.field_changed()
            || a.room != b.room
            || a.ambience != b.ambience
            || (0..N).any(|i| listen(a, i) != listen(b, i))
    }

    fn reproject(
        &self,
        network: &mut Network,
        g: &Geometry,
        banks: &Banks,
        after: &Plates,
    ) -> (Option<Box<Transfer>>, bool) {
        let (a, b) = (&self.old.kit, &self.next.kit);
        let mut tuned = a.present ^ b.present;
        let mut moved = self.moved;
        for i in 0..N {
            if banks.voices[i].is_some() {
                tuned |= 1 << i;
                if a.pieces[i].two_heads(i) != b.pieces[i].two_heads(i) {
                    moved |= 1 << i;
                }
            }
        }
        if tuned | moved != 0 || a.space.coupling_changed(&b.space) {
            network.update(b, g, after, |i| banks.voices[i].as_deref(), moved, tuned);
        } else if a.coupling == b.coupling {
            return (None, true);
        }
        // Only in-place retunes preserve the receiver basis. A solved
        // plate or a change of family requires new force coordinates.
        let compatible = a.present == b.present && tuned == banks.retunes;
        (Some(network.render(b.coupling)), compatible)
    }
    fn outgoing(&self, i: usize) -> bool {
        self.moved & (1 << i) != 0 || self.boundaries
    }
    fn own(&self, i: usize) -> bool {
        let (a, b) = (&self.old.kit.pieces[i], &self.next.kit.pieces[i]);
        self.common
            || microphones(a) != microphones(b)
            || a.two_heads(i) != b.two_heads(i)
            || (b.role(i) == SNARE && (a.wires, a.wire_gap) != (b.wires, b.wire_gap))
    }
    fn mixed(&self, i: usize) -> bool {
        let (a, b) = (&self.old.kit, &self.next.kit);
        let sends = |k: &Kit| (k.channels[i].overhead, k.channels[i].room);
        self.master
            || sends(a) != sends(b)
            || levels(&a.pieces[i]) != levels(&b.pieces[i])
            || (0..N).any(|d| {
                let spill = |k: &Kit| {
                    let gain = k.channels[d].spill[i] * k.bleed;
                    let p = k.pieces[d];
                    (
                        gain * p.level,
                        gain * p.bottom * if p.invert { -1. } else { 1. },
                    )
                };
                d != i
                    && (a.has(d) || b.has(d))
                    && percussion(i) == percussion(d)
                    && ((self.receivers & (1 << d) != 0 && spill(b) != (0., 0.))
                        || spill(a) != spill(b))
            })
    }
}

struct Scene {
    last: Setup,
    geometry: Geometry,
    sources: [Source; N],
    room: Option<room::Survey>,
    network: Network,
}
// The UI keeps the unscaled paths for future edits. The worker takes the
// very voices used to project the pressure network, plus its initial mix.
pub(super) struct Start {
    pub voices: [Box<Voice>; N],
    pub routes: Box<Edit>,
}

#[derive(Default)]
pub(super) struct Cache(Option<Box<Scene>>);
impl Cache {
    pub(super) fn start(&mut self, state: &Setup, plates: &Plates) -> Start {
        let g = Geometry::new(&state.kit);
        let voices = std::array::from_fn(|i| {
            let mut voice = Voice::placed(
                i,
                state.kit.pieces[i],
                plates.get(i).cloned(),
                g.footprints[i],
            );
            voice.grip.set(state.play.grips[i]);
            Box::new(voice)
        });
        let network = Network::new(&state.kit, &g, plates, Some(&voices));
        *self = Self::build(state, g, network);
        Start {
            voices,
            routes: self.initial(state),
        }
    }

    #[cfg(test)]
    pub(super) fn new(state: &Setup) -> Self {
        Self::with_plates(state, &Plates::default())
    }
    pub(super) fn with_plates(state: &Setup, plates: &Plates) -> Self {
        let g = Geometry::new(&state.kit);
        let network = Network::new(&state.kit, &g, plates, None);
        Self::build(state, g, network)
    }
    fn build(state: &Setup, g: Geometry, network: Network) -> Self {
        let sources = std::array::from_fn(|i| Source::new(i, &state.kit, &g));
        Self(Some(Box::new(Scene {
            last: *state,
            room: room::Survey::new(&state.kit, &g),
            network,
            geometry: g,
            sources,
        })))
    }
    pub(super) fn geometry(&self) -> &Geometry {
        &self.0.as_ref().unwrap().geometry
    }
    pub(super) fn initial(&self, state: &Setup) -> Box<Edit> {
        let scene = self.0.as_ref().unwrap();
        Box::new(Edit {
            cleared: Vec::new(),
            pickups: std::array::from_fn(|i| {
                Some(scene.sources[i].listen(i, &state.kit, state.play.solo))
            }),
            transfer: Some(scene.network.render(state.kit.coupling)),
            compatible: false,
            room: Some(room::Plan::prepare(state, scene.room.as_ref())),
        })
    }
    #[cfg(test)]
    fn edit(&mut self, state: &Setup) -> Option<Box<Edit>> {
        self.update(state, &Plates::default(), &Plates::default())?
            .scene
    }

    pub(super) fn update(
        &mut self,
        state: &Setup,
        before: &Plates,
        after: &Plates,
    ) -> Option<Banks> {
        let k = &state.kit;
        let Some(scene) = &mut self.0 else {
            *self = Self::with_plates(state, after);
            let mut banks = Banks::prepare(k, before, after, self.geometry());
            banks.scene = Some(self.initial(state));
            return Some(banks);
        };
        let last = &scene.last;
        if *k == last.kit && state.play.solo == last.play.solo && before == after {
            return None;
        }
        let geometry = geometry_changed(&last.kit, k).then(|| Geometry::new(k));
        let current = geometry.as_ref().unwrap_or(&scene.geometry);
        let mut banks = Banks::prepare(k, before, after, current);
        banks.retune(&last.kit, k, after, &scene.geometry, current);
        let delta = Change::new(last, state, &scene.geometry, current);
        let pickups: [_; N] = std::array::from_fn(|i| scene.sources[i].refresh(i, &delta, current));
        let (transfer, compatible) = delta.reproject(&mut scene.network, current, &banks, after);
        let room = delta.room_changed().then(|| {
            if delta.field_changed() {
                scene.room = room::Survey::new(k, current);
            } else if let Some(survey) = &mut scene.room
                && (geometry.is_some() || delta.moved != 0)
            {
                survey.place(k, current, delta.moved);
            }
            room::Plan::prepare(state, scene.room.as_ref())
        });
        if let Some(g) = geometry {
            scene.geometry = g;
        }
        let removed = last.kit.present & !k.present;
        scene.last = *state;
        if room.is_none() && transfer.is_none() && pickups.iter().all(Option::is_none) {
            return None;
        }
        banks.scene = Some(Box::new(Edit {
            pickups,
            cleared: (0..N)
                .filter(|i| removed & (1 << i) != 0)
                .map(|id| (id, History::new()))
                .collect(),
            transfer,
            compatible,
            room,
        }));
        Some(banks)
    }
}

impl Banks {
    fn retune(
        &mut self,
        old: &Kit,
        kit: &Kit,
        plates: &Plates,
        previous: &Geometry,
        current: &Geometry,
    ) {
        for (i, &q) in kit.pieces.iter().enumerate() {
            if self.voices[i].is_some() {
                continue;
            }
            let p = &old.pieces[i];
            if !q.same_construction(p) {
                self.voices[i] = Some(Box::new(Voice::placed(
                    i,
                    q,
                    plates.get(i).cloned(),
                    current.footprints[i],
                )));
                if p.role(i) == q.role(i) && p.build.map(|b| b.family) == q.build.map(|b| b.family)
                {
                    self.retunes |= 1 << i;
                }
            } else if previous.footprints[i] != current.footprints[i] {
                self.projections[i] = Some(Box::new(Projection::prepare(
                    q.role(i),
                    q.build,
                    current.footprints[i],
                    plates.get(i).map(AsRef::as_ref),
                )));
            }
        }
    }
}

#[cfg(test)]
impl Engine {
    pub(super) fn edit(&mut self, state: Setup, pedal: bool) {
        let mut cache = Cache::new(&self.state);
        let plates = Plates::default();
        if let Some(mut banks) = cache.update(&state, &plates, &plates) {
            self.mount(&mut banks, &state.kit);
        }
        self.apply(state, pedal);
    }
}
