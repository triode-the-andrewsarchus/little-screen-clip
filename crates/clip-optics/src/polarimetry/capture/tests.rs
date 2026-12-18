use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

fn measurement() -> Manifest {
    let mut options = Options {
        pitch_um: 4.2,
        full_stokes: true,
        count: 5,
        reverse: true,
        ..Default::default()
    };
    options.manual[2] = Pose {
        offset: [-1.125, 2.3],
        angle: 0.125,
        scale: 1.00123,
    };
    options.analyzer[1].black = [0.02, 0.04, 0.009];
    options.analyzer[4].delay = [87.5, 90., 95.3];
    let slot = |encoding| {
        Some(Exposure {
            name: "Analyzer 45°".into(),
            size: [223, 111],
            encoding,
            demo: false,
        })
    };
    Manifest {
        options,
        exposures: vec![
            slot(Encoding::Rgb8),
            None,
            slot(Encoding::Rgb16),
            slot(Encoding::Rgb32F),
            None,
        ],
    }
}

fn samples(index: usize) -> Option<Pixels<'static>> {
    let count = 0..223 * 111 * 3;
    match index {
        0 => Some(Pixels::Byte(
            count.map(|i| i as u8).collect::<Vec<_>>().into(),
        )),
        2 => Some(Pixels::Word(
            count.map(|i| (i * 37) as u16).collect::<Vec<_>>().into(),
        )),
        3 => Some(Pixels::Float(
            count
                .map(|i| i as f32 / 91. - 1.)
                .collect::<Vec<_>>()
                .into(),
        )),
        _ => None,
    }
}

#[test]
fn sparse_calibration_with_mixed_precision_round_trips_across_block_boundaries() {
    let manifest = measurement();
    let cancel = false.into();
    let mut bytes = Vec::new();
    encode(&mut bytes, &manifest, &cancel, samples).unwrap();
    let length = bytes.len() as u64;
    assert_eq!(manifest.length().unwrap(), length);
    let (head, start) = Manifest::inspect(&mut bytes.as_slice(), length).unwrap();
    assert_eq!(manifest, head);
    let word = start as usize + 223 * 111 * 3;
    assert_eq!(&bytes[word + 2..word + 6], &[37, 0, 74, 0]);
    let first_float = word + 223 * 111 * 6;
    assert_eq!(&bytes[first_float..first_float + 4], &(-1f32).to_le_bytes());
    let mut delivered = vec![];
    let got = decode(&mut bytes.as_slice(), length, &cancel, |k, meta, pixels| {
        assert_eq!(Some(meta), manifest.exposures[k].as_ref());
        assert_eq!(Some(pixels), samples(k));
        delivered.push(k);
        Ok(())
    })
    .unwrap();
    assert_eq!(got, manifest);
    assert_eq!(delivered, [0, 2, 3]);
}

#[test]
fn a_corrupt_frame_or_changed_calibration_fails_the_final_digest() {
    let mut bytes = Vec::new();
    let cancel = false.into();
    encode(&mut bytes, &measurement(), &cancel, samples).unwrap();
    let length = bytes.len() as u64;
    let check = |b: &[u8]| decode(&mut &b[..], b.len() as u64, &cancel, |_, _, _| Ok(()));
    let name = bytes.windows(8).position(|s| s == b"Analyzer").unwrap();
    for index in [name, bytes.len() - 128, bytes.len() - 1] {
        bytes[index] ^= 1;
        assert!(check(&bytes).unwrap_err().contains("checksum"));
        bytes[index] ^= 1;
    }
    assert!(check(&bytes[..bytes.len() - 1]).is_err());
    assert!(Manifest::inspect(&mut bytes.as_slice(), length + 1).is_err());
    bytes[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(check(&bytes).is_err());
}

#[test]
fn invalid_dimensions_counts_and_nonfinite_values_are_rejected_before_delivery() {
    let mut m = measurement();
    let mut bytes = Vec::new();
    let token = false.into();
    m.options.count = usize::MAX;
    assert!(encode(&mut bytes, &m, &token, samples).is_err());
    assert!(bytes.is_empty());
    m = measurement();
    m.exposures[0].as_mut().unwrap().size = [u32::MAX, 2];
    assert!(m.length().is_err());
    m = measurement();
    m.options.manual[2].scale = 0.;
    assert!(m.length().is_err());
    m = measurement();
    let bad = |i| match samples(i) {
        Some(Pixels::Float(mut v)) => {
            v.to_mut()[65537] = f32::INFINITY;
            Some(Pixels::Float(v))
        }
        pixels => pixels,
    };
    assert!(
        encode(&mut bytes, &m, &token, bad)
            .unwrap_err()
            .contains("Non-finite")
    );
    assert!(encode(&mut Vec::new(), &m, &token, |_| samples(2)).is_err());
    assert!(encode(&mut Vec::new(), &m, &token, |_| None).is_err());
}

#[test]
fn cancellation_stops_at_the_next_block_and_calibration_alone_has_no_pixels() {
    let mut m = measurement();
    let mut bytes = Vec::new();
    let cancel = AtomicBool::new(false);
    encode(&mut bytes, &m, &cancel, samples).unwrap();
    let mut seen = vec![];
    let result = decode(
        &mut bytes.as_slice(),
        bytes.len() as u64,
        &cancel,
        |i, _, _| {
            seen.push(i);
            cancel.store(true, Ordering::Relaxed);
            Ok(())
        },
    );
    assert!(result.is_err());
    assert_eq!(seen, [0]);
    assert!(encode(&mut Vec::new(), &m, &cancel, samples).is_err());
    m.exposures.fill(None);
    bytes.clear();
    cancel.store(false, Ordering::Relaxed);
    encode(&mut bytes, &m, &cancel, |_| unreachable!()).unwrap();
    let same = decode(
        &mut bytes.as_slice(),
        bytes.len() as u64,
        &cancel,
        |_, _, _| unreachable!(),
    )
    .unwrap();
    assert_eq!(same, m);
}
