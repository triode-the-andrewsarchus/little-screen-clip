//! Emit small deterministic arrays for scripts/validate_optics.py.
//! All optical computations here go through the public library API.
mod angular;
mod camera;
mod coatings;
mod physical;
mod rough;
mod vector;
use clip_optics::{
    C,
    field::{Field, Grid, Propagation, jones::Jones},
    polarimetry::{Analyzer, Fit},
    relay::{
        Relay,
        polarized::{Action, Axis, Emitter, Orientation, Pattern, PolarMask},
    },
};
use serde_json::{Value, json};
use std::{io, sync::atomic::AtomicBool};

fn sampled(f: &Field) -> Value {
    json!({
        "pitch_mm": f.grid().pitch_mm(),
        "z": f.samples().iter().map(|v|[v.re,v.im]).collect::<Vec<_>>(),
    })
}

fn polarimeter() -> Result<Value, String> {
    let instrument: Vec<_> = [7., 29., 51., 101., 134., 158., 17.]
        .into_iter()
        .enumerate()
        .map(|(i, angle)| {
            let k = i as f64;
            Analyzer {
                angle,
                axis: 17. * k - 4.,
                delay: [21. * k; 3],
                exposure: 0.8 + 0.1 * k,
                transmission: 0.81 - 0.01 * k,
                leakage: 0.002 * k,
                black: [0.003 * (k + 1.); 3],
                noise_scale: [1.; 3],
            }
        })
        .collect();
    let values = [0.18, 0.19, 0.16, 0.17, 0.24, 0.25, 0.255];
    let fit = Fit::prepare(&instrument, 1, true)?;
    let estimate = fit.solve(&values, 1., 0.001)?;
    let mut calibrated = instrument.clone();
    let scales = [1., 0.73, 1.62, 1.09, 3.1, 0.91, 1.5];
    for (m, scale) in calibrated.iter_mut().zip(scales) {
        m.noise_scale[1] = scale;
    }
    let weighted = Fit::prepare(&calibrated, 1, true)?;
    let state = weighted.solve(&values, 1., 0.001)?;
    let covariance = weighted
        .covariance(0.001)
        .ok_or("Missing sensor covariance")?;
    let p = covariance.precision(state.raw);
    Ok(json!({
        "instrument":instrument, "readings":values, "fit":estimate.raw,
        "condition":fit.condition, "rms":estimate.rms,
        "scales":scales, "weighted":state.raw, "covariance":covariance.matrix(),
        "reduced_chi2":state.reduced_chi2,
        "precision":[p.linear, p.circular, p.degree, p.azimuth_deg,
            p.ellipticity_deg, covariance.analyzer(33.)],
    }))
}

fn interfaces() -> Vec<Value> {
    use clip_optics::fresnel::{Coefficients, transform};
    let mut cases = vec![];
    for (n, k) in [
        (1.5, 0.),
        (1. / 1.5, 0.),
        (1.333, 0.),
        (0.25, 3.1),
        (1.02, 6.2),
    ] {
        for cosine in [1., 0.93, 0.72, 1.5_f64.atan().cos(), 0.35, 0.12] {
            let (r, t) = if k > 0. {
                (Coefficients::conductor(C::new(n, k), cosine), None)
            } else {
                let c = Coefficients::bare([1., n], cosine);
                (c.r, Some(c.t))
            };
            let columns = |v| {
                std::array::from_fn::<_, 4, _>(|j| {
                    transform(std::array::from_fn(|i| f64::from(i == j)), v)
                })
            };
            cases.push(json!({
                "n":n,"k":k,"cos":cosine,"reflection":columns(r),
                "transmission":t.map(columns),"amplitudes":r.map(|z|[z.re,z.im]),
            }));
        }
    }
    cases
}

fn main() -> Result<(), String> {
    let cancel = AtomicBool::new(false);
    let g = Grid::new(64, 0.0125, 532.)?;
    let input = Field::generate(g, |x, y| {
        let r = ((x - 0.067) / 0.082).powi(2) + ((y + 0.051) / 0.128).powi(2);
        C::from_polar(
            (-r).exp(),
            std::f64::consts::TAU * (4. * x - 2.25 * y + 17. * x * y) + 0.2,
        )
    });
    let mut data = json!({"object":sampled(&input),"calibration":polarimeter()?});
    data["interfaces"] = json!(interfaces());
    data["coatings"] = json!(coatings::cases());
    data["rough"] = json!(rough::cases());
    data["camera"] = camera::measure(&input, &cancel)?;
    data["lightfield"] = angular::measure(&cancel)?;
    data["phase_design"] = phase_design(&input, &cancel)?;
    data["finite"] = physical::finite(&input, &cancel)?;
    data["etalon"] = physical::etalon();
    data["cavities"] = physical::cavities()?;
    data["vector"] = vector::measure(&cancel)?;
    data["aberrated"] = physical::aberrated(g)?;
    for (name, model, z) in [
        ("fresnel", Propagation::Fresnel, 8.7),
        ("integral", Propagation::Fresnel, g.sampling_distance()),
        ("angular", Propagation::Angular, 8.7),
        ("bounded", Propagation::BandLimited, 100.),
        ("fraunhofer", Propagation::FarField, 800.),
    ] {
        let mut field = input.clone();
        field.propagate(z, model)?;
        data[name] = sampled(&field);
    }
    images(&mut data, input, &cancel)?;
    serde_json::to_writer(io::stdout().lock(), &data).map_err(|e| e.to_string())
}

