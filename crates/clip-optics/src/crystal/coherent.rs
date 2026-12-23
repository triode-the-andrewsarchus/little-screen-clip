//! Angular transfer of a plane-parallel, uncoated uniaxial plate.
use super::{Crystal, Face, V};
use crate::{
    C,
    field::{jones::Jones, phasor},
    fresnel::layers::Layer,
};
use nalgebra::Matrix2;
use std::sync::atomic::{AtomicBool, Ordering};

impl Face {
    fn block(&self, row: usize, col: usize) -> Matrix2<C> {
        Matrix2::from_fn(|r, c| self.ports[(row + r, col + c)])
    }
    fn phase(&self, n: V, waves: f64) -> Matrix2<C> {
        let nc = n.cast::<C>();
        let [o, e] = self.inner.map(|w| {
            let kz = w.k.dot(&nc);
            let decay = (-(std::f64::consts::TAU * waves * kz.im)).exp();
            phasor(kz.re * waves) * decay
        });
        Matrix2::new(o, C::default(), C::default(), e)
    }
}

impl Crystal {
    /// From entrance to exit, including all coherent internal reflections
    /// in the two coupled channels. `waves` is thickness in vacuum wavelengths.
    pub fn transmission(self, n: V, tangent: V, waves: f64) -> Option<Matrix2<C>> {
        self.transmission_coated(n, tangent, waves, &[], 550.)
    }

    pub fn transmission_coated(
        self,
        n: V,
        tangent: V,
        waves: f64,
        layers: &[Layer],
        nm: f64,
    ) -> Option<Matrix2<C>> {
        let front = self.face_coated(n, tangent, layers, nm)?;
        // Both faces point from air into the crystal, so `layers` keeps air-to-crystal order.
        let back = self.face_coated(-n, tangent, layers, nm)?;
        let forward = front.phase(n, waves);
        let reverse = back.phase(-n, waves);
        let round_trip = front.block(2, 2) * reverse * back.block(2, 2) * forward;
        let cavity = (Matrix2::identity() - round_trip).try_inverse()?;
        Some(back.block(0, 2) * forward * cavity * front.block(2, 0))
    }

    /// Propagate a vector field along +X of the bench, with grid axes Z,Y.
    /// Components encode flux-normalized transverse modes in each angular
    /// bin. Air evanescent waves are removed. Aperture stops at the two
    /// external faces belong to the caller. Internal vignetting is omitted.
    pub fn propagate(
        self,
        field: &mut Jones,
        thickness_mm: f64,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        self.propagate_coated(field, thickness_mm, &[], cancel)
    }

    pub fn propagate_coated(
        self,
        field: &mut Jones,
        thickness_mm: f64,
        layers: &[Layer],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        if !thickness_mm.is_finite() || thickness_mm <= 0. {
            return Err("A crystal plate requires positive thickness.".into());
        }
        let nm = field.grid().nm();
        let lambda = field.grid().wavelength_mm();
        let waves = thickness_mm / lambda;
        field.try_spectrum(|[fx, fy], [s, p]| {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".to_string());
            }
            let u = V::new(0., lambda * fy, lambda * fx);
            if u.norm_squared() >= 1. - 1e-14 || (s == C::default() && p == C::default()) {
                return Ok([C::default(); 2]);
            }
            let t = self
                .transmission_coated(V::x(), u, waves, layers, nm)
                .ok_or("The crystal boundary is singular at this frequency.")?;
            Ok([t[(0, 0)] * s + t[(0, 1)] * p, t[(1, 0)] * s + t[(1, 1)] * p])
        })
    }
}
