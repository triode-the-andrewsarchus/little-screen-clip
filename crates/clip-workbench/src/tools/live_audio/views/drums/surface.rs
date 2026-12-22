//! Galerkin basis on the unit disc. Both angular components are needed:
//! rotating a previous hit when a second one arrives destroys interference.
use super::model::*;
use placement::Footprint;
use std::f32::consts::PI;

pub mod construction;
pub mod free_plate;

pub const PARTS: usize = 48;
pub const HEAD_PARTS: usize = 37;
pub type Pair = [f32; 2];
pub type Field = [Pair; PARTS];

// (azimuthal order, positive zero of J_m, reciprocal peak magnitude).
// J_m(z r) vanishes at r = 1. The acoustic shell and cavity aren't mesh nodes.
const ROOTS: [(i32, f32, f32); 32] = [
    (0, 2.40483, 1.00000),
    (1, 3.83171, 1.71861),
    (2, 5.13562, 2.05550),
    (0, 5.52008, 1.00000),
    (3, 6.38016, 2.30206),
    (1, 7.01559, 1.71861),
    (4, 7.58834, 2.50218),
    (2, 8.41724, 2.05550),
    (0, 8.65373, 1.00000),
    (5, 8.77148, 2.67313),
    (3, 9.76102, 2.30206),
    (6, 9.93611, 2.82374),
    (1, 10.17347, 1.71861),
    (4, 11.06471, 2.50218),
    (7, 11.08637, 2.95918),
    (2, 11.61984, 2.05550),
    (0, 11.79153, 1.00000),
    (8, 12.22509, 3.08280),
    (5, 12.3386, 2.67314),
    (3, 13.0152, 2.30206),
    (1, 13.32369, 1.71861),
    (9, 13.3543, 3.19690),
    (6, 13.58929, 2.82374),
    (4, 14.37254, 2.50218),
    (10, 14.4755, 3.30313),
    (2, 14.79595, 2.05551),
    (7, 14.82127, 2.95918),
    (0, 14.93092, 1.00000),
    (11, 15.58985, 3.40273),
    (5, 15.70017, 2.67314),
    (8, 16.03777, 3.08280),
    (3, 16.22347, 2.30206),
];

pub fn ratio(n: usize) -> f32 {
    ROOTS[n].1 / ROOTS[0].1
}

fn root(id: usize, k: usize) -> Option<usize> {
    match (id, k) {
        (TIMP, 0..=4) => Some([1, 2, 4, 6, 9][k]),
        (TIMP, 5) => Some(0),
        (TIMP, 6..=9) => Some([11, 14, 17, 21][k - 6]),
        (TIMP | SNARE | KICK, 12) => Some(1),
        (TIMP, 13..=19) => Some([7, 8, 10, 15, 20, 24, 30][k - 13]),
        (_, 0..=9) => Some(k),
        (_, 14) => Some(0),
        (_, 15..HEAD_PARTS) => Some(k - 5),
        _ => None,
    }
}

/// Normalized quadrupole of the tension in the angular basis of order m.
/// Products of cos(mθ) and sin(mθ) select the 2m harmonic. Linear interpolation
/// between lugs contributes a sinc² envelope and removes spatial aliases at
/// integral multiples of the lug count.
pub fn imbalance(p: &Piece, side: usize, order: i32) -> Pair {
    if order == 0 || p.offsets[side] == [0; 12] {
        return [0.; 2];
    }
    let mean = p.head_pitch(side);
    let x = 2. * PI * order as f32 / p.lugs as f32;
    let weight = (x.sin() / x).powi(2) / p.lugs as f32;
    let mut moment = [0.; 2];
    for n in 0..p.lugs {
        let a = 2. * x * n as f32 - PI * order as f32;
        let (s, c) = a.sin_cos();
        let amount = ((p.tap(side, n) / mean).powi(2) - 1.) * weight;
        moment[0] += c * amount;
        moment[1] += s * amount;
    }
    moment
}

pub fn split(id: usize, k: usize, p: &Piece, participation: f32) -> Pair {
    let Some(index) = root(id, k) else {
        return [0.; 2];
    };
    let order = ROOTS[index].0;
    let top = imbalance(p, 0, order);
    if !p.two_heads(id) {
        return top;
    }
    // Match the reduced transmission of non-axisymmetric waves to
    // the opposite membrane used by radiate().
    let bottom = imbalance(p, 1, order);
    let share = if matches!(id, SNARE | KICK) && matches!(k, 1 | 12) {
        participation.powi(2)
    } else {
        1. / 1.32
    };
    [0, 1].map(|i| top[i] * share + bottom[i] * (1. - share))
}

