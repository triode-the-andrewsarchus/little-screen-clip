//! Phases for the reversible cloud model. Reduce in f64 before uploading.
//! A single-precision J2000 day already loses minutes of spin at modern dates.
#[cfg(test)]
use clip_geography::solar::GIANT_SPIN;
use clip_geography::solar::giant_meridians;
use egui_glow::glow::{self, HasContext};
use std::f64::consts::TAU;

const REFERENCE_DAY: f64 = 8771.0; // 2024-01-06 noon UTC
const YEAR: f64 = 365.25;

// System II west longitudes at Julian-year intervals from 1979-01-01,
// rounded from IMCCE JGRS (JUPOS). Convert to System III after interpolating.
// Blend into the short HST fit near 2024, then extrapolate the modern rate.
fn red_longitude(day: f64, squeeze: f64) -> f64 {
    const WEST: [f64; 47] = [
        63.9, 56.3, 53.1, 54., 45., 33.1, 23., 19.3, 18.2, 14., 16., 29.7, 27., 32., 36.3, 33.6,
        43.8, 82.8, 73.7, 63.2, 64.6, 61.2, 76., 77.1, 80., 86.2, 98., 101.4, 113.1, 118.9, 132.6,
        141.4, 161.5, 174.1, 187.9, 207.3, 226., 238.1, 260.2, 286., 300.1, 322.9, 346., 369.1,
        412., 409.6, 427.9,
    ];
    let year = ((day + 7670.5) / YEAR).clamp(0., 46.);
    let i = (year.floor() as usize).min(45);
    let past = WEST[i] + (WEST[i + 1] - WEST[i]) * (year - i as f64) + 241.65 + 0.266 * day;
    let t = day - REFERENCE_DAY;
    let recent = 103.849 + 0.30954 * t - 0.646 * squeeze.sin();
    let weight = ((t + 300.) / 240.).clamp(0., 1.);
    let correction = (recent - past + 180.).rem_euclid(360.) - 180.;
    past + weight * correction
}

// Integral of a linear change in frequency over [start,end]. Multiplying
// today's speed by the full historical date would make the wind run backwards.
fn ramp_integral(year: f64, start: f64, end: f64) -> f64 {
    let span = (year - start).clamp(0., end - start);
    span * span / (2. * (end - start)) + (year - end).max(0.)
}

fn red_period_phase(year: f64) -> f64 {
    let cycles = (year - 1979.) / 6.5
        + (1. / 4.5 - 1. / 6.5) * ramp_integral(year, 1979., 2006.)
        + (1. / 3.7 - 1. / 4.5) * ramp_integral(year, 2006., 2014.);
    TAU * (cycles * YEAR).rem_euclid(1.)
}

fn red_width(year: f64) -> f64 {
    // Voyager and Hubble major axes (km). Hold the end values outside
    // the record rather than shrinking the vortex to nothing.
    let years = |a: f64, b: f64| ((year - a) / (b - a)).clamp(0., 1.);
    let km = 23335.
        - 2381. * years(1979., 1995.)
        - 4458. * years(1995., 2014.)
        - 2456. * years(2014., 2024.);
    km / 14040.
}

// Voyager and Hubble discovery windows (Wong et al. 2018, Table 1,
// Simon et al. 2019). The visible intervals and longitudinal motion
// are models. The lifetime envelope fades before switching storms.
fn neptune(year: f64) -> [f64; 4] {
    let (epoch, latitude, duration) = [
        (1989.65, -20., 0.68),
        (1996.25, 32., 2.4),
        (2016.55, -49., 1.45),
        (2019.65, 23., 1.75),
    ]
    .into_iter()
    .find(|(center, _, span)| (year - center).abs() < *span)
    .unwrap_or_else(|| {
        // Outside the observational era, illustrative five-year cycles.
        let cycle = ((year - 2019.) / 5.).round();
        let epoch = 2019. + 5. * cycle;
        let side = if cycle.rem_euclid(2.) < 1. { 1. } else { -1. };
        let duration = if (1987.0..2026.0).contains(&epoch) {
            0.
        } else {
            1.1
        };
        (epoch, side * (26. + 8. * cycle.sin()), duration)
    });
    let age = year - epoch;
    let cloud_cover = 0.5 - 0.5 * (TAU * (year - 2020.) / 11.).cos();
    let stage = if duration > 0. {
        (age / duration).clamp(-1., 1.)
    } else {
        1.
    };
    [
        cloud_cover,
        stage,
        latitude,
        (-40. * age * YEAR).rem_euclid(360.),
    ]
}

fn saturn_storm(year: f64) -> [f64; 4] {
    // Great White Spot apparitions. Only the modern eruptions have
    // well-constrained start dates. Avoid inventing a fixed recurrence.
    let (start, latitude) = [
        (1876.9, 2.),
        (1903.5, 35.),
        (1933.7, 2.),
        (1960.25, 53.),
        (1990.73, 9.),
        (2010.925, 35.),
    ]
    .into_iter()
    .rev()
    .find(|&(start, _)| year >= start)
    .unwrap_or((year - 2., 0.));
    let age = ((year - start) * YEAR).min(365.);
    let drift = if latitude < 15. { 30. } else { -2.8 };
    [age, latitude, (drift * age).rem_euclid(360.), 0.]
}

