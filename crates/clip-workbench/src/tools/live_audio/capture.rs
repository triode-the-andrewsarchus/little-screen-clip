//! Receive-only access to named PipeWire audio channels for the sampler.
//! Call on the sampler's control worker. The consumer is never invoked on
//! the real-time thread and cannot delay graph teardown once it returns.
use super::{
    Setup,
    backend::Graph,
    effects::Chain,
    engine::{Controls, Engine},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// Exact aliases of audio sources. Does not register a node or link ports.
pub fn ports() -> Result<Vec<String>, String> {
    let [sources, _] = Graph::new()?.ports();
    Ok(sources)
}
fn setup(left: &str, right: Option<&str>, rate: u32) -> Result<Setup, String> {
    if !(8000..=384000).contains(&rate) {
        return Err(format!("Unsupported capture rate {rate} Hz"));
    }
    if left.trim().is_empty() || right.is_some_and(|s| s.trim().is_empty()) {
        return Err("Each requested capture channel needs a port".into());
    }
    let mut setup = Setup {
        rate,
        ..Default::default()
    };
    setup.ports[0] = left.to_owned();
    if let Some(right) = right {
        setup.ports[1] = right.to_owned();
    }
    Ok(setup)
}
/// Stream mono duplicated to both channels, or two unprocessed input ports.
/// Returns after consumer completion or cancellation. A discontinuity or
/// graph sample-rate change invalidates the take and returns an error.
pub fn run(
    left: &str,
    right: Option<&str>,
    rate: u32,
    cancel: &AtomicBool,
    mut consume: impl FnMut([f32; 2]) -> bool,
) -> Result<(), String> {
    if cancel.load(Relaxed) {
        return Ok(());
    }
    let setup = setup(left, right, rate)?;
    let targets = setup.targets()?;
    let controls = Arc::new(Controls::default());
    let (producer, mut frames) = rtrb::RingBuffer::new(rate as usize * 2);
    let engine = Engine::new(
        setup.route,
        &targets,
        rate,
        Chain::default(),
        controls.clone(),
        producer,
    );
    let mut graph = Graph::new()?;
    if cancel.load(Relaxed) {
        return Ok(());
    }
    graph.start(engine, &targets)?;
    let mut last = Instant::now();
    while !cancel.load(Relaxed) {
        graph.poll()?;
        validate(&controls, rate)?;
        if frames.is_empty() {
            if last.elapsed() > Duration::from_secs(3) {
                return Err("No frames from the selected PipeWire input".into());
            }
            continue;
        }
        last = Instant::now();
        for _ in 0..frames.slots() {
            let Ok(frame) = frames.pop() else {
                break;
            };
            if cancel.load(Relaxed) || !consume(frame.audio) {
                return validate(&controls, rate);
            }
        }
    }
    Ok(())
}
fn validate(c: &Controls, rate: u32) -> Result<(), String> {
    let actual = c.actual_rate.load(Relaxed);
    if actual != 0 && actual != rate {
        return Err(format!(
            "PipeWire is at {actual} Hz, capture requires {rate} Hz"
        ));
    }
    if c.failed.load(Relaxed) {
        return Err("PipeWire capture callback failed".into());
    }
    let lost = c.dropped.load(Relaxed);
    if lost > 0 {
        return Err(format!(
            "Capture queue overflowed and lost {lost} frames. Retry the take."
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_registers_inputs_and_rejects_alias_collisions() {
        for right in [None, Some("right")] {
            let s = setup("left", right, 48000).unwrap();
            let t = s.targets().unwrap();
            assert_eq!(t[0], "left");
            assert_eq!(t[1], right.unwrap_or_default());
            assert!(t[2..].iter().all(String::is_empty));
        }
        assert!(
            setup("left", Some("left"), 48000)
                .unwrap()
                .targets()
                .is_err()
        );
        assert!(setup("left", None, 0).is_err());
        assert!(setup("  ", Some("right"), 48000).is_err());
        assert!(setup("left", Some("  "), 48000).is_err());
    }
    #[test]
    fn sample_rate_mismatch_and_overflow_invalidate_take() {
        let c = Controls::default();
        c.actual_rate.store(44100, Relaxed);
        assert!(validate(&c, 48000).is_err());
        c.dropped.store(10, Relaxed);
        assert!(validate(&c, 44100).is_err());
        run("left", None, 44100, &AtomicBool::new(true), |_| {
            panic!("cancelled")
        })
        .unwrap();
    }
}
