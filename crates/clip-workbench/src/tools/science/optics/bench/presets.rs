//! Starting layouts use ordinary editable components, including the color effects.
mod effects;
use super::{
    Emission,
    Kind::{self, *},
    Part,
    project::Project,
};

pub(super) const IMAGE_FX: usize = 6;
pub(super) const SPLIT_SPOT: (usize, usize) = (2, 18);

pub(super) const GROUPS: &[(&str, &[&str])] = &[
    (
        "Imaging",
        &[
            "Inverted at 2f",
            "Near focus",
            "Far focus",
            "Aperture study",
            "Half size",
            "Double size",
            "Upright relay",
            "Folded camera",
            "Dual exposure",
            "Light leak & laser",
        ],
    ),
    (
        "Glass & color",
        &[
            "Aged thoriated glass",
            "Crown lens",
            "Dense flint",
            "Fused silica",
            "Custom dispersion",
            "Warm filter",
            "Cool filter",
            "Red separation",
            "Cyan separation",
            "Tinted window",
            "Graduated ND & gel",
            "RGB LED vs prism",
            "Didymium metamerism",
        ],
    ),
    (
        "Polarization",
        &[
            "Parallel axes",
            "Crossed axes",
            "Malus at 45°",
            "Three polarizers",
            "Quarter-wave",
            "Half-wave",
            "Stress colors",
            "Gold & blue",
            "Rotating analyzer",
            "Circular source",
            "Depolarized light",
            "Brewster reflection",
            "Glare suppression",
            "Window reflections",
            "Rough metallic mirror",
            "Calcite walk-off",
            "Double image",
            "Photoelastic hole",
            "Polarization split focus",
            "Calcite prism",
            "Biaxial aragonite",
        ],
    ),
    (
        "Slides",
        &[
            "Positive transparency",
            "Negative transparency",
            "Stacked positives",
            "Positive × negative",
            "Projected negative",
        ],
    ),
    (
        "Ray paths",
        &[
            "Parallel focus",
            "Divergent fan",
            "Concave mirror",
            "Convex mirror",
            "Right-angle fold",
            "Prism spectrum",
            "Glass block",
            "50/50 splitter",
            "Full-power copy",
            "Polarizing split",
            "Dichroic split",
            "Two-mirror periscope",
            "Diffraction grating",
            "Beam blocker",
            "Custom arc lens",
            "Formula lens f(x)<y<g(x)",
            "Frosted diffuser",
            "Parabolic mirror",
            "Multi-slit gobo",
            "GRIN mirage & lens",
            "Stepped Fresnel lens",
            "Corner-cube retroreflector",
            "Porro TIR prism",
            "Axicon ring beam",
            "Beam waist probe",
            "White beam · high dispersion",
        ],
    ),
    (
        "Lens assemblies",
        &[
            "Plano-convex",
            "Meniscus",
            "Even asphere",
            "Vertical cylinder",
            "Cemented doublet",
            "Cemented triplet",
            "Anamorphic singlet",
        ],
    ),
    ("Image FX", &effects::NAMES),
];

pub(super) fn make(group: usize, i: usize) -> Project {
    let mut project = Project::default();
    let s = &mut project.scene;
    match group {
        0 => image(s, i),
        1 => glass(s, i),
        2 if (group, i) == SPLIT_SPOT => {
            project.imaging.active = true;
            project.imaging.frame.polarized = true;
            project.imaging.frame.pupil = 128;
            // Keep the full entrance disk illuminated from the corners so
            // the two spots are easy to compare across the picture.
            s[0].half_angle = 45.;
            s[0].light.degree = 1.;
            s[0].light.ellipticity = 45.;
            let mut plate = Part::new(Retarder, s[1].pos.x + 1.);
            plate.half = s[1].half * 1.02;
            plate.light.axis = 45.;
            plate.light.gradient = 1340.;
            s.push(plate);
        }
        2 if i == 17 => {
            polarization(s, 6);
            if let Some(plate) = s.iter_mut().find(|p| p.kind == Retarder) {
                plate.half = 22.;
                plate.light.axis = 30.;
                plate.light.stress = Some(Default::default());
            }
        }
        2 if i == 19 => {
            project.rgb = false;
            project.nm = 589.3;
            calcite_prism(s);
        }
        2 if i == 20 => {
            project.rgb = false;
            project.nm = 589.3;
            biaxial_aragonite(s);
        }
        2 if i >= 15 => {
            project.rgb = false;
            project.nm = 589.3;
            crystal(s, i == 16);
        }
        2 if i >= 11 => {
            project.rgb = false;
            project.count = if i == 14 { 16 } else { 3 };
            reflection(s, i, project.nm);
        }
        2 => polarization(s, i),
        3 => slides(s, i),
        4 => rays(s, i),
        IMAGE_FX => (effects::RECIPES[i].build)(s),
        _ => assembly(s, i),
    }
    project
}

