//! Keep the overview visible during gestures. Once the camera settles, load
//! detail in descending order of visible area. Reuse recently visited images
//! only within the space left by the current view.
use super::*;
use budget::Capacity;
use std::time::Instant;

const QUIET: Duration = Duration::from_millis(100);

#[derive(PartialEq)]
struct Viewport {
    world: Pos2,
    scale: f32,
    rect: Rect,
    dpi: f32,
}

pub(super) struct Resident {
    pub(super) texture: TextureHandle,
    native: bool,
    last_view: u64,
}

struct Upgrade {
    name: String,
    edge: u32,
}

#[derive(Default)]
pub(super) struct Layer {
    view: Option<Viewport>,
    deadline: Option<Instant>,
    capacity: Capacity,
    generation: u64,
    pub(super) textures: HashMap<String, Resident>,
    queued: Vec<Upgrade>,
    active: Vec<(Upgrade, Task<Option<ColorImage>>)>,
}

impl Layer {
    pub(super) fn pending(&self) -> bool {
        self.deadline.is_some() || !self.active.is_empty() || !self.queued.is_empty()
    }

    pub(super) fn resize(&mut self, capacity: Capacity) {
        if capacity < self.capacity {
            // Retire both textures and pending work before the next paint,
            // even when the board is moving or has been idle.
            *self = Self::default();
        }
        if self.capacity != capacity {
            self.view = None;
            self.capacity = capacity;
        }
    }

    pub(super) fn update(
        &mut self,
        ctx: &egui::Context,
        scene: &paint::Scene,
        view: CanvasTransform,
        rect: Rect,
        sources: &Arc<Sources>,
        originals: &HashMap<String, FileSource>,
    ) {
        if originals.is_empty() || self.capacity == Capacity::Pressured {
            return;
        }
        let current = Viewport {
            world: view.world,
            scale: view.scale,
            rect,
            dpi: ctx.pixels_per_point(),
        };
        if self.view.as_ref() != Some(&current) {
            self.view = Some(current);
            self.deadline = Some(Instant::now() + QUIET);
        }
        if let Some(deadline) = self.deadline {
            if let Some(delay) = deadline.checked_duration_since(Instant::now()) {
                ctx.request_repaint_after(delay);
                return;
            }
            self.deadline = None;
            let limit = ctx.input(|input| input.max_texture_side).min(4096) as u32;
            let wanted = visible(
                scene,
                view,
                rect,
                ctx.pixels_per_point(),
                sources.edge,
                originals,
            );
            self.plan(wanted, sources.edge, limit);
        }
        if self.pending() {
            self.advance(ctx, sources, originals);
            if self.pending() {
                ctx.request_repaint_after(Duration::from_millis(16));
            }
        }
    }

    fn plan(&mut self, mut wanted: Vec<(f32, &str, f32)>, base: u32, limit: u32) {
        wanted.sort_by(|a, b| b.0.total_cmp(&a.0));
        self.generation += 1;
        self.queued.clear();
        self.active.clear();
        let mut left = self.capacity.detail_bytes();
        let mut seen = HashSet::new();
        for (_, name, pixels) in wanted {
            if !seen.insert(name) {
                continue;
            }
            let mut target = pixels * 2.;
            if self.capacity == Capacity::Spacious && pixels >= 512. {
                target = target.max(2048.);
            }
            let Some(edge) = tier(target, base, limit, left) else {
                continue;
            };
            if let Some(item) = self.textures.get_mut(name)
                && item.texture.byte_size() <= left
                && (item.native
                    || item.texture.resolution().into_iter().max().unwrap_or(0) >= edge as usize)
            {
                left -= item.texture.byte_size();
                item.last_view = self.generation;
                continue;
            }
            // Reserve the worst case until the source's true dimensions
            // are known. Smaller originals never get upscaled.
            left -= square_bytes(edge);
            self.queued.push(Upgrade {
                name: name.to_owned(),
                edge,
            });
        }
        self.queued.reverse();
        self.trim(left);
    }

    fn trim(&mut self, mut spare: usize) {
        if self.capacity != Capacity::Spacious {
            spare = 0;
        }
        let mut old: Vec<_> = self
            .textures
            .iter()
            .filter(|(_, item)| item.last_view != self.generation)
            .map(|(name, item)| (item.last_view, name.clone(), item.texture.byte_size()))
            .collect();
        old.sort_unstable_by_key(|(last, ..)| std::cmp::Reverse(*last));
        for (_, name, bytes) in old {
            if bytes > spare {
                self.textures.remove(&name);
            } else {
                spare -= bytes;
            }
        }
    }

    fn advance(
        &mut self,
        ctx: &egui::Context,
        sources: &Arc<Sources>,
        originals: &HashMap<String, FileSource>,
    ) {
        for i in (0..self.active.len()).rev() {
            let Some(result) = self.active[i].1.poll() else {
                continue;
            };
            let (job, _) = self.active.swap_remove(i);
            match result {
                Ok(Some(image)) => {
                    let native = image.width().max(image.height()) < job.edge as usize;
                    let texture = ctx.load_texture("canvas-detail", image, SAMPLER);
                    self.textures.insert(
                        job.name,
                        Resident {
                            texture,
                            native,
                            last_view: self.generation,
                        },
                    );
                }
                Err(little_clip_core::JobError::QueueFull) => self.queued.push(job),
                _ => {}
            }
        }
        let workers = if self.capacity == Capacity::Spacious {
            2
        } else {
            1
        };
        while self.active.len() < workers {
            let Some(job) = self.queued.pop() else { break };
            let source = originals[&job.name].clone();
            let root = Arc::clone(sources);
            let key = job.name.clone();
            let edge = job.edge;
            let task = Task::start(&RASTERS, Duration::from_secs(30), move |cancel| {
                let file = root.root.open_reference(&key).ok()?;
                let image = raster(&file, &source, edge, cancel)?;
                color_image(image, edge)
            });
            self.active.push((job, task));
        }
    }
}

fn visible<'a>(
    scene: &'a paint::Scene,
    view: CanvasTransform,
    rect: Rect,
    dpi: f32,
    base: u32,
    originals: &HashMap<String, FileSource>,
) -> Vec<(f32, &'a str, f32)> {
    scene
        .tiles
        .iter()
        .filter_map(|tile| {
            let name = tile.resource.as_deref()?;
            let area = Rect::from_min_max(view.point(tile.rect.min), view.point(tile.rect.max));
            let visible = area.intersect(rect);
            let pixels = area.width().max(area.height()) * dpi;
            (visible.is_positive() && pixels * 2. > base as f32 && originals.contains_key(name))
                .then_some((visible.area(), name, pixels))
        })
        .collect()
}

fn square_bytes(edge: u32) -> usize {
    4 * edge as usize * edge as usize
}

fn tier(target: f32, base: u32, limit: u32, remaining: usize) -> Option<u32> {
    let mut best = None;
    for edge in [
        128u32, 192, 256, 384, 512, 768, 1024, 1536, 2048, 3072, 4096,
    ] {
        if edge <= base || edge > limit || square_bytes(edge) > remaining {
            continue;
        }
        best = Some(edge);
        if edge as f32 >= target {
            break;
        }
    }
    best
}
