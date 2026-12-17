//! Instrument slots are stable in saves, recorded hits and the mixer.
//! A slot owns its own motion, delayed sound and microphone histories.
use super::*;
use serde::{Deserializer, de::Error};

pub const fn kind(id: usize) -> usize {
    match id {
        LEFT_KICK => KICK,
        RACK_3 | RACK_4 => 3,
        FLOOR_2 | FLOOR_3 => 4,
        CRASH_2 => CRASH,
        _ => id,
    }
}
pub fn tom(id: usize) -> bool {
    (2..HAT).contains(&kind(id))
}
pub fn percussion(id: usize) -> bool {
    (TIMP..=ROTO).contains(&id)
}
pub const TOMS: [usize; 7] = [2, 3, RACK_3, RACK_4, 4, FLOOR_2, FLOOR_3];
const ORIGINAL: usize = ROTO + 1;
pub(super) const fn original() -> u32 {
    (1 << ORIGINAL) - 1
}
const AUX: u32 = (1 << TIMP) | (1 << TAIKO) | (1 << ROTO);

impl Kit {
    pub fn has(&self, id: usize) -> bool {
        id < N && self.present & (1 << id) != 0
    }
    pub(super) fn valid_roster(&self) -> bool {
        let required = AUX | (1 << KICK) | (1 << SNARE) | (1 << HAT);
        self.present & required == required && self.present >> N == 0
    }
    pub fn home_positions(&self) -> Positions {
        (5..KITS.len())
            .map(Kit::preset)
            .find(|k| k.present == self.present)
            .map(|k| k.positions)
            .unwrap_or_default()
    }
    pub fn bank(&self, aux: bool) -> impl Iterator<Item = usize> + Clone + use<> {
        let mask = self.present;
        [
            KICK, LEFT_KICK, SNARE, 2, 3, RACK_3, RACK_4, 4, FLOOR_2, FLOOR_3, HAT, CRASH, CRASH_2,
            RIDE, SPLASH, CHINA, TIMP, TAIKO, ROTO,
        ]
        .into_iter()
        .filter(move |&i| percussion(i) == aux && mask & (1 << i) != 0)
    }
}

// The three bus strips used to immediately follow the first 13 mics.
fn expand<'de, D: Deserializer<'de>, T: Copy + Deserialize<'de>, const L: usize>(
    d: D,
    defaults: impl FnOnce() -> [T; L],
) -> Result<[T; L], D::Error> {
    let v = Vec::<T>::deserialize(d)?;
    if v.len() == ORIGINAL + (L - N) {
        let mut out = defaults();
        out[..ORIGINAL].copy_from_slice(&v[..ORIGINAL]);
        out[N..].copy_from_slice(&v[ORIGINAL..]);
        Ok(out)
    } else {
        v.try_into()
            .map_err(|_| D::Error::custom("Invalid drum channel count"))
    }
}
pub(super) fn mixer<'de, D: Deserializer<'de>>(d: D) -> Result<[Channel; CHANNELS], D::Error> {
    expand(d, channels)
}
pub(super) fn positions<'de, D: Deserializer<'de>>(d: D) -> Result<[[f32; 2]; N], D::Error> {
    expand(d, || Positions::default().0)
}
pub(super) fn pieces<'de, D: Deserializer<'de>>(d: D) -> Result<[Piece; N], D::Error> {
    expand(d, || Kit::default().pieces)
}
pub(super) fn spill<'de, D: Deserializer<'de>>(d: D) -> Result<[f32; N], D::Error> {
    expand(d, || [1.; N])
}

