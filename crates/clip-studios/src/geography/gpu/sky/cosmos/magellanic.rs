//! A schematic HI bridge and trailing stream. Only the Cloud centers and
//! Nidever et al. great-circle pole are anchored. Depth and knots are modeled.
use super::{
    super::{cross, dot, unit},
    GALACTIC,
};

pub(super) fn append(rows: &mut Vec<[f32; 12]>) {
    let center = |kind| {
        rows.iter()
            .find(|row| row[6] == kind)
            .map(|row| [row[0], row[1], row[2]])
    };
    let (Some(large), Some(small)) = (center(7.), center(8.)) else {
        return;
    };
    let (s, c) = 188.5_f32.to_radians().sin_cos();
    let (z, r) = (-7.5_f32).to_radians().sin_cos();
    let pole =
        std::array::from_fn(|i| r * (c * GALACTIC[0][i] + s * GALACTIC[1][i]) + z * GALACTIC[2][i]);
    let trailing = unit(cross(large, pole));
    let zero = cross(pole, trailing);
    let distance = dot(small, small).sqrt();
    let start = dot(small, trailing).atan2(dot(small, zero));

    // Overlapping kernels share continuous world-space noise, so neither
    // rotating nor zooming should reveal their individual outlines.
    for j in 0..=30 {
        let t = j as f32 / 30.;
        let p = std::array::from_fn(|i| {
            large[i] * (1. - t) + small[i] * t + pole[i] * 1200. * (t * 4.).sin()
        });
        rows.push(kernel(p, 4500., 0.020));
    }
    for j in 0..=100 {
        let t = j as f32 / 100.;
        let theta = start + (132_f32.to_radians() - start) * t;
        let (sin, cos) = theta.sin_cos();
        let radius = distance + 14000. * t;
        let offset = dot(small, pole) * (-8. * t).exp() + 1700. * (13. * t).sin();
        let p = std::array::from_fn(|i| {
            radius * (cos * zero[i] + sin * trailing[i]) + offset * pole[i]
        });
        let strength = 0.013 * (1. - t * t);
        rows.push(kernel(p, 6300., strength));
        // A second narrower filament, with illustrative braiding and knots.
        let braid = std::array::from_fn(|i| p[i] + pole[i] * ((17. * t).sin() * 2300. + 900.));
        rows.push(kernel(
            braid,
            3100.,
            strength * (0.75 + 0.35 * (t * 39.).cos()),
        ));
    }
}

fn kernel([x, y, z]: [f32; 3], radius: f32, strength: f32) -> [f32; 12] {
    [
        x,
        y,
        z,
        radius,
        0.,
        0.,
        20.,
        strength,
        x / 1000.,
        y / 1000.,
        z / 1000.,
        radius / 1000.,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gas_requires_both_clouds_and_tapers_at_the_tip() {
        let mut rows = vec![[0.; 12]];
        rows[0][6] = 7.;
        rows[0][0] = 50000.;
        append(&mut rows);
        assert_eq!(rows.len(), 1);
        let mut small = rows[0];
        small[1] = 18000.;
        small[6] = 8.;
        rows.push(small);
        append(&mut rows);
        assert_eq!(rows[2][..3], rows[0][..3]);
        assert!(rows.iter().flatten().all(|v| v.is_finite()));
        assert_eq!(rows.last().unwrap()[7], 0.);
    }
}
