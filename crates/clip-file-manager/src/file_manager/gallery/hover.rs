//! Dedicated native-resolution hover preview cache for gallery and similarity grid tiles.
use super::super::{
    search::PreviewContext,
    shelf::preview::{AnimatedTexture, Previews, Source},
};
use std::path::{Path, PathBuf};
use std::time::Duration;

const UNHOVER_GRACE_PERIOD: Duration = Duration::from_millis(250);
/// Minimum target edge length in pixels for hover previews.
pub const MIN_HOVER_EDGE: u32 = 128;
/// Maximum target edge length in pixels for hover previews.
pub const MAX_HOVER_EDGE: u32 = 4096;
/// Resolution step increment for hover preview caching.
pub const HOVER_EDGE_STEP: u32 = 128;

#[derive(Default)]
pub(in crate::file_manager) struct GalleryHover {
    cache: Previews,
    animation: AnimatedTexture,
    context: PreviewContext,
    key: Option<(PathBuf, u32, uuid::Uuid, u64)>,
    unhover_time: Option<std::time::Instant>,
}

impl GalleryHover {
    pub fn set_context(&mut self, context: &PreviewContext) {
        if self.context.replace(context) {
            self.clear();
        }
    }

    /// Polls in-flight hover preview loads and uploads completed textures.
    pub fn poll(&mut self, ctx: &egui::Context) {
        self.cache.poll(ctx);
        if let Some((_, _, id, _)) = self.key {
            self.animation
                .poll(ctx, id, self.cache.get(id), self.unhover_time.is_none());
        } else {
            self.animation.clear();
        }
    }

    /// Clears all cached textures and active requests.
    pub fn clear(&mut self) {
        self.cache.clear();
        self.animation.clear();
        self.key = None;
        self.unhover_time = None;
    }

    /// Retains the cached preview if `hovered_path` matches the active key, otherwise schedules eviction.
    pub fn retain(&mut self, hovered_path: Option<&Path>) {
        if let Some(path) = hovered_path {
            self.unhover_time = None;
            if self.key.as_ref().is_some_and(|k| k.0.as_path() != path) {
                self.clear();
            }
        } else if self.key.is_some() {
            let now = std::time::Instant::now();
            if let Some(unhover_time) = self.unhover_time {
                if now.duration_since(unhover_time) > UNHOVER_GRACE_PERIOD {
                    self.clear();
                }
            } else {
                self.unhover_time = Some(now);
            }
        }
    }

