//! Surface coordinates in the solar viewer's J2000 ecliptic frame.
use super::{Body, EARTH, GIANT_SPIN, Kind, mean_day_hours};
use erfa::vectors_and_matrices::{inner_product, modulus_and_unit_vector, outer_product, rotate_z};

/// Unit vectors of longitude zero, 90° east and the north pole, in space.
#[derive(Clone, Copy, Debug)]
pub struct SurfaceAxes(pub [[f64; 3]; 3]);

impl SurfaceAxes {
    pub const IDENTITY: Self = Self([[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]);

    pub(super) fn equator(ra: f64, dec: f64) -> Self {
        let (sr, cr) = ra.to_radians().sin_cos();
        let (sd, cd) = dec.to_radians().sin_cos();
        let (se, ce) = 23.43928_f64.to_radians().sin_cos();
        Self(
            [
                [-sr, cr, 0.],
                [-cr * sd, -sr * sd, cd],
                [cr * cd, sr * cd, sd],
            ]
            .map(|[x, y, z]| [x, ce * y + se * z, -se * y + ce * z]),
        )
    }

    pub fn to_space(self, [x, y, z]: [f64; 3]) -> [f64; 3] {
        let [a, b, c] = self.0;
        std::array::from_fn(|i| x * a[i] + y * b[i] + z * c[i])
    }

    pub fn to_surface(self, v: [f64; 3]) -> [f64; 3] {
        self.0.map(|axis| inner_product(axis, v))
    }
}

// Approximate modern TT−UTC. Keep the exact same phase as the weather renderer.
pub(super) fn tt(day: f64) -> f64 {
    day + 69.184 / 86_400.0
}

pub fn giant_meridians(day: f64) -> [f64; 4] {
    let origin = [284.95, 38.90, 0., 253.18];
    std::array::from_fn(|i| (origin[i] + GIANT_SPIN[i] * tt(day)).rem_euclid(360.))
}

impl Body {
    /// Mean poles and linear meridians, omitting nutation and libration.
    /// https://naif.jpl.nasa.gov/pub/naif/generic_kernels/pck/pck00011.tpc
    /// Giant poles and longitude origins match giants.glsl and its cloud maps.
    pub fn surface_axes(&self, day: f64) -> SurfaceAxes {
        let d = tt(day);
        let (ra, dec, w) = match self.id {
            199 => (281.0103, 61.4155, 329.5988 + 6.1385108 * d),
            299 => (272.76, 67.16, 160.20 - 1.4813688 * d),
            EARTH => (0., 90., 190.147 + 360.9856235 * day),
            499 => (317.68143, 52.88650, 176.630 + 350.89198226 * d),
            599 | 699 | 799 | 899 => {
                let i = ((self.id - 599) / 100) as usize;
                let (ra, dec) = [
                    (268.057, 64.495),
                    (40.58, 83.54),
                    (257.311, -15.175),
                    (299.36, 43.46),
                ][i];
                (ra, dec, giant_meridians(day)[i])
            }
            999 => (132.993, -6.163, 302.695 + 56.3625225 * d),
            // New Horizons poles and periods (Weaver et al. 2016, table 1).
            // Epoch longitude is illustrative. These moons are not locked.
            902 => (350., 42., 360. * d / 1.829),
            903 => (257., -24., 360. * d / 0.4295),
            904 => (222., 72., 360. * d / 5.31),
            905 => (196., 61., 360. * d / 3.24),
            // Ortiz et al. 2017 ring pole. Longitude zero is illustrative.
            2_136_108 => (285.1, -10.6, 360. * 24. * d / 3.91534),
            2_000_001 => (291.418, 66.764, 170.650 + 952.1532 * d),
            _ => return self.approximate_axes(day),
        };
        let mut axes = SurfaceAxes::equator(ra, dec);
        rotate_z(w.rem_euclid(360.).to_radians(), &mut axes.0);
        axes
    }

    fn approximate_axes(&self, day: f64) -> SurfaceAxes {
        let Some(hours) = mean_day_hours(self) else {
            return SurfaceAxes::IDENTITY;
        };
        match self.kind() {
            Kind::Moon => {
                // Synchronous satellites keep longitude zero facing the primary.
                let unit = |v| modulus_and_unit_vector(v).1;
                let x = unit(self.at(day).map(|v| -v));
                let z = unit(outer_product(
                    self.orbit_point(0.),
                    self.orbit_point(std::f64::consts::FRAC_PI_2),
                ));
                SurfaceAxes([x, outer_product(z, x), z])
            }
            Kind::DwarfPlanet => {
                let mut axes = SurfaceAxes::IDENTITY;
                rotate_z(
                    std::f64::consts::TAU * (day * 24. / hours).rem_euclid(1.),
                    &mut axes.0,
                );
                axes
            }
            _ => SurfaceAxes::IDENTITY,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solar::{bodies, body};

    #[test]
    fn surface_coordinates_round_trip_for_every_world() {
        for target in bodies() {
            for day in [-60000.5, 0., 9172.1] {
                let axes = target.surface_axes(day);
                let v = [0.2, 0.6, -0.9];
                let result = axes.to_surface(axes.to_space(v));
                assert!(
                    v.into_iter()
                        .zip(result)
                        .all(|(a, b)| (a - b).abs() < 1e-10),
                    "{}",
                    target.name
                );
            }
        }
    }

    #[test]
    fn quarter_turns_follow_signed_sidereal_periods() {
        for (id, rate) in [
            (199, 6.1385108),
            (299, -1.4813688),
            (499, 350.89198226),
            (599, GIANT_SPIN[0]),
            (699, GIANT_SPIN[1]),
            (799, GIANT_SPIN[2]),
            (899, GIANT_SPIN[3]),
        ] {
            let planet = body(id).unwrap();
            let start = planet.surface_axes(9012.);
            let end = planet.surface_axes(9012. + 90. / rate.abs());
            let [x, y, z] = start.to_surface(end.0[0]);
            assert!(x.abs() < 1e-9 && (y - rate.signum()).abs() < 1e-9 && z.abs() < 1e-9);
        }
    }
}
