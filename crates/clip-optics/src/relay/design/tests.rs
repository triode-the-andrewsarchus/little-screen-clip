use super::*;

fn plane(n: usize) -> Field {
    Field::generate(Grid::new(n, 0.004, 532.).unwrap(), |_, _| C::from(1.))
}

#[test]
fn a_single_shifted_spot_writes_the_exact_ramp_relative_to_incident_phase() {
    let mut pupil = plane(32);
    let g = pupil.grid();
    for (j, z) in pupil.samples_mut().iter_mut().enumerate() {
        *z = phasor((j % 11) as f64 / 16.);
    }
    let index = 16 + 3 + 32 * (16 - 2);
    let mut target = vec![Some(0.); g.size()];
    target[index] = Some(0.79);
    let sol = design(
        &pupil,
        &target,
        Options::default(),
        &false.into(),
        |_, _| {},
    )
    .unwrap();
    assert_eq!(sol.best, 1);
    assert!((sol.power[index] - 1.).abs() < 1e-12);
    assert!(sol.history[1].intensity_error < 1e-12);
    let x = |j: usize| i32::from(sol.codes[j]) + 16 * ((j % 11) as i32);
    for j in 0..g.size() {
        let k = j as i32;
        assert_eq!(
            (x(j) - x(0) - 8 * (3 * (k % 32) - 2 * (k / 32))).rem_euclid(256),
            0
        );
    }
}

fn ring(n: usize, free: bool) -> Vec<Option<f64>> {
    (0..n * n)
        .map(|k| {
            let [x, y] = [k % n, k / n].map(|i| i as f64 / n as f64 - 0.5);
            let r = x.hypot(y);
            (!free || r < 0.30).then(|| (-((r - 0.16) / 0.027).powi(2)).exp())
        })
        .collect()
}

#[test]
fn a_free_border_trades_power_for_a_better_normalized_ring() {
    let pupil = plane(64);
    let options = Options {
        iterations: 36,
        ..Default::default()
    };
    let run = |free| design(&pupil, &ring(64, free), options, &false.into(), |_, _| {}).unwrap();
    let a = run(false);
    let b = run(true);
    let hard = a.history[a.best];
    let mixed = b.history[b.best];
    assert!(
        (hard.efficiency - 1.).abs() < 1e-12
            && hard.amplitude_error < a.history[0].amplitude_error * 0.3
    );
    assert!(
        mixed.efficiency < 0.95 && mixed.efficiency > 0.05,
        "{mixed:?}"
    );
    assert!(
        mixed.amplitude_error < hard.amplitude_error * 0.5,
        "{hard:?} {mixed:?}"
    );
    let sum: f64 = b.power.iter().sum();
    assert!((sum - 1.).abs() < 1e-12);
}

#[test]
fn design_cancels_between_projections_and_rejects_empty_targets_or_dark_light() {
    let cancelled = AtomicBool::new(false);
    let g = plane(32);
    let mut o = Options::default();
    let run = |field: &Field, target: &[Option<f64>], o: Options| {
        design(field, target, o, &cancelled, |k, _| {
            if k == 2 {
                cancelled.store(true, Ordering::Relaxed);
            }
        })
    };
    let goal = ring(32, false);
    assert!(run(&g, &vec![Some(0.); 1024], o).is_err());
    let dark = Field::generate(g.grid(), |_, _| C::default());
    assert!(run(&dark, &goal, o).is_err());
    assert!(run(&g, &[None], o).is_err());
    o.levels = 3;
    assert!(run(&g, &goal, o).is_err());
    o.levels = 2;
    assert!(run(&g, &goal, o).is_err_and(|e| e.contains("Cancelled")));
}

#[cfg(feature = "image-plates")]
#[test]
fn archived_codes_replay_at_the_correct_nyquist_offset_and_physical_power() {
    use crate::{
        archive::{Drawing, MaskFile},
        mask::plate::{Bitmap, ImageMask},
    };
    let mut pupil = plane(64);
    pupil.multiply(|x, y| phasor(x * 30. + y * 11.) * (0.8 + x));
    let g = pupil.grid();
    let target = ring(g.side(), false);
    let cancel = false.into();
    let o = Options {
        iterations: 7,
        levels: 16,
        ..Default::default()
    };
    let solution = design(&pupil, &target, o, &cancel, |_, _| {}).unwrap();
    assert!(solution.codes.iter().all(|x| x % 16 == 0));
    let layer = Bitmap {
        size: [64; 2],
        mode: ImageMask::PhaseCode,
        delay_nm: 0.,
        plate: Some(solution.plate()),
    };
    let rgba: Vec<_> = solution
        .codes
        .iter()
        .flat_map(|&x| [x, x, x, 255])
        .collect();
    let file = MaskFile {
        drawing: Drawing::new(Default::default(), None),
        image: Some(layer),
    };
    let bytes = file.encode(&rgba, &cancel).unwrap();
    let (decoded, payload) = MaskFile::read(&bytes, &cancel).unwrap();
    let transfer = decoded.image.unwrap().sample(payload, g, &cancel).unwrap();
    let power = pupil.power();
    for (z, h) in pupil.samples_mut().iter_mut().zip(transfer) {
        *z *= h;
    }
    pupil.focal_transform(74.).unwrap();
    let area = pupil.grid().pitch_mm().powi(2);
    assert!((pupil.power() / power - 1.).abs() < 1e-12);
    for (v, desired) in pupil.samples().iter().zip(solution.power) {
        assert!((v.norm_sqr() * area / power - desired).abs() < 3e-14);
    }
}

#[test]
fn a_downstream_plate_adds_its_phase_to_paint_in_all_three_render_paths() {
    use crate::mask::{
        Mask,
        paint::{Ink, Stroke},
    };
    let p = plane(32);
    let g = p.grid();
    let mid = 16 * 32 + 16;
    let mut mask = Mask {
        strokes: vec![Stroke {
            points: vec![[0.; 2]],
            radius_mm: 0.025,
            conjugate: false,
            ink: Ink::Phase,
            phase_deg: 90.,
            ..Default::default()
        }],
        ..Default::default()
    };
    let layer = vec![C::i(); g.size()];
    for (last, expected) in [(false, C::i()), (true, -C::from(1.))] {
        mask.plate_after_paint = last;
        let cancel = false.into();
        let rendered = mask.raster(&p, None, Some(&layer), &cancel).unwrap();
        let fixed = mask.fixed(g, Some(&layer), &cancel).unwrap();
        let mut native = p.clone();
        mask.modulate(&mut native, None, Some(&layer), &cancel)
            .unwrap();
        assert_eq!(rendered.samples(), fixed.samples());
        assert_eq!(native.samples(), fixed.samples());
        assert!((fixed.samples()[mid] - expected).norm() < 1e-12);
        assert_eq!(fixed.samples()[0], C::i());
    }
}
