use super::C;

/// Jones transfer from input (S, P) to output (S, P), in row-major order.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Matrix(pub [C; 4]);

/// Choose the larger component to be real. This avoids dividing by
/// the vanishing component near either Q pole on the Poincaré sphere.
fn eigenvector(d: f64, q: f64, u: f64, v: f64) -> [C; 2] {
    if d == 0. {
        return [C::from(1.), C::default()];
    }
    let longer = ((d + q.abs()) / (2. * d)).sqrt();
    let shorter = C::new(u, v) / (2. * d * longer);
    if q >= 0. {
        [C::from(longer), shorter]
    } else {
        [shorter.conj(), C::from(longer)]
    }
}

impl Matrix {
    /// Columns are orthogonal Jones modes scaled by the square roots of
    /// their powers. Their incoherent sum reproduces the input coherency.
    /// The caller validates the physical Stokes state before sampling.
    pub(crate) fn modes([intensity, q, u, v]: super::Stokes) -> Self {
        let d = (q * q + u * u + v * v).sqrt();
        let [s, p] = eigenvector(d, q, u, v);
        let main = ((intensity + d.min(intensity)) * 0.5).sqrt();
        let other = ((intensity - d).max(0.) * 0.5).sqrt();
        Self([s * main, -p.conj() * other, p * main, s.conj() * other])
    }

    pub fn apply(self, [s, p]: [C; 2]) -> [C; 2] {
        let [a, b, c, d] = self.0;
        [a * s + b * p, c * s + d * p]
    }

    /// Map an arbitrary coherency matrix as J W J†. Linear in the
    /// input Stokes coordinates, including the signed Mueller basis.
    pub fn transfer(self, [i, q, u, v]: [f64; 4]) -> [f64; 4] {
        let [a, b, c, d] = self.0;
        let (s, p, z) = (0.5 * (i + q), 0.5 * (i - q), 0.5 * C::new(u, v));
        let [x, y] = self.apply([C::from(s), z]);
        let [w, t] = self.apply([z.conj(), C::from(p)]);
        let s = (x * a.conj() + w * b.conj()).re;
        let p = (y * c.conj() + t * d.conj()).re;
        let z = 2. * (y * a.conj() + t * b.conj());
        [s + p, s - p, z.re, z.im]
    }
}

impl Matrix {
    pub const IDENTITY: Self = Self([
        C::new(1., 0.),
        C::new(0., 0.),
        C::new(0., 0.),
        C::new(1., 0.),
    ]);

    /// First rotate into an element's local frame, then scale each component,
    /// then rotate from its outgoing frame. Both angles refer to the first
    /// local axis as seen in the respective ray's reference frame.
    pub fn between(input_deg: f64, output_deg: f64, [s, p]: [C; 2]) -> Self {
        let (a, b) = input_deg.to_radians().sin_cos();
        let (c, d) = output_deg.to_radians().sin_cos();
        Self([
            s * (b * d) + p * (a * c),
            s * (a * d) - p * (b * c),
            s * (b * c) - p * (a * d),
            s * (a * c) + p * (b * d),
        ])
    }

    /// Intensity transmitted by unpolarized unit light.
    pub fn throughput(self) -> f64 {
        0.5 * self.0.iter().map(C::norm_sqr).sum::<f64>()
    }

    /// Append the next element in order of propagation.
    pub fn then(self, next: Self) -> Self {
        let [a, b, c, d] = self.0;
        let [u, v] = next.apply([a, c]);
        let [w, z] = next.apply([b, d]);
        Self([u, w, v, z])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::jones::{element, stokes, vector};

    #[test]
    fn composed_jones_actions_agree_with_the_field_and_the_coherency_tensor() {
        let v = vector(-70., 15.);
        let gains = [C::new(0.2, -0.39), C::new(-0.36, 0.6)];
        let first = Matrix::between(-26., -26., gains);
        let m = first.then(Matrix::between(0., 90., [C::from(1.); 2]));
        let [u, w] = element(v, -26., gains);
        let expected = [-w, u];
        for (a, b) in m.apply(v).into_iter().zip(expected) {
            assert!((a - b).norm() < 1e-14);
        }
        for (a, b) in m.transfer(stokes(v)).into_iter().zip(stokes(expected)) {
            assert!((a - b).abs() < 1e-14);
        }
        assert!((m.throughput() - m.transfer([1., 0., 0., 0.])[0]).abs() < 1e-14);
    }
}
