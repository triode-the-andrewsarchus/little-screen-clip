//! Small, complete 4f setups. All values remain ordinary editable project
//! settings. No lesson code is involved in evaluating a field or a mask.
use super::*;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub(in super::super) enum Guide {
    Iris,
    Crossed,
    Phase,
    Draw,
    Knife,
    Color,
    Transfer,
    Matched,
    Polarization,
    Vortex,
    SortSpin,
    TwoAngles,
    DrawAxes,
    Focus,
    Grain,
}

const EXAMPLES: [(Guide, &str); 15] = [
    (Guide::Iris, "Open the iris"),
    (Guide::Crossed, "Separate two textures"),
    (Guide::Phase, "Reveal transparent cells"),
    (Guide::Draw, "Write in phase"),
    (Guide::Knife, "See a phase gradient"),
    (Guide::Color, "Split detail by color"),
    (Guide::Transfer, "Change the coherence"),
    (Guide::Matched, "Find a repeated motif"),
    (Guide::Polarization, "Cancel the background"),
    (Guide::Vortex, "Turn spin into a vortex"),
    (Guide::SortSpin, "Separate circular states"),
    (Guide::TwoAngles, "Switch patterns with polarization"),
    (Guide::DrawAxes, "Paint a wave plate"),
    (Guide::Focus, "Defocus a real aperture"),
    (Guide::Grain, "Separate grain from detail"),
];

// A large lobe and a smaller satellite give the reference spot a direction.
fn motifs() -> String {
    let pair = |x: f64, y: f64| {
        format!(
            "exp(-1100*((x-({x}))^2+(y-({y}))^2))+0.75*exp(-1800*((x-({}))^2+(y-({}))^2))",
            x + 0.066,
            y + 0.041
        )
    };
    [(-0.5, 0.), (0., 0.), (0.5, 0.25)]
        .map(|(x, y)| pair(x, y))
        .join("+")
}

/// Left opening passes the horizontal diffraction orders of one
/// copy. The vertical opening passes the other copy and swaps S and P.
fn two_angles(s: &mut Settings, scale: f64, nm: f64) {
    use clip_optics::{
        illumination::Profile,
        mask::paint::{Ink, Shape},
        relay::polarized::Orientation,
    };
    s.amplitude = "0.5+0.24*cos(tau*4*x)+0.24*cos(tau*4*y)".into();
    s.illumination.profile = Profile::Pair;
    s.illumination.radius = 9. * nm * 1e-3;
    s.polarized.jones = true;
    s.polarized.analyze = true;
    s.polarized.pupil.pattern.orientation = Orientation::Drawing;
    s.polarized.pupil.delay_nm = nm * 0.5;
    s.mask.preset = Preset::Formula;
    s.mask.amplitude_expr = "0".into();
    s.mask.phase_expr = "0".into();
    let rectangle = |x: f64, dx: f64, dy: f64, ink| Stroke {
        points: vec![
            [(x - dx) * scale, -dy * scale],
            [(x + dx) * scale, dy * scale],
        ],
        shape: Shape::Rectangle,
        ink,
        amplitude: 1.,
        phase_deg: 90.,
        conjugate: false,
        ..Default::default()
    };
    s.mask.strokes = vec![
        rectangle(-9., 5., 1.5, Ink::Amplitude),
        rectangle(9., 1.5, 5., Ink::Amplitude),
        rectangle(9., 1.5, 5., Ink::Phase),
    ];
}

