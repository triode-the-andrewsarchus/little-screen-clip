use super::*;
#[test]
fn match_reduces_only_hotter_mic_and_gates_silence() {
    let mut m = Match::new(48000);
    for _ in 0..240000 {
        m.apply(&mut [0.8, 0.2], true);
    }
    assert!((m.trim[0] - 0.25).abs() < 0.005);
    assert_eq!(m.trim[1], 1.);
    let mut m = Match::new(48000);
    for _ in 0..96000 {
        m.apply(&mut [0., 0.8], true);
    }
    assert_eq!(m.trim, [1.; 2]);
}
#[test]
fn pedal_send_uses_dry_while_recording_uses_returns_and_monitor_is_muted() {
    let mut rig = Rig::new(
        Route::Instrument,
        ["L", "R", "DI", "", "", "send"],
        48000,
        &Signal {
            send: HALF_DB,
            ..Default::default()
        },
    );
    let samples = rig.run([0.1, 0.7, 0.8], 512);
    let (f, outputs) = samples[511];
    assert!((outputs[2] - 0.4).abs() < 0.001);
    assert!(samples.iter().all(|(_, o)| o[..2] == [0., 0.]));
    assert_eq!(f.audio, [0.1, 0.7]);
    assert_eq!(f.dry, 0.8);
}

struct Rig {
    engine: Engine,
    rx: rtrb::Consumer<Frame>,
}
impl Rig {
    fn new(route: Route, ports: [&str; 6], rate: u32, s: &Signal) -> Self {
        let controls = Arc::new(Controls::default());
        s.publish(&controls);
        let (tx, rx) = rtrb::RingBuffer::new(2048);
        let engine = Engine::new(
            route,
            &ports.map(String::from),
            rate,
            Chain::default(),
            controls,
            tx,
        );
        Self { engine, rx }
    }
    fn run(&mut self, input: [f32; 3], n: usize) -> Vec<(Frame, [f32; 3])> {
        let samples = input.map(|v| vec![v; n]);
        let [mut l, mut r, mut send] = [(); 3].map(|_| vec![f32::NAN; n]);
        self.engine.process(
            samples.each_ref().map(Vec::as_slice),
            [&mut l, &mut r, &mut send],
            n,
        );
        (0..n)
            .map(|i| (self.rx.pop().unwrap(), [l[i], r[i], send[i]]))
            .collect()
    }
}
const HALF_DB: f32 = -6.020_6;

#[test]
fn single_mic_uses_its_own_gain_and_meter_before_duplication() {
    let signal = Signal {
        mic: [HALF_DB, -HALF_DB],
        matching: true,
        ..Default::default()
    };
    for (ports, expected, mono) in [
        (["L", "", "", "", "", ""], [0.125, 0.], 0.125),
        (["", "R", "", "", "", ""], [0., -0.25], -0.25),
    ] {
        let mut rig = Rig::new(Route::Mic, ports, 48000, &signal);
        let (f, outputs) = rig.run([0.25, -0.125, 0.8], 1)[0];
        assert!(f.audio.iter().all(|x| (x - mono).abs() < 1e-6));
        assert!(
            f.stages
                .mic
                .iter()
                .zip(expected)
                .all(|(x, e)| (x - e).abs() < 1e-6)
        );
        assert_eq!(f.dry, f.audio[0]);
        assert_eq!(f.trim, [1.; 2]);
        assert_eq!(outputs, [0.; 3]);
    }
}

#[test]
fn di_is_dual_mono_when_no_hardware_is_attached() {
    let mut rig = Rig::new(
        Route::Instrument,
        ["", "", "DI", "", "", ""],
        48000,
        &Signal {
            instrument: HALF_DB,
            monitor: true,
            ..Default::default()
        },
    );
    let (f, outputs) = rig.run([0.9, 0.3, -0.8], 512)[511];
    assert_eq!(f.audio, [-0.4; 2]);
    assert_eq!(f.dry, -0.4);
    assert_eq!(f.stages.instrument, -0.4);
    assert_eq!(f.stages.returns, [0.; 2]);
    assert_eq!(outputs, [0.; 3]);
}

