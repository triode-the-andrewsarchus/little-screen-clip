//! Prepared specular arrivals plus a diffuse late field. All delay storage
//! is allocated at stream creation. Distances are in metres.
use super::*;
mod field;
use crate::tools::live_audio::effects::Convolver;
pub use field::Resonances;
pub(super) use field::Survey;

const CAPTURES: [&[u8]; 3] = [
    include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/assets/live_audio/room-wood.wav"
    )),
    include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/assets/live_audio/room-wide.wav"
    )),
    include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/assets/live_audio/room-balcony.wav"
    )),
];

// These fixed, checked-in responses are stereo PCM16. Only prepare them
// when creating the stream. Changing presets never plans an FFT.
fn prepare(bytes: &[u8]) -> [Convolver; 2] {
    let mut reader =
        hound::WavReader::new(std::io::Cursor::new(bytes)).expect("bundled room response");
    let mut channels = [Vec::new(), Vec::new()];
    for (n, x) in reader.samples::<i16>().enumerate() {
        channels[n % 2].push(x.expect("bundled stereo PCM16") as f32 / 32768.);
    }
    channels.map(|ir| Convolver::new(&ir))
}

#[derive(Default, Clone, Copy)]
struct Radiation {
    cancellation: f32,
    front: f32,
    back: f32,
}
impl Radiation {
    // Low head motion is directional. The short waves reach the room
    // from both faces, especially the wires on the bottom of a snare.
    // These are effective pressure weights, independent of mic controls.
    fn new(id: usize, along: f32, up: f32, brightness: f32) -> Self {
        let (cancellation, front, back) = match kind(id) {
            KICK => (1. - 0.65 * along.abs(), 1.36, 0.84),
            SNARE => (0.39 - 0.27 * up, 0.74, 2.10 - 1.11 * up),
            2..HAT => (1. - 0.25 * up.abs(), 1.48, 0.),
            _ => (0., 1., 0.),
        };
        Self {
            cancellation,
            front: brightness * front,
            back: brightness * back,
        }
    }
    fn sample(self, [body, detail, _, _, back, low]: [f32; 6]) -> f32 {
        body - self.cancellation * low + self.front * detail + self.back * back
    }
}

#[derive(Default, Clone)]
pub(super) struct Early {
    paths: [paths::PickupPaths; 2],
    pub(super) send: f32,
}
impl Early {
    #[cfg(test)]
    pub fn set(&mut self, id: usize, k: &Kit) {
        self.configure(id, k, &Geometry::new(k));
    }
    pub fn configure(&mut self, id: usize, k: &Kit, geometry: &Geometry) {
        self.send = k.channels[id].room;
        for (i, pair) in self.paths.iter_mut().enumerate() {
            let target = paths::Destination::Room(i);
            pair.prepare(
                &paths::Projector {
                    id,
                    target,
                    geometry,
                    kit: k,
                },
                0.,
            );
        }
    }
    pub(super) fn shared(&self, old: &Self) -> bool {
        self.send == old.send && self.paths.iter().zip(&old.paths).all(|(a, b)| a.shared(b))
    }
    pub fn clear(&mut self) {
        for path in &mut self.paths {
            path.reset();
        }
    }
    pub fn feed(&mut self, mic: &History, pair: &mut [f32; 2]) {
        if self.send == 0. || mic.quiet >= HISTORY {
            return;
        }
        for (out, paths) in pair.iter_mut().zip(&mut self.paths) {
            *out += self.send * paths.sample(mic);
        }
    }
}

/// The measured pair has no movable virtual receiver. Its only input
/// is an isolated, dry sum of the radiators, never the room bus.
#[derive(Default)]
struct Capture {
    index: Option<usize>,
    sends: Vec<(usize, f32, Radiation)>,
    level: f32,
}
impl Capture {
    fn new(k: &Kit, solo: usize) -> Self {
        let index = (k.ambience as usize).checked_sub(1);
        let mut sends = Vec::new();
        if index.is_some() {
            for (id, channel) in k.channels.iter().take(N).enumerate() {
                if k.has(id) && channel.room != 0. {
                    sends.push((id, channel.room, Radiation::new(k.role(id), 0.65, 0., 1.)));
                }
            }
        }
        Self {
            index,
            sends,
            level: if matches!(solo, 0 | 4) { k.room } else { 0. },
        }
    }