impl Guide {
    fn plate(self, s: &mut Settings, nm: f64, scale: f64) {
        use clip_optics::{
            mask::paint::{Ink, Shape},
            relay::polarized::Orientation,
        };
        s.polarized.jones = true;
        let p = &mut s.polarized.pupil;
        p.delay_nm = 0.5 * nm;
        s.amplitude = "exp(-48*r^2)".into();
        p.pattern.orientation = match self {
            Self::Vortex => {
                s.polarized.launch.ellipticity_deg = 45.;
                Orientation::Azimuth
            }
            Self::SortSpin => {
                p.pattern.period_mm = scale / 0.375;
                Orientation::Grating
            }
            Self::DrawAxes => {
                s.polarized.analyze = true;
                s.polarized.detector.angle_deg = 90.;
                s.mask.strokes.push(Stroke {
                    points: vec![[0., 0.], [scale * 1.4, 0.]],
                    ink: Ink::Phase,
                    phase_deg: 90.,
                    shape: Shape::Disk,
                    conjugate: false,
                    ..Default::default()
                });
                Orientation::Drawing
            }
            _ => unreachable!(),
        };
    }

    fn setup(self, nm: f64) -> Settings {
        let mut s = Settings {
            active: true,
            guide: Some(self),
            input: Input::Formula,
            width_mm: 2.,
            padding: 1,
            phase: "0".into(),
            ..Default::default()
        };
        let scale = nm * 1e-6 * s.relay.lenses[0].focal(nm);
        let mask = &mut s.mask;
        mask.feather_mm = 0.;
        match self {
            Self::Iris => {
                s.input = Input::Chart;
                s.padding = 2;
                mask.preset = Preset::LowPass;
                mask.radius_mm = scale * 8.;
            }
            Self::Crossed => {
                s.amplitude = "0.5 + 0.25*cos(tau*(10*x+3*y)) + 0.18*cos(tau*(18*y-2*x))".into();
                s.patch = Some(Region {
                    center_mm: [0.; 2],
                    size_mm: [1.5; 2],
                });
                mask.select_peak([10. * scale, 3. * scale], scale, true);
            }
            Self::Phase | Self::Draw => {
                s.amplitude = "1".into();
                if self == Self::Draw {
                    s.object_mask.strokes.push(Stroke {
                        points: vec![[-0.58, -0.46], [-0.41, -0.19], [-0.56, 0.12]],
                        ink: clip_optics::mask::paint::Ink::Phase,
                        phase_deg: 25.,
                        conjugate: false,
                        ..Default::default()
                    });
                } else {
                    s.phase = "0.42*exp(-185*(sqrt((x+0.32)^2+(y+0.23)^2)-0.21)^2) + 0.34*exp(-162*(sqrt((x-0.29)^2+(y-0.28)^2)-0.27)^2) - 0.29*exp(-36*((x-0.29)^2+(y+0.39)^2))".into();
                }
                mask.preset = Preset::PhaseContrast;
                mask.radius_mm = 0.5 * scale / s.width_mm;
                mask.feather_mm = 2. * mask.radius_mm;
                mask.phase_deg = 90.;
            }
            Self::Knife => {
                s.amplitude = "exp(-5*r^4)".into();
                s.phase = "3*exp(-11*r^2)".into();
                mask.preset = Preset::Knife;
            }
            Self::Color => {
                s.rgb = true;
                s.amplitude = "0.6 + 0.32*cos(tau*9*x)".into();
                mask.preset = Preset::LowPass;
                mask.radius_mm = 0.45;
            }
            Self::Transfer => {
                s.amplitude = "0.6 + 0.35*cos(tau*10*x)".into();
                mask.preset = Preset::LowPass;
                mask.radius_mm = scale * 7.5;
                s.coherent = 0.;
            }
            Self::Matched => {
                s.amplitude = motifs();
                s.patch = Some(Region {
                    center_mm: [0.03125, 0.015625],
                    size_mm: [0.42; 2],
                });
                mask.preset = Preset::Matched;
            }
            Self::Polarization => {
                s.amplitude = "0.55 + 0.22*cos(tau*(2*x-y)) + 0.21*cos(tau*(12*x+7*y))".into();
                mask.preset = Preset::LowPass;
                mask.radius_mm = scale * 6.;
                s.polarized.jones = true;
                s.polarized.launch.angle_deg = 45.;
                s.polarized.pupil.action = clip_optics::relay::polarized::Action::Reference;
                s.polarized.analyze = true;
                s.polarized.detector.angle_deg = -45.;
            }
            Self::TwoAngles => two_angles(&mut s, scale, nm),
            Self::Vortex | Self::SortSpin | Self::DrawAxes => self.plate(&mut s, nm, scale),
            Self::Grain => {
                s.coherent = 0.;
                s.samples = 64;
                s.padding = 4;
                s.width_mm = (scale * 32.).sqrt();
                s.amplitude = "(0.65+0.3*cos(tau*(6*x+2*y)))*exp(-14*r^4)".into();
                s.relay.model = Model::Fresnel;
                for lens in &mut s.relay.lenses {
                    lens.radius_mm = 0.42 * s.width_mm;
                }
            }
            Self::Focus => {
                s.input = Input::Chart;
                s.padding = 2;
                s.width_mm = (scale * 128.).sqrt();
                s.relay.model = Model::Fresnel;
                for lens in &mut s.relay.lenses {
                    lens.radius_mm = 0.60 * s.width_mm;
                }
                s.relay.lenses[1].offsets_mm[1] = -12.;
            }
        }
        s
    }

