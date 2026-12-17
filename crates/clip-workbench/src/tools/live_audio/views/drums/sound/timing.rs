//! Manual release-mode comparison. Exercise the same iterator as playback,
//! without opening a device or sleeping for an available output buffer.
use super::*;
use rustix::time::{ClockId, clock_gettime};
use std::hash::{DefaultHasher, Hasher};
use std::time::Instant;

const BLOCKS: usize = 2400;

#[derive(Clone, Copy, Debug)]
enum Load {
    Groove,
    Cymbals,
    Kit,
    Formed,
    Adjust,
    Pedal,
    Spill,
}

impl Load {
    fn setup(self) -> Setup {
        let mut state = Setup::default();
        match self {
            Self::Groove => state.play.looping = true,
            Self::Cymbals => state.kit = Kit::preset(8),
            Self::Kit | Self::Formed | Self::Adjust | Self::Pedal | Self::Spill => {
                if matches!(self, Self::Spill) {
                    state.kit.bleed = 1.;
                    for c in &mut state.kit.channels {
                        c.spill.fill(1.);
                    }
                }
                state.kit.present = (1 << N) - 1;
                state.kit.pieces[KICK].buried = true;
                state.kit.pieces[SNARE].offsets[0][2] = 83;
                state.kit.pieces[4].offsets[1][1] = -54;
            }
        }
        state
    }

    fn play(self, engine: &mut Engine, frame: usize) {
        match self {
            Self::Groove => {}
            Self::Cymbals => {
                for id in [HAT, RIDE, CRASH, CHINA, SPLASH, CRASH_2] {
                    assert!(engine.state.kit.has(id));
                    engine.strike(id, 0.86, 0.74);
                }
                engine.strike(
                    if frame.is_multiple_of(90 * CHUNK) {
                        KICK
                    } else {
                        SNARE
                    },
                    0.3,
                    0.75,
                );
            }
            Self::Kit | Self::Formed | Self::Adjust | Self::Pedal | Self::Spill => {
                for id in 0..N {
                    engine.strike(id, if metal(id) { 0.81 } else { 0.35 }, 0.74);
                }
            }
        }
    }
}

/// Deliberately break cyclic symmetry on each sheet, including a
/// heavily perforated bow. No construction job belongs inside a block.
fn worked_kit() -> Plates {
    use super::super::surface::construction::Request;
    use metalwork::{Design, Template::*};
    let mut plates = Plates::default();
    let kit = Load::Kit.setup().kit;
    for (id, template) in [
        (HAT, Clusters),
        (RIDE, Practice),
        (CRASH, Uneven),
        (CRASH_2, Vintage),
        (CHINA, China51),
        (SPLASH, Swiss),
    ] {
        let p = kit.pieces[id];
        let mut d = Design::from_piece(p);
        d.top = template.face();
        d.top.hammer = HandWorked.face().hammer;
        if id == HAT {
            d.bottom = Some(Wave.face());
        }
        let solved = Request::new(id, p, d).solve(&|| false).unwrap();
        plates.set(id, Some(Arc::new(solved)));
    }
    plates
}

/// Supply pedal and microphone motion at 62.5 Hz. Switch whole cached
/// banks on downbeats without moving the solve into the timing interval.
fn control(block: usize, formed: &Plates, empty: &Plates) -> Option<Update> {
    if !block.is_multiple_of(6) {
        return None;
    }
    let plates = if (block / 450).is_multiple_of(2) {
        formed
    } else {
        empty
    };
    let mut setup = Load::Kit.setup();
    setup.kit = plates.voiced(setup.kit);
    setup.kit.pieces[HAT].open = (block as f32 * 0.01).sin() * 0.5 + 0.5;
    setup.kit.pieces[CRASH].azimuth = (block as f32 * 0.375) % 360. - 180.;
    Some(Update {
        message: Message {
            setup,
            action: None,
        },
        plates: (block != 0 && block.is_multiple_of(450)).then(|| plates.clone()),
    })
}

