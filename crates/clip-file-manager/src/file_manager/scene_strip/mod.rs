//! Four progressive orbit views and one coalesced live hover renderer.
use super::shelf::preview::FrameQueue;
mod backend;
#[cfg(test)]
pub(super) fn test_first_frame(entry: &Entry) -> Result<image::RgbaImage, String> {
    let ready = backend::load(
        &entry.path,
        entry.revision,
        backend::camera(0, 0.),
        SIZE,
        &Default::default(),
        &std::sync::atomic::AtomicBool::new(false),
    )?;
    Ok(ready.frame.image)
}
pub(super) use backend::{spatial_thumbnail, thumbnail};
mod hover;
mod ui;
mod worker;
use super::{filesystem::Entry, preview_job::Task};
use backend::Metadata;
use egui::{Context, TextureHandle};
use little_clip_core::{BackgroundJobs, JobError, jobs::Pool, model3d::ModelFormat};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, LazyLock, mpsc},
    time::Duration,
};

const ORDINARY: usize = 2;
const EXTRA_IMPORTS: usize = 3;
static STRIPS: LazyLock<BackgroundJobs> = LazyLock::new(|| BackgroundJobs::new(ORDINARY, 4));
static IMPORTS: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::shared(Pool::External, EXTRA_IMPORTS, 0));
// A queued surface converter must not hold up the first view of the
// next file. Only the bounded in-process STEP reader runs on this lane.
const STEP_READERS: usize = 4;
static STEPS: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::shared(Pool::Render, STEP_READERS, 0));
static LIVE: LazyLock<BackgroundJobs> = LazyLock::new(|| BackgroundJobs::new(1, 2));
const SIZE: [u32; 2] = [192, 108];
#[derive(Clone)]
struct Progress {
    metadata: Arc<Metadata>,
    view: usize,
    image: Arc<image::RgbaImage>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Work {
    Ordinary,
    Extra(usize),
    Step,
}

struct Pending {
    task: Task<Result<bool, String>>,
    progress: mpsc::Receiver<Progress>,
    work: Work,
}
struct Cached {
    revision: u64,
    palette: little_clip_core::palette::AppPalette,
    metadata: Option<Arc<Metadata>>,
    textures: [Option<TextureHandle>; 4],
    pending: Option<Pending>,
    error: Option<String>,
    complete: bool,
    tried_step: bool,
}
#[derive(Default)]
pub(super) struct Previews {
    context: super::search::PreviewContext,
    files: BTreeMap<PathBuf, Cached>,
    hover: hover::Hover,
    surfaces: FrameQueue<(PathBuf, u64), ORDINARY>,
}
impl Previews {
    #[cfg(feature = "docs")]
    pub(super) fn benchmark(&self, path: &std::path::Path) -> Option<(bool, usize, Option<&str>)> {
        let file = self.files.get(path)?;
        let views = file.textures.iter().flatten().count();
        Some((file.complete, views, file.error.as_deref()))
    }

    pub fn set_context(&mut self, context: &super::search::PreviewContext) {
        if self.context.replace(context) {
            self.clear();
            self.hover.set_context(context);
        }
    }

    pub fn clear(&mut self) {
        self.files.clear();
        self.hover.clear();
        self.surfaces = FrameQueue::default();
    }
    pub fn finish_frame(&mut self, visible: &BTreeSet<PathBuf>) {
        self.files.retain(|path, _| visible.contains(path));
        self.hover.retain(visible);
        // Every visible row has now had a chance to start its first picture.
        // Give any remaining slots to STEP surfaces in display order.
        if self.surfaces.is_empty() {
            return;
        }
        let busy = self
            .files
            .values()
            .filter_map(|c| c.pending.as_ref())
            .filter(|p| p.work == Work::Ordinary)
            .count();
        for (path, revision) in self.surfaces.drain_free(busy) {
            if let Some(cached) = self.files.get_mut(&path)
                && cached.pending.is_none()
                && cached.tried_step
                && cached.revision == revision
            {
                cached.start(path, revision, Work::Ordinary, &self.context);
            }
        }
    }
    pub fn poll(&mut self, ctx: &Context) {
        self.hover.poll(ctx);
        for (path, cached) in &mut self.files {
            poll_strip(ctx, path, cached);
        }
    }
    fn next_job(&self, entry: &Entry) -> Option<Work> {
        let (mut ordinary, mut extras, mut steps) = (0, 0, 0);
        for job in self.files.values().filter_map(|file| file.pending.as_ref()) {
            match job.work {
                Work::Ordinary => ordinary += 1,
                Work::Extra(_) => extras += 1,
                Work::Step => steps += 1,
            }
        }
        if !self.files.get(&entry.path).is_some_and(|c| c.tried_step)
            && ModelFormat::from_path(&entry.path).is_some_and(ModelFormat::is_step)
        {
            return (steps < STEP_READERS).then_some(Work::Step);
        }
        if ordinary < ORDINARY {
            return Some(Work::Ordinary);
        }
        worker::can_expand(&entry.path, entry.size_bytes, extras).then_some(Work::Extra(extras))
    }

