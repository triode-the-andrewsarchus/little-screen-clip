//! Coalesce edits behind a single live preview. During a gesture finish
//! small frames between pointer events. Only the exact, settled request
//! enables exports. Switching the input or model supersedes any preview.
use super::{
    process::{self, ResultSet},
    *,
};
use little_clip_core::jobs::task::AsyncSlot;
use std::time::{Duration, Instant};

#[derive(Clone, PartialEq)]
pub(super) struct Key {
    settings: Settings,
    nm: f64,
    photo: Option<TextureId>,
    mask: Option<TextureId>,
    complex: Option<FieldId>,
    scene: Arc<[super::super::Part]>,
}

const INTERACTIVE_PROBES: usize = 16;

impl Settings {
    /// Vary only numerical precision. Imported complex fields retain their
    /// exact physical grid and random screens retain the chosen seed.
    fn reduce_for_gesture(&mut self) -> bool {
        let before = (self.samples, self.probes);
        let phase = self.phase_sampling();
        let multi =
            self.mode == Mode::Relay && self.coherence() > 0. && self.illumination.extended();
        if self.input != Input::Complex && self.padding > 0 {
            let side = if phase || multi { 128 } else { 256 };
            self.samples = self.samples.min((side / self.padding).max(64));
        }
        if phase && self.probes.valid() && self.probes.exposures() > INTERACTIVE_PROBES {
            self.probes.cycle = self.probes.cycle.min(INTERACTIVE_PROBES / 2);
            self.probes.repeats = self
                .probes
                .repeats
                .min(INTERACTIVE_PROBES / self.probes.cycle);
        }
        before != (self.samples, self.probes)
    }
}

impl Key {
    pub(super) fn new(project: &Project, assets: &Assets) -> Self {
        let s = &project.wave;
        Self {
            settings: s.clone(),
            scene: assets.scene.clone(),
            nm: project.nm,
            photo: assets.source_id(s),
            mask: assets.mask.as_ref().map(|p| p.0),
            complex: assets.complex.as_ref().map(|a| FieldId(Arc::downgrade(a))),
        }
    }
    /// The detector is upstream of a purely virtual analyzer. All other
    /// settings and source identities must still describe the same frame.
    pub(super) fn same_arrival(&self, next: &Self) -> bool {
        let a = &self.settings;
        if a.mode != Mode::Relay || !(a.input.independent() || a.jones_relay()) {
            return false;
        }
        let mut update = self.clone();
        let b = &next.settings;
        update.settings.polarized.detector = b.polarized.detector;
        update.settings.polarized.analyze = b.polarized.analyze;
        update.settings.normalize = b.normalize;
        update.settings.exposure = b.exposure;
        update == *next
    }

    // A slight motion can finish displaying while the latest geometry
    // is queued. Changing the apparatus or selected port supersedes it.
    fn same_layout(&self, next: &Self) -> bool {
        let (from, to) = (&self.settings, &next.settings);
        if from.mode != to.mode || from.input != to.input || from.object_beam != to.object_beam {
            return false;
        }
        match from.mode {
            Mode::Relay => {
                return from.jones_relay() == to.jones_relay()
                    && from.relay.model == to.relay.model
                    && from.phase_sampling() == to.phase_sampling();
            }
            Mode::Experiment => return from.experiment.kind == to.experiment.kind,
            Mode::Train => {}
        }
        let a = &from.train;
        let b = &to.train;
        a.station == b.station
            && a.folded.same_ports(&b.folded)
            && self
                .scene
                .iter()
                .map(|p| (p.kind, p.muted))
                .eq(next.scene.iter().map(|p| (p.kind, p.muted)))
    }

    fn live_frame_for(&self, next: &Self) -> bool {
        let a = &self.settings;
        let b = &next.settings;
        let quick = a.samples * a.padding <= 256
            && (!a.phase_sampling() || a.probes.exposures() <= INTERACTIVE_PROBES);
        (quick || self.same_arrival(next))
            && a.rgb == b.rgb
            && a.padding == b.padding
            && self.photo == next.photo
            && self.mask == next.mask
            && self.complex == next.complex
            && self.same_layout(next)
    }
}

#[derive(Default)]
pub(super) struct Preview {
    desired: Option<Key>,
    completed: Option<Key>,
    // Keep a settled first arm while low-resolution frames replace the
    // visible detector. The final calculation still checks every input.
    settled: Option<process::Cache>,
    pending: Option<AsyncSlot<Key, Result<ResultSet, String>>>,
    pub result: Option<Arc<ResultSet>>,
    pub error: Option<String>,
    settle: Option<Instant>,
    pub paused: bool,
    pub busy: bool,
    pub draft: bool,
}

