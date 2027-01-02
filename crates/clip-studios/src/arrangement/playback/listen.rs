//! The same stereo sink and mixer as transport playback, but only one
//! device period plus a short guard packet ahead. The input clock belongs
//! to the MIDI source, independent of UI refresh and the playhead.
use super::{BLOCK, Meter, Mode, Plan, Playback, Renderer, audio_queue, pump, render_block};
use crate::arrangement::{ports::MonitorTap, signal::Arm};
use std::sync::atomic::Ordering;

impl Plan {
    pub(in crate::arrangement) fn input(
        session: std::sync::Arc<clip_timeline::Session>,
        runtime: super::Runtime,
        cursor: f64,
    ) -> Self {
        Self {
            session,
            runtime,
            range: (cursor, cursor),
            repeat: false,
            recording: false,
            include_tails: false,
        }
    }
}

impl Playback {
    pub(in crate::arrangement) fn listen(plan: Plan, arm: Arm, mut tap: MonitorTap) -> Self {
        let rate = plan.session.project.rate.clamp(44100, 48000);
        let clock = Meter::new(&plan.session, 0);
        Self::start(clock, rate, None, move |status, cancel| {
            let period =
                crate::ui_ext::shared_output_period().ok_or("No audio output device available")?;
            let (count, capacity) = buffering(period, rate);
            let (tx, reader) = audio_queue(rate, status.clone(), capacity);
            let mut renderer = input_renderer(&plan, arm, rate, None, cancel)?;
            pump(tx, reader, 0, cancel, || {
                if let Some(update) = status.revision() {
                    let accepted = update.change.is_some_and(|c| renderer.adjust(c));
                    if !accepted && let Some(plan) = update.plan {
                        renderer = input_renderer(&plan, arm, rate, Some(&mut renderer), cancel)?;
                    }
                }
                if !tap.drain(|bytes| renderer.push_input(arm.track, bytes))? {
                    return Ok(None);
                }
                let pos = renderer.frame();
                let block = render_block(&mut renderer, pos, pos + count, &status, cancel)?;
                Ok(Some((block, false)))
            })?;
            status.active.store(false, Ordering::Release);
            Ok(())
        })
    }
}

fn buffering((period, output_rate): (u32, u32), rate: u32) -> (i64, usize) {
    // Rate conversion in the shared sink can consume several source blocks
    // in a single callback. Bound the queue for anomalous driver reports.
    let frames = (u64::from(period) * u64::from(rate))
        .div_ceil(u64::from(output_rate.max(1)))
        .min(8192) as usize;
    let chunk = (frames / 3).clamp(64, BLOCK);
    (chunk as i64, frames.div_ceil(chunk).max(1) + 1)
}

fn input_renderer(
    plan: &Plan,
    arm: Arm,
    rate: u32,
    mut old: Option<&mut Renderer>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Renderer, String> {
    let cursor = plan.range.0;
    let path = plan.session.input_path(arm.track, cursor)?;
    let running = old
        .as_deref_mut()
        .filter(|r| r.same_input(&path, arm.track) && r.audible(arm.track))
        .map(Renderer::take_racks)
        .unwrap_or_default();
    let mut renderer =
        plan.runtime
            .prepare(path, rate, cursor, Mode::Input(arm), running, cancel)?;
    if let Some(old) = old {
        renderer.inherit_input(old, arm.track)?;
    }
    Ok(renderer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clip_timeline::midi::InputMode;
    #[test]
    fn one_output_period_always_fits_without_a_long_lookahead() {
        for (period, output) in [
            (64, 44100),
            (128, 48000),
            (512, 96000),
            (1024, 44100),
            (2048, 48000),
        ] {
            let (chunk, capacity) = buffering((period, output), 48000);
            let frames = (i64::from(period) * 48000).div_euclid(i64::from(output));
            assert!((1..=BLOCK as i64).contains(&chunk));
            let queued = chunk * capacity as i64;
            assert!(queued >= frames + chunk && queued <= frames + 2 * chunk);
        }
    }
    #[test]
    fn stopped_input_renderer_plays_without_editing_or_starting_transport() {
        let studio = crate::arrangement::Studio::blank(".".into());
        let arm = Arm {
            track: studio.doc.project().tracks[1].id,
            mode: InputMode::Lower,
            range: 48,
        };
        let mut r = input_renderer(&studio.plan(), arm, 48000, None, &false.into()).unwrap();
        r.push_input(arm.track, &[0x91, 65, 120]).unwrap();
        let mut out = [[0.; 2]; 256];
        r.read(&mut out, &false.into()).unwrap();
        assert!(out.iter().flatten().any(|&v| v != 0.));
        let mut plan = studio.plan();
        std::sync::Arc::make_mut(&mut plan.session)
            .project
            .track_mut(arm.track)
            .unwrap()
            .pan = -1.;
        r = input_renderer(&plan, arm, 48000, Some(&mut r), &false.into()).unwrap();
        r.read(&mut out, &false.into()).unwrap();
        assert!(out.iter().any(|v| v[0] != 0.));
        assert!(out.iter().all(|v| v[1] == 0.));
        r.push_input(arm.track, &[0x81, 65, 0]).unwrap();
        r.read(&mut out, &false.into()).unwrap();
        assert_eq!(out.last(), Some(&[0., 0.]));
        assert!(!studio.has_unsaved_changes() && studio.player.is_none());
    }
}
