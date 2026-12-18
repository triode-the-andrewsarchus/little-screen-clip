use super::*;

#[test]
fn native_layout_preserves_aspect_and_every_inverted_sample() {
    for size in [
        [19, 10],
        [13, 13],
        [4, 9],
        [67, 44],
        [1, 1],
        [16, 7],
        [15, 20],
        [72, 53],
    ] {
        for padding in [1., 1.25, 2.] {
            let l = Layout::new(size, padding).unwrap();
            let g = l.grid(4., 540.).unwrap();
            let value = |i: usize| C::from_polar((1 + i) as f64, (i as f64) * 0.27);
            let mut f = l.object(g, &false.into(), value).unwrap();
            let original = f.power();
            for i in 0..g.size() {
                assert_eq!(f.data[i], l.source(i).map_or(C::default(), value));
            }
            f.focal_transform(100.).unwrap();
            f.focal_transform(150.).unwrap();
            assert!((f.grid.pitch_mm() / g.pitch_mm() - 1.5).abs() < 1e-12);
            assert!((f.power() / original - 1.).abs() < 2e-13);
            for i in 0..l.pixels() {
                let v = f.data[l.detector(i, true)];
                assert_eq!(v, f.data[l.detector(l.pixels() - 1 - i, false)]);
                assert!(
                    (v.norm() * 1.5 - value(i).norm()).abs() < 1e-9,
                    "{size:?} #{i}"
                );
            }
        }
    }
}

#[test]
fn large_mixed_radix_round_trip_and_frequency_orientation() {
    let l = Layout::new([1068, 513], 1.).unwrap();
    assert_eq!(l.side(), 1080);
    let g = l.grid(8., 532.).unwrap();
    let fx = 17. / g.span_mm();
    let fy = -38. / g.span_mm();
    let mut f = Field::generate(g, |x, y| crate::field::phasor(x * fx + y * fy));
    f.fft(false);
    let dc = g.side() / 2;
    let peak = f.data[(dc - 38) * g.side() + dc + 17];
    assert!((peak - C::from(g.side() as f64)).norm() < 1e-10);
    f.fft(true);
    for (i, &z) in f.data.iter().enumerate() {
        let [x, y] = g.xy(i);
        assert!((z - crate::field::phasor(x * fx + y * fy)).norm() < 1e-11);
    }
}

#[test]
fn reject_excessive_dimensions_and_invalid_or_cancelled_requests() {
    for (size, pad) in [
        ([8000, 6000], 1.1),
        ([0, 100], 1.),
        ([50, 1], f64::NAN),
        ([u32::MAX, 1], 4.),
    ] {
        assert!(Layout::new(size, pad).is_err());
    }
    let l = Layout::new([6000, 4000], 1.).unwrap();
    assert_eq!(l.side(), 6000);
    let l = Layout::new([500, 300], 1.2).unwrap();
    assert!(
        l.object(l.grid(1., 500.).unwrap(), &true.into(), |_| C::from(1.))
            .is_err()
    );
}
