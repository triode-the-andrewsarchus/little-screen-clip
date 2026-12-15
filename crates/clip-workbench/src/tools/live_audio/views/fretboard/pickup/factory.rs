//! Starting points for comparing instrument families. Pickup locations are
//! measured in mm from the middle saddle. The windings are tonal estimates.
use super::*;
use Switch::*;
use library::Factory;

#[derive(Clone, Copy)]
struct Winding {
    kind: usize,
    turns: u32,
    kohm: f32,
    henry: f32,
}

const fn winding(kind: usize, turns: u32, kohm: f32, henry: f32) -> Winding {
    Winding {
        kind,
        turns,
        kohm,
        henry,
    }
}

impl Winding {
    fn at(self, mm: f32, height: f32, angle: f32) -> Pickup {
        let mut p = Pickup::new(self.kind, mm, 1.);
        p.angle = angle;
        p.coil = Coil {
            turns: self.turns,
            resistance: self.kohm,
            inductance: self.henry,
            height,
            ..p.coil
        };
        p
    }
}

const CHIME: Winding = winding(1, 7800, 5.8, 2.25);
const TWIN: Winding = winding(3, 9800, 7.6, 4.1);
const HOT: Winding = winding(3, 13900, 14.6, 7.5);
const J: Winding = winding(1, 9100, 7.5, 3.4);

fn off() -> Pickup {
    Pickup::new(0, 100., 0.85)
}

