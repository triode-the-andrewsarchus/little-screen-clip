//! Non-ideal systems for direct quadrature and spectral averaging checks.
use super::*;
use clip_optics::{
    experiment::{Experiment, Kind},
    relay::{
        Model,
        polarized::ensemble::{Ensemble, Sampling},
    },
};

/// All four propagation distances match the Fresnel quadrature pitch.
/// Neither lens is in focus. Both finite pupils are decentered and
/// carry defocus and primary coma specified in µm.
pub(super) fn finite(input: &Field, cancel: &AtomicBool) -> Result<Value, String> {
    let g = input.grid();
    let step = g.sampling_distance();
    let mut relay = Relay {
        model: Model::Fresnel,
        ..Default::default()
    };
    for (lens, (ratio, radius, center, defocus, coma)) in relay.lenses.iter_mut().zip([
        (0.94, 0.2753, [0.02, -0.027], 0.016, -0.011),
        (1.09, 0.2594, [-0.038, 0.015], -0.009, 0.021),
    ]) {
        lens.focal_mm = ratio * step;
        lens.offsets_mm = [step - lens.focal_mm; 2];
        lens.radius_mm = radius;
        lens.center_mm = center;
        lens.aberration.0[3] = defocus;
        lens.aberration.0[7] = coma;
    }
    let front = relay.prepare(input.clone(), cancel)?;
    let mask = Field::generate(g, |x, y| {
        C::from_polar((-(x.hypot(y) / 0.19).powi(4)).exp(), 15. * x - 26. * x * y)
    });
    let detector = relay.finish(&front, mask, 1., cancel)?;
    // The two positions have different x parity. Four orthogonal codes
    // give exactly two independent Jones modes per illuminated site.
    let image = Ensemble {
        relay,
        mask: &detector.mask,
        pupil: Some(elliptical_pupil(Orientation::Azimuth)),
        gate: None,
        sampling: Sampling {
            cycle: 4,
            repeats: 3,
            seed: 9,
        },
        cancel,
    }
    .preview(&point_sources(g)?)?;
    Ok(json!({
        "plane": sampled(&front.spectrum),
        "detector": sampled(&detector.out),
        "pupil_stokes": image.spectrum,
        "image_stokes": image.detector,
        "relative_error": image.relative_error()
    }))
}

pub(super) fn etalon() -> Value {
    let mut result = Vec::new();
    for (r, overlap, length) in [
        (0.97, 1., 130.),
        (0.88, 0.67, 30.),
        (0.73, 0.35, 7.),
        (0.9999, 1., 40000.),
    ] {
        let e = Experiment {
            reflectivity: r,
            overlap,
            coherence_um: length,
            ..Experiment::preset(Kind::Etalon)
        };
        for shift in [0., 0.00005, 0.037, 0.5] {
            let opd = (42. + shift) * 0.000532;
            result.push(json!([
                r,
                overlap,
                length,
                opd,
                e.etalon_transmission(opd, 532.)
            ]));
        }
    }
    json!(result)
}

/// Truncated, apodized annulus with all Noll modes through order four.
/// Its coordinates are asymmetric so a phase sign reversal cannot pass.
pub(super) fn aberrated(g: Grid) -> Result<Value, String> {
    use clip_optics::pupil::{Aberration, Response};
    let aberration = Aberration([
        0.056, 0.024, -0.022, 0.032, -0.018, 0.009, 0.025, -0.023, 0.008, -0.006, -0.019, 0.009,
        0.003, -0.004, 0.006,
    ]);
    let pupil = Field::generate(g, |x, y| {
        let radius = x.hypot(y);
        if !(0.047..0.194).contains(&radius) || x > 0.135 && y > 0.032 {
            return C::default();
        }
        let opd = aberration.opd_um(x / 0.2, y / 0.2);
        C::from_polar(
            0.85 + 0.5 * x - y * 0.2,
            std::f64::consts::TAU * opd * 1000. / g.nm(),
        )
    });
    let (response, peak) = Response::with_peak(&pupil, 81.3)?;
    Ok(json!({
        "coefficients_um": aberration.0, "pupil":sampled(&pupil),
        "psf":sampled(&response.psf), "strehl":response.strehl,
        "encircled":response.encircled(),
        "offset_mm":peak.offset_mm, "refined_strehl":peak.strehl,
        "otf":response.otf.iter().map(|v|[v.re,v.im]).collect::<Vec<_>>()
    }))
}

pub(super) fn cavities() -> Result<Value, String> {
    use clip_optics::experiment::{etalon::Cavity, paths::Coherence};
    let mut rows = vec![];
    for (front, back, visits, detuning, overlap, length_um) in [
        (0.81, 0.72, 1, 0.07, 0.91, 50.),
        (0.95, 0.9, 13, 0., 1., 0.),
        (0.87, 0.63, 24, -0.043, 0.83, 919.),
        (0.32, 0.77, 8, 0.29, 0.45, 161.),
        (0.52, 0.22, 27, -0.15, 0., 0.),
    ] {
        // A pair of +i reflection coefficients contributes half a turn.
        let gap_mm = 0.5 * (121.5 + detuning) * 532e-6;
        let c = Cavity {
            mirrors: [front, back],
            gap_mm,
            coherence: Coherence { overlap, length_um },
        };
        let r = c.response(532., visits)?;
        rows.push(json!([
            front,
            back,
            visits,
            detuning,
            overlap,
            length_um,
            r.transmitted,
            r.reflected,
            r.steady_transmission
        ]));
    }
    Ok(json!(rows))
}
