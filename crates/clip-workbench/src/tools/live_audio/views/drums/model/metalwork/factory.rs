//! Starting points inspired by real construction families. These are
//! editable designs, not specifications or measured copies of instruments.
use super::super::{PRACTICE, cutouts};
use super::{Cutter, Design, Face, Hammer, Lathe, Layout, Outline, PI, Pattern, Piece, Shape};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Template {
    Plain,
    Six,
    Eight,
    Staggered,
    China51,
    China64,
    Swiss,
    Uneven,
    Rays,
    Vintage,
    Alternating,
    Petals,
    Practice,
    Clusters,
    HandWorked,
    Raw,
    Dual,
    Octagon,
    Vent,
    Wave,
}

impl Template {
    pub const GROUPS: [(&'static str, &'static [(Self, &'static str)]); 4] = [
        (
            "Blank",
            &[(Self::Plain, "Round"), (Self::Octagon, "Eight sides")],
        ),
        (
            "Cutouts",
            &[
                (Self::Six, "Six large"),
                (Self::Eight, "Eight large"),
                (Self::Staggered, "Staggered rings"),
                (Self::China51, "China · 51"),
                (Self::China64, "China · 64"),
                (Self::Swiss, "Graduated rings"),
                (Self::Uneven, "Offset · three sizes"),
                (Self::Rays, "Radial slots"),
                (Self::Vintage, "Four slots + four holes"),
                (Self::Alternating, "Five alternating pairs"),
                (Self::Petals, "Oval clusters"),
                (Self::Practice, "Low volume"),
            ],
        ),
        (
            "Hammer & lathe",
            &[
                (Self::Clusters, "Clustered"),
                (Self::HandWorked, "Deep hand work"),
                (Self::Raw, "Dry · unlathed"),
                (Self::Dual, "Raw core · bright rim"),
            ],
        ),
        (
            "Hi-hat bottom",
            &[(Self::Vent, "Flat · four vents"), (Self::Wave, "Wavy edge")],
        ),
    ];

    pub fn face(self) -> Face {
        let mut face = Face {
            lathe: Lathe {
                inner: 0.24,
                outer: 0.24,
                ..Lathe::default()
            },
            ..Face::default()
        };
        use Template::*;
        match self {
            Plain => {}
            Six | Eight => face.patterns = legacy(if self == Six { 1 } else { 2 }),
            Staggered => {
                face.patterns = vec![Pattern::ring(6, 0.76, 0.11), ring(6, 0.48, 0.106, 0.)]
            }
            China51 => face.patterns = china(19., [13, 17, 21]),
            China64 => face.patterns = china(21., [16, 21, 27]),
            Swiss => {
                face.patterns = vec![
                    Pattern::ring(8, 0.47, 0.05),
                    ring(8, 0.69, 0.102, 0.),
                    Pattern::ring(8, 0.69, 0.035),
                    Pattern::ring(24, 0.88, 0.035),
                ]
            }
            Uneven => face.patterns = uneven(),
            Rays => face.patterns = rays(),
            Vintage => {
                face.patterns = vec![
                    ring(4, 0.715, 0.112, 0.),
                    Pattern {
                        tool: Cutter {
                            shape: Shape::Capsule,
                            width: 0.044,
                            length: 0.246,
                            angle: 0.,
                        },
                        ..Pattern::ring(4, 0.63, 0.044)
                    },
                ];
            }
            Alternating => {
                face.patterns = vec![
                    ring(5, 0.612, 0.154, PI / 2.),
                    ring(5, 0.612, 0.101, -PI / 2.),
                ];
            }
            Petals => face.patterns = petals(),
            Practice => face.patterns = practice(),
            Clusters | HandWorked | Raw | Dual => return worked(self),
            Octagon => face.outline.sides = 8,
            Vent => {
                face.patterns = vec![Pattern::ring(4, 0.37, 0.055)];
                face.flat = true;
            }
            Wave => {
                face.outline = Outline {
                    waves: 24,
                    lift_mm: 0.85,
                    ..Outline::default()
                }
            }
        }
        face
    }
}

impl Design {
    /// Preview a stock cymbal without opting its sound into the shell model.
    pub fn preview(id: usize, p: Piece) -> Self {
        let mut recipe = Self::from_piece(p);
        recipe.enabled = false;
        if id == super::HAT {
            recipe.bottom = match p.plate.seat {
                1 => Some(Template::Vent.face()),
                2 => Some(Template::Wave.face()),
                _ => None,
            };
        }
        recipe
    }

    /// When entering construction mode, preserve existing choices.
    /// The practice article uses actual fine bores rather than the
    /// coarse display rings used by the calibrated voice.
    pub fn from_piece(p: Piece) -> Self {
        let top = Face {
            patterns: if p.holes == PRACTICE {
                practice()
            } else {
                legacy(p.holes)
            },
            lathe: Lathe {
                inner: p.plate.grooves,
                outer: p.plate.grooves,
                ..Lathe::default()
            },
            ..Face::default()
        };
        Self {
            top,
            enabled: true,
            bottom: None,
        }
    }
}

fn legacy(index: usize) -> Vec<Pattern> {
    cutouts(index)
        .iter()
        .map(|&(n, r, d)| Pattern::ring(n, r, d))
        .collect()
}

fn ring(n: usize, r: f32, d: f32, a: f32) -> Pattern {
    Pattern {
        offset: a,
        ..Pattern::ring(n, r, d)
    }
}

fn china(diameter: f32, counts: [usize; 3]) -> Vec<Pattern> {
    counts
        .into_iter()
        .enumerate()
        .map(|(i, n)| Pattern::ring(n, 0.36 + 0.15 * i as f32, 13. / (25.4 * diameter)))
        .collect()
}

fn uneven() -> Vec<Pattern> {
    [(0.71, 0.12, 0.07), (0.52, 0.067, 0.6), (0.84, 0.039, 0.68)]
        .into_iter()
        .enumerate()
        .map(|(i, (r, d, offset))| Pattern {
            wander: 0.05,
            jitter: 0.22,
            seed: 199 + 67 * i as u32,
            ..ring(6, r, d, offset)
        })
        .collect()
}

fn rays() -> Vec<Pattern> {
    vec![
        Pattern {
            tool: Cutter {
                shape: Shape::Capsule,
                width: 0.036,
                length: 0.248,
                angle: 0.,
            },
            ..Pattern::ring(8, 0.61, 0.036)
        },
        ring(8, 0.73, 0.085, 0.),
        ring(8, 0.42, 0.034, 0.),
    ]
}

fn petals() -> Vec<Pattern> {
    vec![
        Pattern {
            layout: Layout::Rosette,
            clusters: 5,
            reach: 0.098,
            ..Pattern::ring(15, 0.74, 0.051)
        },
        Pattern {
            tool: Cutter {
                shape: Shape::Ellipse,
                width: 0.054,
                length: 0.155,
                angle: PI / 2.,
            },
            ..Pattern::ring(5, 0.45, 0.054)
        },
    ]
}

fn practice() -> Vec<Pattern> {
    // A triangular pitch at the scale of a 16 inch blank. Keep every
    // centre for playing and editing even when the solver homogenizes.
    (0..27)
        .map(|i| {
            let r = 0.113 + 0.0325 * i as f32;
            let n = (2. * PI * r / 0.0375).round() as usize;
            ring(n, r, 0.0105, if i % 2 == 0 { 0. } else { PI / n as f32 })
        })
        .collect()
}

fn worked(preset: Template) -> Face {
    let mut hammer = Hammer {
        regularity: 0.13,
        density: 35.,
        ..Hammer::default()
    };
    let mut lathe = Lathe::default();
    match preset {
        Template::Clusters => {
            hammer.clustering = 0.86;
            hammer.density = 24.;
            hammer.diameter_mm = 15.;
            lathe.boundary = 0.27;
            lathe.outer = 0.7;
        }
        Template::HandWorked => {
            hammer.diameter_mm = 17.;
            hammer.depth_mm = 0.25;
            hammer.stress_mpa = 55.;
            lathe.inner = 0.38;
            lathe.outer = 0.53;
        }
        Template::Raw => {
            hammer.density = 54.;
            hammer.depth_mm = 0.21;
            hammer.clustering = 0.28;
        }
        Template::Dual => {
            hammer.outer = 0.63;
            hammer.density = 59.;
            lathe.outer = 0.95;
        }
        _ => {}
    }
    Face {
        hammer,
        lathe,
        ..Face::default()
    }
}