fn pair(neck: Pickup, bridge: Pickup, switch: Switch, pots: f32, cap: f32) -> Rig {
    Rig {
        neck,
        bridge,
        switch,
        volume: 1.,
        harness: Harness {
            volume_k: pots,
            tone_k: pots,
            cap_nf: cap,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn active(mut pickup: Pickup) -> Pickup {
    pickup.coil.active = true;
    pickup.coil.boost = 3.;
    pickup
}

struct Set {
    bass: bool,
    gauges: &'static [u8],
    flats: bool,
}

impl Set {
    fn build(
        &self,
        name: &'static str,
        voice: &'static str,
        scale: [f32; 2],
        frets: i32,
        pickups: Rig,
    ) -> Factory {
        let mut neck = model::Neck::new(Layout {
            bass: self.bass,
            count: self.gauges.len(),
        });
        [neck.bass_end, neck.treble_end] = scale;
        neck.fan = scale[0] != scale[1];
        for (wire, gauge) in neck.wires.iter_mut().zip(self.gauges) {
            *wire = Wire::new(wire.note, f32::from(*gauge));
            if self.flats && wire.wrap == model::Wrap::Round {
                wire.wrap = model::Wrap::Flats;
            }
        }
        Factory::new(name, voice, Instrument { neck, pickups }, frets)
    }
}

const fn guitar(gauges: &'static [u8]) -> Set {
    Set {
        bass: false,
        gauges,
        flats: false,
    }
}
const fn bass(gauges: &'static [u8]) -> Set {
    Set {
        bass: true,
        gauges,
        flats: false,
    }
}

pub(in crate::tools::live_audio::views::fretboard) fn guitars() -> Vec<Factory> {
    let nines = guitar(&[42, 32, 24, 16, 11, 9]);
    let tens = guitar(&[46, 36, 26, 17, 13, 10]);
    let elevens = guitar(&[49, 38, 28, 18, 14, 11]);
    vec![
        nines.build(
            "S’master",
            "Three singles · glassy",
            [25.5; 2],
            22,
            Rig {
                middle: CHIME.at(100., 2.2, 0.),
                ..pair(
                    CHIME.at(163., 2.6, 0.),
                    winding(1, 8300, 6.3, 2.65).at(43., 1.9, 13.),
                    MiddleBridge,
                    250.,
                    22.,
                )
            },
        ),
        nines.build(
            "Teletar",
            "Twin singles · twang",
            [25.5; 2],
            22,
            pair(
                winding(1, 8050, 7.1, 2.1).at(158., 2.5, 0.),
                winding(1, 9000, 7.4, 3.55).at(40., 2., 16.),
                Bridge,
                250.,
                47.,
            ),
        ),
        tens.build(
            "Pauly",
            "Vintage humbuckers",
            [24.75; 2],
            22,
            pair(
                TWIN.at(152., 2.5, 0.),
                winding(3, 10400, 8.3, 4.9).at(39., 1.9, 0.),
                Bridge,
                500.,
                22.,
            ),
        ),
        elevens.build(
            "Jazzy Guy",
            "Short scale · surf",
            [24.; 2],
            22,
            pair(
                CHIME.at(151., 2.7, 0.),
                CHIME.at(46., 2., 0.),
                Center,
                500.,
                47.,
            ),
        ),
        elevens.build(
            "Jazzter",
            "Wide singles · offset",
            [25.5; 2],
            21,
            pair(
                Pickup::new(6, 159., 0.87),
                winding(6, 8900, 8.5, 4.).at(45., 2., 0.),
                Neck,
                1000.,
                33.,
            ),
        ),
        elevens.build(
            "G-Stretch",
            "Compact twins",
            [24.6; 2],
            22,
            pair(
                winding(5, 5900, 4., 1.6).at(148., 2., 0.),
                winding(5, 6400, 4.8, 2.1).at(40., 1.8, 0.),
                Center,
                500.,
                22.,
            ),
        ),
        tens.build(
            "Soapbox",
            "Single P-90",
            [24.75; 2],
            22,
            pair(off(), Pickup::new(2, 42., 1.), Bridge, 500., 22.),
        ),
        guitar(&[62, 46, 36, 26, 16, 11, 9]).build(
            "Metal Scythe 7",
            "Hot twins",
            [27., 25.5],
            24,
            pair(
                TWIN.at(135., 2.6, -14.),
                HOT.at(40., 2.2, -22.),
                Bridge,
                500.,
                22.,
            ),
        ),
        guitar(&[80, 60, 46, 36, 26, 17, 13, 10]).build(
            "Obsidian 8",
            "Active twins",
            [28., 26.5],
            24,
            pair(
                active(TWIN.at(141., 3., -11.)),
                active(HOT.at(44., 2.7, -19.)),
                Bridge,
                25.,
                100.,
            ),
        ),
        guitar(&[46, 26, 36, 18, 26, 12, 17, 8, 13, 13, 10, 10]).build(
            "Bell Tower 12",
            "Six courses · jangle",
            [24.75; 2],
            21,
            pair(
                CHIME.at(153., 2.6, 0.),
                CHIME.at(37., 2.1, 0.),
                Center,
                250.,
                22.,
            ),
        ),
    ]
}

pub(in crate::tools::live_audio::views::fretboard) fn basses() -> Vec<Factory> {
    let fours = bass(&[105, 85, 65, 45]);
    let split = Pickup::new(4, 142., 1.);
    let punch = winding(3, 8800, 5.2, 2.5);
    let five = active(punch.at(95., 3., 0.));
    vec![
        Set {
            flats: true,
            ..fours
        }
        .build(
            "Pocket P",
            "Split coil · flats",
            [34.; 2],
            20,
            Rig {
                tone: 0.67,
                spacing_mm: Some(19.),
                ..pair(split, off(), Neck, 250., 47.)
            },
        ),
        fours.build(
            "J Walk",
            "Twin singles",
            [34.; 2],
            20,
            Rig {
                spacing_mm: Some(19.),
                ..pair(
                    J.at(154., 2.9, 0.),
                    winding(1, 9600, 8., 3.8).at(70., 2.4, 0.),
                    Center,
                    250.,
                    47.,
                )
            },
        ),
        fours.build(
            "Pony PJ",
            "Short scale · split + J",
            [30.; 2],
            19,
            pair(
                Pickup::new(4, 122., 0.87),
                J.at(59., 2.2, 0.),
                Center,
                250.,
                47.,
            ),
        ),
        bass(&[130, 100, 80, 65, 45]).build(
            "Ray Rider 5",
            "Active bridge twin",
            [34.; 2],
            22,
            pair(off(), five, Bridge, 25., 100.),
        ),
        bass(&[130, 100, 80, 60, 45, 32]).build(
            "Long Reach 6",
            "Active fan",
            [37., 33.25],
            24,
            Rig {
                spacing_mm: Some(18.),
                ..pair(
                    active(punch.at(151., 3., -24.)),
                    active(punch.at(74., 2.6, -30.)),
                    Center,
                    25.,
                    100.,
                )
            },
        ),
        bass(&[100, 50, 80, 40, 65, 30, 45, 18]).build(
            "Orbit 8",
            "Four octave pairs",
            [34.; 2],
            24,
            pair(
                TWIN.at(166., 3., 0.),
                TWIN.at(67., 2.6, 0.),
                Center,
                500.,
                47.,
            ),
        ),
        bass(&[95, 45, 45, 75, 35, 35, 60, 25, 25, 40, 18, 18]).build(
            "Choir 12",
            "Four triple courses",
            [34.; 2],
            21,
            Rig {
                spacing_mm: Some(21.),
                ..pair(
                    TWIN.at(167., 3., 0.),
                    TWIN.at(79., 2.6, 0.),
                    Bridge,
                    500.,
                    47.,
                )
            },
        ),
    ]
}
