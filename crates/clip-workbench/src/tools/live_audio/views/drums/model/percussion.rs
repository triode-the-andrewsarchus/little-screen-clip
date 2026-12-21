//! Construction, voicing and playable regions for auxiliary instruments.
//! Geometry is stored in SI-derived display units, independent of the kit slot.
use super::*;
use Family::*;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Family {
    Gong,
    Bongos,
    Djembe,
    Cabasa,
    Cajon,
    Claves,
    Cowbell,
    Handpan,
    SteelTongue,
    Block,
    WoodTongue,
    Xylophone,
    Vibraphone,
}
pub const FAMILIES: [Family; 13] = [
    Gong,
    Bongos,
    Djembe,
    Cabasa,
    Cajon,
    Claves,
    Cowbell,
    Handpan,
    SteelTongue,
    Block,
    WoodTongue,
    Xylophone,
    Vibraphone,
];
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Build {
    pub family: Family,
    pub material: usize,
    pub scale: usize,
    pub body: [f32; 6],
    pub hardness: f32,
    pub damping: f32,
    pub coupling: f32,
    #[serde(default = "Build::default_flumi")]
    pub flumi_mm: f32,
}
#[derive(Clone, Copy)]
pub struct Parameter(
    pub &'static str,
    pub f32,
    pub f32,
    pub f32,
    pub &'static str,
);
pub const SCALES: [(&str, [i32; 9]); 5] = [
    ("Minor • Kurd", [0, 7, 8, 10, 12, 14, 15, 17, 19]),
    ("Major", [0, 2, 4, 5, 7, 9, 11, 12, 14]),
    ("Minor pentatonic", [0, 3, 5, 7, 10, 12, 15, 17, 19]),
    ("Major pentatonic", [0, 2, 4, 7, 9, 12, 14, 16, 19]),
    ("Hirajoshi", [0, 2, 3, 7, 8, 12, 14, 15, 19]),
];
// Longitudinal elastic modulus (GPa) and bulk density (kg/m³).
pub type Material = (&'static str, f32, f32);
const WOOD: [Material; 5] = [
    ("Rosewood", 17., 850.),
    ("Padauk", 12., 740.),
    ("Maple", 12.6, 680.),
    ("Birch", 13., 650.),
    ("Spruce", 11., 440.),
];
const METAL: [Material; 4] = [
    ("Steel", 200., 7800.),
    ("Bronze", 110., 8700.),
    ("Brass", 100., 8500.),
    ("Aluminium", 69., 2700.),
];
impl Family {
    pub fn name(self) -> &'static str {
        match self {
            Gong => "Gong",
            Bongos => "Bongos",
            Djembe => "Djembe",
            Cabasa => "Cabasa",
            Cajon => "Cajón",
            Claves => "Claves",
            Cowbell => "Cowbell",
            Handpan => "Handpan",
            SteelTongue => "RAV · steel tongues",
            Block => "Wood block",
            WoodTongue => "Wood tongues",
            Xylophone => "Xylophone",
            Vibraphone => "Vibraphone",
        }
    }
    pub fn pitched(self) -> bool {
        matches!(
            self,
            Handpan | SteelTongue | WoodTongue | Xylophone | Vibraphone
        )
    }
    pub fn keys(self) -> bool {
        matches!(self, Xylophone | Vibraphone)
    }
    pub fn zones(self) -> usize {
        match self {
            Bongos => 2,
            Xylophone | Vibraphone => 13,
            Handpan | SteelTongue | WoodTongue => 9,
            _ => 1,
        }
    }
    pub fn materials(self) -> &'static [Material] {
        if matches!(
            self,
            Gong | Handpan | SteelTongue | Vibraphone | Cowbell | Cabasa
        ) {
            &METAL
        } else {
            &WOOD
        }
    }
    pub fn parameters(self) -> [Parameter; 6] {
        use Parameter as P;
        let port = P("Port", 25., 180., 110., " mm");
        let length = P("Length", 100., 420., 210., " mm");
        let tuning = P("Root", 32., 81., 50., " MIDI");
        let oct = P("Overtone", -80., 80., 0., " ct");
        let width = P("Width", 35., 220., 80., " mm");
        let tension = P("Tension", 300., 4800., 1700., " N/m");
        let mass = P("Skin mass", 0.12, 1.2, 0.44, " kg/m²");
        let depth = P("Depth", 6., 32., 17., " cm");
        let beads = P("Bead rows", 2., 18., 9., "");
        let wall = P("Wall", 0.5, 3.5, 1.2, " mm");
        let fundamental = P("Low bar", 40., 81., 60., " MIDI");
        let cut = P("Undercut", 0., 100., 100., " %");
        let tube = P("Tube trim", -20., 20., 0., " %");
        match self {
            Gong => [
                P("Diameter", 25., 110., 65., " cm"),
                P("Gauge", 0.6, 4., 1.55, " mm"),
                P("Crown", 0., 14., 4., " cm"),
                P("Rim depth", 0., 12., 3., " cm"),
                P("Boss", 0., 32., 9., " cm"),
                P("Bloom", 0., 100., 65., " %"),
            ],
            Bongos => [
                P("Macho", 12., 22., 17., " cm"),
                P("Hembra", 16., 29., 22., " cm"),
                P("Tension", 300., 4800., 2650., " N/m"),
                P("Low tension", 300., 4800., 3300., " N/m"),
                mass,
                depth,
            ],
            Djembe => [
                P("Diameter", 18., 42., 31., " cm"),
                tension,
                mass,
                P("Bowl", 4., 36., 18., " L"),
                P("Throat", 5., 18., 11., " cm"),
                P("Stem", 10., 50., 29., " cm"),
            ],
            Cabasa => [
                P("Cylinder", 5., 18., 10., " cm"),
                P("Length", 5., 22., 11., " cm"),
                wall,
                beads,
                P("Bead", 2., 7., 3.5, " mm"),
                P("Travel", 25., 620., 165., " ms"),
            ],
            Cajon => [
                P("Width", 18., 44., 30., " cm"),
                P("Height", 28., 65., 49., " cm"),
                P("Depth", 6., 44., 30., " cm"),
                P("Tapa", 1.5, 7., 3., " mm"),
                port,
                P("Snare", 0., 100., 53., " %"),
            ],
            Claves => [
                length,
                P("Diameter", 12., 40., 24., " mm"),
                P("Bore", 0., 80., 0., " %"),
                P("Support", 5., 48., 22.4, " %"),
                P("Mate length", 70., 130., 95., " %"),
                P("Mate level", 0., 100., 25., " %"),
            ],
            Cowbell => [
                length,
                width,
                wall,
                P("Mouth", 15., 140., 62., " mm"),
                P("Taper", 0., 70., 37., " %"),
                P("Lip flare", 0., 32., 9., "°"),
            ],
            Block => [
                length,
                width,
                P("Height", 25., 130., 56., " mm"),
                P("Slit depth", 12., 93., 72., " %"),
                P("Slit gap", 2., 20., 7., " mm"),
                P("Roof", 3., 19., 4., " mm"),
            ],
            Handpan => [
                tuning,
                P("Diameter", 36., 68., 54., " cm"),
                wall,
                P("Cavity", 6., 38., 21., " L"),
                port,
                oct,
            ],
            SteelTongue | WoodTongue => [
                tuning,
                P("Tongue width", 18., 64., 35., " mm"),
                if self == SteelTongue {
                    wall
                } else {
                    P("Board", 4., 21., 11., " mm")
                },
                P("Volume", 1., 30., 9., " L"),
                port,
                oct,
            ],
            Xylophone => [
                fundamental,
                P("Bar width", 23., 65., 38., " mm"),
                P("Thickness", 10., 35., 21., " mm"),
                cut,
                tube,
                P("Tube Q", 2., 60., 15., ""),
            ],
            Vibraphone => [
                fundamental,
                P("Thickness", 6., 23., 13., " mm"),
                cut,
                tube,
                P("Motor", 0., 10., 5.2, " Hz"),
                P("Shutter", 0., 100., 60., " %"),
            ],
        }
    }
}
impl Build {
    const fn default_flumi() -> f32 {
        45.
    }
    pub fn new(family: Family) -> Self {
        let material = match family {
            Gong => 1,
            Cajon | Vibraphone => 3,
            Djembe | Bongos => 2,
            _ => 0,
        };
        Self {
            family,
            material,
            scale: 0,
            body: family.parameters().map(|p| p.3),
            hardness: match family {
                Gong | Vibraphone => 0.2,
                Claves | Block | Xylophone => 0.82,
                _ => 0.45,
            },
            damping: 0.15,
            coupling: 0.36,
            flumi_mm: Self::default_flumi(),
        }
    }
    pub fn valid(self) -> bool {
        self.scale < SCALES.len()
            && (20.0..=80.).contains(&self.flumi_mm)
            && self.material < self.family.materials().len()
            && self
                .body
                .into_iter()
                .zip(self.family.parameters())
                .all(|(v, p)| (p.1..=p.2).contains(&v))
            && [self.hardness, self.damping, self.coupling]
                .iter()
                .all(|v| (0.0..=1.).contains(v))
    }
    pub fn note(self, zone: usize) -> i32 {
        self.body[0].round() as i32
            + if self.family.keys() {
                zone as i32
            } else {
                SCALES[self.scale].1[zone]
            }
    }
    pub fn zone(self, r: f32, angle: f32) -> usize {
        let x = r * angle.cos();
        match self.family {
            Bongos => usize::from(x >= 0.),
            Xylophone | Vibraphone => (((x + 1.) * 6.5) as usize).min(12),
            Handpan | SteelTongue | WoodTongue if r > 0.31 => {
                1 + ((angle / std::f32::consts::FRAC_PI_4).round() as i32 + 2).rem_euclid(8)
                    as usize
            }
            _ => 0,
        }
    }
    pub fn point(self, zone: usize) -> (f32, f32) {
        match self.family {
            Bongos => (0.5, if zone == 0 { std::f32::consts::PI } else { 0. }),
            Xylophone | Vibraphone => {
                let x = (zone as f32 - 6.) / 6.5;
                (x.abs(), if x < 0. { std::f32::consts::PI } else { 0. })
            }
            _ if zone == 0 => (0., 0.),
            _ => (0.69, (zone as f32 - 3.) * std::f32::consts::FRAC_PI_4),
        }
    }
}

impl Piece {
    pub fn set_build(&mut self, b: Build) {
        let [a, w, c, d, _, f] = b.body;
        // Project the physical envelope onto the stage's equivalent round footprint.
        let (span, depth) = match b.family {
            Gong => (a, c + d + w * 0.1),
            Bongos => (a + w, f),
            Djembe => (a, f + a * 0.75),
            Cabasa => (a, w),
            Cajon => (a, w),
            Claves => (a * 0.1, w * 0.1),
            Cowbell => (a * 0.1, d * 0.1),
            Block => (a * 0.1, c * 0.1),
            Handpan => (w, 0.48 * w),
            SteelTongue | WoodTongue => {
                let span = (d * 4000. / std::f32::consts::PI).cbrt() * 1.4;
                (span, 0.5 * span)
            }
            Xylophone => (w * 1.3, 32.),
            Vibraphone => (52., 40.),
        };
        self.size = span / 2.54;
        self.depth = (depth / 2.54).max(0.2);
        self.build = Some(b);
    }
}
