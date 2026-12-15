//! Physical strings are ordered from the bass end toward the treble end.
//! Each course contains one fundamental followed by its partners.
use super::tuner;

#[derive(
    serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub struct Layout {
    pub bass: bool,
    pub count: usize,
}

impl Layout {
    pub fn courses(self) -> usize {
        match (self.bass, self.count) {
            (true, 8 | 12) => 4,
            (false, 12) => 6,
            _ => self.count,
        }
    }

    pub fn partners(self) -> usize {
        self.count / self.courses()
    }

    fn standard(self) -> &'static [(i32, f32)] {
        match (self.bass, self.courses()) {
            (true, 6) => &[
                (23, 130.),
                (28, 100.),
                (33, 80.),
                (38, 65.),
                (43, 45.),
                (48, 32.),
            ],
            (true, 5) => &[(23, 130.), (28, 100.), (33, 80.), (38, 65.), (43, 45.)],
            (true, _) => &[(28, 100.), (33, 80.), (38, 65.), (43, 45.)],
            (false, 8) => &[
                (30, 74.),
                (35, 59.),
                (40, 46.),
                (45, 36.),
                (50, 26.),
                (55, 17.),
                (59, 13.),
                (64, 10.),
            ],
            (false, 7) => &[
                (35, 59.),
                (40, 46.),
                (45, 36.),
                (50, 26.),
                (55, 17.),
                (59, 13.),
                (64, 10.),
            ],
            _ => &[
                (40, 46.),
                (45, 36.),
                (50, 26.),
                (55, 17.),
                (59, 13.),
                (64, 10.),
            ],
        }
    }

    pub fn id(self, index: usize) -> String {
        let k = self.partners();
        let course = self.courses() - index / k;
        if k == 1 {
            course.to_string()
        } else {
            format!("{course}{}", ['a', 'b', 'c'][index % k])
        }
    }

    pub fn strings(self) -> Vec<Wire> {
        let mut strings = Vec::new();
        for (i, &(note, gauge)) in self.standard().iter().enumerate() {
            strings.push(Wire::new(note, gauge));
            for _ in 1..self.partners() {
                let high = if self.bass {
                    [50., 40., 28., 18.][i]
                } else {
                    [26., 18., 12., 8., 13., 10.][i]
                };
                strings.push(Wire::new(if i < 4 { note + 12 } else { note }, high));
            }
        }
        strings
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Wrap {
    Plain,
    Round,
    Flats,
}

impl Wrap {
    fn legacy(wound: bool) -> Self {
        if wound { Self::Round } else { Self::Plain }
    }
}

fn read_wrap<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Wrap, D::Error> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Name(Wrap),
        Wound(bool),
    }
    Ok(match serde::Deserialize::deserialize(de)? {
        Saved::Name(w) => w,
        Saved::Wound(wound) => Wrap::legacy(wound),
    })
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq)]
pub struct Wire {
    pub note: i32,
    pub cents: i32,
    pub gauge: f32,
    #[serde(alias = "wound", deserialize_with = "read_wrap")]
    pub wrap: Wrap,
}

impl Wire {
    pub(super) fn new(note: i32, gauge: f32) -> Self {
        Self {
            note,
            cents: 0,
            gauge,
            wrap: Wrap::legacy(gauge >= 20.),
        }
    }

    pub fn hz(self, fret: i32, reference: f32) -> f32 {
        tuner::frequency(
            (self.note + fret) as f32 + self.cents as f32 / 100.,
            reference,
        )
    }

    pub fn pounds(self, bass: bool, inches: f32, reference: f32) -> f32 {
        let weight = match self.wrap {
            Wrap::Plain => 22.15 * (self.gauge / 10.).powi(2),
            Wrap::Round | Wrap::Flats => wound_weight(self.gauge, bass, self.wrap == Wrap::Flats),
        };
        weight * 1e-6 * (2. * inches * self.hz(0, reference)).powi(2) / 386.4
    }
}

