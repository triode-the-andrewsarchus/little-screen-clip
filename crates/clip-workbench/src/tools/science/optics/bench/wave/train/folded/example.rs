use super::*;

#[derive(Clone, Copy)]
pub(in super::super::super::super) enum Example {
    MachZehnder,
    Michelson,
    FabryPerot,
    Ring,
}

fn part(kind: Kind, x: f64, y: f64, angle: f64) -> Part {
    let mut p = Part::new(kind, x);
    p.pos.y = y;
    p.angle = angle;
    p.half = 8.;
    p
}

impl Example {
    pub fn install(self, p: &mut Project) {
        let mut source = part(Source, 0., 0., 0.);
        source.light.degree = 1.;
        source.half = 2.;
        let split = part(Splitter, 60., 0., 45.);
        let visits = match self {
            Self::FabryPerot => 12,
            Self::Ring => 8,
            _ => 0,
        };
        p.scene = match self {
            Self::FabryPerot => {
                // A pair of i√R reflections contributes π in addition to
                // the propagation phase. Start at a transmission peak.
                let mut front = part(Splitter, 35., 0., 0.);
                let mut back = part(Splitter, 90. + 0.25 * 550e-6, 0., 0.);
                for p in [&mut front, &mut back] {
                    p.light.split = 0.52;
                }
                vec![source, front, back, part(Plate, 125., 0., 0.)]
            }
            Self::Ring => {
                let mut coupler = split;
                coupler.light.split = 0.64;
                vec![
                    source,
                    coupler,
                    part(Flat, 60., -27.5, 45.),
                    part(Flat, 115., -27.5, -45.),
                    part(Flat, 115., 27.5, 45.),
                    part(Flat, 60., 27.5, -45.),
                    part(Probe, 87.5, -27.5, 0.),
                    part(Plate, 160., 0., 0.),
                ]
            }
            Self::MachZehnder => vec![
                source,
                split,
                part(Flat, 180., 0., 45.),
                part(Flat, 60., -120., 45.),
                part(Splitter, 180., -120., 45.),
                part(Plate, 240., -120., 0.),
                part(Probe, 180., -180., -90.),
            ],
            Self::Michelson => vec![
                source,
                split,
                part(Flat, 180., 0., 0.),
                part(Flat, 60., -120., -90.),
                part(Plate, 60., 60., 90.),
            ],
        };
        p.nm = 550.;
        p.rgb = false;
        p.imaging.active = false;
        let s = &mut p.wave;
        s.active = true;
        s.mode = Mode::Train;
        s.object_beam = false;
        s.input = Input::Chart;
        s.train = Setup {
            folded: Options {
                enabled: true,
                visits,
                ..Default::default()
            },
            use_polarization: true,
            station: 2,
            ..Default::default()
        };
        s.p_component = false;
        s.rgb = false;
        s.exposure = 0.;
        s.normalize = false;
        s.samples = 128;
        s.padding = 2;
        s.width_mm = 4.;
    }
}
