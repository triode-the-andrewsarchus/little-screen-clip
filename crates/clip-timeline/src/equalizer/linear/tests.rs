use super::super::filter::Shape;
use super::*;

const RATE: u32 = 48000;

fn band(hz: f64, gain: f64, channel: Channel) -> (Design, Channel) {
    (
        Design::new(Shape::Bell, hz, gain, 1., 12., f64::from(RATE)),
        channel,
    )
}

#[test]
fn flat_bank_delays_both_channels_by_exactly_the_reported_latency() {
    for taps in [2048, 8192, 32768] {
        let mut processor = Linear::new(&[], RATE, taps).unwrap();
        let delay = processor.latency();
        assert_eq!(delay, HOP + taps / 2);
        let mut data = vec![[0.; 2]; delay * 3];
        for (n, frame) in data.iter_mut().take(delay * 2).enumerate() {
            let phase = n as f32 * 0.03;
            *frame = [phase.sin(), 0.25 * phase.cos()];
        }
        let original = data.clone();
        for chunk in data.chunks_mut(173) {
            processor.process(chunk);
        }
        for (n, actual) in data.iter().enumerate() {
            let expected = n.checked_sub(delay).map_or([0.; 2], |i| original[i]);
            for c in 0..2 {
                assert!((actual[c] - expected[c]).abs() < 1e-6);
            }
        }
    }
}

#[test]
fn impulse_is_symmetric_with_the_requested_response_and_zero_relative_phase() {
    let bands = [
        band(2100., 12., Channel::Stereo),
        band(15000., -9., Channel::Right),
    ];
    let mut processor = Linear::new(&bands, RATE, 8192).unwrap();
    let origin = processor.latency();
    let mut data = vec![[0.; 2]; 2 * origin + 1];
    data[0] = [1., 1.];
    processor.process(&mut data);
    for c in 0..2 {
        for k in 0..origin {
            assert!((data[k][c] - data[2 * origin - k][c]).abs() < 1e-7);
        }
        for hz in [0., 180., 2100., 7500., 15000., 22314., 24000.] {
            let response = dft(&data, c, origin, hz);
            let (r, i) = bands[0].0.response(hz);
            let mut expected = r.hypot(i);
            if c == 1 {
                let (r, i) = bands[1].0.response(hz);
                expected *= r.hypot(i);
            }
            assert!(
                (response.re - expected).abs() < 1e-5,
                "{hz}: {response} vs {expected}"
            );
            assert!(response.im.abs() < 1e-7);
        }
    }
}

fn dft(samples: &[[f32; 2]], channel: usize, origin: usize, hz: f64) -> Complex64 {
    let radians = -2. * PI * hz / f64::from(RATE);
    samples
        .iter()
        .enumerate()
        .map(|(n, x)| {
            let phase = radians * (n as f64 - origin as f64);
            Complex64::from_polar(f64::from(x[channel]), phase)
        })
        .sum()
}

#[test]
fn mid_side_and_channel_bands_multiply_in_signal_order() {
    let db = 20. * 2_f64.log10();
    // At center the first two bands give diag(2, 1). Mid then doubles
    // the sum and Side halves the difference, including the cross-feed.
    let bands = [
        band(3000., db, Channel::Left),
        band(3000., 0., Channel::Right),
        band(3000., db, Channel::Mid),
        band(3000., -db, Channel::Side),
    ];
    for (input, output) in [([1., 0.], [2.5, 1.5]), ([0., 1.], [0.75, 1.25])] {
        let mut processor = Linear::new(&bands, RATE, 2048).unwrap();
        let mut data = vec![[0.; 2]; 4096];
        data[HOP - 1] = input;
        processor.process(&mut data);
        for (c, expected) in output.into_iter().enumerate() {
            let response = dft(&data, c, processor.latency() + HOP - 1, 3000.);
            assert!((response.re - expected).abs() < 1e-5);
            assert!(response.im.abs() < 1e-7);
        }
    }
}

#[test]
fn fragmented_stream_matches_direct_convolution_across_ring_wraps() {
    let bands = [
        band(95., 5., Channel::Left),
        band(1700., -10., Channel::Side),
    ];
    let mut impulse = vec![[0.; 2]; HOP + 2048];
    impulse[0] = [1., -0.3];
    Linear::new(&bands, RATE, 2048)
        .unwrap()
        .process(&mut impulse);
    let mut processor = Linear::new(&bands, RATE, 2048).unwrap();
    let mut actual = vec![[0.; 2]; 12000];
    let mut expected = actual.clone();
    for pos in [0, 511, 512, 513, 1024, 1796, 4095, 6800, 8192] {
        actual[pos] = [1., -0.3];
        for (value, tap) in expected[pos..].iter_mut().zip(&impulse) {
            for c in 0..2 {
                value[c] += tap[c];
            }
        }
    }
    let mut offset = 0;
    for count in [1, 512, 11, 22, 127, 510].into_iter().cycle() {
        let end = (offset + count).min(actual.len());
        processor.process(&mut actual[offset..end]);
        offset = end;
        if offset == actual.len() {
            break;
        }
    }
    for (a, b) in actual.iter().zip(expected) {
        for c in 0..2 {
            assert!((a[c] - b[c]).abs() < 1e-6);
        }
    }
}

#[test]
fn invalid_or_cancelled_setup_returns_before_processing() {
    assert!(Linear::new(&[], RATE, usize::MAX).is_err());
    assert!(Linear::new(&[], 0, 2048).is_err());
    let calls = std::cell::Cell::new(0);
    let cancelled = || {
        calls.set(calls.get() + 1);
        calls.get() > 5
    };
    assert!(Linear::new_with_cancel(&[], RATE, 32768, cancelled).is_err());
    assert_eq!(calls.get(), 6);
}