    pub(super) fn hint(self) -> &'static str {
        match self {
            Self::Iris => {
                "Drag a gold tip at the mask. The coarse vertical bars get through first. Keep opening until the horizontal stripes resolve."
            }
            Self::Crossed => {
                "Gold rings mark the selection. Choose pair 2 and Isolate to see its contribution alone, or Suppress to swap the stripes."
            }
            Self::Phase => {
                "These cells transmit equal power. Change the central phase from +90° through zero to −90° and watch the contrast reverse."
            }
            Self::Draw => {
                "Paint on the white Input. Your marks change phase while the light stays equally bright. The central Fourier phase disk reveals them upside down."
            }
            Self::Knife => {
                "A smooth phase bump bends light to opposite sides. Rotate Angle through 180° to reverse the bright and dark sides."
            }
            Self::Color => {
                "Only blue resolves the bars at 0.45 mm. Open the mask past 0.51 mm for green and 0.61 mm for red."
            }
            Self::Transfer => {
                "The texture is above the coherent cutoff but inside the incoherent passband. In Input, raise Source share to 1 and watch the stripes disappear."
            }
            Self::Matched => {
                "The middle spot pair supplies the reference. The three bright peaks mark matches at inverted relative offsets. Drag a new box in Input."
            }
            Self::Polarization => {
                "One polarization passes a low-pass filter. The other sees a clear plane. Cross the analyzer to subtract the two fields and leave fine detail. Compare with Parallel."
            }
            Self::Vortex => {
                "A half-wave q-plate flips circular polarization and winds phase around a dark core. Move the center in Pupil axes or try order 2."
            }
            Self::SortSpin => {
                "Each circular component goes its own way. Drag a shorter line on Pupil axes to push the spots apart. In Input, launch +V to leave one spot."
            }
            Self::TwoAngles => {
                "Choose Crossed to swap vertical for horizontal stripes. Two source angles light the same grid. The right opening rotates one pattern by 90°. Lower Degree under Input and watch the other pattern leak through."
            }
            Self::DrawAxes => {
                "A crossed analyzer reveals the frequencies that you turn by 90°. Paint near the center of Pupil axes or compare with Parallel."
            }
            Self::Grain => {
                "Independent pixels illuminate two finite lenses. Compare Output with Sampling error · I. Under Optics, try Balanced and then change the seed in Phase sampling. The stripes persist as the grain moves."
            }
            Self::Focus => {
                "The detector is 12 mm too close. In Optics, set Lens 2 → After · Δz to zero and compare. Shrink the clear radius to try a smaller lens."
            }
        }
    }
}

