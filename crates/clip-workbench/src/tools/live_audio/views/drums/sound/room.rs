//! First-order image sources plus a diffuse late field. All delay storage
//! is allocated at stream creation. Distances are in metres.
use super::*;
use crate::tools::live_audio::effects::Convolver;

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

#[derive(Default, Clone, Copy)]
struct Path {
    delay: usize,
    fraction: f32,
    level: f32,
    radiation: Radiation,
}
impl Path {
    fn new(
        id: usize,
        ray: Ray,
        geometry: &Geometry,
        mic: placement::Capsule,
        gain: f32,
        brightness: f32,
    ) -> Self {
        let samples = travel(ray.distance);
        debug_assert!(samples < (HISTORY - 1) as f32);
        let axial = geometry.instruments[id].axes.normal.dot(&ray.departure);
        Self {
            delay: samples as usize,
            fraction: samples.fract(),
            level: gain * ray.response(mic) / ray.distance.max(0.75),
            radiation: Radiation::new(id, axial, axial, brightness),
        }
    }

    #[inline]
    fn sample<const OMNI: bool>(&self, mic: &History) -> f32 {
        let j = mic.pos.wrapping_sub(self.delay);
        let at = |i: usize| {
            let frame = mic.line[i & (HISTORY - 1)];
            if OMNI {
                frame[0] + self.radiation.front * frame[1]
            } else {
                self.radiation.sample(frame)
            }
        };
        let a = at(j);
        self.level * (a + self.fraction * (at(j.wrapping_sub(1)) - a))
    }
}

#[derive(Default, Clone)]
pub(super) struct Early {
    paths: [[Path; 7]; 2],
    pub(super) send: f32,
    omni: bool,
    recorded_send: Option<Radiation>,
}
impl Early {
    #[cfg(test)]
    pub fn set(&mut self, id: usize, k: &Kit) {
        self.configure(id, k, &Geometry::new(k));
    }
    pub fn configure(&mut self, id: usize, k: &Kit, geometry: &Geometry) {
        let room = k.space;
        let source = geometry.instruments[id].anchor;
        let size = geometry.bounds.size;
        self.send = k.channels[id].room;
        // The recorded spaces have one fixed source position. Use a
        // representative radiation angle regardless of adjustable geometry.
        self.recorded_send =
            (k.ambience != Ambience::Modeled).then(|| Radiation::new(id, 0.65, 0., 1.));
        if self.recorded_send.is_some() {
            return;
        }
        // Mean free path 4V/S. Approximate the wall reflection amplitude
        // from the requested decay over that flight time.
        let mean = 2. / size.iter().map(|x| 1. / x).sum::<f32>();
        let reflect = (-6.908 * mean / (SOUND_SPEED * room.rt60)).exp();
        for (paths, receiver) in self.paths.iter_mut().zip(geometry.room) {
            paths[0] = Path::new(
                id,
                Ray::direct(source, receiver.position),
                geometry,
                receiver,
                1.,
                1.,
            );
            for (path, wall) in paths[1..].iter_mut().zip(Wall::ALL) {
                *path = Ray::reflected(&geometry.bounds, source, receiver.position, wall, None)
                    .map(|ray| {
                        Path::new(
                            id,
                            ray,
                            geometry,
                            receiver,
                            reflect,
                            1. - room.damping * 0.52,
                        )
                    })
                    .unwrap_or_default();
            }
        }
        // Many instruments have no directional or rear path. Choose once
        // per routing change, outside the 28 delayed reads per sample.
        self.omni = self
            .paths
            .iter()
            .flatten()
            .all(|p| p.radiation.cancellation == 0. && p.radiation.back == 0.);
    }
    pub fn feed(&self, mic: &History, pair: &mut [f32; 2]) {
        if self.send == 0. || mic.quiet >= HISTORY {
            return;
        }
        if let Some(radiation) = self.recorded_send {
            // One source position per capture. Preserve the measured
            // left/right arrival times and avoid a second early field.
            let dry = self.send * radiation.sample(mic.line[mic.pos]);
            pair[0] += dry;
            pair[1] += dry;
            return;
        }
        for (out, paths) in pair.iter_mut().zip(&self.paths) {
            *out += self.send
                * if self.omni {
                    paths.iter().map(|p| p.sample::<true>(mic)).sum::<f32>()
                } else {
                    paths.iter().map(|p| p.sample::<false>(mic)).sum::<f32>()
                };
        }
    }
}