fn phases(day: f64) -> [[f32; 4]; 5] {
    let t = day - REFERENCE_DAY;
    let angle = |period: f64| TAU * (t / period).rem_euclid(1.0);
    // Simon et al. 2024, Table 1. Fit to the eight dynamical longitudes.
    // Width peaks near minimum westward drift. The sinusoid is illustrative outside the Hubble run.
    let squeeze = angle(90.0) - TAU * 9.2 / 90.0;
    let west = red_longitude(day, squeeze);
    let year = 2000. + day / YEAR;
    let [jupiter, saturn, uranus, neptune_spin] = giant_meridians(day);
    let oval = 120.8 + 0.28 * t + 0.8 * angle(138.0).sin();
    [
        [
            jupiter,
            (-west).rem_euclid(360.0),
            oval.rem_euclid(360.0),
            red_width(year) * (1.0 + 0.023 * squeeze.cos()),
        ],
        [
            (t / 1.5).rem_euclid(360.0),
            red_period_phase(year),
            angle(5.2),
            angle(31.0),
        ],
        [saturn, uranus, neptune_spin, (0.0444 * t).rem_euclid(360.0)],
        neptune(year),
        saturn_storm(year),
    ]
    .map(|row| row.map(|v| v as f32))
}

// SAFETY: the caller must have bound this program on the current GL context.
pub(in super::super) unsafe fn bind(gl: &glow::Context, program: glow::Program, day: f64) {
    unsafe {
        gl.uniform_4_f32_slice(
            gl.get_uniform_location(program, "u_weather[0]").as_ref(),
            phases(day).as_flattened(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(start: f32, end: f32) -> f32 {
        (end - start + 180.0).rem_euclid(360.0) - 180.0
    }

    #[test]
    fn rotation_resolves_seconds_and_reverses_even_at_remote_dates() {
        for day in [-80000.0, REFERENCE_DAY, 80000.0] {
            let start = phases(day);
            let later = phases(day + 1.0 / 86400.0);
            assert!((change(start[0][0], later[0][0]) - 0.01008).abs() < 0.0001);
            assert_eq!(start, phases(day));
            let turn = phases(day + 360.0 / GIANT_SPIN[0]);
            assert!(change(start[0][0], turn[0][0]).abs() < 0.0001);
        }
    }

    #[test]
    fn outer_planets_spin_independently_and_uranus_is_retrograde() {
        let start = phases(REFERENCE_DAY)[2];
        let hour = phases(REFERENCE_DAY + 1. / 24.)[2];
        for (i, degrees) in [33.783, -20.872, 22.346, 0.00185].into_iter().enumerate() {
            assert!((change(start[i], hour[i]) - degrees).abs() < 0.002);
        }
    }

    #[test]
    fn outer_storm_epochs_and_uranian_seasons() {
        use clip_geography::solar::{body, sunlight};
        let uranus = body(799).unwrap();
        let sun_at_pole = |year| {
            let [x, y, z] = sunlight(uranus, (year - 2000.) * YEAR).0;
            -0.212 * x - 0.967989 * y + 0.134363 * z
        };
        assert!(sun_at_pole(1986.) < -0.95);
        assert!(sun_at_pole(2007.95).abs() < 0.05);
        assert!(sun_at_pole(2028.) > 0.95);
        assert!(sun_at_pole(2070.) < -0.95);
        assert!(neptune(2015.)[0] > neptune(2020.)[0] + 0.9);
        assert!(neptune(1989.6)[2] < 0.);
        assert!(neptune(2018.9)[2] > 0.);
        assert_eq!(saturn_storm(2011.)[1], 35.);
        assert!(saturn_storm(2011.)[0] < 40.);
        assert_eq!(saturn_storm(2020.)[0], 365.);
    }

    #[test]
    fn red_spot_tracks_hubble_and_keeps_circulation_separate_from_drift() {
        for (offset, west) in [(-27., 95.7), (0., 104.2), (25., 111.), (62., 123.2)] {
            let state = phases(REFERENCE_DAY + offset);
            assert!((360.0 - state[0][1] - west).abs() < 0.35);
        }
        let [a, flow, ..] = phases(REFERENCE_DAY);
        let [b, ..] = phases(REFERENCE_DAY + 90.0);
        assert!((change(a[1], b[1]) + 27.8586).abs() < 0.001);
        assert!(change(a[2], b[2]) > 20.0);
        assert_eq!(a[3], b[3]);
        assert!((flow[1] - phases(REFERENCE_DAY + 3.7)[1][1]).abs() < 0.00001);
        assert!(red_width(1979.) > 1.6);
        assert_eq!(red_width(2035.), red_width(2200.));
    }
}
