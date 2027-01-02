use super::*;
use crate::{Audio, PanLaw, Point, Send};

fn input() -> Session {
    let mut s = Session::new("", 48000);
    let source = Audio::planar(48000, vec![vec![1., 0.25, -1., 0.5]]).unwrap();
    s.append(source, "Audio", 0., None);
    s.project.tracks[0].pan_law = PanLaw::Balance;
    s
}
fn mix(s: Session) -> [Frame; 4] {
    let mut frames = [[0.; 2]; 4];
    Renderer::new(s, 48000, 0.)
        .unwrap()
        .read(&mut frames, &false.into())
        .unwrap();
    frames
}
#[test]
fn direct_mapping_faders_reverse_and_non_destructive_split() {
    let mut s = input();
    let id = s.project.tracks[0].clips[0].id;
    s.project.clip_mut(id).unwrap().reverse = true;
    let original = mix(s.clone());
    assert_eq!(original, [[0.5; 2], [-1.; 2], [0.25; 2], [1.; 2]]);
    s.project.split(id, 2. / 48000.).unwrap();
    assert_eq!(mix(s.clone()), original);
    let row = &mut s.project.tracks[0];
    row.pan = 1.;
    row.volume.set(Point::new(0., 0.));
    row.volume.set(Point::new(2. / 48000., 1.));
    assert_eq!(mix(s), [[0.; 2], [0., -0.5], [0., 0.25], [0., 1.]]);
}
#[test]
fn auxiliary_sends_pre_and_post_fader_and_bus_solo() {
    let mut s = input();
    let bus = s.project.add_track(Kind::Bus, "bus");
    let t = &mut s.project.tracks[0];
    t.gain = 0.;
    t.sends.push(Send {
        bus,
        gain: 0.5,
        pre_fader: true,
    });
    s.project.tracks[1].solo = true;
    assert_eq!(mix(s.clone())[0], [0.5; 2]);
    s.project.tracks[0].sends[0].pre_fader = false;
    assert_eq!(mix(s.clone())[0], [0.; 2]);
    s.project.tracks[0].mute = true;
    s.project.tracks[0].sends[0].pre_fader = true;
    assert_eq!(mix(s)[0], [0.; 2]);
}
struct Delay(Frame);
impl Processor for Delay {
    fn latency(&self) -> usize {
        1
    }
    fn process(&mut self, _: i64, frames: &mut [Frame], _: &AtomicBool) -> Result<(), String> {
        for f in frames {
            std::mem::swap(f, &mut self.0);
        }
        Ok(())
    }
}
#[test]
fn latency_aligned_parallel_paths_add_in_phase() {
    let mut s = input();
    let bus = s.project.add_track(Kind::Bus, "delayed");
    s.project.tracks[0].sends.push(Send {
        bus,
        gain: 1.,
        pre_fader: false,
    });
    let mut racks = Racks::new();
    racks.insert(bus, Box::new(Delay([0.; 2])));
    let mut r = Renderer::with_racks(s, 48000, 0., racks).unwrap();
    let mut data = [[0.; 2]; 4];
    r.read(&mut data, &false.into()).unwrap();
    assert_eq!(r.latency(), 1);
    assert_eq!(r.frame(), 4);
    assert_eq!(data, [[2.; 2], [0.5; 2], [-2.; 2], [1.; 2]]);
}

#[test]
fn rate_conversion_is_independent_of_chunk_boundaries() {
    let mut s = input();
    let wave = (0..9000).map(|i| ((i as f32) * 0.1).sin()).collect();
    s.append(
        Audio::planar(44100, vec![wave]).unwrap(),
        "Other",
        1. / 48000.,
        None,
    );
    let mut whole = Renderer::new(s.clone(), 48000, 0.).unwrap();
    let mut split = Renderer::new(s, 48000, 0.).unwrap();
    let mut expected = vec![[0.; 2]; 9600];
    whole.read(&mut expected, &false.into()).unwrap();
    let mut actual = vec![[0.; 2]; 9600];
    for chunk in actual.chunks_mut(211) {
        split.read(chunk, &false.into()).unwrap();
    }
    assert_eq!(actual, expected);
}