struct Line {
    data: Vec<f32>,
    index: usize,
    gain: f32,
    low: f32,
}
struct Field {
    lines: [Line; 8],
    reflections: [Scatter<512>; 2],
    pos: usize,
    damping: f32,
    diffuse: f32,
    early: f32,
    width: f32,
}
impl Field {
    fn new(lengths: [usize; 8]) -> Self {
        let lines = lengths.map(|n| Line {
            data: vec![0.; n],
            index: 0,
            gain: 0.,
            low: 0.,
        });
        Self {
            lines,
            // Equal total path lengths on both sides, different individual
            // reflections. Preserve arrival time and spread the first echoes.
            reflections: [[41, 97, 179, 313], [61, 79, 131, 359]].map(|delays| Scatter {
                gain: 0.64,
                wet: 1.,
                delays,
                ..Default::default()
            }),
            pos: 0,
            early: 0.,
            damping: 0.,
            diffuse: 0.,
            width: 0.,
        }
    }
    fn clear(&mut self) {
        for path in &mut self.reflections {
            path.clear();
        }
        for line in &mut self.lines {
            line.data.fill(0.);
            line.low = 0.;
        }
    }
    fn set(&mut self, rt60: f32, damping: f32, width: f32, early: f32, diffuse: f32) {
        self.damping = 1. - (-std::f32::consts::TAU * (17500. - 16200. * damping) / RATE).exp();
        self.width = width;
        self.early = early;
        self.diffuse = diffuse;
        for line in &mut self.lines {
            line.gain = (-6.908 * line.data.len() as f32 / (RATE * rt60)).exp();
        }
    }
    fn process(&mut self, input: [f32; 2]) -> [f32; 2] {
        let mut out = [0.; 2];
        let mut sum = 0.;
        for (i, line) in self.lines.iter_mut().enumerate() {
            let v = line.data[line.index];
            line.low += self.damping * (v - line.low);
            sum += line.low;
            out[i % 2] += line.low * if i < 4 { 0.5 } else { -0.5 };
        }
        for (i, line) in self.lines.iter_mut().enumerate() {
            // Orthogonal Householder mixing keeps the loop passive before
            // applying the lowpass and per-path loss. Offset the return
            // permutation so even a centred impulse excites both sides.
            let feedback = 0.25 * sum - line.low;
            let sample = 0.5 * input[(i / 2) % 2] + feedback * line.gain;
            line.data[line.index] = if sample.abs() < 1e-20 { 0. } else { sample };
            line.index = (line.index + 1) % line.data.len();
        }
        for side in 0..2 {
            let pressure = self.early * input[side] + self.diffuse * out[side];
            out[side] = self.reflections[side].phase(pressure, self.pos);
        }
        self.pos = self.pos.wrapping_add(1);
        let mid = (out[0] + out[1]) * 0.5;
        [0, 1].map(|side| mid + self.width * (out[side] - mid))
    }
}

// Short paths to the overhead bar. Keep the bottom end coherent and
// scatter the upper part of the wavefront, independently of the room fader.
pub(super) struct OverheadField {
    field: Field,
    body: [f32; 2],
    kick_body: [f32; 2],
    amount: f32,
}
impl OverheadField {
    pub fn new() -> Self {
        Self {
            field: Field::new([251, 317, 439, 503, 643, 743, 859, 1019]),
            body: [0.; 2],
            kick_body: [0.; 2],
            amount: 0.,
        }
    }
    pub fn set(&mut self, k: &Kit, solo: usize) {
        let amount = if matches!(solo, 0 | 3) && k.overhead > 0. {
            k.reflections / 0.65 * (k.height / 120.).clamp(0.5, 1.25)
        } else {
            0.
        };
        if amount == 0. && self.amount != 0. {
            self.field.clear();
            self.body = [0.; 2];
            self.kick_body = [0.; 2];
        }
        self.amount = amount;
        let rt60 = 0.425 * (k.space.rt60 / 0.62).sqrt();
        if k.spread == 0. {
            for history in [&mut self.body, &mut self.kick_body] {
                *history = [0.5 * (history[0] + history[1]); 2];
            }
        }
        let width = 1. - (-0.06 * k.spread).exp();
        self.field
            .set(rt60, 0.4 * k.space.damping, width, 0.58, 0.76);
    }
    pub fn process(&mut self, kit: [f32; 2], kick: [f32; 2]) -> [f32; 2] {
        let input = [0, 1].map(|i| kit[i] + kick[i]);
        if self.amount == 0. {
            return input;
        }
        let presence = [0, 1].map(|i| {
            // More of the kick's low-mid energy reaches the diffuse field.
            // Estimate the two corners from the early and late spectra of
            // recorded overhead pairs. Both feed the same reflection paths.
            self.body[i] += 0.11 * (kit[i] - self.body[i]);
            self.kick_body[i] += 0.024 * (kick[i] - self.kick_body[i]);
            input[i] - self.body[i] - self.kick_body[i]
        });
        let wet = self.field.process(presence);
        [0, 1].map(|i| input[i] + self.amount * (wet[i] - 0.32 * presence[i]))
    }
}