#[test]
fn hardware_bypass_fades_send_and_mono_return_at_the_device_rate() {
    for rate in [44100, 48000, 96000] {
        let len = rate as usize * 6 / 1000;
        let mut signal = Signal {
            fx_bypass: true,
            returns: [0., HALF_DB],
            send: 0.,
            ..Default::default()
        };
        let mut rig = Rig::new(
            Route::Instrument,
            ["", "R", "DI", "", "", "send"],
            rate,
            &signal,
        );
        let inputs = [-0.8, 0.5, 0.75];
        let (dry, out) = rig.run(inputs, 1)[0];
        assert_eq!(dry.audio, [0.75; 2]);
        assert_eq!(out, [0.; 3]);
        for bypass in [false, true] {
            signal.fx_bypass = bypass;
            signal.publish(&rig.engine.controls);
            let mut stream = rig.run(inputs, 63);
            stream.extend(rig.run(inputs, len - 63));
            for (i, (f, output)) in stream.iter().enumerate() {
                let progress = (i + 1) as f32 / len as f32;
                let wet = if bypass { 1. - progress } else { progress };
                assert_eq!(f.dry, 0.75);
                assert_eq!(f.stages.returns, [0., 0.25]);
                assert!((f.audio[0] - (0.75 - 0.5 * wet)).abs() < 1e-5);
                assert_eq!(f.audio[0], f.audio[1]);
                assert!((output[2] - 0.75 * wet).abs() < 1e-5);
                assert_eq!(f.stages.send, output[2]);
            }
            assert_eq!(stream[len - 1].1[2], if bypass { 0. } else { 0.75 });
        }
    }
}

#[test]
fn interrupted_master_ramps_are_continuous_and_monitor_is_independent() {
    let mut s = Signal {
        monitor: true,
        level: HALF_DB,
        ..Default::default()
    };
    let mut rig = Rig::new(Route::Mic, ["L", "R", "", "a", "b", ""], 48000, &s);
    let input = [-0.5, 0.25, 0.];
    let (f, out) = rig.run(input, 300)[299];
    assert_eq!(f.audio, [-0.5, 0.25]);
    assert_eq!(out, [-0.25, 0.125, 0.]);
    s.master = HALF_DB;
    s.publish(&rig.engine.controls);
    let midpoint = rig.run(input, 144)[143].0.audio[0];
    assert!((midpoint + 0.375).abs() < 1e-5);
    s.master = 0.;
    s.monitor = false;
    s.publish(&rig.engine.controls);
    let tail = rig.run(input, 288);
    assert!((tail[0].0.audio[0] - midpoint).abs() < 0.001);
    assert_eq!(tail[287].0.audio, [-0.5, 0.25]);
    assert_eq!(tail[287].1, [0.; 3]);
}

#[test]
fn physical_output_clips_but_float_recording_and_meters_retain_overload() {
    let s = Signal {
        monitor: true,
        level: 0.,
        send: 0.,
        instrument: -HALF_DB,
        master: -HALF_DB,
        ..Default::default()
    };
    let mut rig = Rig::new(
        Route::Instrument,
        ["L", "R", "DI", "a", "b", "send"],
        48000,
        &s,
    );
    let (f, out) = rig.run([0.75, -0.75, 1.], 480)[479];
    assert_eq!(out, [1., -1., 1.]);
    assert!((f.audio[0] - 1.5).abs() < 1e-6);
    assert_eq!(f.audio[0], -f.audio[1]);
    assert_eq!(f.stages.monitor, f.audio);
    assert!((f.stages.send - 2.).abs() < 1e-6);
    let (f, out) = rig.run([f32::INFINITY, f32::NAN, f32::NEG_INFINITY], 1)[0];
    assert_eq!(out, [0.; 3]);
    assert_eq!(f.audio, [0.; 2]);
}

#[test]
fn generator_routes_each_noise_color_through_the_selected_filter_and_restarts_cleanly() {
    use little_clip_core::engineering::analysis::FilterChain;
    let rate = 48_000;
    let samples = |settings: noise::Noise| {
        let signal = Signal {
            wave: NOISE,
            noise: settings,
            ..Signal::default()
        };
        let mut rig = Rig::new(Route::Tone, [""; 6], rate, &signal);
        let mut run = || {
            rig.engine.controls.restart.store(true, Relaxed);
            [193, 512, 129, 441]
                .into_iter()
                .flat_map(|n| rig.run([0.; 3], n))
                .map(|(frame, output)| {
                    assert_eq!(output, [0.; 3]);
                    assert_eq!(frame.audio, [frame.dry; 2]);
                    frame.dry
                })
                .collect::<Vec<_>>()
        };
        let first = run();
        assert_eq!(first, run());
        first
    };
    let sources = [0, 1, 2].map(|color| {
        samples(noise::Noise {
            color,
            ..Default::default()
        })
    });
    assert_ne!(sources[0], sources[1]);
    assert_ne!(sources[1], sources[2]);
    for (color, dry) in sources.iter().enumerate() {
        for mode in 1..noise::FILTERS.len() {
            let settings = noise::Noise {
                color,
                mode,
                hz: 730.,
                q: 1.8,
            };
            let mut expected = dry.clone();
            FilterChain::new(rate.into(), settings.stage().as_slice())
                .unwrap()
                .process(&mut expected);
            assert_eq!(samples(settings), expected);
        }
    }
}

