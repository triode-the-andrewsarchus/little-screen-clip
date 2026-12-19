//! Integrate visible normals by low-discrepancy sampling. The Python
//! comparison integrates Mitsuba's PDF over a spherical quadrature instead.
use clip_optics::{C, fresnel::Coefficients, microfacet::Ggx};
use nalgebra::Vector3 as V;
use serde_json::{Value, json};

pub(super) fn cases() -> Vec<Value> {
    [(0.2, 1.), (0.25, 0.75), (0.6, 0.42), (0.8, 0.09)]
        .into_iter()
        .map(|(alpha, cosine)| {
            let surface = Ggx(alpha);
            let view = V::new((1_f64 - cosine * cosine).sqrt(), 0., cosine);
            let axis = V::z();
            let mut results = [0.; 8];
            const N: u32 = 1 << 16;
            for i in 0..N {
                let sample = [
                    (f64::from(i) + 0.5) / f64::from(N),
                    f64::from(i.reverse_bits()) / 4294967296.,
                ];
                let m = surface.visible(view, axis, sample);
                let c = view.dot(&m);
                let gr = surface.masking(2. * c * m.z - cosine);
                let glass = Coefficients::bare([1., 1.5], c);
                let gt = surface.masking((cosine - c * m.z) / 1.5 + glass.cos_t.unwrap() * m.z);
                let [rs, rp] = glass.r.map(|z| z.norm_sqr());
                let [ts, tp] = glass.t.map(|z| z.norm_sqr());
                let [ms, mp] = Coefficients::conductor(C::new(0.25, 3.1), c).map(|z| z.norm_sqr());
                let s_weight = view.cross(&m).normalize().y.powi(2);
                let values = [
                    m.x,
                    m.y,
                    m.z,
                    gr,
                    gr * (rs + rp) / 2.,
                    gt * (ts + tp) / 2.,
                    gr * (ms + mp) / 2.,
                    gr * (ms * s_weight + mp * (1. - s_weight)),
                ];
                for (result, value) in results.iter_mut().zip(values) {
                    *result += value / f64::from(N);
                }
            }
            json!({"alpha":alpha,"cos":cosine,"means":results})
        })
        .collect()
}