// D'Addario XL roundwound and Chromes flatwound reference points, in millionths of a lb/in.
// Interpolate linear density by cross-section between catalog gauges.
fn wound_weight(gauge: f32, bass: bool, flats: bool) -> f32 {
    let table: &[(f32, f32)] = match (flats, bass) {
        (true, true) => &[
            (40., 327.16),
            (45., 397.63),
            (50., 478.55),
            (55., 567.69),
            (60., 701.08),
            (65., 806.55),
            (70., 933.74),
            (75., 1005.53),
            (80., 1207.19),
            (85., 1386.75),
            (90., 1488.96),
            (95., 1732.88),
            (100., 1890.41),
            (105., 2043.02),
            (110., 2264.55),
            (132., 3141.93),
        ],
        (true, false) => &[
            (20., 78.12),
            (22., 97.84),
            (24., 116.01),
            (26., 135.74),
            (28., 146.83),
            (30., 169.58),
            (32., 192.33),
            (35., 241.97),
            (38., 265.20),
            (40., 316.76),
            (42., 343.77),
            (45., 403.93),
            (48., 435.41),
            (50., 470.42),
        ],
        (false, true) => &[
            (32., 190.),
            (35., 223.62),
            (40., 293.22),
            (45., 372.40),
            (50., 464.63),
            (55., 548.16),
            (60., 665.40),
            (65., 795.69),
            (70., 932.18),
            (75., 1049.73),
            (80., 1160.23),
            (85., 1337.02),
            (90., 1502.77),
            (95., 1693.49),
            (100., 1796.87),
            (105., 1983.95),
            (110., 2274.4),
            (120., 2502.8),
            (125., 2748.10),
            (130., 3019.41),
            (135., 3159.44),
            (145., 3632.04),
        ],
        (false, false) => &[
            (20., 74.95),
            (24., 108.57),
            (26., 126.71),
            (30., 172.36),
            (32., 193.47),
            (34., 215.90),
            (36., 239.64),
            (38., 264.71),
            (42., 322.79),
            (44., 351.82),
            (46., 382.16),
            (48., 413.82),
            (52., 481.09),
            (56., 575.98),
            (59., 641.91),
            (60., 665.42),
            (62., 706.97),
            (64., 749.84),
            (66., 798.89),
            (68., 846.14),
            (70., 893.04),
            (72., 941.24),
            (74., 988.69),
            (80., 1150.11),
        ],
    };
    let i = table.partition_point(|(g, _)| *g < gauge);
    if i == 0 || i == table.len() {
        let (g, w) = table[i.saturating_sub(1)];
        return w * (gauge / g).powi(2);
    }
    let (a, lo) = table[i - 1];
    let (b, hi) = table[i];
    lo + (hi - lo) * (gauge * gauge - a * a) / (b * b - a * a)
}

#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq)]
pub struct Neck {
    pub layout: Layout,
    pub wires: Vec<Wire>,
    pub fan: bool,
    pub bass_end: f32,
    pub treble_end: f32,
    pub neutral: i32,
}

impl Neck {
    pub fn new(layout: Layout) -> Self {
        let bass = layout.bass;
        let extended = layout.count == 8 && !bass;
        Self {
            layout,
            wires: layout.strings(),
            fan: false,
            bass_end: if bass {
                35.
            } else if extended {
                28.
            } else {
                26.5
            },
            treble_end: if bass {
                34.
            } else if extended {
                27.
            } else {
                25.5
            },
            neutral: 7,
        }
    }

    pub fn length(&self, index: usize) -> f32 {
        let course = index / self.layout.partners();
        if !self.fan {
            return self.treble_end;
        }
        egui::lerp(
            self.bass_end..=self.treble_end,
            course as f32 / (self.layout.courses() - 1) as f32,
        )
    }
}

pub fn parse_note(s: &str) -> Option<f64> {
    let s = s.trim();
    if let Ok(n) = s.parse::<i32>() {
        return Some(n as f64);
    }
    let mut chars = s.chars();
    let base = match chars.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let (offset, octave) = match chars.as_str() {
        s if s.starts_with(['#', '♯']) => (1, &s[chars.next()?.len_utf8()..]),
        s if s.starts_with(['b', '♭']) => (-1, &s[chars.next()?.len_utf8()..]),
        s => (0, s),
    };
    let octave = octave.parse::<i8>().ok()? as i32;
    Some((12 * (octave + 1) + base + offset) as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn standard_tensions_match_reference_chart() {
        for (bass, gauge, note, scale, expected) in [
            (false, 46., 40, 25.5, 17.5),
            (false, 10., 64, 25.5, 16.2),
            (true, 100., 28, 34., 36.5),
        ] {
            assert!((Wire::new(note, gauge).pounds(bass, scale, 440.) - expected).abs() < 0.1);
        }
    }
    #[test]
    fn partner_strings_are_independent_but_share_scale_length() {
        for (bass, count) in [(true, 12), (true, 8), (false, 12)] {
            let mut neck = Neck::new(Layout { bass, count });
            neck.fan = true;
            assert_eq!(neck.wires.len(), count);
            assert_eq!(neck.length(0), neck.length(1));
            assert_eq!(neck.length(count - 1), neck.treble_end);
            let hz = neck.wires[0].hz(12, 440.);
            assert_eq!(neck.wires[1].hz(0, 440.), hz);
            neck.wires[1].note += 1;
            assert_eq!(neck.wires[0].hz(12, 440.), hz);
            if bass && count == 12 {
                assert_eq!(neck.wires[2].hz(0, 440.), hz);
            }
        }
    }
    #[test]
    fn tuning_accepts_sharps_flats_and_midi() {
        for s in ["A#1", "Bb1", "B♭1", "34"] {
            assert_eq!(parse_note(s), Some(34.));
        }
        assert_eq!(parse_note("E2"), Some(40.));
        assert_eq!(parse_note("E"), None);
    }

    #[test]
    fn legacy_winding_flags_and_flatwound_presets_load() {
        for (flag, wrap) in [(true, Wrap::Round), (false, Wrap::Plain)] {
            let text = format!("note=40\ngauge=46.0\ncents=0\nwound={flag}");
            let mut wire: Wire = toml::from_str(&text).unwrap();
            assert_eq!(wire.wrap, wrap);
            wire.wrap = Wrap::Flats;
            let saved = toml::to_string(&wire).unwrap();
            assert_eq!(toml::from_str::<Wire>(&saved).unwrap().wrap, Wrap::Flats);
        }
    }
}
