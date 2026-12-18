use super::*;
use crate::fresnel::Coefficients;

fn formula(n: &str, k: &str) -> Source {
    Source::Formula {
        n: n.into(),
        k: k.into(),
    }
}

#[test]
fn measured_samples_interpolate_without_extrapolating_and_match_normal_reflectance() {
    let green = [(0.43, 2.455), (0.06, 3.586), (1.02, 2.577)];
    for ((_, text), (n, k)) in NOBLE_METALS.into_iter().zip(green) {
        let curve = Curve::new(Source::Table(text.into())).unwrap();
        curve.check(Medium::Opaque).unwrap();
        curve.check(Medium::Film).unwrap();
        assert!(curve.check(Medium::Dielectric).is_err());
        assert_eq!(curve.range_nm(), [367.9, 821.1]);
        assert_eq!(curve.at(548.6), C::new(n, k));
        let expected = ((1. - n).powi(2) + k * k) / ((1. + n).powi(2) + k * k);
        for r in Coefficients::conductor(curve.at(548.6), 1.) {
            let actual = r.norm_sqr();
            assert!(
                (actual - expected).abs() < 12. * f64::EPSILON,
                "{actual} vs {expected}"
            );
        }
    }
    let text = "# calibrated data\r\nnm, n, κ\r\n450,1.1,1e-5\r\n490,1.5,2e-5\n735,1.6,1e-4 # red";
    let curve = Curve::new(Source::Table(text.into())).unwrap();
    assert_eq!(curve.n_bounds(), [1.1, 1.6]);
    assert_eq!(curve.at(380.), curve.at(450.));
    assert_eq!(curve.at(780.), curve.at(735.));
    assert!((curve.at(480.) - C::new(1.4, 1.75e-5)).norm() < 3e-16);
    assert!((curve.at(612.5) - C::new(1.55, 6e-5)).norm() < 1e-16);
}

#[test]
fn a_millimeter_of_bulk_absorption_and_fractional_dispersion_use_vacuum_nm() {
    let source = formula("1.44 + 4200/nm^2", "ln(2)*nm/(4*pi*1e6)");
    let c = Curve::new(source.clone()).unwrap();
    c.check(Medium::Dielectric).unwrap();
    for nm in [380., 451.6, 550., 687.3, 780.] {
        let n = 1.44 + 4200. / (nm * nm);
        assert!((c.at(nm).re - n).abs() < 1.6e-7);
        assert!((c.transmission(nm, 1.) - 0.5).abs() < 1e-15);
        assert!((c.transmission(nm, 10.) - 2f64.powi(-10)).abs() < 1e-17);
    }
    let bytes = serde_json::to_vec(&c).unwrap();
    assert_eq!(bytes, serde_json::to_vec(&source).unwrap());
    assert_eq!(c, serde_json::from_slice::<Curve>(&bytes).unwrap());
}

#[test]
fn disallow_gain_missing_cells_unsorted_inputs_and_cross_scope_programs() {
    for text in [
        "",
        "440 1.4",
        "560 1.1\n540 1.1",
        "500 1.4\n500 1.5",
        "430,,0.2\n540,1.4,0",
        "450 2\n700 1 0.1",
        "nm n k\n550 1.4\n600 1.5",
        "500\t\t1\n600\t2\t1",
        "0.4 1\n0.7 2",
        "550 NaN\n650 1",
        "550 1.4 -0.1\n620 1.5 0",
        "550 1.4 0\ninf 1.5 0",
    ] {
        assert!(Curve::new(Source::Table(text.into())).is_err(), "{text:?}");
    }
    for source in [
        formula("x", "0"),
        formula("1.3+1/(nm-510)", "0"),
        formula("1.3", "sqrt(480-nm)"),
        formula("1.3", "-1e-5"),
        Source::Table(" ".repeat(MAX_TABLE_BYTES + 1)),
    ] {
        let bytes = serde_json::to_vec(&source).unwrap();
        assert!(serde_json::from_slice::<Curve>(&bytes).is_err());
    }
    let c = Curve::new(Source::Table("nm n\n400 1.50\n570 1.46".into())).unwrap();
    assert_eq!(c.at(410.).im, 0.);
    assert!(c.check(Medium::Opaque).is_err());
    let film = Curve::new(formula("1.4", "0.2")).unwrap();
    assert!(film.check(Medium::Dielectric).is_err());
    film.check(Medium::Film).unwrap();
}
