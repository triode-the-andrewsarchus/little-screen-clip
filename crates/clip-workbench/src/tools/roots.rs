//! Polynomial coefficients in descending order.
use num_complex::Complex64;
pub fn polynomial(coeff: &[f64]) -> Result<Vec<Complex64>, String> {
    if !(2..=65).contains(&coeff.len()) || coeff[0] == 0. || coeff.iter().any(|x| !x.is_finite()) {
        return Err("Use a nonzero leading coefficient and degree 1–64.".into());
    }
    let n = coeff.len() - 1;
    let matrix = nalgebra::DMatrix::from_fn(n, n, |i, j| {
        if i == 0 {
            -coeff[j + 1] / coeff[0]
        } else {
            f64::from(i == j + 1)
        }
    });
    if !matrix.iter().all(|x| x.is_finite()) {
        return Err("Coefficient range too large".into());
    }
    let eigen = nalgebra::linalg::Schur::try_new(matrix, f64::EPSILON, 4096)
        .ok_or("Roots did not converge")?
        .complex_eigenvalues();
    if !eigen.iter().all(|z| z.is_finite()) {
        return Err("Non-finite roots".into());
    }
    Ok(eigen.iter().copied().collect())
}
#[test]
fn conjugate_pair() {
    let r = polynomial(&[1., 0., 1.]).unwrap();
    assert!((r[0].im.abs() - 1.).abs() < 1e-10 && (r[0] + r[1]).norm() < 1e-10);
}
