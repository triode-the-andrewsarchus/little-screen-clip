//! Generalized symmetric eigensystem. Columns are normalized with respect
//! to the physical mass matrix, including any removed or attached material.
use nalgebra::{DMatrix, DVector, SymmetricEigen};

pub(super) struct Forms {
    pub mass: DMatrix<f64>,
    pub stiffness: DMatrix<f64>,
}

pub(super) struct Modes {
    pub squared: DVector<f64>,
    pub vectors: DMatrix<f64>,
}

impl Forms {
    pub fn new(n: usize) -> Self {
        Self {
            mass: DMatrix::zeros(n, n),
            stiffness: DMatrix::zeros(n, n),
        }
    }

    pub fn solve(self) -> Option<Modes> {
        // M = L Lᵀ. Both triangular solves preserve symmetry. Forming M⁻¹K
        // instead would lose it, especially at the thin, free edge.
        let l = self.mass.cholesky()?.l();
        let mut a = self.stiffness;
        l.solve_lower_triangular_mut(&mut a);
        a.transpose_mut();
        l.solve_lower_triangular_mut(&mut a);
        let mut system = SymmetricEigen::try_new(a, f64::EPSILON, 4096)?;
        l.transpose()
            .solve_upper_triangular_mut(&mut system.eigenvectors);
        if system
            .eigenvalues
            .iter()
            .chain(system.eigenvectors.iter())
            .any(|v| !v.is_finite())
        {
            return None;
        }
        Some(Modes {
            squared: system.eigenvalues,
            vectors: system.eigenvectors,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removed_material_affects_both_inertia_and_stiffness() {
        let mass = DMatrix::from_row_slice(2, 2, &[2., 0.25, 0.25, 1.]);
        let stiffness = DMatrix::from_row_slice(2, 2, &[5., -1., -1., 7.]);
        let forms = Forms {
            mass: mass.clone(),
            stiffness: stiffness.clone(),
        };
        let modes = forms.solve().unwrap();
        let q = modes.vectors;
        let gram = q.transpose() * &mass * &q;
        assert!((gram - DMatrix::identity(2, 2)).norm() < 1e-12);
        assert!(
            (stiffness * &q - mass * &q * DMatrix::from_diagonal(&modes.squared)).norm() < 1e-12
        );
        assert!(Forms::new(2).solve().is_none());
    }
}
