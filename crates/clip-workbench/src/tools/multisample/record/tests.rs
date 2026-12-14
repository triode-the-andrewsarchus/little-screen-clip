//! Exercise the real gate, note owner and capture scheduler without a MIDI
//! connection. Event times are audio frame indices, independent of wall time.
use super::*;
use std::sync::mpsc::{Receiver, channel};

fn injected<'a>(
    plan: &'a Plan,
    progress: &'a Progress,
    clock: Arc<AtomicU32>,
) -> (Recorder<'a>, Receiver<(u32, Vec<u8>)>) {
    let (tx, rx) = channel();
    let note = Note {
        send: Box::new(move |bytes| {
            tx.send((clock.load(Relaxed), bytes.to_vec())).unwrap();
            Ok(())
        }),
        key: 69,
        channel: plan.channel - 1,
        active: false,
    };
    let rec = Recorder {
        plan,
        gate: analysis::Gate::new(plan.rate, &[], plan.threshold, plan.quiet),
        note: Some(note),
        velocity: 93,
        progress,
        frames: 0,
        data: VecDeque::new(),
        peak: 0.,
        training: false,
    };
    (rec, rx)
}

#[test]
fn midi_preroll_and_note_duration_are_in_audio_frames() {
    for rate in [44100, 48000, 96000] {
        let plan = Plan {
            mode: Mode::Midi,
            channel: 16,
            rate,
            hold: 0.5,
            tail: 0.25,
            quiet: 30,
            ..Plan::default()
        };
        let tick = Arc::new(AtomicU32::new(0));
        let progress = Progress::default();
        let (mut rec, rx) = injected(&plan, &progress, tick.clone());
        for frame in 1..=rate {
            tick.store(frame, Relaxed);
            // A continuous tone must end at the hard tail limit even when
            // the envelope never enters the quiet region.
            let x = if frame >= rate / 4 { 0.25 } else { 0. };
            assert_eq!(rec.sample([x, -x]).unwrap(), frame < rate);
        }
        assert_eq!(progress.phase.load(Relaxed), 3);
        drop(rec);
        assert_eq!(
            rx.into_iter().collect::<Vec<_>>(),
            [
                (rate / 4, vec![0x9f, 69, 93]),
                (rate * 3 / 4, vec![0x8f, 69, 0])
            ]
        );
    }
}

#[test]
fn early_exit_releases_only_an_armed_note() {
    let plan = Plan {
        mode: Mode::Midi,
        channel: 2,
        ..Plan::default()
    };
    for frames in [plan.rate / 4 - 1, plan.rate / 4 + 3] {
        let progress = Progress::default();
        let tick = Arc::new(AtomicU32::new(0));
        let (mut rec, rx) = injected(&plan, &progress, tick.clone());
        for i in 1..=frames {
            tick.store(i, Relaxed);
            assert!(rec.sample([0.; 2]).unwrap());
        }
        drop(rec);
        let events = rx.into_iter().collect::<Vec<_>>();
        if frames < plan.rate / 4 {
            assert!(events.is_empty());
        } else {
            assert_eq!(
                events,
                [
                    (plan.rate / 4, vec![0x91, 69, 93]),
                    (frames, vec![0x81, 69, 0])
                ]
            );
        }
    }
}
#[test]
fn no_onset_times_out_and_releases_the_pending_note() {
    let plan = Plan {
        mode: Mode::Midi,
        hold: 3.,
        ..Plan::default()
    };
    let tick = Arc::new(AtomicU32::new(0));
    let progress = Progress::default();
    let (mut rec, rx) = injected(&plan, &progress, tick.clone());
    let deadline = plan.rate / 4 + 2 * plan.rate;
    for frame in 1..=deadline {
        tick.store(frame, Relaxed);
        assert!(rec.sample([0.; 2]).unwrap());
    }
    tick.store(deadline + 1, Relaxed);
    assert!(rec.sample([0.; 2]).is_err());
    assert!(rec.data.len() <= plan.rate as usize / 8);
    drop(rec);
    assert_eq!(
        rx.into_iter().collect::<Vec<_>>(),
        [
            (plan.rate / 4, vec![0x90, 69, 93]),
            (deadline + 1, vec![0x80, 69, 0])
        ]
    );
}