pub(super) fn initial_selection(group: usize, index: usize, scene: &[Part]) -> usize {
    match group {
        IMAGE_FX => scene
            .iter()
            .rposition(|p| p.kind == effects::RECIPES[index].focus)
            .unwrap_or(1),
        2 if matches!(index, 17 | 18) => scene.iter().position(|p| p.kind == Retarder).unwrap_or(1),
        2 if index >= 15 => scene.iter().position(|p| p.crystal.is_some()).unwrap_or(1),
        2 => scene.len() - 1,
        1 if index >= 5 => 3,
        _ => 1,
    }
}

pub(super) fn description(group: usize, i: usize) -> &'static str {
    match (group, i) {
        (0, 0) => "1:1 real inverted image at two focal lengths",
        (0, 1) => "Closer image plane showing short focus defocus",
        (0, 2) => "Farther image plane past nominal conjugate",
        (0, 3) => "9 mm aperture stop limiting cone angle and brightness",
        (0, 4) => "Minified real image (0.5x magnification)",
        (0, 5) => "Magnified real image (2x magnification)",
        (0, 6) => "Two thin lenses forming an upright relay",
        (0, 7) => "90-degree flat mirror folding the camera axis",
        (0, 8) => "Two colored photo sources combined on a 50/50 splitter",
        (0, 9) => "Photo projection mixed with a colored lamp leak and narrow laser ray",
        (1, 0) => "Warm amber thoriated glass thick lens at best focus",
        (1, 1) => "N-BK7 crown glass thick lens with aperture stop",
        (1, 2) => "High-dispersion N-SF11 flint thick lens",
        (1, 3) => "Fused silica thick lens for low dispersion",
        (1, 4) => "Thick lens using user-editable custom Sellmeier index",
        (1, 5) => "Warm amber spectral absorption filter in beam",
        (1, 6) => "Cool blue absorption filter in beam",
        (1, 7) => "Pure red channel color-separation filter",
        (1, 8) => "Cyan filter passing green and blue bands",
        (1, 9) => "Tilted greenish glass window introducing lateral shift",
        (1, 10) => "Graduated warm-to-cool split gel filter with ND falloff",
        (1, 11) => "Visually-white 3-spike RGB LED splitting into 3 discrete beams through a prism",
        (1, 12) => "Daylight & RGB LED metamers diverging through multi-notch didymium glass",
        (2, 0) => "Two aligned linear polarizers at 0 deg",
        (2, 1) => "Orthogonal 0 deg / 90 deg crossed polarizers",
        (2, 2) => "Second polarizer at 45 deg following Malus's law",
        (2, 3) => "45 deg polarizer inserted between crossed pair",
        (2, 4) => "Quarter-wave retarder (137.5 nm) between polarizers",
        (2, 5) => "Half-wave retarder (275 nm) rotating polarization",
        (2, 6) => "Position-varying retarder showing photoelastic fringes",
        (2, 7) => "Partially polarized scene light with high-order retardance",
        (2, 8) => "Specular highlights analyzed through 45 deg polarizer",
        (2, 9) => "Elliptical 45 deg polarized light test",
        (2, 10) => "Depolarizer scrambling polarization before analyzer",
        (2, 11) => {
            "Click the first glass face at Brewster incidence and inspect the s-polarized reflection"
        }
        (2, 12) => "Rotate the analyzer in the reflected arm to admit or extinguish glare",
        (2, 13) => "Inspect the displaced partial returns from both sides of a window",
        (2, 14) => "Visible GGX facets scatter a polarized beam from an absorbing conductor",
        (2, 15) => {
            "Rotate the calcite optic axis and watch the extraordinary energy ray walk away from the straight wave normal"
        }
        (2, 16) => {
            "Two images from a calcite plate. Turn the analyzer to 0° or 90° to isolate each polarization"
        }
        (2, 17) => {
            "Stress concentration around a hole. Drag the plate preview to rotate the applied tension between crossed polarizers"
        }
        SPLIT_SPOT => {
            "Open the Jones pupil. A gradient retarder splits the focal spot. Rotate the analyzer to +45° or −45° to isolate each image."
        }
        (2, 19) => {
            "A 26° calcite prism splitting unpolarized light into orthogonally polarized ordinary and extraordinary refracted beams"
        }
        (2, 20) => {
            "A 3D-tilted biaxial aragonite slab (nₓ 1.530, nᵧ 1.681, n_z 1.686) showing double refraction and out-of-plane walk-off"
        }
        (3, 0) => "Collimated beam projecting a positive transparency slide",
        (3, 1) => "Collimated beam projecting an inverted negative slide",
        (3, 2) => "Two positive slides stacked along the optical axis",
        (3, 3) => "Positive slide followed by a negative slide",
        (3, 4) => "Negative-polarity photo source directly on the axis",
        (4, 0) => "Collimated parallel ray fan focused by a thin lens",
        (4, 1) => "Point source diverging into a negative thin lens",
        (4, 2) => "Collimated rays reflected by a concave spherical mirror",
        (4, 3) => "Collimated rays diverged by a convex spherical mirror",
        (4, 4) => "Flat mirror folding collimated rays cleanly",
        (4, 5) => "32 deg dispersive glass prism splitting wavelengths",
        (4, 6) => "Tilted thick glass slab displacing a parallel beam",
        (4, 7) => "50/50 non-polarizing beamsplitter dividing ray power",
        (4, 8) => "Full-power beam duplicator branching the optical path",
        (4, 9) => "Polarizing beamsplitter separating s and p components",
        (4, 10) => "Dichroic beamsplitter routing wavelengths by color",
        (4, 11) => "Two flat mirrors forming a vertical periscope",
        (4, 12) => "500 lines/mm diffraction grating splitting white light by order",
        (4, 13) => "Opaque physical blocker casting a crisp shadow in a parallel beam",
        (4, 14) => "Custom D-shaped glass built from a straight edge and circular arc",
        (4, 15) => "Freeform lens bounded by parabolic inequality curves f(x) < y < g(x)",
        (4, 16) => "Frosted glass screen scattering a narrow laser beam into a soft fan",
        (4, 17) => {
            "Parabolic mirror (k = -1) focusing wide collimated beams without spherical aberration"
        }
        (4, 18) => "5-slit gobo mask carving parallel light into striped beams",
        (4, 19) => "Gradient-index glass block curving rays continuously via Fermat's principle",
        (4, 20) => "8-zone stepped Fresnel lens focusing and dispersing collimated light",
        (4, 21) => "90-degree corner-cube retroreflector returning tilted rays antiparallel",
        (4, 22) => "Porro 90-degree roof prism reversing beams via dual total internal reflection",
        (4, 23) => {
            "Conical glass axicon bending upper and lower beams into a symmetric crossing zone"
        }
        (4, 24) => "Non-blocking beam probes measuring passing flux and beam waist through a focus",
        (4, 25) => {
            "White pencil through dense flint glass. Enable Glow for a continuous-looking spectrum."
        }
        (5, 0) => "Plano-convex singlet focused with front stop",
        (5, 1) => "Positive meniscus singlet with front stop",
        (5, 2) => "Parabolic asphere with 4th-order departure term",
        (5, 3) => "Cylindrical lens focusing in the vertical plane only",
        (5, 4) => "Cemented F2 / N-BK7 achromatic doublet",
        (5, 5) => "Cemented Cooke-style F2 triplet assembly",
        (5, 6) => "Biconic anamorphic lens with distinct vertical and horizontal power",
        (IMAGE_FX, i) => effects::RECIPES[i].description,
        _ => "",
    }
}

