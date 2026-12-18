//! Fourth-order Butterworth high and low branches have complementary
//! squared magnitudes. These two late fields are decorrelated, so it is
//! power that should sum to one through the crossover.
use super::PI;
use super::RATE;

#[derive(Clone, Copy)]
struct Section {
    damping: f32,
    a: f32,
    b: f32,
    c: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Split([Section; 2]);
impl Split {
    pub(super) fn new(frequency: f32) -> Self {
        let g = (PI * frequency / RATE).tan();
        Self([1., 3.].map(|n| {
            let damping = 2. * (n * PI / 8.).cos();
            let a = 1. / (1. + g * (g + damping));
            Section {
                damping,
                a,
                b: a * g,
                c: a * g * g,
            }
        }))
    }
}

#[derive(Clone, Copy, Default)]
struct State {
    band: f32,
    low: f32,
}
impl State {
    fn filter<const HIGH: bool>(&mut self, x: f32, s: Section) -> f32 {
        let delta = x - self.low;
        let b = self.band * s.a + delta * s.b;
        let l = self.low + self.band * s.b + delta * s.c;
        let quiet = |y: f32| if y.abs() < 1e-20 { 0. } else { y };
        self.band = quiet(2. * b - self.band);
        self.low = quiet(2. * l - self.low);
        if HIGH { x - s.damping * b - l } else { l }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Crossover {
    high: [State; 2],
    low: [State; 2],
}

impl Crossover {
    #[inline]
    pub(super) fn sample(&mut self, split: &Split, mut diffuse: f32, mut modes: f32) -> f32 {
        for (i, s) in split.0.iter().enumerate() {
            diffuse = self.high[i].filter::<true>(diffuse, *s);
            modes = self.low[i].filter::<false>(modes, *s);
        }
        diffuse + modes
    }
}

#[test]
fn uncorrelated_modal_and_diffuse_branches_preserve_power_through_the_split() {
    let split = Split::new(120.);
    for f in [30., 60., 90., 120., 150., 210., 360., 900.] {
        let (mut high, mut low) = (Crossover::default(), Crossover::default());
        let (mut a, mut b) = (0., 0.);
        for n in 0..24000 {
            let x = (2. * PI * f * n as f32 / RATE).sin();
            let u = high.sample(&split, x, 0.);
            let v = low.sample(&split, 0., x);
            if n >= 8000 {
                a += u * u;
                b += v * v;
            }
        }
        assert!(((a + b) / 8000. - 1.).abs() < 0.002, "{f} {a} {b}");
        if f == 120. {
            assert!((a - b).abs() < 10.);
        }
    }
}
