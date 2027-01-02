use super::*;
use crate::{
    effects::{
        Insert, Unit, Utility,
        modulation::{Follower, Source, Target},
    },
    equalizer::{Band, Channel, Equalizer, Phase, Shape},
    spectral::{Action, Edit},
};

fn render(s: Session, n: usize, chunk: usize) -> Vec<Frame> {
    let mut r = Renderer::new(s, 48_000, 0.).unwrap();
    let mut out = vec![[0.; 2]; n];
    for block in out.chunks_mut(chunk) {
        r.read(block, &false.into()).unwrap();
    }
    assert_eq!(r.frame(), n as i64);
    out
}

fn flat_delay() -> Insert {
    Insert::new(Unit::Equalizer(Equalizer {
        phase: Phase::LinearShort,
        ..Default::default()
    }))
}

#[test]
fn compensated_fir_on_track_and_master_keeps_sample_automation_and_dry_path_aligned() {
    let mut s = input();
    let other = s.project.add_track(Kind::Bus, "Auxiliary");
    let row = &mut s.project.tracks[0];
    row.sends.push(Send {
        bus: other,
        gain: 1.,
        pre_fader: true,
    });
    row.effects.entries.push(flat_delay());
    let master = &mut s.project.master_effects;
    master.entries.push(flat_delay());
    let mut envelope = crate::Curve {
        shape: crate::Shape::Hold,
        ..Default::default()
    };
    envelope.set(Point::new(0., 0.));
    envelope.set(Point::new(2. / 48_000., 1.));
    master.sources.push(Source::Envelope(envelope));
    let mut insert = Insert::new(Unit::Utility(Utility::default()));
    insert.map(0, Target::Amplitude, -1.);
    master.entries.push(insert);
    let out = render(s, 4, 3);
    for (actual, want) in out.iter().zip([2., 0.5, 0., 0.]) {
        assert!((actual[0] - want).abs() < 1e-5, "{out:?}");
    }
}

#[test]
fn delayed_muted_key_controls_only_its_targets_and_cannot_form_cycles() {
    let mut s = input();
    s.append(
        Audio::planar(48000, vec![vec![0., 0., 1., 1.]]).unwrap(),
        "Ghost key",
        0.,
        None,
    );
    let key = &mut s.project.tracks[1];
    let key_id = key.id;
    key.mute = true;
    key.effects.entries.push(flat_delay());
    let t = &mut s.project.tracks[0];
    let target = t.id;
    t.effects.key = Some(key_id);
    t.effects.sources.push(Source::Follower(Follower {
        external: true,
        attack_ms: 0.05,
        ..Default::default()
    }));
    let mut utility = Insert::new(Unit::Utility(Utility::default()));
    utility.map(0, Target::Amplitude, -1.);
    t.effects.entries.push(utility);
    let out = render(s.clone(), 4, 1);
    // The 0.05 ms attack is still rising on the first nonzero key frame.
    let attack = -(-1_f32 / 2.4).exp_m1();
    let third = (20. * attack.log10() + 42.) / 36. - 1.;
    assert_eq!(out[..2], [[1.; 2], [0.25; 2]]);
    assert!((out[2][0] - third).abs() < 1e-6);
    assert_eq!(out[3], [0.; 2]);
    s.project.tracks[1].effects.key = Some(target);
    assert!(s.validate().is_err());
}

fn tone(freq: f32, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| (std::f32::consts::TAU * freq * i as f32 / 48000.).sin() * 0.5)
        .collect()
}

fn tone_session() -> Session {
    let mut s = Session::new("tone", 48000);
    let samples = tone(1500., 24000);
    s.append(
        Audio::planar(48000, vec![samples.clone(), samples]).unwrap(),
        "Aligned",
        0.,
        None,
    );
    s
}

#[test]
fn dynamic_mid_band_changes_both_channels_equally_and_is_continuous_across_calls() {
    let mut s = tone_session();
    let mut band = Band::new(Shape::Bell, 1500., 0.);
    band.channel = Channel::Mid;
    band.dynamics.range_db = -18.;
    band.dynamics.auto = false;
    band.dynamics.threshold_db = -32.;
    let insert = Insert::new(Unit::eq([band]));
    s.project.tracks[0].effects.entries.push(insert);
    let whole = render(s.clone(), 24000, 512);
    let irregular = render(s, 24000, 133);
    assert_eq!(whole, irregular);
    let max = whole[20000..].iter().map(|x| x[0].abs()).fold(0., f32::max);
    assert!((0.059..0.069).contains(&max), "{max}");
    assert!(whole.iter().all(|f| f[0] == f[1]));
}

#[test]
fn gain_and_removed_audition_use_identical_timing_and_leave_other_regions_alone() {
    let mut s = tone_session();
    let clean = render(s.clone(), 24000, 512);
    s.project.tracks[0].spectral.edits.push(Edit {
        start: 0.125,
        end: 0.375,
        low_hz: 1400.,
        high_hz: 1600.,
        fade_ms: 4.,
        feather_hz: 25.,
        action: Action::Delete,
        enabled: true,
    });
    let result = render(s.clone(), 24000, 203);
    let id = s.project.tracks[0].id;
    let mut r = Renderer::new(s, 48000, 0.).unwrap();
    r.listen_removed(id);
    let mut removed = vec![[0.; 2]; 24000];
    r.read(&mut removed, &false.into()).unwrap();
    assert_eq!(clean[..6000], result[..6000]);
    assert_eq!(clean[18000..], result[18000..]);
    assert!(result[8000..16000].iter().all(|s| s[0].abs() < 0.01));
    for i in 0..24000 {
        assert!((result[i][0] + removed[i][0] - clean[i][0]).abs() < 1e-6);
    }
}

#[test]
fn a_single_oscillator_can_control_two_insert_types_and_bypass_is_exact() {
    let mut s = tone_session();
    let dry = render(s.clone(), 4800, 333);
    let v = &mut s.project.tracks[0].effects;
    v.tremolo();
    let mut eq = Insert::new(Unit::eq([Band::new(Shape::LowShelf, 900., 0.)]));
    eq.map(0, Target::BandGain(0), -9.);
    v.entries.push(eq);
    let irregular = render(s.clone(), 4800, 211);
    assert!(irregular[8][0].abs() < 0.2);
    assert_eq!(irregular, render(s.clone(), 4800, 512));
    s.project.tracks[0].effects.active = false;
    assert_eq!(dry, render(s, 4800, 197));
}