fn add(s: &mut Vec<Part>, kind: Kind, x: f64) -> &mut Part {
    let mut p = Part::new(kind, x);
    p.half = 45.;
    s.push(p);
    s.last_mut().unwrap()
}

fn image(s: &mut Vec<Part>, i: usize) {
    match i {
        1 => s[2].pos.x = 265.,
        2 => s[2].pos.x = 345.,
        3 => {
            s[2].pos.x = 270.;
            add(s, Stop, 158.).half = 9.;
            s[2].light.power = 3.;
        }
        4 => {
            s[1].pos.x = 230.;
            s[2].pos.x = 335.;
        }
        5 => {
            s[1].pos.x = 125.;
            s[2].pos.x = 335.;
            s[2].half = 42.;
        }
        6 => {
            s[2].pos.x = 580.;
            add(s, Thin, 440.).focal = 70.;
        }
        7 => {
            s[2].pos.x = 230.;
            s[2].pos.y = -70.;
            s[2].angle = -90.;
            add(s, Flat, 230.);
            add(s, Stop, 159.99).half = 29.;
        }
        8 => {
            s[0].light.tint = [255, 80, 30];
            add(s, Splitter, 220.).half = 52.;
            let mut second = s[0].clone();
            second.pos.x = 220.;
            second.pos.y = 200.;
            second.angle = -90.;
            second.light.tint = [30, 170, 255];
            s.push(second);
            let mut lens = s[1].clone();
            lens.pos.x = 220.;
            lens.pos.y = 60.;
            lens.angle = -90.;
            s.push(lens);
        }
        9 => {
            let mut lamp = Part::new(Source, 230.);
            lamp.emission = Emission::Point;
            lamp.pos.y = -48.;
            lamp.angle = 65.;
            lamp.half_angle = 40.;
            lamp.light.tint = [255, 130, 40];
            lamp.light.power = 0.6;
            s.push(lamp);

            let mut laser = Part::new(Source, 95.);
            laser.emission = Emission::SingleRay;
            laser.pos.y = -10.;
            laser.angle = -2.;
            laser.light.tint = [50, 220, 255];
            laser.light.power = 1.4;
            s.push(laser);
        }
        _ => {}
    }
}

