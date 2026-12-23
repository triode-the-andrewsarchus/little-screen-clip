//! Wavelength-dependent overrides for the glass or mirror backing and for
//! each film on a part. The original constants stay intact for A/B checks.
use super::{C, Part};
use clip_optics::fresnel::dispersion::{Curve, Medium};
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(in super::super) struct Spectra {
    pub bulk: [Option<Curve>; 3],
    pub layers: [Option<Curve>; 6],
}

impl Spectra {
    pub fn empty(&self) -> bool {
        self.bulk.iter().chain(&self.layers).all(Option::is_none)
    }
}

impl Part {
    pub fn valid_spectra(&self) -> bool {
        let medium = if self.reflector() {
            Medium::Opaque
        } else if self.refractive() {
            Medium::Dielectric
        } else {
            return self.spectra.empty();
        };
        self.spectra
            .bulk
            .iter()
            .flatten()
            .all(|c| c.check(medium).is_ok())
    }

    /// Constrain a common shift on glass 1 by its lowest spectral index,
    /// including anomalous dispersion between the blue and red ends.
    pub fn min_index_offset(&self) -> f64 {
        let minimum = match &self.spectra.bulk[0] {
            Some(curve) => 1.001 - curve.n_bounds()[0],
            None => 1. - self.base_index(780.),
        };
        minimum.max(-0.1)
    }

    pub fn backing(&self, nm: f64) -> C {
        self.spectra.bulk[0]
            .as_ref()
            .map_or_else(|| self.finish.index(nm), |c| c.at(nm))
    }

    /// Tint is a separate power modifier shared by all glass elements.
    pub fn glass_transmission(&self, nm: f64, layer: usize) -> f64 {
        let tint = self.transmission(nm).clamp(0., 1.);
        let Some(curve) = self.spectra.bulk.get(layer).and_then(Option::as_ref) else {
            return tint;
        };
        tint * curve.transmission(nm, 10.)
    }

    /// At numbered face i, the incident glass is i−1 in the forward
    /// direction and i in reverse. Unnumbered bodies have a single medium.
    pub fn bulk_factor(&self, nm: f64, face: usize, reverse: bool, distance: f64) -> f64 {
        let layer = if self.lens.is_some() {
            face.saturating_sub(usize::from(!reverse))
        } else {
            0
        };
        self.glass_transmission(nm, layer).powf(distance / 10.)
    }
}