pub(super) fn collection(index: usize) -> Kit {
    let mut kit = Kit::preset([1, 3, 2, 2, 0][index - 5]);
    kit.present = AUX;
    let layout: &[(usize, f32, f32)] = match index {
        5 => &[
            (KICK, 0.53, 0.18),
            (SNARE, 0.37, 0.52),
            (2, 0.34, 0.29),
            (4, 0.73, 0.5),
            (HAT, 0.15, 0.45),
            (RIDE, 0.8, 0.19),
            (CRASH, 0.15, 0.16),
        ],
        6 => &[(KICK, 0.55, 0.23), (SNARE, 0.39, 0.52), (HAT, 0.22, 0.31)],
        7 => &[
            (KICK, 0.48, 0.16),
            (SNARE, 0.32, 0.54),
            (2, 0.33, 0.31),
            (4, 0.63, 0.53),
            (FLOOR_2, 0.88, 0.51),
            (HAT, 0.105, 0.45),
            (RIDE, 0.812, 0.325),
            (CRASH, 0.16, 0.15),
            (CRASH_2, 0.741, 0.073),
        ],
        8 => &[
            (KICK, 0.59, 0.135),
            (LEFT_KICK, 0.32, 0.135),
            (SNARE, 0.412, 0.583),
            (2, 0.30, 0.345),
            (3, 0.532, 0.357),
            (4, 0.65, 0.52),
            (FLOOR_2, 0.89, 0.57),
            (FLOOR_3, 0.14, 0.585),
            (HAT, 0.107, 0.339),
            (RIDE, 0.854, 0.29),
            (CRASH, 0.1, 0.115),
            (CRASH_2, 0.826, 0.083),
            (CHINA, 0.946, 0.433),
            (SPLASH, 0.456, 0.056),
        ],
        _ => &[
            (KICK, 0.51, 0.12),
            (SNARE, 0.42, 0.545),
            (2, 0.085, 0.35),
            (3, 0.22, 0.24),
            (RACK_3, 0.39, 0.265),
            (RACK_4, 0.59, 0.29),
            (4, 0.66, 0.512),
            (FLOOR_2, 0.917, 0.566),
            (HAT, 0.177, 0.56),
            (RIDE, 0.849, 0.226),
            (CRASH, 0.112, 0.086),
        ],
    };
    for &(i, x, y) in layout {
        kit.present |= 1 << i;
        kit.move_piece(i, [x, y]);
    }
    match index {
        5 => {
            kit.pieces[KICK].buried = false;
            kit.pieces[4].tune(4, 104., 0);
            kit.pieces[RIDE].thickness = 1.13;
        }
        6 => {
            kit.pieces[KICK].liner = [3., 2.];
            kit.pieces[HAT].open = 0.035;
        }
        7 => {
            kit.pieces[4].size = 16.;
            kit.pieces[4].tune(4, 82., 1);
            kit.pieces[CRASH_2].size = 17.;
        }
        8 => twin(&mut kit),
        _ => concert(&mut kit),
    }
    kit
}

fn twin(k: &mut Kit) {
    for (id, hz) in [(KICK, 53.), (LEFT_KICK, 55.)] {
        let p = &mut k.pieces[id];
        p.size = 22.;
        p.variant = 1;
        p.liner = [2., 1.];
        p.tune(id, hz, 1);
    }
    for (id, (size, depth, hz)) in [2, 3, 4, FLOOR_2, FLOOR_3].into_iter().zip([
        (10., 9., 140.),
        (12., 10., 110.),
        (14., 14., 88.),
        (16., 16., 73.),
        (20., 14., 59.),
    ]) {
        let p = &mut k.pieces[id];
        p.size = size;
        p.depth = depth;
        p.tune(id, hz, 1);
    }
    k.pieces[CRASH].size = 16.;
    k.pieces[CRASH_2].size = 18.;
    k.pieces[CRASH_2].thickness = 1.08;
    k.pieces[HAT].size = 14.;
}
fn concert(k: &mut Kit) {
    // Sustained pitches estimated from the isolated descending strokes,
    // with compression and reverb off. Dimensions are approximate.
    for (id, (size, depth, hz)) in TOMS.into_iter().zip([
        (8., 6., 245.),
        (10., 7., 203.),
        (12., 8., 174.),
        (13., 9., 130.),
        (16., 14., 92.),
        (18., 16., 71.),
    ]) {
        let p = &mut k.pieces[id];
        p.variant = 3;
        p.heads[0] = 0;
        p.size = size;
        p.depth = depth;
        p.tune(id, hz, 0);
    }
}
