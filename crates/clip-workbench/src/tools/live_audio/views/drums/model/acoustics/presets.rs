//! Starting conditions, not locked profiles. Loading one copies the
//! enclosure, treatment and room-pair geometry. Stands and kit offsets
//! remain edits to the kit, just like moving a rig between rooms.
use super::*;
use Material::*;

#[derive(Clone, Copy)]
pub struct Preset {
    pub name: &'static str,
    pub description: &'static str,
    pub room: Room,
}

// Keep each room's size, room-pair placement, manual fallback and wall
// order together. Wall order is left, right, back, front, floor, ceiling.
const fn space(
    name: &'static str,
    description: &'static str,
    [width, depth, ceiling]: [f32; 3],
    [distance, spacing, height]: [f32; 3],
    [rt60, damping]: [f32; 2],
    walls: [Material; 6],
    rug: bool,
) -> Preset {
    let mut treatment = Treatment::new(walls, Rug::new(width * 0.5, rug));
    if matches!(walls, [Open, Open, Open, Open, Open, Open]) {
        treatment.quality = Quality::Direct;
    }
    Preset {
        name,
        description,
        room: Room {
            width,
            depth,
            ceiling,
            distance,
            spacing,
            height,
            rt60,
            damping,
            treatment,
        },
    }
}

const fn studio(
    name: &'static str,
    description: &'static str,
    front: Material,
    ceiling: f32,
) -> Preset {
    space(
        name,
        description,
        [5., 6.5, ceiling],
        [2.8, 1.8, 1.55],
        [0.62, 0.55],
        [Wood, Drywall, Drapes, front, Hardwood, Ceiling],
        false,
    )
}

impl Room {
    pub(crate) const LOFT: Preset = studio(
        "Studio loft",
        "Studio floor plan with a six-metre ceiling for a later, softer ceiling bounce and a longer room tail.",
        Drywall,
        6.,
    );

    // Keep the first four entries in their original order.
    pub const PRESETS: [Preset; 12] = [
        space(
            "Booth",
            "Tight isolation booth with heavy treatment and a padded floor.",
            [3.2, 4., 2.5],
            [1.45, 0.8, 1.1],
            [0.24, 0.82],
            [Panel, Drapes, Panel, Drywall, Padded, Ceiling],
            false,
        ),
        studio(
            "Studio",
            "Tracking room with hardwood, a drywall front wall and curtains behind the player.",
            Drywall,
            3.2,
        ),
        space(
            "Garage",
            "Bare brick and a concrete floor with a distant, low stereo pair.",
            [4., 7., 2.6],
            [4.2, 2., 1.2],
            [1.13, 0.28],
            [Brick, Brick, Wood, Concrete, Concrete, Drywall],
            false,
        ),
        space(
            "Hall",
            "Rectangular concert hall approximation with wood surfaces and a curtained end.",
            [9., 12., 6.],
            [6., 3., 1.8],
            [2.25, 0.37],
            [Brick, Brick, Wood, Drapes, Hardwood, Wood],
            false,
        ),
        space(
            "Bedroom",
            "A low ceiling and carpet, with a curtained window on one side.",
            [3.6, 4.35, 2.4],
            [1.95, 1.1, 1.25],
            [0.36, 0.62],
            [Drapes, Drywall, Wood, Drywall, Carpet, Drywall],
            false,
        ),
        space(
            "Basement",
            "A rug under the drums, concrete on three sides and a low suspended ceiling.",
            [5.35, 7.6, 2.32],
            [3.4, 1.45, 1.15],
            [0.53, 0.52],
            [Concrete, Concrete, Concrete, Wood, Concrete, Ceiling],
            true,
        ),
        space(
            "Live room",
            "Wide stereo pair, hardwood floor and a diffusing rear wall.",
            [7.8, 9.45, 4.35],
            [4.9, 3.6, 1.85],
            [1.18, 0.36],
            [Wood, Glass, Diffuser, Brick, Hardwood, Wood],
            false,
        ),
        space(
            "Vintage rock",
            "High, lively brick room. Tall, wide microphones catch strong floor reflections.",
            [6.8, 8.75, 5.6],
            [5.6, 3., 2.65],
            [2.1, 0.28],
            [Brick, Brick, Wood, Concrete, Hardwood, Drywall],
            false,
        ),
        space(
            "Stairwell",
            "Tall, narrow shaft with the pair high above the kit. A rectangular approximation without steps or landings.",
            [3., 4.5, 7.],
            [1.6, 0.85, 5.2],
            [3.25, 0.14],
            [Brick, Concrete, Wood, Concrete, Tile, Concrete],
            false,
        ),
        space(
            "Anechoic",
            "No boundary returns. Direct sound and direct sympathetic vibration remain.",
            [5., 6.5, 3.2],
            [2.8, 1.8, 1.55],
            [0.15, 0.85],
            [Open; 6],
            false,
        ),
        studio(
            "Brick studio",
            "Original Studio room with a bare brick front wall and a long bass decay.",
            Brick,
            3.2,
        ),
        Self::LOFT,
    ];

    pub fn preset(&self) -> Option<Preset> {
        Self::PRESETS.into_iter().find(|p| p.room == *self)
    }
}