pub fn radial(id: usize, k: usize, r: f32) -> (i32, f32) {
    if free_plate::applies(id) {
        return free_plate::radial(k, r);
    }
    // The ride, flanged China and paired hats retain their fitted shapes.
    if metal(id) {
        let k = if id == HAT { k / 2 } else { k };
        let n = (k % 8) as i32;
        let bend = (PI * (0.5 + (k / 8) as f32) * r).sin();
        return (n, bend * r.powi(n.min(3)));
    }
    let Some(index) = root(id, k) else {
        return (0, 0.);
    };
    membrane_radial(index, r)
}

pub(super) fn membrane_radial(index: usize, r: f32) -> (i32, f32) {
    let (order, z, scale) = ROOTS[index];
    (
        order,
        if r >= 1. {
            0.
        } else {
            scale * libm::jn(order, (z * r) as f64) as f32
        },
    )
}

pub fn basis(id: usize, k: usize, r: f32, theta: f32) -> Pair {
    let (m, a) = radial(id, k, r);
    let (sin, cos) = (theta * m as f32).sin_cos();
    [a * cos, a * sin]
}

// Integrate squared motion over a vertical chord, in square metres.
// Reflection across the horizontal diameter cancels the sine/cosine
// cross term. Sample the upper half and account for its mirror below.
pub fn strip_overlap(felt: Felt, size: f32, shape: usize) -> Pair {
    let offset = felt.offset * 0.01;
    let half = felt.width / size;
    let start = offset - half;
    let dx = ((offset + half).min(1.) - start) / 3.;
    let mut area = [0.; 2];
    for i in 0..3 {
        let x = start + (i as f32 + 0.5) * dx;
        let dy = (1. - x * x).sqrt() / 8.;
        for j in 0..8 {
            let y = (j as f32 + 0.5) * dy;
            let basis = basis(KICK, shape, x.hypot(y), y.atan2(x));
            for (sum, value) in area.iter_mut().zip(basis) {
                *sum += value * value * dy;
            }
        }
    }
    area.map(|value| value * 2. * dx * (size * 0.0127).powi(2))
}

pub fn dot(a: Pair, b: Pair) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

// Integral of the squared shape over the disc, divided by disc area.
// Non-axisymmetric modes integrate cos² or sin² over the circumference.
pub fn mass_fraction(id: usize, k: usize) -> f32 {
    let Some(index) = root(id, k) else { return 1. };
    let (m, z, scale) = ROOTS[index];
    (scale * libm::jn(m + 1, z as f64) as f32).powi(2) * if m == 0 { 1. } else { 0.5 }
}

// Signed mean over the entire head. Angular modes cancel. For a
// concentric mode, integrate J0(z r) over the unit disc. Skip the
// fundamental shape, already present in the coupled head pair.
pub fn ring_mean(id: usize, k: usize) -> f32 {
    match root(id, k) {
        Some(n) if n != 0 && ROOTS[n].0 == 0 => {
            let z = ROOTS[n].1;
            2. * libm::j1(z.into()) as f32 / z
        }
        _ => 0.,
    }
}

// Squared offset of a strike from the projected capsule, in radii.
fn strike_offset(p: Footprint, [r, angle, _]: [f32; 3]) -> f32 {
    let mic = p.radius;
    let cos = (angle - p.azimuth).cos();
    (mic * mic + r * r - 2. * mic * r * cos).max(0.)
}

// Local bow radiation spreads over a larger patch as the mic recedes.
// The mixer applies the remaining height loss to all local motion.
pub fn bow_pickup(p: Footprint, strike: [f32; 3]) -> f32 {
    let height = p.height;
    1.24 / (1. + strike_offset(p, strike) / (0.16 + height * height)).sqrt()
}

// Additional near-field pressure at the beater. Smooth the distance
// over a few cm of moving film around the contact patch. The exponent
// and bound are empirical, over and above the ordinary mic attenuation.
pub fn beater_pickup(p: Piece, mic: Footprint, strike: [f32; 3]) -> f32 {
    let lateral_sq = (p.size * 1.27).powi(2) * strike_offset(mic, strike);
    let spread_sq = 5_f32.powi(2) + (p.beater.patch_mm * 0.05).powi(2);
    let distance_sq = mic.close_cm.powi(2) + lateral_sq + spread_sq;
    // A capsule further down the shell averages over the patch.
    // Fit this extra loss to the damped, ported kick comparisons.
    let axial = 1. / (1. + (mic.close_cm / 15.).powi(4));
    axial * (16_f32.powi(2) / distance_sq).powf(0.75).min(4.)
}