    fn dry(&self, sources: &[Mics; N]) -> f32 {
        let mut dry = 0.;
        for &(id, send, p) in &self.sends {
            let history = &sources[id].history;
            if history.quiet < HISTORY {
                let cursor = history.pos.wrapping_sub(1) & (HISTORY - 1);
                dry += send * p.sample(history.line[cursor]);
            }
        }
        dry
    }
}

struct Captured(Vec<[Convolver; 2]>);

impl Captured {
    fn new() -> Self {
        Self(CAPTURES.into_iter().map(prepare).collect())
    }
    fn start(&mut self, old: &Capture, new: &Capture, running: bool) -> u16 {
        if old.index != new.index {
            if let Some(i) = new.index {
                for channel in &mut self.0[i] {
                    channel.reset();
                }
            }
            // The captured IR has 256 samples of convolution latency.
            // Let that first block arrive before fading out the old room.
            if running {
                return 1440;
            }
        }
        if running { 480 } else { 0 }
    }

    fn render(&mut self, index: Option<usize>, dry: f32, modeled: [f32; 2]) -> [f32; 2] {
        match index {
            Some(i) => [0, 1].map(|side| self.0[i][side].sample(dry)),
            None => modeled,
        }
    }

    fn mix(
        &mut self,
        mics: &[Mics; N],
        modeled: [f32; 2],
        current: &Capture,
        previous: Option<(&Capture, f32)>,
    ) -> [f32; 2] {
        let dry = current.dry(mics);
        let Some((old, t)) = previous else {
            return self
                .render(current.index, dry, modeled)
                .map(|x| x * current.level);
        };
        let blend = |a: f32, b: f32| t * a + (1. - t) * b;
        if current.index == old.index {
            // A send or level edit must never run a convolver twice per frame.
            let level = blend(old.level, current.level);
            return self
                .render(current.index, blend(old.dry(mics), dry), modeled)
                .map(|x| x * level);
        }
        let a = self.render(old.index, old.dry(mics), modeled);
        let b = self.render(current.index, dry, modeled);
        [0, 1].map(|i| blend(a[i] * old.level, b[i] * current.level))
    }
}

#[derive(Default)]
pub(super) struct Plan {
    pair: Capture,
    space: field::Layout,
}

impl Plan {
    pub(super) fn prepare(s: &Setup, survey: Option<&Survey>) -> Box<Self> {
        let k = &s.kit;
        Box::new(Self {
            pair: Capture::new(k, s.play.solo),
            space: survey
                .map(|room| room.listen(k, s.play.solo))
                .unwrap_or_default(),
        })
    }
}

pub(super) struct RoomSound {
    plan: Box<Plan>,
    motion: Transition<Plan>,
    field: field::Field,
    captured: Captured,
    running: bool,
}

