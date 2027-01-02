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
        brush: Default::default(),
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

#[test]
fn live_master_gain_ramps_without_resetting_the_transport() {
    let mut s = tone_session();
    let gain = |db| {
        Insert::new(Unit::Utility(Utility {
            gain_db: db,
            ..Default::default()
        }))
    };
    s.project.master_effects.entries.push(gain(0.));
    let mut r = Renderer::new(s, 48000, 0.).unwrap();
    let change = |item| Adjustment {
        track: 0,
        slot: 0,
        item,
        source: None,
    };
    let mut out = [[0.; 2]; 512];
    r.read(&mut out, &false.into()).unwrap();
    assert!(!r.adjust(change(gain(f32::NAN))));
    assert!(!r.adjust(change(flat_delay())));
    assert!(r.adjust(change(gain(-12.))));
    assert_eq!(r.frame(), 512);
    r.read(&mut out, &false.into()).unwrap();
    assert!(out[8][0] > 0.45);
    assert!(out[104][0] < 0.25 && out[104][0] > 0.2);
    assert!((out[328][0] - 0.5 * 10f32.powf(-0.6)).abs() < 0.0001);
}

#[test]
fn a_first_live_mapping_and_removal_return_to_the_unmodulated_base() {
    let mut s = tone_session();
    let row = &mut s.project.tracks[0];
    let track = row.id;
    let plain = Insert::new(Unit::Utility(Utility::default()));
    row.effects.entries.push(plain.clone());
    row.effects
        .sources
        .push(Source::Envelope(Default::default()));
    let mut r = Renderer::new(s, 48000, 0.).unwrap();
    let mut mapped = plain.clone();
    mapped.map(0, Target::Amplitude, -1.);
    let mut env = crate::Curve::default();
    env.set(Point::new(0., 1.));
    let mut command = Adjustment {
        track,
        slot: 0,
        item: mapped,
        source: Some((0, Source::Envelope(env))),
    };
    assert!(r.adjust(command.clone()));
    let mut out = [[0.; 2]; 512];
    r.read(&mut out, &false.into()).unwrap();
    assert_eq!(out, [[0.; 2]; 512]);
    command.item = plain;
    command.source = None;
    assert!(r.adjust(command));
    r.read(&mut out, &false.into()).unwrap();
    assert!((out[8][0] - 0.5).abs() < 1e-5);
}

#[test]
fn continuous_eq_drag_keeps_overlap_and_rejects_topology_changes_atomically() {
    for spectral in [false, true] {
        let mut s = tone_session();
        let row = &mut s.project.tracks[0];
        let track = row.id;
        let mut band = Band::new(Shape::Bell, 1500., 0.);
        band.dynamics.spectral = spectral;
        band.dynamics.auto = false;
        band.dynamics.threshold_db = -50.;
        band.dynamics.range_db = -6.;
        band.dynamics.attack_ms = 0.5;
        let change = |b| Adjustment {
            track,
            slot: 0,
            item: Insert::new(Unit::eq([b])),
            source: None,
        };
        row.effects.entries.push(change(band).item);
        let mut r = Renderer::new(s, 48000, 0.).unwrap();
        let mut out = [[0.; 2]; 512];
        for n in 0..36 {
            if n == 10 {
                let mut bad = band;
                bad.dynamics.spectral = !spectral;
                assert!(!r.adjust(change(bad)));
                assert_eq!(
                    r.session.project.tracks[0].effects.entries[0],
                    change(band).item
                );
            }
            if n >= 12 {
                band.hz += 0.5;
                band.gain_db = -6.;
                assert!(r.adjust(change(band)));
            }
            r.read(&mut out, &false.into()).unwrap();
            if n > 9 {
                let peak = out.iter().map(|x| x[0].abs()).fold(0., f32::max);
                assert!(
                    peak > 0.09 && peak < 0.31,
                    "block {n} with spectral {spectral}: {peak}"
                );
                if n > 24 {
                    assert!(peak < 0.17);
                }
            }
        }
    }
}