// The strand lanes run along the y diameter. A close mic just under
// the wires picks up more local detail than one facing the open film.
// Smooth the distance over the finite patch of moving coils.
pub fn bed_pickup(p: Piece, mic: Footprint) -> f32 {
    let radius = p.size * 1.27;
    let height = mic.height;
    let across = mic.radius * mic.azimuth.cos();
    // Average incoherent power over the actual strand centres. A
    // single broadened source makes a near mic miss the concentration
    // along the wires, especially on a split bed. Keep a finite 1 cm
    // sampling patch even if a wall forces the capsule onto the head.
    let distance2 = height * height + (1. / radius).powi(2);
    let count = p.wires.clamp(1, 42);
    let power = (0..count)
        .map(|i| {
            let fraction = (i as f32 + 0.5) / count as f32 - 0.5;
            let x = across - p.wire_offset_mm(fraction) / (10. * radius);
            (distance2 + x * x).recip()
        })
        .sum::<f32>();
    height.hypot(0.36) * (power / count as f32).sqrt()
}

// Approximate a cardioid observing a patch of the head. Project the inclined
// axis part way toward the centre; distance averages out shorter wavelengths.
pub fn pickup(id: usize, k: usize, mic: Footprint) -> Pair {
    if !metal(id) && root(id, k).is_none() {
        return [1., 0.];
    }
    let height = mic.height;
    let mut weight = basis(id, k, mic.radius, mic.azimuth);
    let order = if metal(id) {
        (k as f32 + 1.).sqrt()
    } else {
        ratio(root(id, k).unwrap_or(0))
    };
    let focus = 1. / (1. + height * order * 0.62);
    for x in &mut weight {
        *x *= focus;
    }
    weight
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Buzz {
    Short,
    #[default]
    Medium,
    Long,
}

// A normal force opposes both rigid translation and bending at the tip.
// In tip coordinates each bending mode receives the same impulse, with
// its own effective mass. The spring stores energy between contacts.
#[derive(Default, Clone, Copy)]
struct Shaft {
    offset: f32,
    velocity: f32,
    inverse_mass: f32,
    omega: f32,
    damping: f32,
    loss: f32,
}
impl Shaft {
    fn for_stick(p: Piece) -> Self {
        // Wagner, appendix B. Approximate first bending mode for a held
        // wooden stick. The participation and grip losses are estimates.
        let hz = match p.stick {
            1 => 385.,
            2 => 435.,
            3 => 455.,
            4 => 305.,
            5 => 175.,
            _ => 410.,
        };
        let omega = std::f32::consts::TAU * hz;
        let (participation, damping, loss) = match p.stick {
            5 => (0.20, 0.19, 0.24),
            4 => (0.48, 0.24, 0.14),
            _ => (0.38, 0.08, 0.035 / p.hardness()),
        };
        Self {
            inverse_mass: participation / p.stick_mass(),
            omega,
            damping: 2. * omega * damping,
            loss,
            ..Self::default()
        }
    }
    fn advance(&mut self, dt: f32) -> f32 {
        let restoring = self.omega * self.omega * self.offset;
        self.velocity -= dt * (restoring + self.damping * self.velocity);
        self.offset += dt * self.velocity;
        self.velocity
    }
}

#[derive(Default, Clone, Copy)]
pub struct Stick {
    pub speed: f32,
    // Negative values are a gap, positive values compress the tip.
    pub(super) compression: f32,
    mass: f32,
    stiffness: f32,
    remaining: u32,
    felt: bool,
    shaft: Shaft,
    spring: f32,
    preload: f32,
    squeeze: f32,
    grip_loss: f32,
    limit: f32,
}
impl Stick {
    pub fn new(hardness: f32, v: f32, mass: f32) -> Self {
        Self {
            speed: v * 7.,
            compression: 0.,
            mass,
            stiffness: 0.65e6 * (1. + 24. * hardness.powi(3)),
            remaining: 480,
            ..Self::default()
        }
    }
    pub fn beater(hardness: f32, v: f32, mass: f32, rate: f32) -> Self {
        // The beater can still be compressing the head after the stick's
        // 10 ms window, particularly with fleece and a low tuning. Let
        // advance() find separation. Keep a bound for a trapped beater.
        Self {
            remaining: (0.060 * rate) as u32,
            // Estimate loss in the compressible face, greatest on fleece.
            // The elastic tip alone could chatter against the returning
            // film, repeatedly exciting the same short-wavelength modes.
            shaft: Shaft {
                loss: 0.12 / (0.50 + hardness),
                ..Default::default()
            },
            ..Self::new(hardness, v, mass)
        }
    }
    pub fn bachi(hardness: f32, v: f32, mass: f32) -> Self {
        let mut stick = Self::new(hardness, v, mass);
        // Estimated Hunt–Crossley loss at the wooden tip.
        stick.shaft.loss = 0.05;
        // The hide indents under the end grain. Put the compliant hide
        // in series with the tip instead of treating the skin as rigid.
        stick.stiffness /= 1. + stick.stiffness / 1.8e6;
        stick
    }
    pub fn kit_stick(id: usize, p: Piece, hardness: f32, v: f32) -> Self {
        let mut stick = Self::new(hardness, v, p.stick_mass());
        stick.shaft = Shaft::for_stick(p);
        if tom(id) {
            // Effective loss into unresolved short waves on the tom batter.
            // Fitted in s/m from the attack, separate from free head decay.
            stick.shaft.loss += 0.07;
        }
        // Short waves below the retained spatial resolution let the film
        // indent locally. Put this compliance in series with the bead.
        // Effective Hertz coefficient in N/m^1.5, fitted around the 14"
        // batter. Bound extrapolation in tension and estimate the added
        // stretching from incident speed squared, fixed during the stroke.
        let film = 700. * p.tension(id, 0).clamp(1000., 4000.) + 4e6 * v * v;
        stick.stiffness /= 1. + stick.stiffness / film;
        stick
    }
    // A short impulse at the hoop opposes rigid rotation about the grip
    // and also loads the first bending mode. The further back the contact,
    // the less it robs the bead of speed. Effective grip distance and
    // compliance are estimates for a held kit stick.
    pub fn load_shoulder(&mut self, overhang: f32) {
        let lever = (1. - overhang / 0.27).max(0.);
        let shape = 2. * lever - 1.;
        let compliance = (overhang / 0.095).min(1.).powi(2);
        let inverse_mass = lever * lever / self.mass
            + shape * shape * self.shaft.inverse_mass
            + (0.17 + 0.83 * compliance) / 0.011;
        let impulse = 1.25 * self.speed * lever / inverse_mass;
        self.speed -= impulse * lever / self.mass;
        self.shaft.velocity -= impulse * shape * self.shaft.inverse_mass;
    }
    pub fn plate(p: Piece, v: f32) -> Self {
        // Samejima (2021), Table 1, gives a felt mallet law. A wooden
        // or polymer tip is a much smaller, harder Hertzian contact.
        let felt = p.stick == 5;
        let stiffness = if felt {
            1.6e8
        } else {
            9.7e7 * p.hardness().powi(3)
        };
        Self {
            speed: 7. * v,
            mass: p.stick_mass(),
            stiffness,
            felt,
            shaft: Shaft::for_stick(p),
            remaining: 480,
            ..Self::default()
        }
    }
    // Project the grip's restoring torque and finger pressure onto the tip.
    // A looser grip lets the stick travel farther. Contact times and speeds
    // emerge from the collisions with the moving head.
    pub fn press(&mut self, buzz: Buzz, rate: f32) {
        // Effective grip estimates from MDLib wires-off press strokes.
        // A tight squeeze absorbs more energy on each return. Short
        // presses have a nearly fixed length. On medium strokes a higher
        // drop sustains more bounces at similar initial spacing.
        let v = (self.speed / 7.).clamp(0., 1.);
        let (duration, omega, limit, squeeze_time, load, loss) = match buzz {
            Buzz::Short => (
                0.078,
                48.,
                167.,
                0.039,
                224. * (0.30 + 0.70 * v / 0.76),
                32.,
            ),
            Buzz::Medium => (
                0.113 + 0.10 * v,
                51.,
                109.,
                0.093,
                89. * (0.20 + 0.80 * v / 0.76),
                16.,
            ),
            Buzz::Long => (0.32, 59., 70., 0.15, 13. * v / 0.76, 8.),
        };
        self.remaining = (duration * rate) as u32;
        self.spring = omega * omega;
        self.limit = limit * limit;
        self.squeeze = (self.limit - self.spring) / (squeeze_time * rate);
        // Taper finger pressure below the lightest measured stroke.
        self.preload = load * (v / 0.4).min(1.);
        self.grip_loss = loss;
    }
    pub fn bend_mm(&self) -> f32 {
        self.shaft.offset * 1000.
    }
    pub fn tip_speed(&self) -> f32 {
        self.speed + self.shaft.velocity
    }
    pub fn active(self) -> bool {
        self.remaining > 0
    }
    pub fn yield_impulse(&self, speed: f32, inverse_mass: f32) -> f32 {
        // Perfectly inelastic instantaneous contact for excess *new*
        // bodies at a single sample. Relative kinetic energy can only fall.
        (self.tip_speed() - speed).max(0.)
            / (1. / self.mass + self.shaft.inverse_mass + inverse_mass)
    }

    // Separate the grip update from the contact quadrature so every
    // hand sees the same moving surface at the start of each substep.
    pub fn begin_step(&mut self, dt: f32) {
        self.remaining -= 1;
        if self.spring > 0. {
            self.spring = (self.spring + self.squeeze).min(self.limit);
            self.speed +=
                dt * (self.preload - self.spring * self.compression - self.grip_loss * self.speed);
            // Releasing the grip cannot remove the bead from inside
            // the film. Let it unload like a free stroke, once.
            if self.remaining == 0 && self.compression > 0. {
                self.spring = 0.;
                self.remaining = (0.010 / dt).round() as u32;
            }
        }
    }

    // Hertz F = K delta^(3/2). A separating tip cannot pull the film.
    // Return None only when no further collision is possible this step.
    pub fn collide(&mut self, velocity: f32, dt: f32) -> Option<f32> {
        let relative = self.speed + self.shaft.advance(dt) - velocity;
        self.compression += relative * dt;
        if self.compression <= 0. {
            if self.speed <= 0. && self.spring == 0. && self.shaft.omega == 0. {
                self.remaining = 0;
                return None;
            }
            // Local waves can briefly outrun an incoming tip. Keep
            // tracking its gap so the head can touch it again.
            return Some(0.);
        }
        let strain = if self.felt {
            self.compression.powf(2.54)
        } else {
            self.compression * self.compression.sqrt()
        };
        // Hunt–Crossley damping. Compression takes more work than
        // unloading returns. Never pull the surfaces together.
        let factor = (1. + self.shaft.loss * relative).clamp(0., 4.);
        let j = self.stiffness * strain * dt * factor;
        self.shaft.velocity -= j * self.shaft.inverse_mass;
        self.speed -= j / self.mass;
        Some(j)
    }

    pub fn advance(&mut self, mut velocity: f32, inverse_mass: f32, dt: f32) -> f32 {
        self.begin_step(dt);
        let mut impulse = 0.;
        for _ in 0..4 {
            let Some(j) = self.collide(velocity, dt * 0.25) else {
                break;
            };
            velocity += j * inverse_mass;
            impulse += j;
        }
        impulse
    }
}

#[test]
fn grip_release_allows_a_loaded_tip_to_unload_once() {
    let mut stick = Stick::new(0.6, 0., 0.04);
    stick.press(Buzz::Medium, 48000.);
    assert_eq!(stick.preload, 0.);
    stick.remaining = 1;
    stick.compression = 0.0002;
    for _ in 0..500 {
        if !stick.active() {
            break;
        }
        stick.advance(0., 0., 1. / 48000.);
    }
    assert!(stick.compression < 0.);
    assert!(!stick.active());
}

#[test]
fn snare_contact_yields_with_the_film_and_stiffens_on_accents() {
    let mut drum = Kit::default().pieces[SNARE];
    let bead = Stick::new(0.7, 0.4, drum.stick_mass());
    let light = Stick::kit_stick(SNARE, drum, 0.7, 0.4);
    let accent = Stick::kit_stick(SNARE, drum, 0.7, 1.);
    drum.edge[0] *= 1.2;
    let tight = Stick::kit_stick(SNARE, drum, 0.7, 0.4);
    for contact in [tight, accent] {
        assert!(light.stiffness < contact.stiffness && contact.stiffness < bead.stiffness);
    }
}

#[test]
fn tip_can_recontact_after_the_head_moves_away() {
    let mut stick = Stick::new(0.6, 0.7, 0.016);
    let dt = 1. / 48000.;
    assert_eq!(stick.advance(9., 180., dt), 0.);
    assert!(stick.active());
    assert_eq!(stick.advance(4., 180., dt), 0.);
    assert!(stick.advance(-2., 180., dt) > 0.);
}