fn glass(s: &mut Vec<Part>, i: usize) {
    match i {
        0..=4 => {
            let p = &mut s[1];
            p.kind = Thick;
            p.glass = [3, 0, 1, 2, 4][i];
            p.radius = 2. * 70. * (p.ior(546.1) - 1.);
            p.thick = 18.;
            if i == 0 {
                p.light.tint = [250, 199, 95];
            }
            add(s, Stop, 149.).half = 10.;
            s[2].light.power = 3.;
            focus_plate(s);
        }
        9 => {
            let window = add(s, Slab, 100.);
            window.light.tint = [145, 230, 188];
            window.angle = 20.;
        }
        10 => {
            let f = add(s, Filter, 180.);
            f.filter_grad = true;
            f.light.tint = [255, 165, 60];
            f.filter_density_a = 0.95;
            f.filter_tint_b = [70, 170, 255];
            f.filter_density_b = 0.25;
        }
        11 => {
            s.truncate(1);
            s[0].emission = Emission::Collimated;
            s[0].half = 12.;
            s[0].light.spectral = true;
            s[0].light.spd = super::spectrum::SpectralCurve::rgb_led();
            let prism = add(s, Prism, 160.);
            prism.apex = 32.;
            prism.glass = 1; // N-SF11 high dispersion
        }
        12 => {
            s[0].light.spectral = true;
            s[0].light.spd = super::spectrum::SpectralCurve::daylight_d65();
            let f = add(s, Filter, 190.);
            f.light.spectral = true;
            f.light.spd = super::spectrum::SpectralCurve::didymium();
            let mut led = Part::new(Source, 20.);
            led.emission = Emission::Collimated;
            led.half = 14.;
            led.pos.y = 40.;
            led.light.spectral = true;
            led.light.spd = super::spectrum::SpectralCurve::rgb_led();
            s.push(led);
        }
        _ => {
            add(s, Filter, 180.).light.tint =
                [[255, 175, 72], [95, 185, 255], [255, 0, 0], [0, 255, 255]][i - 5]
        }
    }
}