    /// Returns a cached texture handle for the given image path at or above `edge` resolution.
    pub fn texture_for(
        &mut self,
        path: &Path,
        revision: u64,
        edge: u32,
        fallback: Option<(egui::TextureId, egui::Vec2)>,
    ) -> Option<(egui::TextureId, egui::Vec2)> {
        self.unhover_time = None;
        let edge = edge
            .clamp(MIN_HOVER_EDGE, MAX_HOVER_EDGE)
            .div_ceil(HOVER_EDGE_STEP)
            * HOVER_EDGE_STEP;
        if !self
            .key
            .as_ref()
            .is_some_and(|key| key.0 == path && key.1 == edge && key.3 == revision)
        {
            self.clear();
            self.key = Some((path.to_path_buf(), edge, uuid::Uuid::new_v4(), revision));
        }
        let Some((_, _, id, _)) = self.key else {
            return fallback;
        };
        if self.cache.needs(id) {
            self.cache.request(
                id,
                Source::Gallery {
                    path: path.to_path_buf(),
                    revision,
                    edge,
                    orientation: None,
                    animate: true,
                }
                .checked(path, &self.context),
            );
        }
        self.animation
            .texture()
            .or_else(|| self.cache.get(id).and_then(|ready| ready.texture.as_ref()))
            .map(|t| (t.id(), t.resolution_vec2()))
            .or(fallback)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_context_retires_old_hover_and_rejects_unpublished_photo() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("photo.png");
        image::RgbaImage::new(2, 2).save(&path).unwrap();
        let mut hover = GalleryHover::default();
        hover.texture_for(&path, 1, 128, None);
        let previous = hover.key.as_ref().unwrap().2;

        hover.set_context(&PreviewContext::empty_results());
        assert!(hover.key.is_none());
        assert!(hover.cache.needs(previous));
        hover.texture_for(&path, 1, 128, None);
        let id = hover.key.as_ref().unwrap().2;
        let ctx = egui::Context::default();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while hover.cache.get(id).is_none() {
            hover.poll(&ctx);
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        let ready = hover.cache.get(id).unwrap();
        assert!(ready.texture.is_none());
        assert!(ready.data.detail.contains("outside the published search"));
    }

    #[test]
    fn replacing_hovered_photo_retires_the_old_texture_identity() {
        let mut hover = GalleryHover::default();
        let path = Path::new("/photos/replaced.png");
        hover.texture_for(path, 1, 128, None);
        let before = hover.key.as_ref().unwrap().2;
        hover.texture_for(path, 2, 128, None);
        assert_ne!(hover.key.as_ref().unwrap().2, before);
    }

    #[test]
    fn gallery_hover_requests_native_edge_and_evicts_on_retain() {
        let mut hover = GalleryHover::default();
        let path_a = Path::new("/photos/a.png");
        let path_b = Path::new("/photos/b.png");

        // Request native edge 2048 for photo A with fallback
        let fallback = Some((egui::TextureId::Managed(42), egui::vec2(128.0, 128.0)));
        let result = hover.texture_for(path_a, 1, 2048, fallback);
        assert_eq!(result, fallback);
        assert!(hover.key.is_some());
        assert_eq!(hover.key.as_ref().unwrap().0, path_a);
        assert_eq!(hover.key.as_ref().unwrap().1, 2048);

        // Retain with same hovered path preserves key
        hover.retain(Some(path_a));
        assert!(hover.key.is_some());

        // Retain with different hovered path or None clears cache
        hover.retain(Some(path_b));
        assert!(hover.key.is_none());
    }

    fn write_test_gif(path: &Path, frame_count: usize) {
        use image::codecs::gif::{GifEncoder, Repeat};
        let mut bytes = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut bytes);
            encoder.set_repeat(Repeat::Infinite).unwrap();
            let frames = (0..frame_count).map(|idx| {
                let color = if idx % 2 == 0 {
                    image::Rgba([255, 0, 0, 255])
                } else {
                    image::Rgba([0, 255, 0, 255])
                };
                image::Frame::from_parts(
                    image::RgbaImage::from_pixel(4, 4, color),
                    0,
                    0,
                    image::Delay::from_numer_denom_ms(100, 1),
                )
            });
            encoder.encode_frames(frames).unwrap();
        }
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn animated_gif_hover_loads_frames_while_still_gif_stays_static() {
        let folder = tempfile::tempdir().unwrap();
        let animated_path = folder.path().join("animated.gif");
        let still_path = folder.path().join("still.gif");
        write_test_gif(&animated_path, 3);
        write_test_gif(&still_path, 1);
        let entries = crate::file_manager::filesystem::read_directory(
            folder.path(),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap()
        .entries;
        let animated_rev = entries
            .iter()
            .find(|e| e.path == animated_path)
            .unwrap()
            .revision;
        let still_rev = entries
            .iter()
            .find(|e| e.path == still_path)
            .unwrap()
            .revision;

        let ctx = egui::Context::default();
        let mut hover = GalleryHover::default();

        hover.texture_for(&animated_path, animated_rev, 128, None);
        let id = hover.key.as_ref().unwrap().2;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while hover.cache.get(id).is_none() {
            hover.poll(&ctx);
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        hover.poll(&ctx);
        assert!(hover.cache.get(id).unwrap().data.animated_frames.is_some());
        assert!(hover.animation.texture().is_some());

        hover.texture_for(&still_path, still_rev, 128, None);
        let still_id = hover.key.as_ref().unwrap().2;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while hover.cache.get(still_id).is_none() {
            hover.poll(&ctx);
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        hover.poll(&ctx);
        assert!(
            hover
                .cache
                .get(still_id)
                .unwrap()
                .data
                .animated_frames
                .is_none()
        );
        assert!(hover.animation.texture().is_none());
        assert!(
            hover
                .texture_for(&still_path, still_rev, 128, None)
                .is_some()
        );
    }
}
