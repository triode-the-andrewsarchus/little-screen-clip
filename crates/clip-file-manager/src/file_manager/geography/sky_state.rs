//! Sky assets, scene caching, and animated time transitions.

use super::{
    gpu, sky, solar,
    timeline::{self, interpolate_instant},
};
use crate::file_manager::geography_downloader::asset_workers;
use chrono::{DateTime, Utc};
use little_clip_core::jobs::task::Task;
use std::{
    path::Path,
    sync::{Arc, atomic::Ordering},
};

pub(super) struct SkyState {
    pub(super) assets: Option<Arc<sky::Assets>>,
    job: Option<Task<Option<Result<sky::Assets, String>>>>,
    last: Option<(DateTime<Utc>, Option<sky::Scene>)>,
    transition: Option<SceneTransition>,
    pub(super) visible: bool,
    pub(super) readable: bool,
    pub(super) constellations: bool,
    pub(super) lighting: bool,
    pub(super) magnetic: std::collections::BTreeMap<solar::Id, solar::magnetic::Layers>,
    pub(super) error: Option<String>,
}

const SCENE_TRANSITION_SECONDS: f64 = 0.1;

struct SceneTransition {
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    started_at: f64,
}

impl SceneTransition {
    fn at(&self, now: f64) -> DateTime<Utc> {
        let t = ((now - self.started_at) / SCENE_TRANSITION_SECONDS).clamp(0.0, 1.0);
        interpolate_instant(self.from, self.to, t * t * (3.0 - 2.0 * t))
    }
}

impl SkyState {
    pub(super) fn magnetic_layers(&self, id: solar::Id) -> solar::magnetic::Layers {
        self.magnetic.get(&id).copied().unwrap_or_default()
    }

    pub(super) fn is_loading(&self) -> bool {
        self.job.is_some()
    }

    pub(super) fn scene(&self) -> Option<&sky::Scene> {
        self.last.as_ref().and_then(|(_, scene)| scene.as_ref())
    }

    pub(super) fn new() -> Self {
        Self {
            assets: None,
            job: None,
            last: None,
            transition: None,
            visible: true,
            readable: true,
            constellations: false,
            lighting: true,
            magnetic: Default::default(),
            error: None,
        }
    }

    pub(super) fn reload(&mut self, root: &Path) {
        let root = root.to_owned();
        self.job = Some(Task::start_unbounded(asset_workers(), move |cancel| {
            if cancel.load(Ordering::Relaxed)
                || !root.join(sky::DIRECTORY).join(sky::KERNEL).is_file()
            {
                return None;
            }
            Some(sky::Assets::load(&root))
        }));
    }

    pub(super) fn poll(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else { return };
        if let Some(result) = job.poll() {
            self.job = None;
            self.last = None;
            self.transition = None;
            match result {
                Ok(Some(Ok(assets))) => {
                    self.assets = Some(Arc::new(assets));
                    self.error = None;
                }
                Ok(Some(Err(error))) => self.error = Some(error),
                Ok(None) => {
                    self.assets = None;
                    self.error = None;
                }
                Err(little_clip_core::JobError::QueueFull) => {}
                Err(error) => self.error = Some(error.to_string()),
            }
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }
    }

    fn at(&mut self, time: DateTime<Utc>) -> Option<sky::Scene> {
        let assets = self.assets.as_ref()?;
        if let Some((last, scene)) = &self.last
            && *last == time
        {
            return scene.clone();
        }
        let scene = assets.at(time).or_else(|| assets.estimate(time));
        self.last = Some((time, scene.clone()));
        scene
    }

    pub(super) fn prepare_frame(
        &mut self,
        frame: &mut gpu::Frame,
        timeline: &timeline::Timeline,
        scrub: Option<timeline::Preview>,
        ctx: &egui::Context,
    ) {
        let visible = self.visible && frame.camera.globe_blend() > 0.0;
        if !(visible || self.lighting || frame.moon_view) {
            return;
        }
        let manual = scrub
            .map(|preview| preview.time)
            .or_else(|| timeline.fixed());
        let (time, star_trail) = if let Some(time) = manual {
            self.transition = None;
            (time, 0.0)
        } else {
            self.scene_time(timeline.contextual_time(), ctx)
        };
        frame.sky = self.at(time);
        frame.directional_light = scrub.map_or(1.0, |preview| preview.directional_light);
        frame.star_trail = scrub.map_or(star_trail, |preview| preview.star_trail);
        frame.show_sky = visible;
        frame.readable_sky = self.readable;
        frame.auroras = self.magnetic_layers(solar::EARTH).auroras;
        frame.show_constellations = self.constellations;
        frame.earth_sun = if self.lighting {
            frame
                .sky
                .as_ref()
                .map(|scene| scene.sun)
                .or_else(|| sky::estimated_sun(time))
        } else {
            None
        };
    }

