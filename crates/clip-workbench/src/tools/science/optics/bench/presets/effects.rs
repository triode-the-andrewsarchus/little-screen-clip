//! Photographic effects constructed from ordinary, editable bench parts.
//! Starting conjugates are x=20 / 160 / 300 mm, with a 42 mm picture.
use super::super::spectrum::SpectralCurve;
use super::{
    Emission,
    Kind::{self, *},
    Part, add,
};

type Scene = Vec<Part>;
pub(super) struct Recipe {
    name: &'static str,
    pub description: &'static str,
    pub build: fn(&mut Scene),
    pub focus: Kind,
}

pub(super) const RECIPES: &[Recipe] = &[
    Recipe {
        name: "After the rain",
        description: "A daylight beam grazes the frame through a grating. Tilt the grating to sweep the rainbow.",
        build: after_rain,
        focus: Grating,
    },
    Recipe {
        name: "Three-strip print",
        description: "Two dichroic folds register red and blue against green. Move a side source to slip the ink.",
        build: three_strip,
        focus: Source,
    },
    Recipe {
        name: "Oil slick",
        description: "Crossed polarizers reveal iridescent bands from two stressed wave plates.",
        build: oil_slick,
        focus: Retarder,
    },
    Recipe {
        name: "Ember leak",
        description: "A frosted tungsten edge washes over a cool, soft-focus print.",
        build: ember,
        focus: Diffuser,
    },
    Recipe {
        name: "Pepper’s ghost",
        description: "A splitter overlays an upright amber reflection on a cool inverted image.",
        build: ghost,
        focus: Splitter,
    },
    Recipe {
        name: "Venetian blinds",
        description: "Complementary slit masks weave two opposite views into alternating ribbons.",
        build: venetian,
        focus: SlitMask,
    },
    Recipe {
        name: "Night bus",
        description: "A grating repeats the lights as violet and red vertical trails under a clear central exposure.",
        build: night_bus,
        focus: Grating,
    },
    Recipe {
        name: "Blue hour",
        description: "A negative slide and a blue backlight turn shadows into cyan highlights.",
        build: blue_hour,
        focus: Slide,
    },
    Recipe {
        name: "Rose velvet",
        description: "Rotate the analyzer to shift polarized highlights between rose and ice blue.",
        build: velvet,
        focus: Polarizer,
    },
    Recipe {
        name: "Halation",
        description: "A clear pupil keeps fine detail while a warm, diffused rim spills into shadows.",
        build: halation,
        focus: Diffuser,
    },
    Recipe {
        name: "Carbon relief",
        description: "An offset negative masks a positive slide, embossing edges in a copper tint.",
        build: relief,
        focus: Slide,
    },
    Recipe {
        name: "Contact strip",
        description: "Three small images share a lens. Source tints separate the exposures into warm, neutral and cool frames.",
        build: contact,
        focus: Source,
    },
    Recipe {
        name: "Mirror well",
        description: "Two facing beam splitters recirculate a fading, stretched reflection.",
        build: mirror_well,
        focus: Splitter,
    },
    Recipe {
        name: "Polar night",
        description: "An upright relay with crossed axes, a striped intermediate image and a cool graduated gel.",
        build: polar_night,
        focus: Retarder,
    },
    Recipe {
        name: "Last transmission",
        description: "A masked neon reflection, split spectrum and twin laser lines interrupt a violet broadcast.",
        build: transmission,
        focus: Grating,
    },
    Recipe {
        name: "Midnight matinee",
        description: "A folded amber projection meets a blue negative in a soft-edged, two-stage cinema relay.",
        build: matinee,
        focus: Splitter,
    },
];

pub(super) const NAMES: [&str; RECIPES.len()] = {
    let mut names = [""; RECIPES.len()];
    let mut i = 0;
    while i < names.len() {
        names[i] = RECIPES[i].name;
        i += 1;
    }
    names
};

