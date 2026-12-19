use super::*;

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-10, "{a} versus {b}");
}

fn cavity(mirrors: [f64; 2], shift: f64) -> Cavity {
    Cavity {
        mirrors,
        gap_mm: (83.25 + shift) * 0.0005,
        coherence: paths::Coherence::default(),
    }
}

#[test]
fn two_quadrature_reflections_shift_the_resonances_by_a_quarter_wave() {
    for r in [0., 0.55, 0.99, 0.99999] {
        let c = cavity([r; 2], 0.);
        for n in [1, 3, 17, 32] {
            let v = c.response(500., n).unwrap();
            let residual = r.powi(n as i32);
            close(v.transmitted, (1. - residual).powi(2));
            close(v.reflected, r * residual * residual);
            close(v.steady_transmission, 1.);
        }
        let dark = cavity([r, r], 0.25).response(500., 32).unwrap();
        close(dark.steady_transmission, ((1. - r) / (1. + r)).powi(2));
    }
}

#[test]
fn unequal_mirrors_separate_the_prompt_return_and_the_coherence_envelope() {
    for mirrors in [[0., 0.3], [0.2, 0.88], [0.62, 0.83], [0.71, 1.], [1., 1.]] {
        for shift in [0., 0.107, 0.25] {
            let mut c = cavity(mirrors, shift);
            for length_um in [0., 0.1, 180., 1000.] {
                c.coherence = paths::Coherence {
                    overlap: 0.81,
                    length_um,
                };
                let v = c.response(500., 384).unwrap();
                close(v.transmitted, v.steady_transmission);
                close(v.reflected, 1. - v.steady_transmission);
                if length_um == 0.1 && mirrors[0] < 1. {
                    let [r, s] = mirrors;
                    close(v.transmitted, (1. - r) * (1. - s) / (1. - r * s));
                }
            }
        }
    }
}

#[test]
fn finite_cavity_rejects_singular_inputs() {
    let c = cavity([0.5, 0.75], 0.1);
    assert!(c.response(500., 0).is_err());
    assert!(c.response(f64::NAN, 1).is_err());
    assert!(cavity([1.1, 0.5], 0.).response(500., 2).is_err());
}