impl RoomSound {
    pub(super) fn new() -> Self {
        Self {
            plan: Box::default(),
            motion: Transition::default(),
            field: field::Field::new(),
            captured: Captured::new(),
            running: false,
        }
    }
    pub(super) fn offer(&mut self, next: Box<Plan>) -> Option<Box<Plan>> {
        self.motion.offer(&mut self.plan, next, |old, new| {
            new.space.inherit(&old.space);
            self.captured.start(&old.pair, &new.pair, self.running)
        })
    }
    pub(super) fn process(&mut self, mics: &[Mics; N], buses: &mut Levels) {
        self.running = true;
        let mut prior = self.motion.previous();
        self.field.process(
            mics,
            buses,
            &mut self.plan.space,
            prior.as_mut().map(|(p, t)| (&mut p.space, *t)),
        );
        buses[ROOM] = self.captured.mix(
            mics,
            buses[ROOM],
            &self.plan.pair,
            prior.as_ref().map(|(p, t)| (&p.pair, *t)),
        );
        if prior.is_some() {
            self.motion.advance(&mut self.plan, |old, new| {
                new.space.inherit(&old.space);
                self.captured.start(&old.pair, &new.pair, true)
            });
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn image_sources_follow_room_geometry_and_ignore_overhead_movement() {
        let mut k = Kit::default();
        let arrivals = |kit: &Kit| {
            let g = Geometry::new(kit);
            [0, 1].map(|side| {
                let target = paths::Destination::Room(side);
                let p = paths::Projector {
                    id: HAT,
                    target,
                    geometry: &g,
                    kit,
                };
                let direct = p.ray(p.origin(false));
                for reflection in p.images(false) {
                    assert!(reflection.ray.distance > direct.distance);
                }
                direct.distance
            })
        };
        for preset in Room::PRESETS {
            k.space = preset.room;
            assert!(k.valid());
            let [left, right] = arrivals(&k);
            assert!(left < right);
            k.height = 241.;
            k.spread = 115.;
            assert_eq!(left, arrivals(&k)[0]);
            k.space.spacing = 0.;
            let [a, b] = arrivals(&k);
            assert_eq!(a, b);
        }
    }

    #[test]
    fn room_hears_the_wire_bed_and_the_floor_sees_more_of_it() {
        let k = Kit::default();
        let mut mic = Mics::new();
        // Isolate the underside without the top or the low-band history.
        let mut underside = [0.; 6];
        underside[4] = 1.;
        mic.history.line.fill(underside);
        for t in 0..HISTORY {
            mic.history.back.emit(t, 1., 0.);
        }
        mic.history.quiet = 0;
        mic.current.early.set(SNARE, &k);
        let mut pair = [0.; 2];
        mic.current.early.feed(&mic.history, &mut pair);
        assert!(pair.iter().all(|v| *v > 0.));
        let g = Geometry::new(&k);
        let p = paths::Projector {
            id: SNARE,
            target: paths::Destination::Room(0),
            geometry: &g,
            kit: &k,
        };
        let amplitude = |wall| {
            let r =
                Ray::reflected(&g.bounds, p.origin(true), g.room[0].position, wall, None).unwrap();
            p.arrival(r, true).gain[1]
        };
        let floor = amplitude(Wall::Floor);
        let ceiling = amplitude(Wall::Ceiling);
        assert!(floor > ceiling && ceiling > 0.);
        mic.current.early.set(CRASH, &k);
        let mut pair = [0.; 2];
        mic.current.early.feed(&mic.history, &mut pair);
        assert_eq!(pair, [0.; 2]);
    }
}

#[test]
fn measured_rooms_preserve_stereo_arrivals_and_clear_tails_on_switch() {
    let mut room = Captured::new();
    let mut kit = Kit {
        room: 1.,
        ..Default::default()
    };
    for (n, (space, _)) in Ambience::ALL.into_iter().skip(1).enumerate() {
        let input = hound::WavReader::new(std::io::Cursor::new(CAPTURES[n])).unwrap();
        assert_eq!(input.spec().channels, 2);
        assert_eq!(input.spec().sample_rate, 48000);
        kit.ambience = space;
        let pair = Capture::new(&kit, 4);
        room.start(&Capture::default(), &pair, false);
        let mut stereo = 0.;
        let mut power = 0.;
        let frames = input.duration() as usize;
        let mut published = input.into_samples::<i16>();
        for index in 0..(frames + 256) {
            let frame = room.render(pair.index, f32::from(index == 0), [1.; 2]);
            for channel in frame {
                let expected = if index < 256 {
                    0.
                } else {
                    published.next().unwrap().unwrap() as f32 / 32768.
                };
                assert!(
                    (channel - expected).abs() < 1e-5,
                    "{index} {channel} vs {expected}"
                );
            }
            power += frame[0] * frame[0];
            stereo += (frame[0] - frame[1]).abs();
        }
        assert!(
            stereo > 0.1 && (0.4..0.5).contains(&power),
            "{stereo} {power}"
        );
        room.render(pair.index, 1., [0.; 2]);
        let modeled = Capture::default();
        room.start(&pair, &modeled, true);
        room.start(&modeled, &pair, true);
        for _ in 0..2400 {
            assert_eq!(room.render(pair.index, 0., [1.; 2]), [0.; 2]);
        }
    }
}