fn gel(s: &mut Scene, x: f64, top: [u8; 3], bottom: [u8; 3]) -> &mut Part {
    let p = add(s, Filter, x);
    p.half = 25.;
    p.light.tint = top;
    p.filter_grad = true;
    p.filter_tint_b = bottom;
    p.filter_density_b = 1.;
    p
}

fn wave(s: &mut Scene, x: f64, axis: f64, delay: f64, slope: f64) {
    let p = add(s, Retarder, x);
    p.half = 24.;
    p.light.axis = axis;
    p.light.delay = delay;
    p.light.gradient = slope;
}

// Keep the zero order above the plate. Only the long, first-order spectrum
// crosses the photograph. The lamp and grating move together as a unit.
fn rainbow(s: &mut Scene, power: f64) {
    let lamp = add(s, Source, 200.);
    lamp.pos.y = -51.5;
    lamp.angle = 15.;
    lamp.half = 1.5;
    lamp.light.power = power;
    lamp.light.spectral = true;
    lamp.light.spd = SpectralCurve::daylight_d65();
    lamp.group = 2;
    let grating = add(s, Grating, 216.);
    grating.pos.y = -47.21;
    grating.angle = 15.;
    grating.half = 8.;
    grating.grating_lines = 560.;
    grating.grating_orders = 1;
    grating.group = 2;
}

fn after_rain(s: &mut Scene) {
    add(s, Stop, 154.).half = 26.;
    gel(s, 33., [198, 223, 255], [255, 215, 174]);
    s[2].light.power = 1.2;
    rainbow(s, 1.6);
}

// The source-to-fold distance equals the section of the main axis being
// replaced. Both lenses therefore still image at 2f. A reflection restores
// upright orientation. Positive side means a projector below the main axis.
fn projector(s: &mut Scene, x: f64, side: f64, shift: f64, power: f64) {
    let source = add(s, Source, x + shift);
    source.pos.y = side * (x - 20.);
    source.angle = -90. * side;
    source.half = 21.;
    source.emission = Emission::Photo;
    source.light.power = power;
    let lens = add(s, Thin, x);
    lens.pos.y = side * (x - 160.);
    lens.angle = -90. * side;
    lens.focal = 70.;
    lens.half = 29.;
}

fn three_strip(s: &mut Scene) {
    // One reflection on each path so all three records have the same parity.
    s[0].pos.x = 102.;
    s[0].pos.y = 82.;
    s[0].angle = -90.;
    add(s, Flat, 102.).half = 51.;
    add(s, Stop, 156.).half = 24.;
    add(s, Dichroic, 210.).light.tint = [0, 255, 255];
    projector(s, 210., 1., 0.52, 1.);
    let blue = add(s, Dichroic, 265.);
    blue.angle = -45.;
    blue.light.tint = [255, 255, 0];
    projector(s, 265., -1., 0.52, 1.);
    s[2].light.power = 1.2;
}

fn oil_slick(s: &mut Scene) {
    add(s, Stop, 154.).half = 25.;
    add(s, Polarizer, 24.).light.axis = 5.;
    wave(s, 28., 49., 1270., 1030.);
    wave(s, 286., -17., 730., 510.);
    add(s, Polarizer, 295.).light.axis = 88.;
    s[2].light.power = 4.5;
}

fn ember(s: &mut Scene) {
    add(s, Stop, 154.).half = 24.;
    s[1].focal = 70.35;
    gel(s, 42., [155, 197, 255], [228, 239, 255]);
    s[2].light.power = 1.25;
    let beam = add(s, Source, 218.);
    beam.pos.y = 60.;
    beam.angle = -26.;
    beam.half = 9.;
    beam.light.tint = [255, 45, 4];
    beam.light.power = 0.64;
    beam.group = 1;
    let frost = add(s, Diffuser, 242.);
    frost.pos.y = 48.3;
    frost.angle = -26.;
    frost.half = 11.;
    frost.diffuser_rays = 9;
    frost.diffuser_spread = 16.;
    frost.group = 1;
}

