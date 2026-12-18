use super::*;

#[test]
fn integrated_complex_plate_and_centroid_survive_rotation_pitch_and_padding() {
    let texel = |x, y| C::new(f64::from(x + 1) * 0.2, f64::from(2 - y) * 0.2);
    let size = [4, 2];
    for angle_deg in [0., 0.01, 26.3, 45., 90., 179.9, -69.] {
        let plate = Plate {
            center_mm: [0.13, -0.03],
            span_mm: 0.63,
            clear_outside: false,
            angle_deg,
        };
        let area = plate.pitch_mm(size).powi(2);
        let mut expected = C::default();
        for y in 0..2 {
            for x in 0..4 {
                expected += area * texel(x, y);
            }
        }
        for (n, pitch) in [(32, 0.05), (64, 0.025), (128, 0.025), (16, 0.2)] {
            let g = Grid::new(n, pitch, 540.).unwrap();
            let data = plate.sample(g, size, texel, &false.into()).unwrap();
            let sum = data.iter().sum::<C>() * pitch.powi(2);
            assert!(
                (sum - expected).norm() < 1e-12,
                "{angle_deg}° {n}² {sum} vs {expected}"
            );
            let rect = plate
                .sample(g, size, |_, _| C::from(1.), &false.into())
                .unwrap();
            let m: C = rect
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    let [x, y] = g.xy(i);
                    v * C::new(x, y)
                })
                .sum();
            let centroid = m * pitch.powi(2) / (8. * area);
            assert!((centroid - C::new(0.13, -0.03)).norm() < pitch * 0.25);
        }
    }
}

#[test]
fn phase_steps_cancel_by_area_and_uncovered_background_is_configurable() {
    let grid = Grid::new(8, 1., 550.).unwrap();
    let mut plate = Plate {
        span_mm: 2.,
        ..Default::default()
    };
    let step = |x, _| C::from(if x == 0 { -1. } else { 1. });
    let z = plate.sample(grid, [2, 1], step, &false.into()).unwrap();
    assert_eq!(z[4 * 8 + 4], C::default());
    assert_eq!(z[0], C::from(1.));
    plate.clear_outside = false;
    let z = plate.sample(grid, [2, 1], step, &false.into()).unwrap();
    assert_eq!(z[0], C::default());
    assert_eq!(z[4 * 8 + 3], C::from(-0.5));
    let invalid = Plate {
        angle_deg: f64::NAN,
        ..plate
    };
    assert!(invalid.sample(grid, [2, 1], step, &false.into()).is_err());
    assert!(plate.sample(grid, [2, 1], step, &true.into()).is_err());
}

#[test]
fn dense_rotated_texels_tile_the_common_cell_without_losing_energy() {
    let grid = Grid::new(8, 1., 600.).unwrap();
    for angle_deg in [0., 45., 90., 120., 179.99] {
        let plate = Plate {
            angle_deg,
            span_mm: 12.,
            ..Default::default()
        };
        let z = plate
            .sample(grid, [101, 103], |_, _| C::new(0.5, -0.5), &false.into())
            .unwrap();
        assert!((z[36] - C::new(0.5, -0.5)).norm() < 2e-13);
    }
}