#[test]
fn choke_and_velocity_ranges_follow_the_performed_notes() {
    use crate::{Layer, Note};
    let mut s = input();
    let a = *s.media.keys().next().unwrap();
    let p = &mut s.project;
    p.tracks.clear();
    p.add_track(Kind::Instrument, "Rack");
    let mut open = Layer::pad(p.allocate(), a, "Open".into(), 0);
    open.choke = 1;
    let mut shut = Layer::pad(p.allocate(), a, "Closed".into(), 1);
    shut.choke = 1;
    shut.velocity = [1, 64];
    let mut loud = shut.clone();
    loud.id = p.allocate();
    loud.velocity = [65, 127];
    loud.gain = 0.;
    let notes = vec![
        Note::new(p.allocate(), 0., 0.2, 0, 1.),
        Note::new(p.allocate(), 2. / 24000., 0.2, 1, 0.5),
    ];
    let part = &mut p.tracks[0].sequence;
    part.notes = notes;
    part.layers = vec![open, shut, loud];
    assert_eq!(mix(s), [[1.; 2], [0.25; 2], [0.5; 2], [0.125; 2]]);
}
#[test]
fn equal_power_and_balance_are_distinct_at_center() {
    let mut s = input();
    assert_eq!(mix(s.clone())[0], [1.; 2]);
    s.project.tracks[0].pan_law = PanLaw::EqualPower;
    let [l, r] = mix(s.clone())[0];
    assert!((l * l + r * r - 1.).abs() < 1e-6);
    s.project.tracks[0].pan = -1.;
    assert_eq!(mix(s)[0], [1., 0.]);
}

#[test]
fn one_shots_ring_out_but_choked_and_gated_samples_end_early() {
    use crate::{Layer, Note};
    let mut s = input();
    let source = s.project.tracks[0].clips[0].source;
    let p = &mut s.project;
    p.tracks.clear();
    let id = p.add_track(Kind::Instrument, "Kit");
    let n = Note::new(p.allocate(), 0., 1. / 24000., 60, 1.);
    let l = Layer::pad(p.allocate(), source, "test".into(), 60);
    let seq = &mut p.track_mut(id).unwrap().sequence;
    seq.layers.push(l);
    seq.notes.push(n);
    let end = |s: &Session| Renderer::new(s.clone(), 48000, 0.).unwrap().end_frame();
    assert_eq!(end(&s), 4);
    s.project.tracks[0].sequence.layers[0].cents = -1200.;
    assert_eq!(end(&s), 8);
    s.project.tracks[0].sequence.layers[0].one_shot = false;
    assert_eq!(end(&s), 1);
    let seq = &mut s.project.tracks[0].sequence;
    seq.events = vec![
        crate::Event {
            beat: 0.,
            data: vec![0xb0, 64, 127],
        },
        crate::Event {
            beat: 3. / 24000.,
            data: vec![0xb0, 64, 0],
        },
    ];
    let held = mix(s);
    assert!(held[2][0].abs() > 0.1);
    assert_eq!(held[3], [0.; 2]);
}

#[test]
fn direct_seek_into_a_bent_sample_tracks_the_uninterrupted_voice() {
    use crate::{Layer, Note, Tempo};
    let rate = 48000;
    let mut s = Session::new("", rate);
    let p = &mut s.project;
    let src = p.allocate();
    let wave = (0..36000).map(|i| ((i as f32) * 0.04).sin()).collect();
    s.media
        .insert(src, Audio::planar(rate, vec![wave]).unwrap().into());
    p.clock.changes.push(Tempo {
        beat: 0.2,
        bpm: 96.,
    });
    let id = p.add_track(Kind::Instrument, "one");
    let mut note = Note::new(p.allocate(), 0., 0.6, 60, 1.);
    note.pitch.set(Point::new(0., 0.));
    note.pitch.set(Point::new(1., 700.));
    let layer = Layer::pad(p.allocate(), src, "hit".into(), 60);
    let part = &mut p.track_mut(id).unwrap().sequence;
    part.notes.push(note);
    part.layers.push(layer);
    let mut all = Renderer::new(s.clone(), rate, 0.).unwrap();
    let mut output = vec![[0.; 2]; all.end_frame() as usize];
    all.read(&mut output, &false.into()).unwrap();
    assert!(output.len() > 18_000 && output.len() < 36_000);
    for i in [8192, 17408] {
        let mut direct = Renderer::new(s.clone(), rate, i as f64 / rate as f64).unwrap();
        let mut short = [[0.; 2]; BLOCK];
        direct.read(&mut short, &false.into()).unwrap();
        for (a, b) in short.iter().zip(&output[i..]) {
            assert!((a[0] - b[0]).abs() < 5e-4, "{:?} vs {:?}", a, b);
        }
    }
}