fn ghost(s: &mut Scene) {
    double_exposure(s, 3., [255, 123, 21]);
}

fn double_exposure(s: &mut Scene, shift: f64, tint: [u8; 3]) {
    s[0].light.tint = [35, 178, 255];
    add(s, Stop, 154.).half = 24.;
    add(s, Splitter, 237.).light.split = 0.4;
    projector(s, 237., 1., shift, 0.86);
    let filter = add(s, Filter, 237.);
    filter.angle = -90.;
    filter.pos.y = 166.;
    filter.light.tint = tint;
    s[2].light.power = 1.9;
}

fn venetian(s: &mut Scene) {
    weave(s, [255, 123, 21]);
}

fn weave(s: &mut Scene, tint: [u8; 3]) {
    double_exposure(s, 0., tint);
    // Keep the two complementary masks at equal distances from their sources.
    for second in [false, true] {
        let mask = add(s, SlitMask, if second { 237. } else { 20.3 });
        mask.half = 21.;
        mask.slit_count = 9;
        mask.slit_duty = 0.5;
        mask.slit_invert = second;
        if second {
            mask.pos.y = 216.7;
            mask.angle = -90.;
        }
    }
    s[2].light.power = 2.6;
}

fn night_bus(s: &mut Scene) {
    add(s, Stop, 156.).half = 25.;
    gel(s, 30., [255, 94, 221], [114, 191, 255]);
    let g = add(s, Grating, 230.);
    g.half = 8.;
    g.grating_lines = 230.;
    g.grating_orders = 2;
    let blur = add(s, Diffuser, 250.);
    blur.pos.y = 9.;
    blur.half = 5.;
    blur.diffuser_spread = 6.;
    s[2].light.power = 1.55;
}

fn blue_hour(s: &mut Scene) {
    s[0].emission = Emission::Collimated;
    s[1] = Part::new(Slide, 82.);
    s[1].half = 21.;
    s[1].negative = true;
    gel(s, 55., [13, 123, 255], [49, 222, 246]);
    add(s, Polarizer, 109.);
    wave(s, 183., 45., 500., 86.);
    add(s, Polarizer, 242.).light.axis = 17.;
    s[2].light.power = 2.9;
}

fn velvet(s: &mut Scene) {
    s[0].light.degree = 0.98;
    s[0].light.highlights = true;
    add(s, Stop, 154.).half = 25.;
    add(s, Rotator, 51.).light.axis = 14.;
    wave(s, 68., 54., 1035., 50.);
    add(s, Polarizer, 192.).light.axis = 78.;
    gel(s, 288., [142, 125, 255], [255, 195, 141]);
    s[2].light.power = 2.7;
}

fn halation(s: &mut Scene) {
    add(s, Stop, 155.).half = 26.;
    for side in [-1., 1.] {
        let warm = add(s, Filter, 158.);
        warm.half = 6.;
        warm.pos.y = side * 20.;
        warm.light.tint = [255, 47, 12];
        let frost = add(s, Diffuser, 163.);
        frost.half = 6.;
        frost.pos.y = side * 20.;
        frost.diffuser_spread = 3.;
        frost.diffuser_rays = 7;
    }
    s[2].light.power = 1.7;
}

fn relief(s: &mut Scene) {
    s[0].emission = Emission::Collimated;
    s[1] = Part::new(Slide, 72.);
    s[1].half = 21.;
    let neg = add(s, Slide, 150.);
    neg.half = 21.4;
    neg.pos.y = 0.38;
    neg.negative = true;
    gel(s, 200., [255, 94, 35], [240, 195, 90]);
    add(s, Polarizer, 205.);
    wave(s, 219., 45., 550., 150.);
    add(s, Polarizer, 250.).light.axis = 18.;
    s[2].light.power = 15.;
}

