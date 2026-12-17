//! Free circular bending modes for the crash and splash. The contact solver,
//! pickup and motion display share one signed basis. Frequencies include an
//! approximate shallow-shell correction, not a solution for a cast bell.
use super::*;
use std::sync::LazyLock;

mod roots;
use roots::ROOTS;

pub fn applies(id: usize) -> bool {
    matches!(kind(id), CRASH | SPLASH)
}

// Solve on the unit disc once, during initial voice setup. Sampling the
// radial part avoids Bessel evaluations on stick and brush contacts.
const STEPS: usize = 256;
static SHAPES: LazyLock<[[f32; STEPS + 1]; PARTS]> = LazyLock::new(|| {
    ROOTS.map(|(m, _, z, a, b)| {
        std::array::from_fn(|i| {
            let x = z * i as f64 / STEPS as f64;
            (a * libm::jn(m, x) + b * modified_bessel(m, x)) as f32
        })
    })
});

// Positive series for I_m, bounded here by m <= 39 and x < 57. The
// exponentially small coefficient in ROOTS is applied in double precision.
fn modified_bessel(m: i32, x: f64) -> f64 {
    let half = 0.5 * x;
    let mut term = (1..=m).fold(1., |v, j| v * half / f64::from(j));
    let mut sum = term;
    for k in 1..=100 {
        term *= half * half / f64::from(k * (m + k));
        sum += term;
        if term <= f64::EPSILON * sum {
            break;
        }
    }
    sum
}

pub fn radial(k: usize, r: f32) -> (i32, f32) {
    let table = &SHAPES[k];
    let pos = r.clamp(0., 1.) * STEPS as f32;
    let j = (pos as usize).min(STEPS - 1);
    let value = table[j] + (pos - j as f32) * (table[j + 1] - table[j]);
    (ROOTS[k].0, value)
}

// Return frequency, normalized spectral position for loss/radiation and
// a fixed casting perturbation. High angular orders sample the thin rim.
pub fn resonance(k: usize, p: &Piece, cut: f32) -> (f32, f32, f32) {
    let (m, n, z, ..) = ROOTS[k];
    let (m, rings, z) = (m as f32, f32::from(n) + 1., z as f32);
    let g = p.plate;
    let radius = p.size * 0.0127;
    // sqrt(E / (rho * (1 - nu²))) in m/s, with the existing alloy ratios.
    let speed = 3730. * [1., 1.06, 0.88, 0.95][p.material];
    let taper = g.taper * (0.55 + 0.42 * m / z);
    let h = p.thickness * 0.001 * (1. - taper);
    let bending = speed * h * (z / radius).powi(2) / (2. * PI * 12_f32.sqrt());
    // Curvature raises stretching modes most. Map the normalized profile
    // control to cap rise/radius and soften the upturned flange.
    let rise = (0.026 + 0.117 * g.bow) * (1. - 0.55 * g.lip);
    let ring = speed * rise / (PI * radius);
    let stretch = ring * rings / rings.hypot(0.5 * m);
    let irregular = (z * 73.42).sin();
    let shift = 1. + irregular * (0.035 * g.hammer + 0.22 * cut);
    let frequency = bending.hypot(stretch) * shift;
    (frequency, z / 66., irregular)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_changes_bending_more_than_curvature() {
        let mut p = Kit::default().pieces[CRASH];
        p.size = 12.;
        let low = resonance(0, &p, 0.).0;
        let high = resonance(PARTS - 1, &p, 0.).0;
        p.size *= 2.;
        assert!((1.99..2.1).contains(&(low / resonance(0, &p, 0.).0)));
        assert!((3.9..4.01).contains(&(high / resonance(PARTS - 1, &p, 0.).0)));
        let before = resonance(0, &p, 0.).0;
        p.plate.bow = 0.9;
        assert!(resonance(0, &p, 0.).0 > before);
    }

    #[test]
    fn free_disc_has_no_rigid_modes_and_unit_consistent_modal_mass() {
        for (k, (m, n, z, ..)) in ROOTS.into_iter().enumerate() {
            assert!(z > 2. && z < 57. && m < 40);
            let mut mean = 0.;
            let mut nodes = 0;
            let mut last = 0.;
            for j in 0..1024 {
                let r = (j as f32 + 0.5) / 1024.;
                let (_, w) = radial(k, r);
                nodes += u8::from(w * last < 0.);
                last = w;
                mean += w * w * r / 1024.;
            }
            assert_eq!(nodes, n, "family {k}");
            mean *= if m == 0 { 2. } else { 1. };
            assert!((mean - 0.14).abs() < 0.002, "{k}: {mean}");
            assert!(radial(k, 1.).1 > 0.);
        }
        for (k, expected) in [(2, 5.262), (0, 9.069), (3, 12.244)] {
            assert!((ROOTS[k].2.powi(2) - expected).abs() < 0.001);
        }
    }
}