fn focus_plate(s: &mut [Part]) {
    let center = |t| super::trace(&s[..2], s[0].launch(t), 546.1);
    if let (Some(a), Some(b)) = (center(-0.01), center(0.01))
        && let Some((focus, false)) = super::crossing(a, b)
    {
        s[2].pos = focus;
    }
}
fn assembly(s: &mut Vec<Part>, i: usize) {
    use super::lens::{Face, Form, Prescription};
    let p = &mut s[1];
    p.kind = Thick;
    p.group = 1;
    p.half = 14.;
    p.thick = 13.;
    let mut lens = Prescription::from_part(p);
    let radii = match i {
        0 => [36., 0., 0., 0.],
        1 => [25., 72., 0., 0.],
        2 => [70., -70., 0., 0.],
        3 => [72., -72., 0., 0.],
        4 => [38., -27., -137., 0.],
        5 => [54., -55., 55., -54.],
        _ => [68., -68., 0., 0.],
    };
    lens.faces = radii.map(Face::spherical);
    if i == 2 {
        lens.faces[0].conic = -1.;
        lens.faces[1].departure[0] = -10.;
    } else if i == 3 {
        lens.form = Form::VerticalPower;
    } else if i == 6 {
        lens.form = Form::Anamorphic;
        lens.faces[0].radius_x = 136.;
        lens.faces[1].radius_x = -136.;
    } else if i >= 4 {
        lens.layers = i - 2;
        lens.joins = if i == 4 { [0.66, 0.8] } else { [0.35, 0.65] };
        lens.glass[0] = super::catalog::find_by_name("F2").unwrap();
    }
    p.lens = Some(lens);
    let stop = add(s, Stop, 152.);
    stop.group = 1;
    stop.half = 10.;
    s[2].light.power = 3.;
    focus_plate(s);
}
fn crystal(s: &mut Vec<Part>, photo: bool) {
    s[0].limits.threshold = 1e-7;
    if photo {
        // Move the image plane by the paraxial focus shift of the ordinary branch.
        s[2].pos.x += 32. * (1. - 1. / 1.6583);
        s[1].half = 8.;
        s[0].light.power = 4.;
        add(s, Polarizer, 270.).light.axis = 45.;
    } else {
        s.truncate(1);
        s[0].emission = Emission::SingleRay;
        s[0].light.power = 1.;
        add(s, Plate, 160.);
    }
    let p = add(s, Slab, if photo { 220. } else { 90. });
    p.crystal = Some(Default::default());
    p.thick = if photo { 32. } else { 48. };
}

fn calcite_prism(s: &mut Vec<Part>) {
    s.truncate(1);
    s[0].limits.threshold = 1e-7;
    s[0].emission = Emission::SingleRay;
    s[0].light.power = 1.;
    let p = add(s, Prism, 90.);
    p.apex = 26.;
    p.crystal = Some(super::crystal::Plate {
        material: clip_optics::crystal::Material::Calcite,
        axis_deg: 90.,
        ..Default::default()
    });
    add(s, Plate, 210.);
}

fn biaxial_aragonite(s: &mut Vec<Part>) {
    s.truncate(1);
    s[0].limits.threshold = 1e-7;
    s[0].emission = Emission::SingleRay;
    s[0].light.power = 1.;
    let p = add(s, Slab, 90.);
    p.thick = 48.;
    p.crystal = Some(super::crystal::Plate {
        material: clip_optics::crystal::Material::Aragonite,
        axis_deg: 42.,
        tilt_deg: 15.,
        roll_deg: 65.,
    });
    add(s, Plate, 160.);
}