impl Preview {
    pub fn suspend(&mut self) {
        self.pending = None;
        self.settled = None;
        self.busy = false;
    }

    fn retire(&mut self, ctx: &egui::Context, key: &Key) {
        let Some((done, out)) = AsyncSlot::take_ready(&mut self.pending) else {
            return;
        };
        self.publish(done, key, out.map_err(|e| e.to_string()).and_then(|x| x));
        ctx.request_repaint();
    }

    fn publish(&mut self, done: Key, key: &Key, out: Result<ResultSet, String>) {
        if done != *key
            && (!done.live_frame_for(key) || out.is_err() || self.completed.as_ref() == Some(key))
        {
            return;
        }
        match out {
            Ok(result) => {
                if self.desired.as_ref() == Some(&done) {
                    self.settled = None;
                } else if self.settled.is_none()
                    && let Some(previous) = &self.result
                {
                    self.settled = Some(previous.cache.clone());
                }
                self.result = Some(Arc::new(result));
                self.error = None;
            }
            Err(msg) => self.error = Some(msg),
        }
        self.completed = Some(done);
    }

    pub fn exportable(&self, settings: &Settings) -> bool {
        !self.busy
            && !self.draft
            && self.error.is_none()
            && self
                .completed
                .as_ref()
                .is_some_and(|k| k.settings == *settings)
    }

    /// The inspector runs before tick. Check the full current project in
    /// case a layout, wavelength, or image changed in this very frame.
    pub fn current(&self, project: &Project, assets: &Assets) -> bool {
        if !self.exportable(&project.wave) {
            return false;
        }
        let mut key = Key::new(project, assets);
        if project.wave.mode == Mode::Train {
            key.scene = project.traced_scene().into_owned().into();
        }
        self.completed.as_ref() == Some(&key)
    }

    fn on_detector(&self, key: &Key) -> bool {
        self.error.is_none()
            && self.result.is_some()
            && self
                .completed
                .as_ref()
                .is_some_and(|old| old.same_arrival(key))
    }

