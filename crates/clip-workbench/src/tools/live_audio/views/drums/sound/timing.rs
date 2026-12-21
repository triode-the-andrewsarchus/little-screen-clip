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
    Room {
        quality: acoustics::Quality,
        modes: bool,
        reflections: bool,
    },
}

impl Load {
    fn setup(self) -> Setup {
        let mut state = Setup::default();
        match self {
            Self::Groove => state.play.looping = true,
            Self::Cymbals => state.kit = Kit::preset(8),
            Self::Kit
            | Self::Formed
            | Self::Adjust
            | Self::Pedal
            | Self::Spill
            | Self::Room { .. } => {
                if let Self::Room {
                    quality,
                    modes,
                    reflections,
                } = self
                {
                    let t = &mut state.kit.space.treatment;
                    t.quality = quality;
                    t.modes = modes;
                    t.reflected_coupling = reflections;
                }
                if matches!(self, Self::Spill | Self::Room { .. }) {
                    state.kit.bleed = 1.;
                    for c in &mut state.kit.channels {
                        c.spill.fill(1.);
                    }
                }
                state.kit.present = (1 << FIXED) - 1;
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
            Self::Kit
            | Self::Formed
            | Self::Adjust
            | Self::Pedal
            | Self::Spill
            | Self::Room { .. } => {
                for id in 0..FIXED {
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
fn control(
    cache: &mut scene::Cache,
    block: usize,
    formed: &Plates,
    empty: &Plates,
) -> Option<Update> {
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
        banks: {
            let before = if block != 0 && block.is_multiple_of(450) {
                if plates == formed { empty } else { formed }
            } else {
                plates
            };
            cache.update(&setup, before, plates)
        },
    })
}

struct Rig {
    stream: Stream,
    retired: rtrb::Consumer<Banks>,
    tx: rtrb::Producer<Update>,
    meters: rtrb::Consumer<MeterFrame>,
    snapshots: rtrb::Consumer<Snapshot>,
    samples: rtrb::Consumer<Trace>,
}

impl Rig {
    fn new(load: Load, plates: &Plates) -> Self {
        let (tx, rx) = rtrb::RingBuffer::new(exchange::QUEUE);
        let (recycle, retired) = rtrb::RingBuffer::new(exchange::QUEUE + 1);
        let mut setup = load.setup();
        setup.kit = plates.voiced(setup.kit);
        let (scope, meters) = rtrb::RingBuffer::new(512);
        let (motion, snapshots) = rtrb::RingBuffer::new(2048);
        let (trace, samples) = rtrb::RingBuffer::new(HIT_SAMPLES * 2);
        let mut stream = Stream {
            replay: None,
            midi: Default::default(),
            tap: super::super::take::Input::default().connect(),
            trace,
            envelope: Envelope::default(),
            raw_trace: false,
            motion,
            last_motion: None,
            scope,
            frames: 0,
            engine: Engine::new(setup, Default::default()),
            rx,
            recycle,
        };
        stream.engine.install(plates.clone());
        Self {
            stream,
            retired,
            tx,
            meters,
            snapshots,
            samples,
        }
    }
}

#[test]
fn recalls_recycle_retired_banks_without_losing_the_pending_play_command() {
    use super::super::surface::construction::Request;
    let empty = Plates::default();
    let mut solved = empty.clone();
    let mut rig = Rig::new(Load::Kit, &empty);
    let mut setup = rig.stream.engine.state;
    let p = setup.kit.pieces[CRASH];
    let design = metalwork::Design::from_piece(p);
    let s = Request::new(CRASH, p, design).solve(&|| false).unwrap();
    solved.set(CRASH, Some(Arc::new(s)));
    for i in 0..exchange::QUEUE + 2 {
        let (before, after) = if i % 2 == 0 {
            (&empty, &solved)
        } else {
            (&solved, &empty)
        };
        let action = (i == exchange::QUEUE + 1).then_some(Action::Hit(CRASH, 0.8, 0.7));
        setup.play.looping = false;
        let update = Update {
            message: Message { setup, action },
            banks: Some(Banks::prepare(
                &setup.kit,
                before,
                after,
                &Geometry::new(&setup.kit),
            )),
        };
        assert!(rig.tx.push(update).is_ok());
        rig.stream.next().unwrap();
    }
    assert!(rig.stream.recycle.is_full());
    assert_eq!(rig.stream.engine.voices[CRASH].serial, 0);
    assert!(rig.retired.pop().is_ok());
    rig.stream.next().unwrap();
    let v = &rig.stream.engine.voices[CRASH];
    assert!(v.construction.is_none());
    assert_eq!(v.serial, 1);
    assert!(rig.stream.rx.is_empty());
}

#[test]
fn midi_burst_and_grid_replay_match_a_live_stream_at_the_original_sample_offsets() {
    let mut rig = Rig::new(Load::Groove, &Plates::default());
    let stream = &mut rig.stream;
    stream.engine.state.play.feel = 0.;
    let send = stream.midi.inject();
    for (frame, bytes) in [
        (0, [0x99, 38, 107]),
        (0, [0xb9, 4, 31]),
        (0, [0x99, 49, 114]),
        (0, [0x99, 51, 122]),
        (7, [0x99, 50, 89]),
        (27, [0xa9, 49, 36]),
        (29, [0xb9, 4, 127]),
        (29, [0x99, 44, 69]),
        (31, [0x99, 38, 74]),
        (405, [0xa9, 49, 0]),
    ] {
        send(frame, bytes);
    }
    let mut take = vec![stream.engine.contacts.initial];
    let audio: Vec<_> = (0..3200)
        .map(|frame| {
            let out = stream.next().unwrap();
            let contacts = &stream.engine.contacts;
            assert!(!contacts.incomplete);
            take.extend(contacts.events.iter().map(|g| {
                let mut event = *g;
                event.frame = frame;
                event
            }));
            out
        })
        .collect();
    assert!(take.iter().filter(|e| e.frame == 0 && e.struck()).count() >= 5);
    for expected in [7, 27, 29, 31, 405] {
        assert!(
            take.iter().any(|e| e.frame == expected),
            "lost input at sample {expected}"
        );
    }
    let position = Arc::new(std::sync::atomic::AtomicUsize::default());
    let mut replay = Replay::new(&take, 0..audio.len(), position.clone());
    let mut clean = Engine::new(Setup::default(), Default::default());
    for (i, output) in audio.into_iter().enumerate() {
        replay.advance(&mut clean, None);
        assert_eq!(clean.frame(), output, "frame {i}");
    }
}

fn measure<const FRAMES: usize>(load: Load, plates: &Plates) -> u64 {
    let blocks = BLOCKS * CHUNK / FRAMES;
    let empty = Plates::default();
    let Rig {
        mut stream,
        mut retired,
        mut tx,
        mut meters,
        mut snapshots,
        mut samples,
    } = Rig::new(load, plates);
    let mut cache = scene::Cache::with_plates(&stream.engine.state, plates);
    let send =
        matches!(load, Load::Pedal | Load::Spill | Load::Room { .. }).then(|| stream.midi.inject());
    let mut cc = 0;
    let mut times = Vec::with_capacity(blocks);
    let mut hash = DefaultHasher::new();
    let mut cpu_peak = 0f64;
    let mut samples_cpu = Vec::with_capacity(blocks);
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
            && let Some(update) = control(&mut cache, block, plates, &empty)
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
        samples_cpu.push((micros, block));
        times.push(wall);
        for sample in chunk.as_flattened() {
            assert!(sample.is_finite());
            hash.write_u32(sample.to_bits());
        }
        while retired.pop().is_ok() {}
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
    samples_cpu.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    let top = &samples_cpu[..20];
    let strikes = top
        .iter()
        .filter(|(_, b)| (b * FRAMES).is_multiple_of(45 * CHUNK))
        .count();
    let attack = top
        .iter()
        .filter(|(_, b)| (b * FRAMES) % (45 * CHUNK) < 4 * CHUNK)
        .count();
    println!(
        "CPU peak block {} · slowest 20 CPU blocks · {strikes} at grid strike · {attack} in first 512 frames of grid · CPU late {}",
        top[0].1,
        samples_cpu.iter().filter(|(us, _)| *us > budget).count()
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

// The fingerprint must agree across hosts with different callback sizes.
fn matrix(load: Load, solved: &Plates) {
    let expected = measure::<32>(load, solved);
    assert_eq!(expected, measure::<64>(load, solved));
    assert_eq!(expected, measure::<128>(load, solved));
    assert_eq!(expected, measure::<256>(load, solved));
}

#[test]
#[ignore = "compare host callback sizes with --release --nocapture"]
fn drum_callback_matrix() {
    let solved = worked_kit();
    for load in [Load::Groove, Load::Formed, Load::Pedal, Load::Spill] {
        matrix(load, &solved);
    }
}

/// Keep the exact same strikes, solved plates, 1 kHz pedal traffic and
/// maximum bleed while changing only acoustic quality.
#[test]
#[ignore = "compare physical room costs with --release --nocapture"]
fn drum_room_matrix() {
    use acoustics::Quality::*;
    let solved = worked_kit();
    for (quality, modes, reflections) in [
        (Direct, false, false),
        (Live, true, false),
        (Studio, false, false),
        (Studio, true, false),
        (Studio, true, true),
        (Detailed, false, false),
        (Detailed, true, false),
        (Detailed, true, true),
    ] {
        matrix(
            Load::Room {
                quality,
                modes,
                reflections,
            },
            &solved,
        );
    }
}
