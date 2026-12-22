//! A drum key changes membrane tension. Store its more useful, measurable
//! proxy, the pitch of a tap near a lug with the opposite head damped.
use serde::{Deserialize, Serialize};

pub const KICK: usize = 0;
pub const SNARE: usize = 1;
pub const HAT: usize = 5;
pub const CRASH: usize = 6;
pub const RIDE: usize = 7;
pub const SPLASH: usize = 8;
pub const CHINA: usize = 9;
pub const TIMP: usize = 10;
pub const TAIKO: usize = 11;
pub const ROTO: usize = 12;
pub mod acoustics;
mod layout;
pub mod metalwork;
pub mod percussion;
pub mod placement;
pub use layout::*;
pub use percussion::{Build, FAMILIES, Family};
pub const LEFT_KICK: usize = 13;
pub const RACK_3: usize = 14;
pub const RACK_4: usize = 15;
pub const FLOOR_2: usize = 16;
pub const FLOOR_3: usize = 17;
pub const CRASH_2: usize = 18;
pub const FIXED: usize = CRASH_2 + 1;
// Leave three bits in the 32-bit solo mask for the buses.
pub const N: usize = 29;
pub fn metal(i: usize) -> bool {
    (HAT..=CHINA).contains(&kind(i))
}
pub fn double(i: usize) -> bool {
    kind(i) < HAT || i == TAIKO
}
pub const NAMES: [&str; N] = [
    "Kick",
    "Snare",
    "High tom",
    "Mid tom",
    "Floor tom",
    "Hi-hat",
    "Crash",
    "Ride",
    "Splash",
    "China",
    "Timpani",
    "Taiko",
    "Rototom",
    "Left kick",
    "Rack 3",
    "Rack 4",
    "Floor 2",
    "Floor 3",
    "Crash 2",
    "Extra 1",
    "Extra 2",
    "Extra 3",
    "Extra 4",
    "Extra 5",
    "Extra 6",
    "Extra 7",
    "Extra 8",
    "Extra 9",
    "Extra 10",
];
pub fn choices(i: usize) -> [&'static str; 5] {
    match kind(i) {
        SNARE => WIRES,
        KICK => ["Felt", "Plastic", "Wood", "Hard rubber", "Fleece"],
        TIMP => ["Copper", "Fiberglass", "Aluminum", "Brass", "Steel"],
        TAIKO => ["Keyaki", "Oak", "Maple", "Pine", "Composite"],
        ROTO => [
            "Open frame",
            "Muted frame",
            "Resonance ring",
            "Practice",
            "Bright ring",
        ],
        _ if metal(i) => [
            "Traditional",
            "Flat",
            "Heavy bell",
            "Dark hammered",
            "Bright lathed",
        ],
        _ => [
            "Triple flange",
            "Die cast",
            "Wood hoop",
            "Concert · open",
            "Damped hoop",
        ],
    }
}
pub const SHELLS: [&str; 6] = ["Maple", "Birch", "Mahogany", "Oak", "Steel", "Brass"];
pub const ALLOYS: [&str; 4] = ["B20 bronze", "B8 bronze", "Brass", "Nickel silver"];
// Preserve the original head slots in saved kits. The studio setup
// uses slot zero on both sides.
pub const HIDES: [f32; 5] = [4., 3., 5., 2.07, 1.38];
pub const HEADS: [&str; 5] = [
    "Clear · 10 mil",
    "Coated · 10 mil",
    "Two ply · 14 mil",
    "Thin · 7 mil",
    "Snare side · 3 mil",
];
pub const PRACTICE: usize = 4;
pub const HOLES: [&str; 5] = [
    "Solid",
    "Six large",
    "Eight large",
    "Double ring",
    "Perforated · quiet",
];
/// Count, offset and bore radius, in fractions of the outer radius.
/// The first hole is half a pitch from the positive x-axis.
pub fn cutouts(pattern: usize) -> &'static [(usize, f32, f32)] {
    match pattern {
        1 => &[(6, 0.72, 0.132)],
        2 => &[(8, 0.72, 0.117)],
        3 => &[(12, 0.74, 0.065), (8, 0.49, 0.048)],
        // Coarsen the thousands of bores on a practice cymbal for display,
        // retaining the radial graduation and about a quarter open area.
        PRACTICE => &[
            (14, 0.14, 0.018),
            (20, 0.20, 0.019),
            (23, 0.27, 0.022),
            (26, 0.35, 0.025),
            (31, 0.44, 0.027),
            (35, 0.53, 0.028),
            (40, 0.63, 0.029),
            (46, 0.73, 0.030),
            (52, 0.83, 0.030),
            (59, 0.93, 0.030),
        ],
        _ => &[],
    }
}

/// Keep a stroke over a cutout playable. Only the closest hole in each
/// ring can intersect the tip, including on dense practice plates.
pub fn nearest_metal(pattern: usize, r: f32, angle: f32) -> (f32, f32) {
    for &(n, offset, size) in cutouts(pattern) {
        if (r - offset).abs() >= size {
            continue;
        }
        let pitch = std::f32::consts::TAU / n as f32;
        let center = ((angle / pitch).floor() + 0.5) * pitch;
        let (s, c) = (angle - center).sin_cos();
        let dx = r * c - offset;
        let dy = r * s;
        let distance = dx.hypot(dy);
        if distance < 1e-6 {
            return (offset + size, center);
        }
        if distance < size {
            let x = offset + dx * size / distance;
            let y = dy * size / distance;
            return (x.hypot(y), center + y.atan2(x));
        }
    }
    (r, angle)
}

