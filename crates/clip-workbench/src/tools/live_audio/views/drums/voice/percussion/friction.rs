//! Velocity-weakening friction at a moving rubber-ball contact. The same
//! spatial projection measures plate speed and applies the reaction impulse.
use super::*;

#[derive(Clone, Default)]
pub(in super::super) struct Rub {
    tip: Axes<PARTS>,
    target: Axes<PARTS>,
    point: Pair,
    remaining: u32,
    load: f32,
    pressure: f32,
    speed: f32,
    drive: f32,
}

impl Rub {
    pub(in super::super) fn lift(&mut self) {
        self.remaining = 0;
        self.load = 0.;
        self.speed = 0.;
    }

    fn move_to(&mut self, b: Build, modes: &[Mode], r: f32, angle: f32, pressure: f32, speed: f32) {
        // A large, compliant head averages out shorter wavelengths.
        // Use the flexural relation k² proportional to frequency. This
        // footprint includes the compliance of the ball and handle.
        let rolloff = 580. * (45. / b.flumi_mm).powi(2) / (0.6 + pressure);
        // The bent stem rocks the patch about the direction of travel.
        // Estimate the slope between opposite sides of that footprint.
        let here = [r * angle.cos(), r * angle.sin()];
        let dx = here[0] - self.point[0];
        let dy = here[1] - self.point[1];
        self.point = here;
        let half = 0.1 * b.flumi_mm / b.body[0];
        let span = if self.remaining > 0 {
            half / dx.hypot(dy).max(1e-6)
        } else {
            0.
        };
        let edge = |scale: f32| {
            let x = here[0] + dx * scale;
            let y = here[1] + dy * scale;
            (x.hypot(y).min(1.), y.atan2(x))
        };
        let (rf, af) = edge(span);
        let (rb, ab) = edge(-span);
        for (k, mode) in modes.iter().enumerate() {
            let shape = b.shape(k, r, angle);
            let front = b.shape(k, rf, af);
            let back = b.shape(k, rb, ab);
            let gain = 0.54 / (1. + (mode.hz / rolloff).powi(2));
            self.target.set(
                k,
                std::array::from_fn(|i| gain * (shape[i] + 0.84 * (front[i] - back[i]))),
            );
        }
        // Hand speed is tangential. Approximate the part transmitted
        // normal to the plate by the flexing rubber stem.
        self.drive = 0.13 * speed / (0.32 + speed);
        self.pressure = pressure * b.coupling;
        if self.remaining == 0 && self.load == 0. {
            self.tip.clone_from(&self.target);
            self.speed = self.drive;
        }
        // Missing pointer-up events must not generate a latched drone.
        self.remaining = (0.06 * RATE) as u32;
    }
    pub(super) fn step(&mut self, bank: &mut Motion, count: usize) -> f32 {
        if self.remaining == 0 && self.load < 0.00001 {
            self.lift();
            return 0.;
        }
        let target = if self.remaining > 0 {
            self.pressure
        } else {
            0.
        };
        self.remaining = self.remaining.saturating_sub(1);
        self.load += (target - self.load) * 0.004;
        self.speed += (self.drive - self.speed) * 0.004;
        for k in 0..count {
            self.tip.first[k] += 0.005 * (self.target.first[k] - self.tip.first[k]);
            self.tip.second[k] += 0.005 * (self.target.second[k] - self.tip.second[k]);
        }
        let [v, inverse_mass] = bank.contact(count, &self.tip);
        let slip = self.speed - v;
        // Smooth transition from sticking to sliding. Never push past
        // zero slip in a time step, even on the steep sticking branch.
        let relative = slip / 0.013;
        let traction = self.load * 0.24 / (1. + relative * relative);
        let j = slip * traction.min(1. / inverse_mass.max(1e-6));
        bank.impulse(count, &self.tip, j);
        j * RATE
    }
}
impl Voice {
    pub(in super::super) fn rub(
        &mut self,
        b: Build,
        r: f32,
        angle: f32,
        pressure: f32,
        speed: f32,
    ) {
        let Some(rub) = &mut self.rub else { return };
        if speed <= 0. || pressure <= 0. {
            rub.remaining = 0;
            return;
        }
        let start = rub.remaining == 0;
        rub.move_to(b, &self.modes[..self.count], r, angle, pressure, speed);
        if start {
            self.begin(r, angle, pressure);
        }
        self.contact = 0.;
        self.strike = [r, angle, pressure];
        self.ring = 1.;
    }
}

#[test]
fn drag_drives_the_shared_plate_then_lifts_and_damps() {
    let mut piece = Kit::default().pieces[ROTO];
    piece.set_build(Build::new(Gong));
    let mut v = Voice::new(FIXED, piece);
    let mut energy = 0.;
    for n in 0..48000 {
        if n % 800 == 0 {
            v.sweep(piece, 0.37, n as f32 / 48000., 0.72, 0.32);
        }
        let sample = v.frame(piece, 0.)[0];
        assert!(sample.is_finite() && sample.abs() < 2.);
        if n > 24000 {
            energy += sample * sample;
        }
    }
    assert!(energy > 0.02, "{energy}");
    assert_eq!(v.serial, 1);
    for _ in 0..8000 {
        v.frame(piece, 0.);
    }
    assert_eq!(v.force, 0.);
    assert!(v.ringing());
    v.sweep(piece, 0.5, 0., 0.85, 0.2);
    v.choke();
    for _ in 0..24000 {
        v.frame(piece, 0.);
    }
    assert!(!v.ringing());
}

#[test]
fn resting_contact_cannot_add_mechanical_energy() {
    let b = Build::new(Gong);
    let mut piece = Kit::default().pieces[ROTO];
    piece.set_build(b);
    let mut v = Voice::new(FIXED, piece);
    v.hit(piece, 0.55, 0.8, 0.);
    for _ in 0..200 {
        v.frame(piece, 0.);
    }
    let rub = v.rub.as_mut().unwrap();
    rub.move_to(b, &v.modes[..v.count], 0.55, 0., 1., 0.);
    let power = |bank: &Motion| (0..v.count).map(|k| bank.motion_squared(k)).sum::<f32>();
    let before = power(&v.bank);
    for _ in 0..2000 {
        rub.step(&mut v.bank, v.count);
    }
    assert!(power(&v.bank) < before);
}

#[test]
fn old_kits_get_a_medium_ball_and_changing_it_keeps_the_ringing_bank() {
    let mut b = Build::new(Gong);
    let mut saved = serde_json::to_value(b).unwrap();
    saved.as_object_mut().unwrap().remove("flumi_mm");
    let original: Build = serde_json::from_value(saved).unwrap();
    assert_eq!(original.flumi_mm, 45.);
    let mut piece = Kit::default().pieces[ROTO];
    piece.set_build(original);
    let mut changed = piece;
    b.flumi_mm = 60.;
    b.coupling = 0.8;
    changed.set_build(b);
    assert!(changed.same_construction(&piece));
    b.flumi_mm = 0.;
    assert!(!b.valid());
}