    fn scene_time(
        &mut self,
        recorded: Option<DateTime<Utc>>,
        ctx: &egui::Context,
    ) -> (DateTime<Utc>, f32) {
        let Some(target) = recorded else {
            self.transition = None;
            return (live_scene_time(ctx), 0.0);
        };
        let Some((previous, _)) = self.last else {
            return (target, 0.0);
        };
        let now = ctx.input(|input| input.time);
        let current_target = self
            .transition
            .as_ref()
            .map_or(previous, |active| active.to);
        if target != current_target {
            let from = self
                .transition
                .as_ref()
                .map_or(previous, |active| active.at(now));
            self.transition = Some(SceneTransition {
                from,
                to: target,
                started_at: now,
            });
        }
        let Some(active) = &self.transition else {
            return (target, 0.0);
        };
        if now >= active.started_at + SCENE_TRANSITION_SECONDS {
            self.transition = None;
            return (target, 0.0);
        }
        let time = active.at(now);
        ctx.request_repaint();
        // Blur by the right ascension the stars have travelled since the
        // previous frame, capped at six texels of the 4K star map.
        let turns = (time - previous).num_milliseconds() as f64 / 86_164_090.0;
        let short_turn = turns - turns.round();
        let trail = short_turn.clamp(-6.0 / 4096.0, 6.0 / 4096.0) as f32;
        (time, trail)
    }
}

pub(super) fn live_scene_time(ctx: &egui::Context) -> DateTime<Utc> {
    let (time, repaint_delay) = scene_second(Utc::now());
    ctx.request_repaint_after(repaint_delay);
    time
}

fn scene_second(now: DateTime<Utc>) -> (DateTime<Utc>, std::time::Duration) {
    const NANOS_PER_SECOND: u32 = 1_000_000_000;
    // Chrono represents a leap second with nanoseconds above one billion.
    let fraction = now.timestamp_subsec_nanos() % NANOS_PER_SECOND;
    let time = DateTime::from_timestamp(now.timestamp(), now.timestamp_subsec_nanos() - fraction)
        .unwrap_or(now);
    (
        time,
        std::time::Duration::from_nanos(u64::from(NANOS_PER_SECOND - fraction)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeDelta;

    #[test]
    fn magnetic_layers_are_independent_for_each_world() {
        let mut sky = SkyState::new();
        assert!(!sky.magnetic_layers(solar::EARTH).field);
        let earth = sky.magnetic.entry(solar::EARTH).or_default();
        earth.field = true;
        earth.auroras = false;
        for id in [199, 503, 599, 699, 799, 899] {
            let layers = sky.magnetic_layers(id);
            assert!(!layers.field && layers.auroras);
        }
        assert!(!sky.magnetic_layers(solar::EARTH).auroras);
        assert!(sky.magnetic_layers(solar::EARTH).field && sky.lighting);
    }

    #[test]
    fn scene_ticks_preserve_leap_seconds_and_repaint_on_the_next_second() {
        let normal = "2016-12-31T23:59:59.750Z".parse::<DateTime<Utc>>().unwrap();
        let leap = "2016-12-31T23:59:60.750Z".parse::<DateTime<Utc>>().unwrap();
        for (now, fraction) in [(normal, 0), (leap, 1_000_000_000)] {
            let (scene_time, delay) = scene_second(now);
            assert_eq!(scene_time.timestamp(), now.timestamp());
            assert_eq!(scene_time.timestamp_subsec_nanos(), fraction);
            assert_eq!(delay, std::time::Duration::from_millis(250));
        }
    }

    #[test]
    fn scene_transition_eases_through_real_instants_in_both_directions() {
        let from = "2024-04-08T16:40:00Z".parse::<DateTime<Utc>>().unwrap();
        let to = from + TimeDelta::hours(1);
        for (from, to) in [(from, to), (to, from)] {
            let transition = SceneTransition {
                from,
                to,
                started_at: 10.0,
            };
            assert_eq!(transition.at(10.0), from);
            assert_eq!(transition.at(10.025), from + (to - from) * 5 / 32);
            assert_eq!(transition.at(10.050), from + (to - from) / 2);
            assert_eq!(transition.at(10.101), to);
        }
    }
}