pub(super) struct Tail {
    field: Field,
    spaces: Vec<[Convolver; 2]>,
    active: Option<usize>,
    gain: f32,
}
impl Tail {
    pub fn new() -> Self {
        Self {
            field: Field::new([883, 1061, 1193, 1301, 1499, 1699, 1867, 2081]),
            spaces: CAPTURES.into_iter().map(prepare).collect(),
            active: None,
            gain: 0.,
        }
    }
    pub fn set(&mut self, k: &Kit, solo: usize) {
        let active = (k.ambience as usize).checked_sub(1);
        if self.active != active {
            self.active = active;
            if let Some(index) = active {
                for convolution in &mut self.spaces[index] {
                    convolution.reset();
                }
            } else {
                self.field.clear();
            }
        }
        let r = k.space;
        self.gain = if matches!(solo, 0 | 4) { k.room } else { 0. };
        let width = 1. - (-3. * r.spacing).exp();
        let diffuse = 0.72 * (r.rt60 / 0.62).sqrt().min(1.5);
        self.field.set(r.rt60, r.damping, width, 0.68, diffuse);
    }
    pub fn process(&mut self, input: [f32; 2]) -> [f32; 2] {
        if let Some(index) = self.active {
            return [0, 1].map(|i| self.gain * self.spaces[index][i].sample(input[i]));
        }
        self.field.process(input).map(|s| s * self.gain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overhead_reflections_respect_spacing_and_clear_on_bypass() {
        let mut k = Kit {
            room: 0.,
            ..Kit::default()
        };
        let mut pair = OverheadField::new();
        for spacing in [90., 0.] {
            k.spread = spacing;
            pair.set(&k, 3);
            let first = pair.process([1.; 2], [0.; 2]);
            assert!(first[0] > 0.5);
            let mut stereo = 0.;
            let mut energy = 0.;
            for _ in 0..2400 {
                let [l, r] = pair.process([0.; 2], [0.; 2]);
                stereo += (l - r).abs();
                energy += l * l + r * r;
            }
            assert!(energy > 0.1);
            assert_eq!(stereo > 0., spacing > 0.);
            pair.set(&k, 1);
            assert_eq!(pair.process([0.; 2], [0.; 2]), [0.; 2]);
            pair.set(&k, 0);
            for _ in 0..2400 {
                assert_eq!(pair.process([0.; 2], [0.; 2]), [0.; 2]);
            }
        }
        k.spread = 90.;
        pair.set(&k, 3);
        pair.process([1., 0.], [0., 1.]);
        k.spread = 0.;
        pair.set(&k, 3);
        for _ in 0..1200 {
            let [left, right] = pair.process([0.; 2], [0.; 2]);
            assert_eq!(left, right);
        }
        k.reflections = 0.;
        pair.set(&k, 0);
        assert_eq!(pair.process([0.8, -0.1], [0.; 2]), [0.8, -0.1]);
    }

    #[test]
    fn kick_reflections_retain_more_upper_bass_on_the_same_paths() {
        let mut field = OverheadField::new();
        let kit = Kit::default();
        let [other, kick] = [false, true].map(|is_kick| {
            field.set(&kit, 3);
            let mut tail = 0.;
            for n in 0..7200 {
                let sample = if n < 1600 {
                    (std::f32::consts::TAU * 150. * n as f32 / RATE).sin()
                } else {
                    0.
                };
                let mut sends = [[0.; 2]; 2];
                sends[usize::from(is_kick)] = [sample; 2];
                let pair = field.process(sends[0], sends[1]);
                if n >= 2400 {
                    tail += pair[0].powi(2) + pair[1].powi(2);
                }
            }
            field.set(&kit, 1);
            tail
        });
        assert!(other > 0. && kick > 3. * other);
    }

    #[test]
    fn image_sources_follow_room_geometry_and_ignore_overhead_movement() {
        let mut k = Kit::default();
        let mut early = Early::default();
        for (_, room) in Room::PRESETS {
            k.space = room;
            assert!(k.valid());
            early.set(HAT, &k);
            let left = early.paths[0][0].delay;
            assert!(left < early.paths[1][0].delay);
            for paths in &early.paths {
                for reflection in &paths[1..] {
                    assert!(reflection.delay > paths[0].delay);
                    assert!(reflection.level < paths[0].level);
                }
            }
            k.height = 241.;
            k.spread = 115.;
            early.set(HAT, &k);
            assert_eq!(left, early.paths[0][0].delay);
            k.space.spacing = 0.;
            early.set(HAT, &k);
            assert_eq!(early.paths[0][0].delay, early.paths[1][0].delay);
        }
    }

    #[test]
    fn room_hears_the_wire_bed_and_the_floor_sees_more_of_it() {
        let mut k = Kit::default();
        let mut mic = Mics::new();
        // Isolate the underside without the top or the low-band history.
        let mut underside = [0.; 6];
        underside[4] = 1.;
        mic.history.line.fill(underside);
        mic.history.quiet = 0;
        for (space, _) in Ambience::ALL {
            k.ambience = space;
            mic.current.early.set(SNARE, &k);
            let mut pair = [0.; 2];
            mic.current.early.feed(&mic.history, &mut pair);
            assert!(pair.iter().all(|v| *v > 0.));
            if space == Ambience::Modeled {
                let paths = mic.current.early.paths[0];
                let floor = paths[5].radiation.sample(underside);
                let ceiling = paths[6].radiation.sample(underside);
                assert!(floor > ceiling && ceiling > 0.);
            } else {
                // The capture is already stereo and has its own flight time.
                k.space = Room::PRESETS[3].1;
                mic.current.early.set(SNARE, &k);
                let mut moved = [0.; 2];
                mic.current.early.feed(&mic.history, &mut moved);
                assert_eq!(moved, pair);
            }
        }
        mic.current.early.set(CRASH, &k);
        let mut pair = [0.; 2];
        mic.current.early.feed(&mic.history, &mut pair);
        assert_eq!(pair, [0.; 2]);
    }

    #[test]
    fn early_room_reflections_spread_before_the_late_field_and_clear_on_switch() {
        let mut k = Kit {
            room: 1.,
            ..Kit::default()
        };
        let mut tail = Tail::new();
        tail.set(&k, 0);
        let mut side = 0.;
        let mut energy = 0.;
        for i in 0..850 {
            let [l, r] = tail.process([f32::from(i == 0); 2]);
            side += (l - r).powi(2);
            energy += l * l + r * r;
        }
        assert!(energy > 0.1 && side > 0.4 * energy);
        k.ambience = Ambience::Wood;
        tail.set(&k, 0);
        k.ambience = Ambience::Modeled;
        tail.set(&k, 0);
        for _ in 0..2400 {
            assert_eq!(tail.process([0.; 2]), [0.; 2]);
        }
    }

    #[test]
    fn late_field_decays_and_respects_mic_spacing_and_solo() {
        let [booth, hall] = [0, 3].map(|i| {
            let mut k = Kit {
                space: Room::PRESETS[i].1,
                ..Default::default()
            };
            k.space.spacing = 0.;
            let mut tail = Tail::new();
            tail.set(&k, 0);
            tail.process([1.; 2]);
            let mut energy = [0.; 3];
            for j in 0..96000 {
                let [l, r] = tail.process([0.; 2]);
                assert_eq!(l, r);
                energy[if j < 9600 {
                    0
                } else if j < 48000 {
                    1
                } else {
                    2
                }] += l * l;
            }
            assert!(energy[0] > 0. && energy[0] > energy[1] && energy[1] > energy[2]);
            tail.set(&k, 1);
            assert_eq!(tail.process([1.; 2]), [0.; 2]);
            energy[1] / energy[0]
        });
        assert!(hall > booth * 100.);
    }
}

#[test]
fn measured_rooms_preserve_stereo_arrivals_and_clear_tails_on_switch() {
    let mut room = Tail::new();
    let mut kit = Kit {
        room: 1.,
        ..Default::default()
    };
    for (n, (space, _)) in Ambience::ALL.into_iter().skip(1).enumerate() {
        let input = hound::WavReader::new(std::io::Cursor::new(CAPTURES[n])).unwrap();
        assert_eq!(input.spec().channels, 2);
        assert_eq!(input.spec().sample_rate, 48000);
        kit.ambience = space;
        room.set(&kit, 4);
        let mut stereo = 0.;
        let mut power = 0.;
        let frames = input.duration() as usize;
        let mut published = input.into_samples::<i16>();
        for index in 0..(frames + 256) {
            let frame = room.process([f32::from(index == 0); 2]);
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
        room.process([1.; 2]);
        kit.ambience = Ambience::Modeled;
        room.set(&kit, 4);
        kit.ambience = space;
        room.set(&kit, 4);
        for _ in 0..2400 {
            assert_eq!(room.process([0.; 2]), [0.; 2]);
        }
    }
}