#[test]
fn seeking_the_pedalled_part_of_a_pitch_bend_matches_playing_through_the_gate() {
    use crate::{Event, Note};
    let rate = 8000;
    let mut s = Session::new("", rate);
    let p = &mut s.project;
    let id = p.add_track(Kind::Instrument, "Monitor");
    let n = Note::new(p.allocate(), 0., 0.4, 60, 0.75);
    let seq = &mut p.track_mut(id).unwrap().sequence;
    seq.notes.push(n);
    seq.events = vec![
        Event {
            beat: 0.,
            data: vec![0xb0, 64, 127],
        },
        Event {
            beat: 0.6,
            data: vec![0xe0, 0, 96],
        },
        Event {
            beat: 0.9,
            data: vec![0xe0, 0, 32],
        },
        Event {
            beat: 2.,
            data: vec![0xb0, 64, 0],
        },
    ];
    let mut full = Renderer::new(s.clone(), rate, 0.).unwrap();
    let mut data = vec![[0.; 2]; 6000];
    full.read(&mut data, &false.into()).unwrap();
    assert!(data[4800..].iter().any(|x| x[0].abs() > 0.01));
    let mut seek = Renderer::new(s, rate, 4800. / f64::from(rate)).unwrap();
    let mut tail = [[0.; 2]; BLOCK];
    seek.read(&mut tail, &false.into()).unwrap();
    for (a, b) in tail.iter().zip(&data[4800..]) {
        assert!((a[0] - b[0]).abs() < 5e-5, "{a:?} vs {b:?}");
    }
}

#[test]
fn resampling_a_gap_and_a_trim_matches_a_single_native_rate_recording() {
    let input_rate = 48000;
    let output_rate = 44100;
    let pcm = |v| Audio::planar(input_rate, vec![v]).unwrap();
    let mut whole = Session::new("", output_rate);
    let mut source = vec![0.; 6400];
    // A boundary impulse inside the anti-aliasing filter footprint makes
    // resetting the filter or rounding a clip to the output grid audible.
    source[512] = 0.5;
    source[990] = -0.7;
    source[6347] = 0.4;
    whole.append(pcm(source.clone()), "Whole", 0., None);
    let mut cut = Session::new("", output_rate);
    cut.append(
        pcm(source[512..1100].to_vec()),
        "First",
        512. / 48000.,
        None,
    );
    let track = cut.project.tracks[0].id;
    cut.append(
        pcm(source[6347..].to_vec()),
        "Second",
        6347. / 48000.,
        Some(track),
    );
    let render = |session, chunk| {
        let mut render = Renderer::new(session, output_rate, 0.).unwrap();
        let mut out = vec![[0.; 2]; 6100];
        for buf in out.chunks_mut(chunk) {
            render.read(buf, &false.into()).unwrap();
        }
        out
    };
    let expected = render(whole, 512);
    assert!(expected[470][0] > 0.1);
    assert_eq!(render(cut, 19), expected);
}

#[test]
fn logarithmic_gain_rounds_once_and_jumps_on_the_correct_frame() {
    let mut s = input();
    let c = &mut s.project.tracks[0].clips[0];
    c.envelope.points = vec![
        Point::new(0., 0.86296296),
        Point::new(3. / 48000. + 1e-16, 0.65925926),
        Point::new(3. / 48000. + 1e-16, 1.),
    ];
    let a = f64::from(c.envelope.points[0].value);
    let b = f64::from(c.envelope.points[1].value);
    let samples = mix(s);
    assert_eq!(samples[1][0], (0.25 * a * (b / a).powf(1. / 3.)) as f32);
    assert_eq!(samples[2][0], (-a * (b / a).powf(2. / 3.)) as f32);
    assert_eq!(samples[3], [0.5; 2]);
}

#[test]
fn trimmed_pitch_is_cached_by_audible_region_and_envelope_stays_in_source_seconds() {
    struct Pass;
    impl AudacityEngine for Pass {
        fn pitch(
            &mut self,
            _: &crate::Clip,
            _: u32,
            pcm: &[Vec<f32>],
            out: &mut [Vec<f32>],
            _: &AtomicBool,
        ) -> Result<(), String> {
            assert_eq!(pcm[0].len(), 2);
            out[0].copy_from_slice(&pcm[0]);
            Ok(())
        }
        fn finish(&mut self, _: &AtomicBool) -> Result<(), String> {
            Ok(())
        }
    }
    let mut s = input();
    let clip = &mut s.project.tracks[0].clips[0];
    let id = clip.id;
    clip.cents = 507.;
    clip.pitch_mode = crate::PitchMode::Voice;
    s.project.split(id, 2. / 48_000.).unwrap();
    let second = &mut s.project.tracks[0].clips[1];
    second.envelope.set(Point::new(0., 1.));
    second.envelope.set(Point::new(2. / 48_000., 0.5));
    let mut r = Renderer::new(s, 48_000, 0.).unwrap();
    r.use_audacity(Box::new(Pass));
    let mut block = [[0.; 2]; 4];
    r.read(&mut block, &false.into()).unwrap();
    assert_eq!(block, [[1.; 2], [0.25; 2], [-0.5; 2], [0.25; 2]]);
}

mod effects;