    fn request(&mut self, entry: &Entry, palette: &little_clip_core::palette::AppPalette) {
        if let Some(cached) = self.files.get(&entry.path) {
            if cached.revision != entry.scene_revision() || cached.palette != *palette {
                self.files.remove(&entry.path);
            } else if cached.pending.is_some() || cached.complete {
                return;
            } else if cached.tried_step && cached.metadata.is_some() {
                self.surfaces
                    .offer(false, || (entry.path.clone(), entry.revision));
                return;
            }
        }
        let work = self.next_job(entry);
        let cached = self
            .files
            .entry(entry.path.clone())
            .or_insert_with(|| Cached::new(entry, palette));
        if let Some(work) = work {
            cached.start(entry.path.clone(), entry.revision, work, &self.context);
        }
    }
}

impl Cached {
    fn new(entry: &Entry, palette: &little_clip_core::palette::AppPalette) -> Self {
        Self {
            revision: entry.scene_revision(),
            palette: palette.clone(),
            metadata: None,
            textures: Default::default(),
            pending: None,
            error: None,
            complete: false,
            tried_step: false,
        }
    }

    fn start(
        &mut self,
        path: PathBuf,
        revision: u64,
        work: Work,
        context: &super::search::PreviewContext,
    ) {
        let pool = match work {
            Work::Ordinary => &*STRIPS,
            Work::Extra(_) => &*IMPORTS,
            Work::Step => &*STEPS,
        };
        // At most one interim splat image, followed by the four final views.
        let (tx, progress) = mpsc::sync_channel(5);
        let palette = self.palette.clone();
        let context = context.clone();
        let task = Task::start(pool, Duration::from_secs(120), move |token| {
            worker::run(
                &path,
                revision,
                palette,
                context.read_check(&path)?,
                token,
                tx,
                work,
            )
        });
        self.pending = Some(Pending {
            task,
            progress,
            work,
        });
    }
}
fn poll_strip(ctx: &Context, path: &std::path::Path, cached: &mut Cached) {
    let Some(pending) = &cached.pending else {
        return;
    };
    // A completed task has sent every frame. Polling after draining would
    // occasionally retire a frame sent between the two operations.
    let result = pending.task.poll();
    for progress in pending.progress.try_iter() {
        cached.metadata = Some(progress.metadata);
        set_texture(
            ctx,
            &mut cached.textures[progress.view],
            &format!("scene-strip-{}-{}", path.display(), progress.view),
            &progress.image,
        );
        ctx.request_repaint();
    }
    if let Some(result) = result {
        let work = pending.work;
        cached.pending = None;
        match result {
            Err(JobError::QueueFull) => {}
            // If capacity fell between queueing and starting an extra
            // import, leave it eligible for the next ordinary slot.
            Ok(Ok(rendered)) => {
                cached.tried_step |= work == Work::Step;
                cached.complete = rendered;
            }
            Ok(Err(error)) => {
                cached.error = Some(error);
                cached.complete = true;
            }
            Err(error) => {
                cached.error = Some(error.to_string());
                cached.complete = true;
            }
        }
        if cached.error.is_some() {
            // A failed or stale conversion cannot turn an interim image into
            // a completed preview or hide the source error in the detail area.
            cached.metadata = None;
            cached.textures = Default::default();
        }
        ctx.request_repaint();
    } else {
        ctx.request_repaint_after(Duration::from_millis(16));
    }
}
fn set_texture(
    ctx: &Context,
    texture: &mut Option<TextureHandle>,
    name: &str,
    image: &image::RgbaImage,
) {
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    );
    if let Some(texture) = texture {
        texture.set(image, egui::TextureOptions::LINEAR);
    } else {
        *texture = Some(ctx.load_texture(name, image, egui::TextureOptions::LINEAR));
    }
}

#[cfg(test)]
#[test]
fn blank_scene_admission_precedes_step_surfaces_even_when_last_in_the_list() {
    use super::{filesystem, search::PreviewContext};
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    for name in ["first.step", "second.stp", "third.obj"] {
        fs::write(dir.path().join(name), "").unwrap();
    }
    let mut entries = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| filesystem::read_entry(e.unwrap(), false))
        .collect::<Vec<_>>();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let mut previews = Previews {
        context: PreviewContext::empty_results(),
        ..Default::default()
    };
    let palette = little_clip_core::palette::AppPalette::default();
    let visible = entries.iter().map(|e| e.path.clone()).collect();
    // The two STEP rows already have edges. Only their final import
    // competes with the OBJ for the two ordinary worker slots.
    for entry in &entries[..2] {
        let edges = Metadata::Mesh {
            summary: "edges".into(),
            preview_count: "12".into(),
            properties: String::new(),
            dimensions: [1.; 3],
            units: "mm",
            color: "Single color",
            z_up: true,
        };
        previews.files.insert(
            entry.path.clone(),
            Cached {
                tried_step: true,
                metadata: Some(Arc::new(edges)),
                ..Cached::new(entry, &palette)
            },
        );
    }
    for entry in &entries {
        previews.request(entry, &palette);
    }
    previews.finish_frame(&visible);
    let active = |p: &Previews| {
        entries
            .iter()
            .map(|e| p.files[&e.path].pending.is_some())
            .collect::<Vec<_>>()
    };
    assert_eq!(active(&previews), [true, false, true]);
    // Simulate the OBJ leaving the visible set before the next pass ends.
    previews.request(&entries[1], &palette);
    previews.finish_frame(&BTreeSet::from([
        entries[0].path.clone(),
        entries[1].path.clone(),
    ]));
    assert!(previews.files.values().all(|c| c.pending.is_some()));
    assert!(previews.surfaces.is_empty());
}
