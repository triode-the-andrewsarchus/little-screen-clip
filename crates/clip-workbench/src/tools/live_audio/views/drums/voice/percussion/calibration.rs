//! Dry single-event fixtures for comparison with external recordings.
use super::*;

fn render(dir: &std::path::Path, name: &str, b: Build, r: f32, a: f32) {
    let mut p = Kit::default().pieces[ROTO];
    p.set_build(b);
    let mut voice = Voice::new(FIXED, p);
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE as u32,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut file = hound::WavWriter::create(dir.join(format!("{name}.wav")), spec).unwrap();
    let rub = name.starts_with("Rub");
    if !rub {
        voice.hit(p, r, 0.72, a);
    }
    for frame in 0..RATE as usize * 5 {
        if rub && frame < 3 * RATE as usize && frame % 800 == 0 {
            let t = frame as f32 / RATE;
            voice.sweep(p, r, t * 0.88, 0.72, r * b.body[0] * 0.005 * 0.88);
        }
        let [body, attack] = voice.frame(p, 0.);
        file.write_sample(body + attack).unwrap();
    }
    file.finalize().unwrap();
}

#[test]
#[ignore = "write dry percussion WAVs to a new DRUM_RENDER_DIR"]
fn render_percussion_comparisons() {
    let dir = std::path::PathBuf::from(std::env::var_os("DRUM_RENDER_DIR").unwrap());
    std::fs::create_dir(&dir).unwrap();
    for family in FAMILIES {
        let mut b = Build::new(family);
        for zone in 0..family.zones().min(2) {
            let (r, a) = b.point(zone);
            render(&dir, &format!("{family:?}{zone}"), b, r, a);
        }
        if family.zones() == 1 {
            render(&dir, &format!("{family:?}Edge"), b, 0.78, 0.5);
        }
        if family == Cowbell {
            for (name, length, width) in [("Large", 203., 99.), ("Small", 114., 73.)] {
                let mut bell = b;
                bell.body[0] = length;
                bell.body[1] = width;
                render(&dir, &format!("Cowbell{name}"), bell, 0., 0.);
            }
        }
        if family == Gong {
            for inches in [20., 30.] {
                let mut wind = b;
                wind.body[0] = inches * 2.54;
                wind.body[2..5].copy_from_slice(&[1.5, 0., 0.]);
                for mm in [30., 60.] {
                    wind.flumi_mm = mm;
                    render(&dir, &format!("Rub{inches}-{mm}"), wind, 0.59, 0.);
                }
            }
        }
        let notes: &[f32] = match family {
            SteelTongue => &[41., 45., 50., 57., 60., 69.],
            Handpan | WoodTongue => &[45., 48., 53., 57., 60., 62.],
            Xylophone | Vibraphone => &[60., 65., 69., 72.],
            Gong => &[24., 32., 40.],
            _ => &[],
        };
        for &note in notes {
            if family == Gong {
                b = Build::new(Gong);
                b.body[0] = note * 2.54;
                if note < 40. {
                    b.body[2..5].copy_from_slice(&[1.5, 0., 0.]);
                } else {
                    b.body[2..5].copy_from_slice(&[4., 6., 14.]);
                }
                render(&dir, &format!("Gong{note}"), b, 0.42, 0.);
            } else {
                b.body[0] = note;
                let (r, a) = b.point(0);
                render(&dir, &format!("{family:?}N{note}"), b, r, a);
            }
        }
    }
}

#[test]
fn recorded_pitch_and_sustain_landmarks_survive_construction_edits() {
    for (inches, peak) in [(24., 83.), (32., 64.)] {
        let mut b = Build::new(Gong);
        b.body[0] = inches * 2.54;
        b.body[2..5].copy_from_slice(&[1.5, 0., 0.]);
        let (hz, t, _) = b.partial(0);
        assert!((hz - peak).abs() < 5. && t * b.decay_scale() > 20.);
    }
    let d = Build::new(Djembe);
    let (air, _, level) = d.partial(8);
    assert!((59.0..70.).contains(&air) && level > d.partial(0).2);
    let bars = Build::new(Vibraphone);
    assert!(bars.partial(0).1 * bars.decay_scale() > 9.);
    let mut tongue = Build::new(SteelTongue);
    tongue.body[0] = 41.;
    assert!(tongue.partial(18).2 > tongue.partial(0).2);
    assert!((tongue.partial(18).0 - 440.).abs() < 6.);
    tongue.body[0] = 57.;
    assert!(tongue.partial(18).2 < tongue.partial(0).2);
}