pub const MALLETS: [&str; 4] = ["Soft felt", "Hard felt", "Leather", "Wood"];
pub const WIRES: [&str; 5] = [
    "Steel coil",
    "Brass coil",
    "Twisted steel",
    "Cable",
    "Gut style",
];
pub const KITS: [&str; 10] = [
    "Studio maple",
    "Bop club",
    "Arena birch",
    "Dry funk",
    "Quiet practice",
    "Small hours",
    "Pocket trio",
    "Roadhouse",
    "Twin engine",
    "Concert six",
];
pub const LAYOUT: [(f32, f32, f32); N] = [
    (0.50, 0.155, 0.144),
    (0.363, 0.562, 0.114),
    (0.342, 0.312, 0.094),
    (0.657, 0.317, 0.106),
    (0.729, 0.553, 0.135),
    (0.122, 0.497, 0.111),
    (0.137, 0.145, 0.128),
    (0.848, 0.154, 0.132),
    (0.206, 0.337, 0.057),
    (0.914, 0.397, 0.074),
    (0.20, 0.34, 0.187),
    (0.55, 0.34, 0.153),
    (0.84, 0.34, 0.105),
    (0.32, 0.15, 0.144),
    (0.52, 0.30, 0.102),
    (0.71, 0.32, 0.11),
    (0.86, 0.56, 0.13),
    (0.93, 0.35, 0.14),
    (0.71, 0.115, 0.122),
    (0.10, 0.12, 0.09),
    (0.30, 0.12, 0.09),
    (0.50, 0.12, 0.09),
    (0.70, 0.12, 0.09),
    (0.90, 0.12, 0.09),
    (0.10, 0.52, 0.09),
    (0.30, 0.52, 0.09),
    (0.50, 0.52, 0.09),
    (0.70, 0.52, 0.09),
    (0.90, 0.52, 0.09),
];