fn contact(s: &mut Scene) {
    // 3:1 reduction. The three sources are aimed at a common entrance pupil.
    s[1].pos.x = 244.;
    s[1].focal = 56.;
    s[2].pos.x = 244. + 224. / 3.;
    for (i, tint) in [[255, 102, 43], [195, 255, 189], [95, 155, 255]]
        .into_iter()
        .enumerate()
    {
        let mut src = s[0].clone();
        src.pos.y = (i as f64 - 1.) * 42.;
        src.light.tint = tint;
        if i == 0 {
            s[0] = src;
        } else {
            s.push(src);
        }
    }
    add(s, Stop, 240.).half = 23.;
    for y in [-7., 7.] {
        let bar = add(s, Blocker, 317.);
        bar.half = 1.;
        bar.pos.y = y;
    }
    s[2].light.power = 0.94;
}

fn mirror_well(s: &mut Scene) {
    add(s, Stop, 156.).half = 25.;
    for (x, angle) in [(213., 0.), (227., 4.)] {
        let glass = add(s, Splitter, x);
        glass.angle = angle;
        glass.light.split = 0.72;
    }
    gel(s, 280., [119, 213, 255], [214, 133, 255]);
    s[2].light.power = 10.;
}

fn relay(s: &mut Scene) {
    s[2].pos.x = 580.;
    add(s, Stop, 154.).half = 24.;
    add(s, Thin, 440.).focal = 70.;
    add(s, Stop, 435.).half = 27.;
}

fn polar_night(s: &mut Scene) {
    relay(s);
    add(s, Polarizer, 90.);
    wave(s, 292., 43., 1100., 320.);
    add(s, Polarizer, 336.).light.axis = 90.;
    let bars = add(s, SlitMask, 298.);
    bars.slit_count = 14;
    bars.half = 22.;
    bars.slit_duty = 0.8;
    gel(s, 570., [36, 100, 255], [104, 255, 196]);
    s[2].light.power = 7.;
}

fn transmission(s: &mut Scene) {
    weave(s, [98, 255, 217]);
    s[0].light.tint = [146, 70, 255];
    s[2].light.power = 3.2;
    rainbow(s, 0.32);
    for (y, tint) in [(-14., [255, 23, 91]), (16., [22, 255, 224])] {
        let line = add(s, Source, 260.);
        line.emission = Emission::SingleRay;
        line.pos.y = y;
        line.light.tint = tint;
        line.light.power = 0.12;
    }
    add(s, Polarizer, 41.);
    wave(s, 52., 54., 1240., 1060.);
    add(s, Polarizer, 66.).light.axis = 32.;
    let g = add(s, Grating, 270.);
    g.grating_lines = 185.;
    g.grating_orders = 1;
    g.half = 9.;
    gel(s, 290., [255, 122, 210], [255, 203, 156]);
}

fn matinee(s: &mut Scene) {
    relay(s);
    s[0].negative = true;
    s[0].light.power = 2.65;
    s[0].light.tint = [43, 122, 255];
    add(s, Splitter, 234.).light.split = 0.64;
    projector(s, 234., 1., 0., 0.97);
    let amber = add(s, Filter, 234.);
    amber.angle = -90.;
    amber.pos.y = 150.;
    amber.light.tint = [255, 170, 64];
    let gate = add(s, SlitMask, 299.);
    gate.slit_count = 1;
    gate.half = 21.;
    gate.slit_duty = 0.83;
    gel(s, 390., [240, 178, 160], [232, 212, 255]);
    for side in [-1., 1.] {
        let edge = add(s, Diffuser, 445.);
        edge.pos.y = side * 21.;
        edge.half = 6.;
        edge.diffuser_spread = 4.;
        let filter = add(s, Filter, 450.);
        filter.pos.y = side * 21.;
        filter.half = 6.;
        filter.light.tint = [255, 128, 35];
    }
    add(s, Polarizer, 53.);
    wave(s, 63., 47., 1250., 322.);
    add(s, Polarizer, 78.).light.axis = 28.;
    s[2].light.power = 2.55;
}