#[test]
fn feedback_latches_both_monitors_without_silencing_recording_or_reopening_on_reset() {
    let mut signal = Signal {
        monitor: true,
        ..Signal::default()
    };
    let mut rig = Rig::new(Route::Mic, ["L", "R", "", "a", "b", ""], 48000, &signal);
    let controls = rig.engine.controls.clone();
    let mut heard = false;
    for block in 0..30 {
        let mut r = [0.; 256];
        let mut l = [0.; 256];
        let wave: [f32; 256] = std::array::from_fn(|i| {
            let t = (i + block * 256) as f32 / 48000.;
            0.014 * 2f32.powf(t * 28.) * (std::f32::consts::TAU * 975. * t).sin()
        });
        rig.engine
            .process([&[0.01; 256], &wave, &[]], [&mut l, &mut r, &mut []], 256);
        for i in 0..256 {
            let frame = rig.rx.pop().unwrap();
            assert_eq!(frame.stages.monitor, [l[i], r[i]]);
            assert_eq!(frame.audio, [0.01, wave[i]]);
            heard |= l[i] > 0.;
        }
        if controls.feedback_hz.load(Relaxed) != 0 {
            assert_eq!([l[255], r[255]], [0.; 2]);
            break;
        }
    }
    assert!(heard);
    assert!(controls.feedback_hz.load(Relaxed).abs_diff(975) < 24);
    signal.publish(&controls);
    assert!(
        rig.run([0.4, 0.5, 0.], 32)
            .iter()
            .all(|(f, o)| f.audio == [0.4, 0.5] && o[..2] == [0., 0.])
    );
    signal.monitor = false;
    signal.publish(&controls);
    controls
        .feedback_hz
        .store(0, std::sync::atomic::Ordering::Release);
    assert!(
        rig.run([0.4, 0.5, 0.], 64)
            .iter()
            .all(|(_, o)| o[..2] == [0., 0.])
    );
    signal.monitor = true;
    signal.publish(&controls);
    assert!(rig.run([0.4, 0.5, 0.], 512)[511].1[1] > 0.);
}

#[test]
fn guard_detects_growth_on_either_channel_and_a_sustained_full_scale_tone() {
    for rate in [44100, 48000, 88200, 96000] {
        let mut guard = feedback::Guard::new(rate);
        for (channel, hz) in [(0, 175.), (1, 997.5), (0, 3891.), (1, 7950.)] {
            guard.reset();
            let detected = (0..rate * 16 / 100).find_map(|i| {
                let t = i as f32 / rate as f32;
                let mut frame = [0.; 2];
                frame[channel] =
                    0.014 * 2f32.powf(t * 28.) * (std::f32::consts::TAU * t * hz).sin();
                guard.sample(frame)
            });
            assert!(
                detected.is_some_and(|f| (f as f32 - hz).abs() < 25.),
                "{rate} Hz, {hz} tone: {detected:?}"
            );
        }
        guard.reset();
        assert!((0..rate / 5).any(|i| guard.sample([(i as f32 * 0.25).sin(), 0.]).is_some()));
    }
}

#[test]
fn guard_leaves_steady_notes_noise_short_bursts_and_sweeps_alone() {
    let mut guard = feedback::Guard::new(48000);
    let mut random = 1u32;
    for i in 0..96000 {
        let t = i as f32 / 48000.;
        random = random.wrapping_mul(1664525).wrapping_add(1013904223);
        let right = match i {
            0..=1023 => (i as f32 * 0.3).sin(),
            1024..=48000 => random as i32 as f32 / i32::MAX as f32 * 0.8,
            _ => 0.5 * (std::f32::consts::TAU * 2400. * t * t).sin(),
        };
        let steady = 0.5 * (std::f32::consts::TAU * 440. * t).sin();
        assert_eq!(guard.sample([steady, right]), None);
    }
}