impl Lab {
    pub(super) fn tutorial(&mut self, ui: &mut Ui, s: &mut Settings, nm: f64) {
        ui.horizontal_wrapped(|ui| {
            ui.menu_button("Try a 4f experiment", |ui| {
                ui.weak("Replace the 4f setup. Undo restores it.");
                for (guide, name) in EXAMPLES {
                    if ui.button(name).on_hover_text(guide.hint()).clicked() {
                        let next = guide.setup(nm);
                        *s = Settings {
                            train: std::mem::take(&mut s.train),
                            experiment: s.experiment.clone(),
                            ..next
                        };
                        self.link = None;
                        self.link_error = None;
                        self.display = Default::default();
                        self.display.compare_error = guide == Guide::Grain;
                        if s.polarized.pupil.pattern.varies() {
                            self.display.frequency.zoom =
                                if guide == Guide::TwoAngles { 4. } else { 8. };
                        }
                        self.editor = Default::default();
                        self.object = Default::default();
                        if guide == Guide::Draw {
                            self.panel = Pane::Object;
                            self.display.focus = View::Input;
                            self.object.editor.pen.ink = clip_optics::mask::paint::Ink::Phase;
                        }
                        if guide == Guide::DrawAxes {
                            self.paint_axes();
                        }
                        self.peak = 0;
                        self.spatial = false;
                        self.job.paused = false;
                        ui.close();
                    }
                }
            });
            if s.guide.is_some() && ui.small_button("Hide tip").clicked() {
                s.guide = None;
            }
        });
        if let Some(guide) = s.guide {
            ui.label(guide.hint());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &Settings) -> ResultSet {
        process::render(
            &egui::Context::default(),
            s,
            &Assets::default(),
            550.,
            Default::default(),
            &false.into(),
        )
        .unwrap()
    }

    #[test]
    fn orthogonal_orders_switch_patterns_and_unpolarized_light_erases_separation() {
        let mut s = Guide::TwoAngles.setup(550.);
        s.samples = 64;
        for (degree, analyzer) in [(1., 0.), (1., 90.), (0.25, 0.), (0., 90.)] {
            s.polarized.degree = degree;
            s.polarized.detector.angle_deg = analyzer;
            let r = run(&s);
            let sign = if analyzer == 0. { 1. } else { -1. };
            let g = s.grid(550.).unwrap();
            for (i, &actual) in r.detected.iter().enumerate() {
                let [x, y] = g.xy(i);
                let pattern =
                    |x: f64| (0.5 + 0.24 * (std::f64::consts::TAU * 4. * x).cos()).powi(2);
                let expected =
                    0.25 * ((1. + sign * degree) * pattern(x) + (1. - sign * degree) * pattern(y));
                assert!((actual - expected).abs() < 1e-10, "{actual} vs {expected}");
            }
        }
    }

    #[test]
    fn complete_examples_survive_project_round_trips_and_use_real_outputs() {
        for (guide, name) in EXAMPLES {
            let mut p = Project::default();
            p.wave = guide.setup(550.);
            let restored = Project::decode(&serde_json::to_vec(&p).unwrap()).unwrap();
            assert_eq!(restored.wave, p.wave);
            let frame = run(&p.wave);
            let max = frame.detected.iter().copied().fold(0., f64::max);
            assert!(
                max > 0. && frame.detected.iter().all(|i| i.is_finite() && *i >= 0.),
                "{name}"
            );
            if guide == Guide::Vortex {
                assert_eq!(frame.warnings.len(), 1);
                assert!(frame.warnings[0].contains("Vortex core"));
            } else {
                assert!(frame.warnings.is_empty(), "{name}: {:?}", frame.warnings);
            }
            if guide == Guide::Crossed {
                assert_eq!(frame.cache.texture.unwrap().peaks.len(), 2);
            }
        }
    }

    #[test]
    fn phase_plate_reverses_contrast_and_coherence_removes_the_intensity_band() {
        let mut phase = Guide::Phase.setup(550.);
        let a = run(&phase);
        phase.mask.phase_deg = -90.;
        let b = run(&phase);
        let p = display::nearest(phase.grid(550.).unwrap(), [0.32, 0.44]);
        assert!(a.detected[p] > 1.5 && b.detected[p] < 0.5);
        phase.mask.phase_deg = 0.;
        assert!(run(&phase).detected.iter().all(|v| (v - 1.).abs() < 1e-11));
        let mut bars = Guide::Transfer.setup(550.);
        let contrast = |s: &Settings| {
            let frame = run(s);
            let values = &frame.detected;
            let max = values.iter().copied().fold(0., f64::max);
            let min = values.iter().copied().fold(f64::INFINITY, f64::min);
            (max - min) / (max + min)
        };
        assert!(contrast(&bars) > 0.1);
        bars.coherent = 1.;
        assert!(contrast(&bars) < 1e-10);
    }

    #[test]
    fn crossed_reference_cancels_the_coarse_pattern_only_after_projection() {
        let mut s = Guide::Polarization.setup(550.);
        let crossed = run(&s);
        s.polarized.detector.angle_deg = 45.;
        let parallel = run(&s);
        let g = s.grid(550.).unwrap();
        for i in (0..g.size()).step_by(71) {
            let [x, y] = g.xy(i);
            let detail = 0.105 * (std::f64::consts::TAU * (12. * x + 7. * y)).cos();
            let coarse = 0.55 + 0.22 * (std::f64::consts::TAU * (2. * x - y)).cos();
            assert!((crossed.detected[i] - detail * detail).abs() < 1e-11);
            assert!((parallel.detected[i] - (coarse + detail).powi(2)).abs() < 1e-11);
            let total = crossed.observed(process::Plane::Output, i)[0];
            assert!((total - crossed.detected[i] - parallel.detected[i]).abs() < 1e-11);
        }
    }

    #[test]
    fn patterned_pupils_show_the_actual_state_after_the_second_lens() {
        let s = Guide::Vortex.setup(550.);
        let g = s.grid(550.).unwrap();
        let center = display::nearest(g, [0.; 2]);
        let vortex = run(&s);
        assert!(vortex.tile(View::PupilAxes).is_some());
        assert!(vortex.detected[center] < 1e-15);
        let [i, _, _, v] = vortex.observed(Plane::Output, center + 24);
        assert!(i > 0.02 && (i + v).abs() < 1e-11);
        let spots = run(&Guide::SortSpin.setup(550.));
        for position in [center - 48, center + 48] {
            let [i, _, _, v] = spots.observed(Plane::Output, position);
            assert!((i - 0.5).abs() < 1e-10);
            assert!((i - v.abs()).abs() < 1e-10);
        }
        assert!(
            spots.observed(Plane::Output, center - 48)[3]
                * spots.observed(Plane::Output, center + 48)[3]
                < 0.
        );
        let mut s = Guide::DrawAxes.setup(550.);
        let painted = run(&s);
        assert!(painted.detected[center] > 0.01);
        assert!(!painted.exportable_plane(View::MaskPhase));
        s.mask.strokes.clear();
        assert!(run(&s).detected.iter().all(|&i| i < 1e-20));
    }

    #[test]
    fn color_cutoff_and_reference_positions_appear_in_actual_tiles() {
        let mut color = Guide::Color.setup(550.);
        for (radius, resolved) in [
            (0.45, [false, false, true]),
            (0.515, [false, true, true]),
            (0.62, [true; 3]),
        ] {
            color.mask.radius_mm = radius;
            let frame = run(&color);
            let image = &frame.tile(View::Output).unwrap().pixels;
            let contrast = |k: usize| image[(128, 128)][k].abs_diff(image[(135, 128)][k]) > 45;
            assert_eq!(std::array::from_fn(contrast), resolved, "at {radius}");
        }
        let s = Guide::Matched.setup(550.);
        let frame = run(&s);
        let max = frame.detected.iter().copied().fold(0., f64::max);
        for at in [[0., 0.], [0.5, 0.], [-0.5, -0.25]] {
            let i = display::nearest(s.grid(550.).unwrap(), at);
            assert!(frame.detected[i] > 0.999 * max);
        }
    }
}