fn reflection(s: &mut Vec<Part>, i: usize, nm: f64) {
    s.truncate(1);
    let src = &mut s[0];
    src.emission = if i == 14 {
        Emission::Collimated
    } else {
        Emission::SingleRay
    };
    src.limits.threshold = 1e-8;
    src.light.power = 1.;
    let pane = add(s, if i == 14 { Flat } else { Slab }, 130.);
    pane.angle = if i >= 13 {
        45.
    } else {
        pane.ior(nm).atan().to_degrees()
    };
    pane.thick = if i == 13 { 24. } else { 8. };
    if i == 14 {
        pane.finish.metal = true;
        pane.finish.roughness = 0.12;
    }
    let normal = pane.axis();
    let direction = super::V::x() - 2. * normal.x * normal;
    let start = pane.pos
        - super::V::x()
            * if i == 14 {
                0.
            } else {
                pane.thick * 0.5 / normal.x
            };
    let mut along = |kind, distance| {
        let component = add(s, kind, 0.);
        component.pos = start + direction * distance;
        component.angle = direction.y.atan2(direction.x).to_degrees();
        if kind == Polarizer {
            component.light.axis = 90.;
        }
    };
    if i == 12 {
        along(Polarizer, 58.);
    }
    along(Plate, 115.);
}

fn polarization(s: &mut Vec<Part>, i: usize) {
    add(s, Stop, 159.99).half = 29.;
    s[2].light.power = 2.;
    match i {
        7..=9 => {
            s[0].light.degree = 0.94;
            s[0].light.highlights = i == 8;
            s[0].light.gradient = if i == 9 { 0. } else { 70. };
            if i == 9 {
                s[0].light.ellipticity = 45.;
            }
        }
        _ => {
            add(s, Polarizer, if i == 6 { 23. } else { 115. });
        }
    }
    match i {
        3 => {
            add(s, Polarizer, 140.).light.axis = 45.;
            s[2].light.power = 4.;
        }
        4..=7 | 9 => {
            let wave = add(s, Retarder, 140.);
            wave.light.delay = match i {
                5 => 275.,
                6 => 1100.,
                7 => 1190.,
                _ => 137.5,
            };
            if i == 6 {
                wave.light.gradient = 1600.;
                wave.pos.x = 27.;
            }
        }
        10 => {
            add(s, Depolarizer, 140.);
        }
        _ => {}
    }
    add(s, Polarizer, 195.).light.axis = match i {
        0 | 7 | 9 => 0.,
        2 | 8 => 45.,
        _ => 90.,
    };
}