// The stage spans 180 cm horizontally, seen from the drummer's seat.
// Separate positions from construction so changing a cymbal leaves its stand in place.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Positions(#[serde(deserialize_with = "layout::positions")] pub [[f32; 2]; N]);
impl Default for Positions {
    fn default() -> Self {
        Self(LAYOUT.map(|(x, y, _)| [x, y]))
    }
}
impl Positions {
    fn valid(&self) -> bool {
        self.0
            .iter()
            .all(|&[x, y]| (0.0..=1.).contains(&x) && (0.0..=0.72).contains(&y))
    }
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Gel {
    /// Centre in head radii. Zero mass leaves the pad off.
    pub xy: [f32; 2],
    pub grams: f32,
}

impl Gel {
    fn valid(self, id: usize) -> bool {
        self.xy[0].hypot(self.xy[1]) <= 0.98
            && (self.grams == 0. || (!metal(id) && (0.5..=10.).contains(&self.grams)))
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Felt {
    pub heads: [bool; 2],
    pub width: f32,  // inches
    pub offset: f32, // percent of head radius
}
impl Default for Felt {
    fn default() -> Self {
        Self {
            heads: [false; 2],
            width: 2.25,
            offset: 58.,
        }
    }
}
impl Felt {
    pub fn active(self) -> bool {
        self.heads != [false; 2]
    }

    pub(super) fn valid(self, id: usize) -> bool {
        (!self.active() || id == KICK)
            && (0.5..=4.).contains(&self.width)
            && (0.0..=90.).contains(&self.offset)
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_of: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<Build>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_note: Option<u8>,
    pub variant: usize,
    pub size: f32,
    pub depth: f32,
    pub material: usize,
    pub heads: [usize; 2],
    pub edge: [f32; 2],
    pub lugs: usize,
    /// Per-head taps relative to the target, in cents, clockwise from noon.
    #[serde(default)]
    pub offsets: [[i16; 12]; 2],
    #[serde(default)]
    pub gels: [Gel; 2],
    /// Effective resistance of soft filling at the batter and front heads.
    #[serde(default)]
    pub liner: [f32; 2],
    #[serde(default)]
    pub felt: Felt,
    pub damping: f32,
    pub wires: usize,
    /// Additional space between the two central snare strands, in mm.
    #[serde(default)]
    pub wire_gap: f32,
    /// Bead position from the centre, in percent of the head radius.
    #[serde(default = "Piece::standard_rim_tip")]
    pub rim_tip: f32,
    #[serde(default)]
    pub released: bool,
    pub wire_tension: f32,
    pub port: f32,
    pub buried: bool,
    #[serde(default)]
    pub beater: Beater,
    pub mallet: usize,
    pub thickness: f32,
    #[serde(default)]
    pub plate: Plate,
    #[serde(default)]
    pub stick: usize,
    #[serde(default)]
    pub tip: usize,
    pub holes: usize,
    pub open: f32,
    /// Extra foot load at the closed stop, from resting to firmly pressed.
    #[serde(default = "Piece::firm_pedal")]
    pub foot_pressure: f32,
    pub level: f32,
    pub close: f32,
    // Fraction of shell depth from the batter head. Preserve the
    // external mic distance independently when moving back outside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inside: Option<f32>,
    pub radial: f32,
    #[serde(default)]
    pub azimuth: f32,
    #[serde(default)]
    pub polar: Polar,
    #[serde(default)]
    pub proximity: bool,
    #[serde(default)]
    pub under: UnderMic,
    pub angle: f32,
    pub bottom: f32,
    pub invert: bool,
}

/// A horizontal stereo bar looking down on the kit. Angle is the full
/// included angle between the two outward-facing microphone axes.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StereoBar {
    pub pattern: Polar,
    pub angle: f32,
    pub offset: f32,
}
impl Default for StereoBar {
    fn default() -> Self {
        Self {
            pattern: Polar::Omni,
            angle: 0.,
            offset: 0.,
        }
    }
}

impl StereoBar {
    pub const SETUPS: [(&'static str, Polar, f32, f32); 5] = [
        ("A/B", Polar::Omni, 90., 0.),
        ("X/Y", Polar::Cardioid, 0., 90.),
        ("ORTF", Polar::Cardioid, 17., 110.),
        ("NOS", Polar::Cardioid, 30., 90.),
        ("Blumlein", Polar::Eight, 0., 90.),
    ];
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Kit {
    #[serde(default = "layout::original")]
    pub present: u32,
    #[serde(default)]
    pub positions: Positions,
    #[serde(default)]
    pub placement: placement::Placement,
    #[serde(default = "Pads::legacy")]
    pub pads: Pads,
    #[serde(default = "channels", deserialize_with = "layout::mixer")]
    pub channels: [Channel; CHANNELS],
    #[serde(deserialize_with = "layout::pieces")]
    pub pieces: [Piece; N],
    pub overhead: f32,
    #[serde(default)]
    pub reflections: f32,
    pub height: f32,
    pub spread: f32,
    #[serde(default)]
    pub bar: StereoBar,
    pub coupling: f32,
    pub room: f32,
    #[serde(default = "Room::studio")]
    pub space: Room,
    #[serde(default)]
    pub ambience: Ambience,
    pub bleed: f32,
    #[serde(default = "Kit::full_width")]
    pub stereo_width: f32,
    pub mono: bool,
    pub align: bool,
}

impl Default for Kit {
    fn default() -> Self {
        Self::preset(0)
    }
}
impl Kit {
    pub const fn full_width() -> f32 {
        100.
    }
    pub const MIC_BLEED: f32 = 0.80;
    pub fn move_piece(&mut self, id: usize, point: [f32; 2]) {
        let pan = &mut self.channels[id].pan;
        // Leave an intentional mixer override alone.
        if (*pan - (2. * self.positions.0[id][0] - 1.)).abs() < 1e-5 {
            *pan = point[0] * 2. - 1.;
        }
        self.positions.0[id] = point;
    }
    pub fn preset(preset: usize) -> Self {
        if (5..KITS.len()).contains(&preset) {
            return layout::collection(preset);
        }
        let (sizes, depths, notes, wood, damp) = match preset {
            1 => (
                [18., 14., 10., 12., 14., 14., 16., 20.],
                [14., 5., 7., 8., 14.],
                [73., 196., 165., 124., 92.],
                0,
                0.06,
            ),
            2 => (
                [24., 14., 12., 13., 18., 15., 19., 22.],
                [18., 7., 9., 10., 16.],
                [48., 173., 110., 87., 65.],
                1,
                0.25,
            ),
            3 => (
                [20., 13., 8., 10., 14., 13., 16., 20.],
                [15., 4., 6., 7., 12.],
                [60., 213., 156., 117., 88.],
                2,
                0.61,
            ),
            _ => (
                [22., 14., 10., 12., 16., 14., 18., 21.],
                [17., 5.5, 7., 8., 15.],
                [55., 185., 131., 98., 73.4],
                0,
                0.19,
            ),
        };
        let pieces = std::array::from_fn(|i| {
            let i = kind(i);
            let mut p = Piece::factory(i, preset, wood, damp, sizes, depths);
            if i >= TIMP {
                p.tune(i, [110., 103., 221.][i - TIMP], 0);
                p.damping = 0.05;
            }
            if i < HAT {
                p.tune(
                    i,
                    notes[i],
                    if preset == 1 {
                        0
                    } else if preset == 3 {
                        2
                    } else {
                        1
                    },
                );
            }
            p
        });
        let mut kit = Self {
            present: layout::original(),
            pieces,
            positions: Positions::default(),
            placement: Default::default(),
            pads: Pads::default(),
            channels: channels(),
            coupling: 0.38,
            overhead: 0.45,
            reflections: 0.65,
            height: 120.,
            spread: 90.,
            bar: StereoBar::default(),
            room: 0.19,
            space: Room::default(),
            ambience: Ambience::default(),
            bleed: Self::MIC_BLEED,
            stereo_width: Self::full_width(),
            mono: false,
            align: false,
        };
        kit.studio_balance();
        kit
    }
    // Keep deserialization of older kits flat. Balance only new kits or
    // explicit mixer requests, leaving the master and percussion alone.
    pub fn studio_balance(&mut self) {
        for (i, channel) in self.channels.iter_mut().enumerate() {
            (channel.trim, channel.low_cut) = match self.pieces.get(i).map_or(i, |p| p.role(i)) {
                // Let the close kick carry the bass. Lift the shared mics for
                // stick detail without summing another pair of low notes.
                KICK => (-4., 33.),
                SNARE => (5., 135.),
                2..HAT => (-2.5, 75.),
                HAT..=CHINA => (-1., 225.),
                OVERHEAD => (3.5, 180.),
                ROOM => (4., 165.),
                _ => continue,
            };
        }
    }
    pub fn valid(&self) -> bool {
        self.valid_roster()
            && self.space.valid()
            && self.pads.valid()
            && self.pieces.iter().enumerate().all(|(i, p)| p.valid_in(i))
            && self.channels.iter().all(Channel::valid)
            && self.positions.valid()
            && self.placement.valid()
            && [
                self.coupling,
                self.overhead,
                self.reflections,
                self.room,
                self.bleed,
            ]
            .iter()
            .all(|v| (0.0..=1.).contains(v))
            && (0.0..=Self::full_width()).contains(&self.stereo_width)
            && (40.0..=250.).contains(&self.height)
            && (0.0..=240.).contains(&self.spread)
            && (-90.0..=90.).contains(&self.bar.offset)
            && (0.0..=180.).contains(&self.bar.angle)
    }
}
impl Piece {
    const SEATED_PRESSURE: f32 = 0.75;

    fn firm_pedal() -> f32 {
        1.
    }

    // Pressure changes the contact patch only at the bottom of travel.
    fn seated(&self) -> f32 {
        (1. - 10. * self.open).max(0.).powi(2)
    }

    pub fn pedal_relief(&self) -> f32 {
        (1. - self.foot_pressure) * self.seated()
    }

    // The final part of pedal travel squeezes the already seated rims.
    // This is a normalized control, not a measurement of pedal force.
    pub fn rim_compression(&self) -> f32 {
        let extra = (self.foot_pressure - Self::SEATED_PRESSURE).max(0.);
        extra * self.seated() / (1. - Self::SEATED_PRESSURE)
    }

    pub fn standard_rim_tip() -> f32 {
        48.
    }
    fn factory(
        i: usize,
        preset: usize,
        wood: usize,
        damp: f32,
        sizes: [f32; 8],
        depths: [f32; 5],
    ) -> Self {
        Piece {
            copy_of: None,
            build: None,
            midi_note: None,
            variant: 0,
            size: match i {
                SPLASH => 10.,
                CHINA => 18.,
                TIMP => 26.,
                TAIKO => 19.,
                ROTO => 8.,
                _ => sizes[i],
            },
            depth: match i {
                TIMP => 15.,
                TAIKO => 23.,
                _ => depths.get(i).copied().unwrap_or(1.),
            },
            material: if metal(i) {
                usize::from(preset == 4)
            } else if i == SNARE {
                [4, 0, 5, 5, 0][preset]
            } else {
                wood
            },
            heads: match (i, preset) {
                (SNARE, _) => [1, 4],
                (_, 1) => [1, 0],
                (KICK, _) | (_, 2) => [2, 0],
                _ => [0, 0],
            },
            edge: [150.; 2],
            offsets: [[0; 12]; 2],
            gels: [Gel::default(); 2],
            liner: [0.; 2],
            felt: Felt::default(),
            lugs: [10, 10, 6, 6, 8, 8, 8, 8, 8, 8, 8, 12, 6][i],
            damping: if i == KICK { damp + 0.21 } else { damp },
            wires: if preset == 3 { 16 } else { 20 },
            wire_gap: 0.,
            rim_tip: Self::standard_rim_tip(),
            released: false,
            wire_tension: 0.55,
            buried: true,
            beater: Beater::default(),
            mallet: 0,
            port: if preset == 1 { 0. } else { 5. },
            thickness: [1.0, 1., 1., 1., 1., 1.15, 0.94, 1.4, 0.72, 0.93, 1., 1., 1.][i],
            holes: if preset == 4 { PRACTICE } else { 0 },
            open: 0.09,
            foot_pressure: if i == HAT {
                Self::SEATED_PRESSURE
            } else {
                Self::firm_pedal()
            },
            stick: 0,
            tip: 0,
            plate: Plate::factory(i),
            level: if i < HAT { 0.81 } else { 0.48 },
            inside: None,
            close: if i < HAT { 6. } else { 22. },
            radial: 0.65,
            azimuth: -45.,
            polar: Polar::default(),
            proximity: false,
            under: UnderMic::default(),
            angle: 38.,
            bottom: if i == SNARE { 0.36 } else { 0. },
            invert: true,
        }
    }

    pub fn role(&self, slot: usize) -> usize {
        if self.build.is_some() {
            ROTO
        } else {
            self.copy_of.map_or_else(|| kind(slot), usize::from)
        }
    }
    fn valid_in(&self, i: usize) -> bool {
        let custom = self.build.is_some() || self.copy_of.is_some();
        (!custom || i >= LEFT_KICK)
            && self
                .copy_of
                .is_none_or(|k| usize::from(k) <= ROTO && self.build.is_none())
            && self.build.is_none_or(Build::valid)
            && self
                .midi_note
                .is_none_or(|note| note <= 128 - self.zone_count())
            && self.valid(self.role(i))
    }
    fn valid_choices(&self, i: usize) -> bool {
        self.material < if metal(i) { ALLOYS.len() } else { SHELLS.len() }
            && self.heads.iter().all(|h| *h < HEADS.len())
            && self.holes < HOLES.len()
            && self.stick < STICKS.len()
            && self.tip < TIPS.len()
            && self.variant < 5
            && self.mallet < MALLETS.len()
            && self
                .inside
                .is_none_or(|fraction| i == KICK && (0.05..=0.95).contains(&fraction))
    }

    fn valid(&self, i: usize) -> bool {
        self.valid_choices(i)
            && self.plate.valid()
            && self.beater.valid()
            && [4, 6, 8, 10, 12].contains(&self.lugs)
            && self
                .offsets
                .iter()
                .flatten()
                .all(|v| (-300..=300).contains(v))
            && self.gels.iter().all(|g| g.valid(i))
            && self.felt.valid(i)
            && (self.liner == [0.; 2]
                || (i == KICK && self.liner.iter().all(|r| (0.0..=8.).contains(r))))
            && self.wires <= 42
            && [
                self.damping,
                self.wire_tension,
                self.open,
                self.foot_pressure,
                self.level,
                self.radial,
                self.bottom,
            ]
            .iter()
            .all(|v| (0.0..=1.).contains(v))
            && [
                (self.wire_gap, 0., 25.),
                (self.rim_tip, 0., 90.),
                if self.build.is_some() {
                    (self.size, 1., 44.)
                } else {
                    (self.size, 6., 30.)
                },
                if self.build.is_some() {
                    (self.depth, 0.2, 33.)
                } else {
                    (self.depth, 1., 24.)
                },
                (self.close, 2., 100.),
                (self.azimuth, -180., 180.),
                (self.under.azimuth.unwrap_or(self.azimuth), -180., 180.),
                (self.under.distance, 2., 100.),
                (self.under.angle, 0., 90.),
                (self.under.radial, 0., 1.),
                (self.angle, 0., 90.),
                (self.port, 0., 10.),
                (self.thickness, 0.4, 3.),
                (self.edge[0], 35., 600.),
                (self.edge[1], 35., 600.),
            ]
            .iter()
            .all(|(v, min, max)| (min..=max).contains(&v))
    }
    pub fn transpose(&mut self, id: usize, hz: f32) {
        let factor = hz / self.pitch(id);
        for f in &mut self.edge {
            *f = (*f * factor).clamp(35., 600.);
        }
    }
    pub fn tune(&mut self, i: usize, hz: f32, profile: usize) {
        let i = self.role(i);
        let ratios = match i {
            2..=4 if self.variant == 3 => [self.concert_ratio(); 2],
            TIMP | ROTO => [1., 1.],
            TAIKO => [1.62, 1.67],
            SNARE => [1.36, 2.04],
            KICK => [1.45, 1.76],
            _ => [[1.75, 1.75], [1.50, 1.85], [1.4, 2.0], [1.85, 1.50]][profile],
        };
        self.edge = ratios.map(|r| (hz * r).clamp(35., 600.));
        if i == SNARE {
            self.edge[1] = self.edge[1].min(400.);
        } else if (2..=4).contains(&i) {
            // Keep the requested note as the interval changes, including
            // the contribution of any existing per-lug adjustments.
            self.transpose(i, hz);
        }
    }
    // In the fundamental the head moves a column of air through the
    // open shell. The first diametric mode has nearly zero net flow.
    // Approximate the extra moving mass with a flanged mouth correction
    // and effective area fitted to single-head tom modal measurements.
    pub fn concert_ratio(&self) -> f32 {
        let length = 0.0254 * (self.depth + 0.40 * self.size);
        let load = 0.84 * 1.20 * length / self.head_mass(2, 0);
        1.593 * (1. + load.min(1.65)).sqrt()
    }

    pub fn two_heads(&self, i: usize) -> bool {
        double(self.role(i)) && !(tom(self.role(i)) && self.variant == 3)
    }
    pub fn volume(&self) -> f32 {
        std::f32::consts::PI * (self.size * 0.0127).powi(2) * self.depth * 25.4
    }
    // Surface density in kg/m². Suzuki et al. measured approximately
    // 2 mm at 2,000 kg/m³ on nagado. Ono et al. found lighter skins.
    pub fn head_mass(&self, id: usize, side: usize) -> f32 {
        let material = self.heads[side];
        if self.role(id) == TAIKO {
            HIDES[material]
        } else {
            [10., 10.6, 14., 7., 3.][material] * 0.0000254 * 1390.
        }
    }

    // Response gains are calibrated to either the reference hide or
    // a 10 mil film. Physical forces always use the absolute density.
    pub fn relative_mass(&self, id: usize, side: usize) -> f32 {
        self.head_mass(id, side) / if self.role(id) == TAIKO { 4. } else { 0.353 }
    }

    pub fn tap(&self, side: usize, n: usize) -> f32 {
        self.edge[side] * 2_f32.powf(self.offsets[side][n] as f32 / 1200.)
    }

    pub fn head_pitch(&self, side: usize) -> f32 {
        if self.offsets[side] == [0; 12] {
            return self.edge[side];
        }
        // Tension scales with squared frequency. Preserve its mean when
        // decomposing the angular variation into pairs of standing waves.
        let sum = (0..self.lugs)
            .map(|n| self.tap(side, n).powi(2))
            .sum::<f32>();
        (sum / self.lugs as f32).sqrt()
    }

    pub fn tension(&self, id: usize, side: usize) -> f32 {
        // Rototoms use the open head's fundamental. A lug tap or
        // kettle pitch instead represents the first diametric mode.
        let zero = if id == ROTO { 2.40483 } else { 3.83171 };
        self.head_mass(id, side)
            * (self.head_pitch(side) * std::f32::consts::PI * self.size * 0.0254 / zero).powi(2)
    }
    pub fn pitch(&self, i: usize) -> f32 {
        let i = self.role(i);
        let [a, b] = [self.head_pitch(0), self.head_pitch(1)];
        let gm = (a * b).sqrt();
        let mismatch = (a / b).ln().abs();
        // Empirical loaded pitch, calibrated to common two-head lug ratios.
        // The two isolated membrane modes are not the note of the assembled drum.
        match i {
            TIMP | ROTO => a,
            2..=4 if self.variant == 3 => a / self.concert_ratio(),
            TAIKO => gm / 1.645,
            KICK => gm / 1.60,
            SNARE => gm / 1.665,
            _ => gm / (1.75 - 0.10 * mismatch.min(0.34)),
        }
    }
    // Physical width of the strands without the optional centre gap.
    pub fn wire_width_mm(&self) -> f32 {
        2.2 * self.wires as f32
    }

    // Signed position across the bed, in mm. The four simulation lanes
    // and the individual visible coils share the same contact footprint.
    pub fn wire_offset_mm(&self, fraction: f32) -> f32 {
        self.wire_width_mm() * fraction + self.wire_gap * 0.5 * fraction.signum()
    }

    // A normalized strainer control. Estimate where loading the snare side
    // starts to choke it, relative to 20 strands on a 14" head at 360 Hz.
    // This predicts sensitivity, not the breaking load of a wire.
    pub fn wires_engaged(&self) -> bool {
        self.wires != 0 && !self.released
    }

    pub fn wire_knee(&self) -> f32 {
        let support = (self.tension(SNARE, 1) / 1100.).sqrt().clamp(0.55, 1.6);
        let density = (self.wires.max(1) as f32 / 20.).sqrt();
        (0.78 * (support / density).powf(0.28)).clamp(0.52, 0.92)
    }
    pub fn wire_choke(&self) -> f32 {
        if !self.wires_engaged() {
            return 0.;
        }
        let knee = self.wire_knee();
        ((self.wire_tension - knee) / (1. - knee)).max(0.).powi(2)
    }
    // Large cutouts still allow a quiet crash ring. Practice ride bells
    // also retain their low register well after the bright tap fades.
    pub fn ring_damping_index(&self, id: usize) -> usize {
        if (id == CRASH && self.holes < PRACTICE) || (id == RIDE && self.holes == PRACTICE) {
            0
        } else {
            self.holes
        }
    }
    pub fn decay(&self, i: usize) -> f32 {
        let i = self.role(i);
        if metal(i) {
            let sustain = match i {
                HAT => 0.72 + 7.5 * self.open.powf(1.75),
                SPLASH => 2.7,
                CHINA => 4.1,
                CRASH => 7.4,
                _ => 9.6,
            };
            return sustain
                * [1., 0.75, 0.63, 0.53, 0.24][self.ring_damping_index(i)]
                * (1. - 0.67 * self.damping)
                * (1.18 - 0.60 * self.plate.mount)
                * (1.14 - 0.40 * self.plate.hammer)
                * (self.thickness / 1.1).sqrt().clamp(0.72, 1.3)
                * (self.size / 18.).sqrt();
        }
        if i == KICK {
            // Quiet-limit sustain. Heavy muffling masks the extra ring.
            let sustain = 1. + 0.54 * (1.9 - 2. * self.damping).clamp(0., 1.);
            return sustain * 2.75 * (1.55 + 0.025 * self.depth)
                / (1.
                    + 5. * self.damping
                    + 15. * (self.damping - 0.45).max(0.)
                    + 0.16 * self.port);
        }
        if i == TIMP {
            // Free decay belongs to the head, even after changing mallets.
            let seconds = 5.4;
            let register = (142. / self.pitch(i)).clamp(0.55, 1.7);
            return seconds * register / (1. + 6. * self.damping);
        }
        if i == ROTO {
            // A bare frame loses roughly a fixed fraction per cycle.
            let cycles = [430., 255., 590., 95., 510.][self.variant];
            return cycles / self.pitch(i).max(90.) / (1. + 5. * self.damping);
        }
        if !self.two_heads(i) {
            // Open shells lose energy through the mouth. The deep floor
            // drums sustain low motion much longer than small concert toms.
            let seconds = (1.0 + self.depth * 0.068) * (150. / self.pitch(i)).powf(0.28);
            return seconds / (1. + 4. * self.damping);
        }
        if i == TAIKO {
            return (1.25 + 0.044 * self.depth) / (1. + 5. * self.damping);
        }
        let load = if i == SNARE {
            1.5 * self.wire_choke()
        } else {
            0.
        };
        let mismatch = (self.head_pitch(0) / self.head_pitch(1)).ln().abs();
        (if (2..=4).contains(&i) {
            2.2 + 0.19 * self.depth
        } else {
            0.84 + 0.035 * self.depth
        }) * [1., 0.91, 0.85, 1.06, 1.18, 1.09][self.material]
            * [1., 0.9, 0.73, 0.94, 1.][self.heads[0]]
            / (1. + load + mismatch * 1.5 + 4. * self.damping)
    }
}
pub fn note(hz: f32, reference: f32) -> String {
    let n = (69. + 12. * (hz / reference).log2()).round() as i32;
    format!(
        "{}{}",
        [
            "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"
        ][n.rem_euclid(12) as usize],
        n.div_euclid(12) - 1
    )
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct UnderMic {
    // Legacy layouts put both capsules on the same radial line.
    #[serde(default)]
    pub azimuth: Option<f32>,
    #[serde(default)]
    pub polar: Polar,
    #[serde(default)]
    pub proximity: bool,
    pub distance: f32,
    pub angle: f32,
    pub radial: f32,
}
impl Default for UnderMic {
    fn default() -> Self {
        Self {
            azimuth: None,
            polar: Polar::default(),
            proximity: false,
            distance: 6.,
            angle: 25.,
            radial: 0.45,
        }
    }
}

pub const BRUSH: usize = 6;
pub const STICKS: [&str; 8] = [
    "Hickory 5A",
    "Maple 7A",
    "Oak 5B",
    "Hickory 2B",
    "Birch rods",
    "Felt mallet",
    "Wire brush · 95 mm",
    "Wire brush · 127 mm",
];
pub const SHOULDER: usize = 4;
pub const TIPS: [&str; 5] = [
    "Wood acorn",
    "Nylon ball",
    "Wood barrel",
    "Small round",
    "Shoulder",
];
impl Piece {
    pub fn stick_mass(self) -> f32 {
        [0.016, 0.010, 0.021, 0.025, 0.012, 0.026, 0.003, 0.002][self.stick]
    }
    pub fn brush_span(self) -> Option<f32> {
        let mm = match self.stick {
            BRUSH => 95.,
            7 => 127.,
            _ => return None,
        };
        Some(mm / (25.4 * self.size))
    }
    pub fn hardness(self) -> f32 {
        if self.stick >= BRUSH {
            return if self.stick == BRUSH { 0.42 } else { 0.31 };
        }
        ([1., 0.82, 1.14, 1.04, 0.48, 0.19][self.stick]
            * [1., 1.39, 0.89, 1.16, 0.67][self.tip] as f32)
            .min(1.55)
    }
}

// Bell / lip dimensions are fractions of the radius. Taper is the fractional
// reduction of stock thickness from the inner bow to the edge.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plate {
    pub bell: f32,
    pub taper: f32,
    pub bow: f32,
    pub hammer: f32,
    pub grooves: f32,
    pub lip: f32,
    pub mount: f32,
    pub bottom_ratio: f32,
    pub seat: usize,
    pub tilt_deg: f32,
}
impl Default for Plate {
    fn default() -> Self {
        Self {
            bell: 0.22,
            taper: 0.26,
            bow: 0.46,
            hammer: 0.35,
            grooves: 0.55,
            lip: 0.,
            mount: 0.30,
            bottom_ratio: 1.24,
            seat: 0,
            tilt_deg: 0.7,
        }
    }
}
impl Plate {
    pub fn factory(id: usize) -> Self {
        let mut p = Self::default();
        match id {
            CHINA => {
                p.lip = 0.23;
                p.bow = 0.62;
                p.hammer = 0.62;
                p.bell = 0.17;
            }
            SPLASH => {
                p.taper = 0.38;
                p.bell = 0.24;
            }
            HAT => {
                p.bell = 0.19;
                p.taper = 0.14;
            }
            RIDE => {
                p.bell = 0.25;
                p.taper = 0.18;
            }
            _ => {}
        }
        p
    }
    fn valid(self) -> bool {
        [self.hammer, self.grooves, self.mount, self.bow]
            .iter()
            .all(|v| (0.0..=1.).contains(v))
            && (0.0..=0.45).contains(&self.bell)
            && (0.0..=0.75).contains(&self.taper)
            && (0.0..=0.4).contains(&self.lip)
            && (0.65..=1.8).contains(&self.bottom_ratio)
            && self.seat < 3
            && (0.0..=3.0).contains(&self.tilt_deg)
    }
    pub fn elevation(self, r: f32) -> f32 {
        self.section(f64::from(r))[0] as f32
    }
    /// Height, slope and second radial derivative of the metal midsurface,
    /// in units of the outer radius. Shared by the mesh and the drawing.
    pub fn section(self, r: f64) -> [f64; 3] {
        let bow = f64::from(self.bow) * 0.22;
        let bell = f64::from(self.bell);
        let lip = f64::from(self.lip);
        let mut height = bow * (1. - r * r);
        let mut slope = -2. * bow * r;
        let mut second = -2. * bow;
        if r < bell {
            let t = r / bell;
            height += 0.45 * bell * (1. - t * t).powi(2);
            slope -= 1.8 * t * (1. - t * t);
            second -= 1.8 * (1. - 3. * t * t) / bell;
        }
        if lip > 0. && r > 1. - lip {
            let t = (r - 1. + lip) / lip;
            height += 0.84 * lip * t * t;
            slope += 1.68 * t;
            second += 1.68 / lip;
        }
        [height, slope, second]
    }
}

#[derive(Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Ambience {
    #[default]
    Modeled,
    Wood,
    Wide,
    Balcony,
}
impl Ambience {
    pub const ALL: [(Self, &'static str); 4] = [
        (Self::Modeled, "Adjustable room"),
        (Self::Wood, "Wheldrake Wood"),
        (Self::Wide, "Nashville · wide"),
        (Self::Balcony, "Nashville · balcony"),
    ];
    pub fn label(self) -> &'static str {
        Self::ALL[self as usize].1
    }
}
pub const OVERHEAD: usize = N;
pub const ROOM: usize = N + 1;
pub const MASTER: usize = N + 2;
pub const CHANNELS: usize = N + 3;
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Channel {
    #[serde(skip_serializing_if = "super::fx::Chain::empty")]
    pub inserts: super::fx::Chain,
    pub dynamics: crate::tools::live_audio::compressor::Settings,
    pub trim: f32,
    pub pan: f32,
    pub mute: bool,
    pub invert: bool,
    pub low_cut: f32,
    pub bass: f32,
    pub air: f32,
    pub overhead: f32,
    pub room: f32,
    #[serde(deserialize_with = "layout::spill")]
    pub spill: [f32; N],
}
impl Default for Channel {
    fn default() -> Self {
        Self {
            dynamics: Default::default(),
            inserts: Default::default(),
            trim: 0.,
            pan: 0.,
            mute: false,
            invert: false,
            low_cut: 0.,
            bass: 0.,
            air: 0.,
            overhead: 1.,
            room: 1.,
            spill: [1.; N],
        }
    }
}
pub fn channels() -> [Channel; CHANNELS] {
    std::array::from_fn(|i| Channel {
        pan: LAYOUT.get(i).map_or(0., |pos| pos.0 * 2. - 1.),
        ..Default::default()
    })
}
impl Channel {
    fn valid(&self) -> bool {
        self.dynamics.valid()
            && self.inserts.valid()
            && (-60.0..=12.).contains(&self.trim)
            && (-1.0..=1.).contains(&self.pan)
            && (0.0..=360.).contains(&self.low_cut)
            && (-12.0..=12.).contains(&self.bass)
            && (-12.0..=12.).contains(&self.air)
            && (0.0..=1.).contains(&self.overhead)
            && (0.0..=1.).contains(&self.room)
            && self.spill.iter().all(|v| (0.0..=1.).contains(v))
    }
}

pub const PAD_KEYS: [u8; 25] = [
    36, 35, 38, 37, 40, 48, 50, 45, 47, 41, 43, 42, 46, 44, 26, 49, 57, 51, 53, 59, 55, 52, 65, 66,
    67,
];

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Pads {
    pub notes: [u8; PAD_KEYS.len()],
    pub curve: f32,
    pub threshold: u8,
    pub reversed: bool,
    /// Percentage of pedal travel for the open articulation without CC4.
    #[serde(default = "Pads::full_gap")]
    pub open_hat_gap: u8,
}
impl Default for Pads {
    fn default() -> Self {
        Self {
            notes: PAD_KEYS,
            curve: 1.,
            threshold: 1,
            reversed: false,
            // Leave a sustained sizzle between repeated GM open notes.
            // Continuous pedal input still determines the actual travel.
            open_hat_gap: 30,
        }
    }
}
pub fn pad_target(note: u8) -> (usize, f32) {
    match note {
        35 | 36 => (KICK, 0.12),
        37 | 40 => (SNARE, 0.97),
        38 => (SNARE, 0.23),
        41 | 43 => (4, if note == 41 { 0.45 } else { 0.88 }),
        45 | 47 => (3, if note == 45 { 0.42 } else { 0.88 }),
        48 | 50 => (2, if note == 48 { 0.31 } else { 0.88 }),
        42 | 44 | 46 => (HAT, 0.72),
        26 => (HAT, 0.96),
        49 | 57 => (CRASH, if note == 49 { 0.92 } else { 0.61 }),
        51 | 59 => (RIDE, if note == 51 { 0.59 } else { 0.94 }),
        53 => (RIDE, 0.12),
        52 => (CHINA, 0.84),
        55 => (SPLASH, 0.8),
        65 => (TIMP, 0.64),
        66 => (TAIKO, 0.32),
        67 => (ROTO, 0.34),
        _ => unreachable!("pad target is a member of PAD_KEYS"),
    }
}

impl Pads {
    // Before note travel was configurable, both unmapped kits and
    // saved pad maps always lifted the upper plate all the way.
    fn full_gap() -> u8 {
        100
    }

    fn legacy() -> Self {
        Self {
            open_hat_gap: Self::full_gap(),
            ..Self::default()
        }
    }

    fn valid(&self) -> bool {
        self.notes
            .iter()
            .enumerate()
            .all(|(i, n)| *n < 128 && !self.notes[..i].contains(n))
            && (0.4..=2.5).contains(&self.curve)
            && (1..=126).contains(&self.threshold)
            && (1..=100).contains(&self.open_hat_gap)
    }
    pub fn assign(&mut self, index: usize, note: u8) {
        if let Some(prev) = self.notes.iter().position(|&n| n == note) {
            self.notes.swap(index, prev);
        } else {
            self.notes[index] = note;
        }
    }
}

/// Rectangular live room. Dimensions and receiver offsets are in metres.
/// Stand coordinates are referenced to the kit origin in Placement.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default = "Room::studio")]
pub struct Room {
    pub width: f32,
    pub depth: f32,
    pub ceiling: f32,
    pub distance: f32,
    pub spacing: f32,
    pub height: f32,
    pub rt60: f32,
    pub damping: f32,
    #[serde(default = "acoustics::Treatment::legacy")]
    pub treatment: acoustics::Treatment,
}
impl Default for Room {
    fn default() -> Self {
        Self::LOFT.room
    }
}
impl Room {
    // Kits saved before room dimensions were stored used the lower ceiling.
    fn studio() -> Self {
        Self::PRESETS[1].room
    }

    fn valid(self) -> bool {
        [
            (self.width, 3., 10.),
            (self.depth, 3.5, 12.),
            (self.ceiling, 2.3, 7.),
            (self.distance, 0.9, self.depth - 1.7),
            (self.spacing, 0., self.width - 0.5),
            (self.height, 0.35, self.ceiling - 0.2),
            (self.rt60, 0.15, 3.5),
            (self.damping, 0., 1.),
        ]
        .iter()
        .all(|&(x, min, max)| (min..=max).contains(&x))
            && self.treatment.rug.valid()
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Beater {
    pub grams: f32,
    pub patch_mm: f32,
    pub pressure: f32,
}
impl Default for Beater {
    fn default() -> Self {
        Self {
            grams: 90.,
            patch_mm: 28.,
            pressure: 0.55,
        }
    }
}
impl Beater {
    fn valid(self) -> bool {
        (35.0..=150.).contains(&self.grams)
            && (6.0..=55.).contains(&self.patch_mm)
            && (0.0..=1.).contains(&self.pressure)
    }

    // A buried beater both resists motion and supports the film.
    // Fit the elastic and viscous terms to the held/released pitch
    // and decay differences. The spring stiffens sublinearly with
    // pressure as the contact broadens.
    pub fn support(self, load: f32, dt: f32) -> [f32; 2] {
        let contact = self.pressure * (self.patch_mm / 28.).sqrt();
        let stiffness = 2400. * contact.sqrt();
        let resistance = 1.7 * (0.8 + 0.4 * load) * contact + stiffness * dt;
        // Use the end-of-step velocity for both elements, as in the
        // gel contact. Only the local patch sees this reaction.
        [stiffness, resistance]
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Polar {
    Omni,
    Wide,
    #[default]
    Cardioid,
    Super,
    Hyper,
    Eight,
}
impl Polar {
    pub const ALL: [(Self, &'static str); 6] = [
        (Self::Omni, "Omni"),
        (Self::Wide, "Wide cardioid"),
        (Self::Cardioid, "Cardioid"),
        (Self::Super, "Supercardioid"),
        (Self::Hyper, "Hypercardioid"),
        (Self::Eight, "Figure 8"),
    ];
    pub fn gradient(self) -> f32 {
        match self {
            Self::Omni => 0.,
            Self::Wide => 0.25,
            Self::Cardioid => 0.5,
            Self::Super => 0.63,
            Self::Hyper => 0.75,
            Self::Eight => 1.,
        }
    }
    // Signed pressure. The rear lobe changes polarity.
    pub fn response(self, cosine: f32) -> f32 {
        1. - self.gradient() * (1. - cosine.clamp(-1., 1.))
    }
}

impl Piece {
    // Performance and pickup controls leave the modal basis intact.
    pub fn same_construction(&self, previous: &Self) -> bool {
        if self == previous {
            return true;
        }
        let mut prior = previous.with_mics(self);
        // CC4 drives only the primary pedal. Extra hats retain an independent gap.
        if self.copy_of != Some(HAT as u8) {
            prior.open = self.open;
            prior.foot_pressure = self.foot_pressure;
        }
        prior.midi_note = self.midi_note;
        prior.stick = self.stick;
        prior.tip = self.tip;
        prior.rim_tip = self.rim_tip;
        prior.buried = self.buried;
        prior.mallet = self.mallet;
        if let (Some(old), Some(b)) = (&mut prior.build, self.build) {
            old.flumi_mm = b.flumi_mm;
            if b.family == Family::Gong {
                old.coupling = b.coupling;
            }
        }
        *self == prior
    }

    pub fn with_mics(mut self, other: &Self) -> Self {
        self.level = other.level;
        self.bottom = other.bottom;
        self.invert = other.invert;
        self.close = other.close;
        self.inside = other.inside;
        self.radial = other.radial;
        self.azimuth = other.azimuth;
        self.angle = other.angle;
        self.polar = other.polar;
        self.under = other.under;
        self.proximity = other.proximity;
        self
    }

    pub fn move_top(&mut self, degrees: f32) {
        // Old kits stored one azimuth for both mics. Preserve the
        // previous underside location when the top mic first moves.
        if self.azimuth != degrees {
            self.under.azimuth.get_or_insert(self.azimuth);
            self.azimuth = degrees;
        }
    }
    pub fn mic(self, bottom: bool) -> Self {
        if bottom {
            self.underside()
        } else {
            self.close_mic()
        }
    }

    pub fn mic_limits(self) -> [f32; 2] {
        if self.inside.is_some() {
            let depth = self.shell_cm();
            [depth * 0.05, depth * 0.95]
        } else {
            [2., 100.]
        }
    }

    pub fn close_mic(mut self) -> Self {
        if let Some(fraction) = self.inside {
            self.close = fraction * self.shell_cm();
        }
        self
    }

    pub fn shell_cm(self) -> f32 {
        self.depth * 2.54
    }

    pub fn mic_names(self, id: usize) -> [&'static str; 2] {
        if self.role(id) == KICK {
            [
                if self.inside.is_some() {
                    "Inside"
                } else {
                    "Beater"
                },
                "Outside",
            ]
        } else {
            ["Close", "Under"]
        }
    }

    pub fn position_mic(&mut self, mic: Self, bottom: bool) {
        if bottom {
            if mic.azimuth != self.under.azimuth.unwrap_or(self.azimuth) {
                self.under.azimuth = Some(mic.azimuth);
            }
            self.bottom = mic.level;
            self.under.distance = mic.close;
            self.under.radial = mic.radial;
            self.under.angle = mic.angle;
            self.under.polar = mic.polar;
            self.under.proximity = mic.proximity;
        } else {
            self.move_top(mic.azimuth);
            self.level = mic.level;
            if self.inside.is_none() {
                self.close = mic.close;
            } else if self.close_mic().close != mic.close {
                self.inside = Some((mic.close / self.shell_cm()).clamp(0.05, 0.95));
            }
            self.radial = mic.radial;
            self.angle = mic.angle;
            self.polar = mic.polar;
            self.proximity = mic.proximity;
        }
    }
    pub fn underside(self) -> Self {
        Self {
            inside: None,
            close: self.under.distance,
            radial: self.under.radial,
            angle: self.under.angle,
            azimuth: self.under.azimuth.unwrap_or(self.azimuth),
            polar: self.under.polar,
            proximity: self.under.proximity,
            level: self.bottom,
            ..self
        }
    }

    pub fn axis_cosine(self) -> f32 {
        (self.angle.to_radians() - (self.radial * self.size * 1.27).atan2(self.close)).cos()
    }

    // First-order low shelf. A drum is an extended radiator, so the
    // effective near-field distance never collapses to a point singularity.
    fn bass_lift(self, standoff_cm: f32, cosine: f32) -> f32 {
        if !self.proximity {
            return 0.;
        }
        let distance = standoff_cm.hypot(self.size * 0.45);
        let gradient = self.polar.gradient() * cosine;
        let ratio =
            gradient * placement::SOUND_SPEED / (std::f32::consts::TAU * 160. * distance * 0.01);
        (ratio.hypot(1.) - 1.).min(3.)
    }
}
