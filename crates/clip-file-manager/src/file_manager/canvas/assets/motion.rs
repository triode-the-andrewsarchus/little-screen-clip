//! Stream only the largest visible animations. The channel holds one upcoming
//! frame; slow displays apply backpressure instead of accumulating decoded RGBA.
use super::*;
use crate::file_manager::media::{AnimatedFrame, raster_preview_limits};
use image::{
    AnimationDecoder, ImageDecoder, ImageFormat,
    codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder},
    metadata::LoopCount,
};
use std::{
    io::{BufReader, Seek},
    sync::mpsc,
    time::Instant,
};

static JOBS: LazyLock<BackgroundJobs> = LazyLock::new(|| BackgroundJobs::new(2, 4));

pub(super) fn animated(file: &File, format: ImageFormat) -> bool {
    match format {
        ImageFormat::Gif => true,
        ImageFormat::Png => PngDecoder::with_limits(BufReader::new(file), raster_preview_limits())
            .and_then(|p| p.is_apng())
            .unwrap_or(false),
        ImageFormat::WebP => {
            WebPDecoder::new(BufReader::new(file)).is_ok_and(|w| w.has_animation())
        }
        _ => false,
    }
}

fn frames(file: &mut File, format: ImageFormat) -> Option<(LoopCount, image::Frames<'_>)> {
    file.rewind().ok()?;
    let mut limits = raster_preview_limits();
    limits.max_alloc = Some(64 * 1024 * 1024);
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    let reader = BufReader::new(file);
    match format {
        ImageFormat::Gif => {
            let mut decoder = GifDecoder::new(reader).ok()?;
            decoder.set_limits(limits).ok()?;
            Some((decoder.loop_count(), decoder.into_frames()))
        }
        ImageFormat::Png => {
            let decoder = PngDecoder::with_limits(reader, limits).ok()?.apng().ok()?;
            Some((decoder.loop_count(), decoder.into_frames()))
        }
        ImageFormat::WebP => {
            let mut decoder = WebPDecoder::new(reader).ok()?;
            decoder.set_limits(limits).ok()?;
            Some((decoder.loop_count(), decoder.into_frames()))
        }
        _ => None,
    }
}

#[derive(Clone)]
pub(super) struct Animation {
    pub source: FileSource,
    pub format: ImageFormat,
}

impl Animation {
    fn stream(
        &self,
        mut file: File,
        tx: mpsc::SyncSender<(ColorImage, Duration)>,
        token: &AtomicBool,
    ) -> Option<()> {
        for pass in 1_u64.. {
            self.source.check_file(&file).ok()?;
            let (repeat, frames) = frames(&mut file, self.format)?;
            let mut count = 0;
            for frame in frames {
                if token.load(Ordering::Relaxed) {
                    return None;
                }
                let frame = AnimatedFrame::from_animation_frame(frame.ok()?, 768);
                tx.send((color_image(frame.image, 768)?, frame.delay))
                    .ok()?;
                count += 1;
            }
            if count < 2 || matches!(repeat,LoopCount::Finite(n) if pass>=u64::from(n.get())) {
                break;
            }
        }
        Some(())
    }
}

struct Stream {
    task: Task<Option<()>>,
    rx: mpsc::Receiver<(ColorImage, Duration)>,
    next: Instant,
    texture: Option<TextureHandle>,
}

impl Stream {
    fn new(sources: Arc<Sources>, name: String, animation: Animation) -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        let task = Task::start_unbounded(&JOBS, move |token| {
            let file = sources.root.open_reference(&name).ok()?;
            animation.stream(file, tx, token)
        });
        Self {
            task,
            rx,
            next: Instant::now(),
            texture: None,
        }
    }
    fn poll(&mut self, ctx: &egui::Context) -> bool {
        let now = Instant::now();
        if now >= self.next {
            match self.rx.try_recv() {
                Ok((pixels, delay)) => {
                    if let Some(tex) = &mut self.texture {
                        tex.set(pixels, SAMPLER);
                    } else {
                        self.texture = Some(ctx.load_texture("canvas-animation", pixels, SAMPLER));
                    }
                    self.next = now + delay;
                }
                Err(mpsc::TryRecvError::Empty) => self.next = now + Duration::from_millis(10),
                Err(mpsc::TryRecvError::Disconnected) => {
                    return !matches!(
                        self.task.poll(),
                        Some(Err(little_clip_core::JobError::QueueFull))
                    );
                }
            }
        }
        ctx.request_repaint_after(self.next.saturating_duration_since(now));
        true
    }
}

#[derive(Default)]
pub(super) struct Motion {
    pub animations: HashMap<String, Animation>,
    pub paused: HashSet<String>,
    streams: HashMap<String, Stream>,
}

impl Motion {
    pub fn suspend(&mut self) {
        self.streams.clear();
    }

    pub fn texture(&self, name: &str) -> Option<&TextureHandle> {
        self.streams.get(name)?.texture.as_ref()
    }

    pub fn update(
        &mut self,
        ctx: &egui::Context,
        sources: &Arc<Sources>,
        scene: &paint::Scene,
        view: CanvasTransform,
        rect: Rect,
        selected: Option<usize>,
    ) {
        if self.animations.is_empty() {
            return;
        }
        let mut visible = Vec::new();
        for (index, tile) in scene.tiles.iter().enumerate() {
            let Some(name) = tile
                .resource
                .as_ref()
                .filter(|key| self.animations.contains_key(*key) && !self.paused.contains(*key))
            else {
                continue;
            };
            let area = Rect::from_min_max(view.point(tile.rect.min), view.point(tile.rect.max))
                .intersect(rect);
            let priority = selected == Some(index);
            if area.is_positive() && (priority || area.area() >= 4096.) {
                visible.push((priority, area.area(), name));
            }
        }
        visible.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.total_cmp(&a.1)));
        let mut wanted = Vec::new();
        for (_, _, name) in visible {
            if !wanted.contains(&name) {
                wanted.push(name);
            }
            if wanted.len() == 2 {
                break;
            }
        }
        self.streams.retain(|name, _| wanted.contains(&name));
        for name in wanted {
            let stream = self.streams.entry(name.clone()).or_insert_with(|| {
                Stream::new(sources.clone(), name.clone(), self.animations[name].clone())
            });
            if !stream.poll(ctx) {
                self.streams.remove(name);
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
    }
}

#[test]
fn streaming_gif_advances_and_terminates_when_tile_retires() {
    use image::{
        Frame, Rgba, RgbaImage,
        codecs::gif::{GifEncoder, Repeat},
    };
    let mut tmp = tempfile::NamedTempFile::new().unwrap();
    {
        let mut encoder = GifEncoder::new(&mut tmp);
        encoder.set_repeat(Repeat::Infinite).unwrap();
        for color in [[255, 0, 0, 255], [0, 255, 0, 255]] {
            encoder
                .encode_frame(Frame::new(RgbaImage::from_pixel(4, 4, Rgba(color))))
                .unwrap();
        }
    }
    let file = tmp.reopen().unwrap();
    let animation = Animation {
        source: FileSource::capture_file(&file).unwrap(),
        format: ImageFormat::Gif,
    };
    let (tx, rx) = mpsc::sync_channel(1);
    let task = std::thread::spawn(move || animation.stream(file, tx, &AtomicBool::new(false)));
    for expected in [[255, 0, 0, 255], [0, 255, 0, 255], [255, 0, 0, 255]] {
        let frame = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(frame.0.pixels[0].to_array(), expected);
    }
    drop(rx);
    assert!(task.join().unwrap().is_none());
}