fn slides(s: &mut Vec<Part>, i: usize) {
    if i == 4 {
        s[0].negative = true;
        return;
    }
    s[0].emission = Emission::Collimated;
    s[1] = Part::new(Slide, 110.);
    s[1].half = 21.;
    s[1].negative = i == 1;
    if i >= 2 {
        let mut second = s[1].clone();
        second.pos.x = 210.;
        second.negative = i == 3;
        s.push(second);
    }
}
fn rays(s: &mut Vec<Part>, i: usize) {
    s.truncate(1);
    s[0].emission = if i == 1 {
        Emission::Point
    } else {
        Emission::Collimated
    };
    let kind = [
        Thin,
        Thin,
        Mirror,
        Mirror,
        Flat,
        Prism,
        Slab,
        Splitter,
        CopyBeam,
        PolarSplit,
        Dichroic,
        Flat,
        Grating,
        Blocker,
        GlassShape,
        GlassShape,
        Diffuser,
        Mirror,
        SlitMask,
        Grin,
        Fresnel,
        Retroreflector,
        GlassShape,
        GlassShape,
        Thin,
        Prism,
    ][i];
    let p = add(s, kind, 160.);
    p.negative = matches!(i, 1 | 3);
    match i {
        5 => {
            p.apex = 32.;
            s[0].half = 12.;
        }
        6 => {
            p.angle = 32.;
            p.thick = 35.;
        }
        11 => {
            let second = add(s, Flat, 160.);
            second.pos.y = -110.;
        }
        12 => {
            p.grating_lines = 500.;
            p.grating_orders = 2;
            s[0].half = 10.;
        }
        13 => {
            p.half = 9.;
            s[0].half = 26.;
        }
        14 => {
            p.custom_glass = Some(super::custom_glass::CustomGlass::d_lens());
        }
        15 => {
            p.custom_glass = Some(super::custom_glass::CustomGlass::parabolic_lens());
            s[0].half = 18.;
        }
        16 => {
            p.diffuser_spread = 28.;
            p.diffuser_rays = 7;
            s[0].emission = Emission::SingleRay;
        }
        17 => {
            p.radius = 90.;
            p.mirror_conic = -1.0;
            s[0].half = 36.;
        }
        18 => {
            p.slit_count = 5;
            p.slit_duty = 0.45;
            s[0].half = 30.;
        }
        19 => {
            p.thick = 55.;
            p.grin_delta = 0.22;
            s[0].half = 24.;
        }
        20 => {
            p.focal = 90.;
            p.fresnel_zones = 8;
            s[0].half = 32.;
        }
        21 => {
            p.angle = 15.;
            p.half = 34.;
            s[0].emission = Emission::SingleRay;
            s[0].pos.y = -12.;
        }
        22 => {
            p.custom_glass = Some(super::custom_glass::CustomGlass::porro_prism());
            s[0].emission = Emission::SingleRay;
            s[0].pos.y = 8.;
        }
        23 => {
            p.custom_glass = Some(super::custom_glass::CustomGlass::axicon());
            s[0].half = 22.;
        }
        25 => {
            p.apex = 48.;
            p.angle = 22.;
            p.glass = 1;
            p.half = 61.;
            s[0].emission = Emission::SingleRay;
            let stop = add(s, Blocker, 340.);
            stop.pos.y = 165.;
            stop.angle = 45.;
            stop.half = 30.;
        }
        24 => {
            p.focal = 90.;
            s[0].half = 24.;
            add(s, Probe, 110.);
            add(s, Probe, 250.);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn image_effects_form_distinct_exposures() {
        use super::super::plate::{Quality, expose};
        let photo = image::RgbaImage::from_fn(12, 64, |x, y| {
            image::Rgba([
                (x * 21) as u8,
                (y * 4) as u8,
                if y % 13 < 5 { 208 } else { 56 },
                255,
            ])
        });
        let mut images = std::collections::HashSet::new();
        for (i, name) in GROUPS[IMAGE_FX].1.iter().enumerate() {
            let p = make(IMAGE_FX, i);
            assert!(p.photo() && p.scene.len() >= 5, "{name}");
            let selected = initial_selection(IMAGE_FX, i, &p.scene);
            assert_eq!(p.scene[selected].kind, effects::RECIPES[i].focus, "{name}");
            let frame = expose(
                &p.scene,
                None,
                (&photo).into(),
                Quality::Live,
                &false.into(),
                &Default::default(),
            )
            .unwrap();
            let detailed_rows = frame
                .pixels
                .rows()
                .filter(|row| {
                    let mut values = row.clone().map(|p| p[0]);
                    let first = values.next().unwrap();
                    values.any(|r| r.abs_diff(first) > 8)
                })
                .count();
            assert!(detailed_rows > 12, "{name} lost the source image");
            assert!(
                images.insert(frame.pixels.into_raw()),
                "{name} duplicates another effect"
            );
        }
    }

    #[test]
    fn every_preset_round_trips_and_projects() {
        use super::super::plate::{Quality, expose};
        let photo = image::RgbaImage::from_pixel(3, 32, image::Rgba([180; 4]));
        for (group, (_, items)) in GROUPS.iter().enumerate() {
            for (i, label) in items.iter().enumerate() {
                let p = make(group, i);
                for part in &p.scene {
                    if let Some(lens) = &part.lens {
                        lens.check(part).unwrap();
                    }
                }
                let bytes = serde_json::to_vec(&p).unwrap();
                let restored = Project::decode(&bytes).unwrap();
                assert_eq!(restored.scene.len(), p.scene.len());
                if p.photo() {
                    let frame = expose(
                        &p.scene,
                        None,
                        (&photo).into(),
                        Quality::Live,
                        &false.into(),
                        &Default::default(),
                    )
                    .unwrap();
                    let max = frame
                        .pixels
                        .pixels()
                        .map(|p| p[0].max(p[1]).max(p[2]))
                        .max()
                        .unwrap();
                    assert_eq!(max > 0, *label != "Crossed axes", "{label}");
                }
            }
        }
    }
}