fn measure<const FRAMES: usize>(load: Load, plates: &Plates) -> u64 {
    let blocks = BLOCKS * CHUNK / FRAMES;
    let mut audio = Audio::default();
    let (mut tx, rx) = rtrb::RingBuffer::new(128);
    let empty = Plates::default();
    let mut setup = load.setup();
    setup.kit = plates.voiced(setup.kit);
    let (scope, mut meters) = rtrb::RingBuffer::new(512);
    let (motion, mut snapshots) = rtrb::RingBuffer::new(2048);
    let (trace, mut samples) = rtrb::RingBuffer::new(HIT_SAMPLES * 2);
    let mut stream = Stream {
        replay: None,
        midi: audio.midi.clone(),
        tap: audio.input.connect(),
        trace,
        envelope: Envelope::default(),
        raw_trace: false,
        motion,
        last_motion: None,
        scope,
        frames: 0,
        engine: Engine::new(setup, Default::default()),
        rx,
    };
    stream.engine.install(plates.clone());
    let send = matches!(load, Load::Pedal | Load::Spill).then(|| stream.midi.inject());
    let mut cc = 0;
    let mut times = Vec::with_capacity(blocks);
    let mut hash = DefaultHasher::new();
    let mut cpu_peak = 0f64;
    let mut slowest = (0., 0., 0);
    for block in 0..blocks {
        // 1 kHz CC4, full travel in 127 ms. MIDI device callbacks
        // enqueue ahead of time. Parsing and dispatch are timed.
        if let Some(send) = &send {
            while cc * 48 < (block + 1) * FRAMES {
                send((cc * 48) as u64, [0xb9, 4, (cc % 254).abs_diff(127) as u8]);
                cc += 1;
            }
        }
        if matches!(load, Load::Adjust)
            && let Some(update) = control(block, plates, &empty)
        {
            assert!(tx.push(update).is_ok());
        }
        let cpu = clock_gettime(ClockId::ThreadCPUTime);
        let start = Instant::now();
        let frame = block * FRAMES;
        let next = frame.next_multiple_of(45 * CHUNK);
        let chunk: [[f32; 2]; FRAMES] = std::array::from_fn(|i| {
            if frame + i == next {
                load.play(&mut stream.engine, next);
            }
            stream.next().unwrap()
        });
        let wall = start.elapsed().as_nanos() as f64 / 1000.;
        let cost = clock_gettime(ClockId::ThreadCPUTime) - cpu;
        let micros = cost.tv_sec as f64 * 1e6 + cost.tv_nsec as f64 * 0.001;
        cpu_peak = cpu_peak.max(micros);
        if wall > slowest.0 {
            slowest = (wall, micros, block);
        }
        times.push(wall);
        for sample in chunk.as_flattened() {
            assert!(sample.is_finite());
            hash.write_u32(sample.to_bits());
        }
        while samples.pop().is_ok() {}
        while snapshots.pop().is_ok() {}
        while meters.pop().is_ok() {}
    }
    let mean = times.iter().sum::<f64>() / blocks as f64;
    times.sort_unstable_by(f64::total_cmp);
    let budget = 1e6 * FRAMES as f64 / RATE as f64;
    let late = times.iter().filter(|&&t| t > budget).count();
    let [p50, p99, p999, max] =
        [500, 990, 999, 1000].map(|p| times[(blocks * p).div_ceil(1000) - 1]);
    println!(
        "{load:?} {blocks} x {FRAMES} frames, µs median {p50:.1} p99 {p99:.1} p99.9 {p999:.1} max {max:.1} late {late} PCM {:016x} CPU peak {cpu_peak:.1}, {:.1} in slowest block {} mean {mean:.1}",
        hash.finish(),
        slowest.1,
        slowest.2
    );
    hash.finish()
}

#[test]
#[ignore = "manual render timing, run in release mode with --nocapture"]
fn drum_render_blocks() {
    for load in [Load::Groove, Load::Cymbals, Load::Kit] {
        measure::<CHUNK>(load, &Plates::default());
    }
}

#[test]
#[ignore = "time complete worked-metal playback with --release --nocapture"]
fn drum_render_blocks_with_construction() {
    let plates = worked_kit();
    for load in [Load::Formed, Load::Adjust] {
        measure::<CHUNK>(load, &plates);
    }
}

/// Equal-duration runs. A change of host buffer size must never alter
/// the played notes or move the pedal relative to a sample.
#[test]
#[ignore = "compare host callback sizes with --release --nocapture"]
fn drum_callback_matrix() {
    let solved = worked_kit();
    for load in [Load::Groove, Load::Formed, Load::Pedal, Load::Spill] {
        let expected = measure::<32>(load, &solved);
        assert_eq!(expected, measure::<64>(load, &solved));
        assert_eq!(expected, measure::<128>(load, &solved));
        assert_eq!(expected, measure::<256>(load, &solved));
    }
}