    pub fn tick(&mut self, ctx: &egui::Context, project: &Project, assets: Assets) {
        let mut key = Key::new(project, &assets);
        let now = Instant::now();
        if self.desired.as_ref() != Some(&key) {
            self.desired = Some(key.clone());
            self.settle = Some(now + Duration::from_millis(170));
            if self.error.take().is_some() {
                self.completed = None;
            }
        }
        self.draft = self.settle.is_some_and(|t| now < t)
            && !self.on_detector(&key)
            && key.settings.reduce_for_gesture();
        if self.draft {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        self.retire(ctx, &key);
        self.busy = self.completed.as_ref() != Some(&key);
        if self.paused || !self.busy {
            self.pending = None;
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(18));
        if let Some(job) = &self.pending {
            if job.key == key || job.key.live_frame_for(&key) {
                return;
            }
            self.pending = None;
        }
        self.dispatch(ctx, key, assets);
    }

    fn dispatch(&mut self, ctx: &egui::Context, key: Key, assets: Assets) {
        let replay = self.on_detector(&key);
        let previous = self.result.clone();
        let settled = if self.draft {
            None
        } else {
            self.settled.clone()
        };
        self.pending = Some(super::super::data::preview(
            ctx,
            key,
            move |ctx, key, cancel| {
                if replay && let Some(result) = &previous {
                    return result.reanalyze(ctx, &key.settings, cancel);
                }
                let cache = settled
                    .or_else(|| previous.as_ref().map(|p| p.cache.clone()))
                    .unwrap_or_default();
                drop(previous);
                process::render(ctx, &key.settings, &assets, key.nm, cache, cancel)
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moving_mirror_can_display_a_draft_but_cannot_export_a_stale_detector() {
        let mut project = Project::default();
        train::Example::Michelson.install(&mut project);
        let assets = Assets {
            scene: project.scene.clone().into(),
            ..Default::default()
        };
        let first = Key::new(&project, &assets);
        let mut job = Preview::default();
        job.publish(first.clone(), &first, Ok(ResultSet::default()));
        assert!(job.current(&project, &assets));
        project.scene[2].pos.x += 0.000001;
        assert!(!job.current(&project, &assets));
        let mut next = Key::new(&project, &assets);
        next.scene = project.scene.clone().into();
        assert!(first.live_frame_for(&next));
        project.scene[2].muted = true;
        next.scene = project.scene.clone().into();
        assert!(!first.live_frame_for(&next));
        project.scene = assets.scene.to_vec();
        project.nm += 1.;
        assert!(!job.current(&project, &assets));
    }

    #[test]
    fn a_drag_can_publish_small_frames_but_only_the_final_request_can_export() {
        let first = Key {
            settings: Settings {
                samples: 128,
                padding: 2,
                ..Default::default()
            },
            nm: 550.,
            photo: Some(TextureId::Managed(1)),
            mask: None,
            complex: None,
            scene: Arc::default(),
        };
        let mut next = first.clone();
        next.settings.mask.radius_mm = 0.1;
        let mut job = Preview::default();
        assert!(first.live_frame_for(&next));
        job.publish(first.clone(), &next, Ok(ResultSet::default()));
        assert!(job.result.is_some());
        assert!(!job.exportable(&next.settings));
        let mut other = first.clone();
        other.photo = Some(TextureId::Managed(2));
        assert!(!other.live_frame_for(&next));
        let report = job.result.clone().unwrap();
        job.publish(other, &next, Ok(ResultSet::default()));
        job.publish(first.clone(), &next, Err("Old error".into()));
        assert!(job.error.is_none() && Arc::ptr_eq(&report, job.result.as_ref().unwrap()));
        job.publish(next.clone(), &next, Ok(ResultSet::default()));
        job.draft = true;
        assert!(!job.exportable(&next.settings));
        job.draft = false;
        assert!(job.exportable(&next.settings));
        job.publish(first, &next, Ok(ResultSet::default()));
        assert!(job.exportable(&next.settings));
        let mut high = next.clone();
        high.settings.samples = 512;
        assert!(!high.live_frame_for(&next));
    }

    #[test]
    fn drafts_bound_phase_work_and_keep_the_sampling_of_a_complex_field() {
        let mut s = Settings {
            input: Input::Complex,
            coherent: 0.3,
            samples: 1024,
            padding: 1,
            ..Default::default()
        };
        s.relay.model = Model::Angular;
        s.probes.cycle = 256;
        s.probes.repeats = 4;
        s.probes.seed = 7;
        let mut project = Project::default();
        project.wave = s.clone();
        let key = Key::new(&project, &Assets::default());
        assert!(s.reduce_for_gesture());
        assert_eq!(s.probes.exposures(), INTERACTIVE_PROBES);
        assert_eq!(s.samples, 1024);
        assert_eq!(s.probes.seed, 7);
        assert!(s.valid());
        s.input = Input::Slide;
        assert!(s.reduce_for_gesture());
        assert_eq!(s.samples, 128);
        assert!(!s.reduce_for_gesture());
        let mut mask_edit = key.clone();
        mask_edit.settings.mask.preset = Preset::LowPass;
        assert!(!key.live_frame_for(&mask_edit));
    }

    #[test]
    fn drag_drafts_leave_the_settled_first_lens_available_for_the_final_mask() {
        let ctx = egui::Context::default();
        let assets = Assets::default();
        let mut project = Project::default();
        let s = &mut project.wave;
        s.coherent = 0.;
        s.samples = 64;
        s.padding = 1;
        s.relay.model = Model::Fresnel;
        s.probes.cycle = 16;
        let compute = |key: &Key| {
            process::render(
                &ctx,
                &key.settings,
                &assets,
                key.nm,
                Default::default(),
                &false.into(),
            )
            .unwrap()
        };
        let start = Key::new(&project, &assets);
        let mut job = Preview {
            desired: Some(start.clone()),
            ..Default::default()
        };
        job.publish(start.clone(), &start, Ok(compute(&start)));
        let saved = job.result.clone().unwrap();
        project.wave.mask.preset = Preset::LowPass;
        let target = Key::new(&project, &assets);
        job.desired = Some(target.clone());
        let mut draft = target.clone();
        assert!(draft.settings.reduce_for_gesture());
        job.publish(draft.clone(), &draft, Ok(compute(&draft)));
        assert!(!job.current(&project, &assets));
        assert!(job.settled.is_some());
        job.dispatch(&ctx, target.clone(), assets.clone());
        let limit = Instant::now() + Duration::from_secs(10);
        while job.pending.is_some() {
            assert!(Instant::now() < limit);
            std::thread::sleep(Duration::from_millis(5));
            job.retire(&ctx, &target);
        }
        assert!(job.current(&project, &assets));
        assert!(job.settled.is_none());
        let final_image = job.result.unwrap();
        assert!(std::ptr::eq(
            saved.cache.reference_beam().unwrap(),
            final_image.cache.reference_beam().unwrap()
        ));
        assert_ne!(saved.detected, final_image.detected);
        assert_eq!(final_image.detected, compute(&target).detected);
    }
}