fn images(data: &mut Value, input: Field, cancel: &AtomicBool) -> Result<(), String> {
    let mut relay = Relay::default();
    relay.lenses[0].focal_mm = 80.;
    relay.lenses[1].focal_mm = 120.;
    let front = relay.prepare(input, cancel)?;
    data["fourier"] = sampled(&front.spectrum);
    let mask = Field::generate(front.spectrum.grid(), |x, y| {
        let inside = (x - 0.08).hypot(y + 0.035) < 0.64;
        C::from_polar(
            if inside { 0.8 + 0.18 * x } else { 0. },
            3. * x + 1.25 * y * y,
        )
    });
    let coherent = relay.finish(&front, mask.clone(), 1., cancel)?;
    data["image"] = sampled(&coherent.out);
    let frame = relay.finish(&front, mask.clone(), 0.37, cancel)?;
    data["rms_image"] = sampled(&frame.out);
    data["rms_fourier"] = sampled(
        frame
            .rms_spectrum
            .as_ref()
            .ok_or("Expected an RMS spectrum")?,
    );
    data["detected"] = json!(frame.detected);
    let response = frame.response.ok_or("Expected an isoplanatic response")?;
    data["psf"] = sampled(&response.psf);
    data["otf"] = json!(
        response
            .otf
            .iter()
            .map(|v| [v.re, v.im])
            .collect::<Vec<_>>()
    );

    polarized_images(data, relay, front, &mask, cancel)
}

/// Partially and fully polarized point sources shared by the two relays.
fn point_sources(g: Grid) -> Result<Emitter, String> {
    let mut points = vec![[0.; 4]; g.size()];
    points[31 * 64 + 34] = [1., 0.2, 0.35, -0.4];
    points[13 * 64 + 17] = [2., -1.2, 0., 1.6];
    Emitter::new(g, points)
}

fn elliptical_pupil(orientation: Orientation) -> PolarMask {
    PolarMask {
        action: Action::Reference,
        axis: Axis {
            angle_deg: 21.,
            ellipticity_deg: 14.,
        },
        delay_nm: 130.,
        pattern: Pattern {
            orientation,
            order: -3,
            center_mm: [0.012, -0.034],
            ..Default::default()
        },
    }
}

fn polarized_images(
    data: &mut Value,
    relay: Relay,
    front: clip_optics::relay::Front,
    mask: &Field,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let g = front.object.grid();
    let emitter = point_sources(g)?;
    let mut partner = front.object.clone();
    partner.multiply(|x, y| C::new(0.5 + 2. * x, 0.35 - 1.7 * y));
    let pair = Jones::new(front.spectrum, relay.prepare(partner, cancel)?.spectrum)?;
    for (prefix, orientation) in [
        ("", Orientation::Uniform),
        ("spiral_", Orientation::Azimuth),
    ] {
        let pupil = elliptical_pupil(orientation);
        if orientation == Orientation::Azimuth {
            data["polarized_mixture"] = extended(&front.object, relay, mask, pupil, cancel)?;
        }
        data[format!("{prefix}stokes")] =
            json!(relay.image(&emitter, mask, pupil, cancel)?.detector);
        let fields = relay.finish_jones(&pair, mask, pupil, cancel)?;
        data[format!("{prefix}polar_psf")] = sampled(&fields.response.ok_or("Missing PSF")?.psf);
        for (key, plane) in [("filtered", fields.filtered), ("jones", fields.out)] {
            let [s, p] = plane.components();
            data[format!("{prefix}{key}_s")] = sampled(s);
            data[format!("{prefix}{key}_p")] = sampled(p);
        }
    }
    Ok(())
}

/// Combine oblique illumination with independent emission at every pixel.
/// The independent reference propagates the source coherency matrix.
fn extended(
    input: &Field,
    relay: Relay,
    mask: &Field,
    pupil: PolarMask,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    use clip_optics::{
        illumination::{Profile, Source},
        relay::polarized::{Launch, Modes},
    };
    let source = Source {
        profile: Profile::Pair,
        center: [-0.08, 0.13],
        radius: 0.93,
        azimuth_deg: 27.,
        ..Default::default()
    };
    let launch = Launch {
        axis: Axis {
            angle_deg: 32.,
            ellipticity_deg: -17.,
        },
        degree: 0.58,
        share: 0.67,
    };
    let primary = relay.prepare_lit(input.clone(), source, input.grid().span_mm(), 0, cancel)?;
    let modes = Modes {
        primary: &primary,
        partner: None,
        launch,
    };
    Ok(json!(
        relay.average_jones(modes, mask, pupil, cancel)?.detector
    ))
}

fn phase_design(input: &Field, cancel: &AtomicBool) -> Result<Value, String> {
    use clip_optics::relay::design::{Options, design};
    let mut pupil = input.clone();
    let g = pupil.grid();
    let mut target = Vec::with_capacity(g.size());
    for (j, z) in pupil.samples_mut().iter_mut().enumerate() {
        let [x, y] = g.xy(j);
        *z += C::from_polar(0.55, 5.31 * x - 3.71 * y);
        let v = ((x + 0.041) / 0.049).powi(2) + ((y - 0.067) / 0.036).powi(2);
        target.push((x.abs() < 0.29 && y.abs() < 0.32).then(|| (-v).exp()));
    }
    let options = Options {
        iterations: 9,
        levels: 32,
        seed: None,
        mixing: 0.42,
    };
    let sol = design(&pupil, &target, options, cancel, |_, _| {})?;
    Ok(json!({
        "history":sol.history.iter().map(|s|[s.efficiency,s.amplitude_error,s.intensity_error]).collect::<Vec<_>>(),
        "codes":sol.codes, "power":sol.power,
    }))
}
