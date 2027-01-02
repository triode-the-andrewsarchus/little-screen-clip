use super::{
    super::{Channels, Recording},
    *,
};
use little_clip_core::{BackgroundJobs, jobs::task::Task};
use rodio::cpal::StreamInstant;
use std::sync::mpsc;

fn timestamp() -> InputStreamTimestamp {
    InputStreamTimestamp {
        callback: StreamInstant::new(1, 100_000_000),
        capture: StreamInstant::new(1, 0),
    }
}

fn data(audio: &Audio, channel: usize) -> Vec<f32> {
    let mut values = vec![0.0; audio.frames() as usize];
    audio.read(channel, 0, &mut values).unwrap();
    values
}

#[test]
fn channel_selection_rejects_invalid_indices_and_expands_a_valid_range() {
    assert_eq!(Channels::default().indices().unwrap(), [0]);
    assert_eq!(Channels::Stereo(4, 1).indices().unwrap(), [4, 1]);
    assert_eq!(
        Channels::Range { first: 5, count: 3 }.indices().unwrap(),
        [5, 6, 7]
    );
    assert!(Channels::Stereo(2, 2).indices().is_err());
    assert!(Channels::Range { first: 6, count: 0 }.indices().is_err());
    assert!(
        Channels::Range {
            first: usize::MAX,
            count: 2
        }
        .indices()
        .is_err()
    );
    assert!(Channels::Mono(usize::from(u16::MAX)).indices().is_err());
}

#[test]
fn captured_int_samples_keep_channel_order_and_supply_peaks_and_first_sample_time() {
    let state = Arc::new(State::new(2));
    let (mut input, mut pcm) = buffers(vec![2, 0], 3, 16, 10, &state);
    let started = Instant::now();
    let samples = [16_384i16, 8, i16::MIN, 8192, 10, 0];
    input.push(&samples, timestamp());
    assert!(pcm.drain(&state));
    let status = state.status();
    assert_eq!(status.channels, 2);
    assert_eq!(status.frames, 2);
    assert_eq!(&status.peak[..2], [1.0, 0.5]);
    assert_eq!(&state.status().peak[..2], [0., 0.]);
    let first = status.first_sample.unwrap();
    let delay = Duration::from_millis(100);
    assert!(first >= started - delay);
    assert!(first <= Instant::now() - delay);

    let take = pcm.finish(48_000, &state).unwrap();
    assert_eq!(take.first_sample, first);
    assert!(take.warning.is_none());
    assert_eq!(data(&take.audio, 0), [-1.0, 0.0]);
    assert_eq!(data(&take.audio, 1), [0.5, 0.25]);
}

#[test]
fn crossing_the_memory_limit_retains_the_contiguous_prefix_once() {
    let state = Arc::new(State::new(1));
    let (mut input, mut pcm) = buffers(vec![1], 2, 16, 2, &state);
    input.push(&[0., 0.1, 0., 0.2, 0., 0.3], timestamp());
    assert!(pcm.drain(&state));
    input.push(&[0., 0.4], timestamp());
    assert!(!pcm.drain(&state));
    let take = pcm.finish(48_000, &state).unwrap();
    assert!(take.warning.unwrap().contains("memory limit"));
    assert_eq!(data(&take.audio, 0), [0.1, 0.2]);
}

#[test]
fn queue_overflow_finishes_only_complete_frames_and_never_splices() {
    let state = Arc::new(State::new(3));
    let (mut input, mut pcm) = buffers(vec![0, 1, 2], 3, 5, 10, &state);
    input.push(&[0.1, 0.2, 0.3, 0.5, 0.6, 0.7], timestamp());
    assert!(pcm.drain(&state));
    input.push(&[0.8, 0.9, 1.0], timestamp());
    assert!(!pcm.drain(&state));

    let take = pcm.finish(48_000, &state).unwrap();
    assert!(take.warning.unwrap().contains("could not keep up"));
    assert_eq!(take.audio.channels(), 3);
    assert_eq!(take.audio.frames(), 1);
    assert_eq!(data(&take.audio, 2), [0.3]);
}

#[test]
fn device_failure_keeps_audio_queued_before_shutdown() {
    let state = Arc::new(State::new(1));
    let (mut input, mut pcm) = buffers(vec![0], 1, 4, 10, &state);
    input.push(&[0.1, 0.2, 0.3], timestamp());
    assert!(pcm.drain(&state));
    input.push(&[0.4, 0.5], timestamp());
    state.fail(Fault::Dropout);
    input.push(&[1.0], timestamp());
    assert!(pcm.drain(&state));

    let take = pcm.finish(48_000, &state).unwrap();
    assert!(take.warning.unwrap().contains("dropout"));
    assert_eq!(data(&take.audio, 0), [0.1, 0.2, 0.3, 0.4, 0.5]);
}

#[test]
fn malformed_callback_keeps_complete_frames_and_replaces_nonfinite_samples() {
    let state = Arc::new(State::new(2));
    let (mut input, mut pcm) = buffers(vec![1, 2], 3, 8, 10, &state);
    input.push(&[0.0, f64::INFINITY, f64::NAN, 0.0], timestamp());
    assert!(pcm.drain(&state));
    let take = pcm.finish(48_000, &state).unwrap();
    assert!(take.warning.unwrap().contains("malformed audio"));
    assert_eq!(data(&take.audio, 0), [0.0]);
    assert_eq!(data(&take.audio, 1), [0.0]);
}

#[test]
fn stopping_without_samples_returns_an_error() {
    let state = Arc::new(State::new(1));
    let (mut input, mut pcm) = buffers(vec![0], 1, 4, 10, &state);
    state.stop.store(true, Relaxed);
    input.push(&[0.1], timestamp());
    assert!(!pcm.drain(&state));
    assert_eq!(
        pcm.finish(48_000, &state).err().as_deref(),
        Some("No audio was captured")
    );
}

#[test]
fn stop_delivers_a_take_from_the_worker_once() {
    let jobs = BackgroundJobs::new_named(1, 1, "capture-test");
    let state = Arc::new(State::new(1));
    let worker = Arc::clone(&state);
    let (mut input, mut pcm) = buffers(vec![0], 1, 8, 10, &state);
    let (entered, ready) = mpsc::channel();
    let job = Task::start_unbounded(&jobs, move |_| {
        entered.send(()).unwrap();
        pcm.collect(&worker);
        pcm.drain(&worker);
        pcm.finish(48_000, &worker)
    });
    let mut recording = Recording {
        state,
        job: Some(job),
    };
    input.push(&[0.1, 0.2], timestamp());
    ready.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(recording.poll().is_none());
    recording.stop();

    let deadline = Instant::now() + Duration::from_secs(2);
    let take = loop {
        if let Some(result) = recording.poll() {
            break result.unwrap();
        }
        assert!(Instant::now() < deadline, "worker did not deliver the take");
        thread::sleep(Duration::from_millis(1));
    };
    assert_eq!(data(&take.audio, 0), [0.1, 0.2]);
    assert!(take.warning.is_none());
    assert!(recording.poll().is_none());
}
