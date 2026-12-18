use super::*;

#[derive(Clone, Copy)]
pub(in super::super::super::super) enum Example {
    MachZehnder,
    Michelson,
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
        p.scene = match self {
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
