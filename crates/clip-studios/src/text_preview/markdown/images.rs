//! Bounded, off-UI-thread local and Hugo-`static` image decoding cache for Markdown.

use little_clip_core::{
    BackgroundJobs, JobError,
    file_source::{FileSource, ReadCheck},
    jobs::task::Task,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const MAX_CACHED_IMAGES: usize = 192;
const MAX_IMAGE_PIXELS: usize = 32 * 1024 * 1024;
const MAX_PENDING_IMAGES: usize = 4;
const MARKDOWN_IMAGE_EDGE: u32 = 1280;
const LOAD_TIMEOUT: Duration = Duration::from_secs(20);
const RETRY_DELAY: Duration = Duration::from_millis(250);
const GUARDED_LEASE: Duration = Duration::from_secs(5);

type AssetAuthorization = dyn Fn(&Path) -> Result<ReadCheck, String> + Send + Sync;

/// Source identity and the host's authorization for dependent Markdown assets.
#[derive(Clone, Default)]
pub struct MarkdownAssetScope {
    source: Option<FileSource>,
    origin: ReadCheck,
    authorize: Option<Arc<AssetAuthorization>>,
}

impl MarkdownAssetScope {
    pub fn for_source(source: FileSource) -> Self {
        Self {
            source: Some(source),
            ..Self::default()
        }
    }

    pub fn with_authorization(
        mut self,
        origin: ReadCheck,
        authorize: impl Fn(&Path) -> Result<ReadCheck, String> + Send + Sync + 'static,
    ) -> Self {
        self.origin = origin;
        self.authorize = Some(Arc::new(authorize));
        self
    }

    pub(crate) fn replace_source(&mut self, source: Option<FileSource>) {
        self.source = source;
    }

    pub(super) fn verify_origin(&self, path: &Path, cancel: &AtomicBool) -> Result<(), String> {
        self.origin.validate(cancel)?;
        if let Some(source) = &self.source
            && FileSource::capture(path)? != *source
        {
            return Err("Markdown source changed".into());
        }
        Ok(())
    }

    fn asset_check(self, doc_path: PathBuf, asset: &Path) -> Result<ReadCheck, String> {
        let asset_check = self
            .authorize
            .as_ref()
            .map(|authorize| authorize(asset))
            .transpose()?
            .unwrap_or_default();
        Ok(ReadCheck::new(move |cancel| {
            self.verify_origin(&doc_path, cancel)?;
            asset_check.validate(cancel)
        }))
    }
}

struct LoadedImage {
    color_image: egui::ColorImage,
    pixel_size: [u32; 2],
}

enum CacheEntry {
    Loading {
        task: Task<Option<LoadedImage>>,
    },
    RetryAt(Instant),
    Ready {
        texture: egui::TextureHandle,
        pixel_size: [u32; 2],
        validated: Instant,
    },
    Unavailable,
}

pub(in crate::text_preview) enum ImageStatus {
    Loading,
    Ready {
        texture: egui::TextureHandle,
        pixel_size: [u32; 2],
    },
    Unavailable,
}

#[derive(Default)]
pub(crate) struct ImageCache {
    base_doc: Option<PathBuf>,
    #[cfg(feature = "obsidian-bases")]
    bases: super::bases::Cache,
    entries: HashMap<String, CacheEntry>,
    pub(crate) scope: MarkdownAssetScope,
}

impl ImageCache {
    pub(super) fn set_base_path(&mut self, path: Option<&Path>) {
        if self.base_doc.as_deref() != path {
            self.base_doc = path.map(Path::to_path_buf);
            self.clear();
        }
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        #[cfg(feature = "obsidian-bases")]
        self.bases.clear();
    }

    #[cfg(feature = "obsidian-bases")]
    pub(super) fn show_base(&mut self, ui: &mut egui::Ui, id: u64, text: &str, is_reference: bool) {
        let origin = self
            .base_doc
            .as_deref()
            .filter(|_| self.scope.authorize.is_none() && self.scope.source.is_some());
        self.bases
            .show(ui, id, text, is_reference, origin, &self.scope);
    }

    // Poll the whole session once per frame, including images in collapsed
    // details or inactive tabs. Their jobs must release admission slots too.
    pub(super) fn poll(&mut self, ctx: &egui::Context) {
        #[cfg(feature = "obsidian-bases")]
        self.bases.poll(ctx);
        for (reference, entry) in &mut self.entries {
            let CacheEntry::Loading { task } = entry else {
                continue;
            };
            let Some(delivery) = task.poll() else {
                ctx.request_repaint_after(Duration::from_millis(24));
                continue;
            };
            *entry = match delivery {
                Ok(Some(loaded)) => CacheEntry::Ready {
                    texture: ctx.load_texture(
                        format!("md_img:{reference}"),
                        loaded.color_image,
                        egui::TextureOptions::LINEAR,
                    ),
                    pixel_size: loaded.pixel_size,
                    validated: Instant::now(),
                },
                Err(JobError::QueueFull) => CacheEntry::RetryAt(Instant::now() + RETRY_DELAY),
                _ => CacheEntry::Unavailable,
            };
        }
    }

    fn capacity(&self) -> Result<(), ImageStatus> {
        if self.entries.len() >= MAX_CACHED_IMAGES {
            return Err(ImageStatus::Unavailable);
        }
        // Reserve space for each in-flight decode at its maximum size.
        let mut pixels = 0;
        let mut pending = 0;
        for entry in self.entries.values() {
            match entry {
                CacheEntry::Ready {
                    pixel_size: [w, h], ..
                } => pixels += *w as usize * *h as usize,
                CacheEntry::Loading { .. } => pending += 1,
                _ => {}
            }
        }
        if pending >= MAX_PENDING_IMAGES {
            return Err(ImageStatus::Loading);
        }
        if pixels + (pending + 1) * (MARKDOWN_IMAGE_EDGE as usize).pow(2) > MAX_IMAGE_PIXELS {
            return Err(ImageStatus::Unavailable);
        }
        Ok(())
    }

    pub(super) fn resolve(&mut self, ui: &egui::Ui, reference: &str) -> ImageStatus {
        let Some(doc_path) = self.base_doc.as_ref() else {
            return ImageStatus::Unavailable;
        };
        match self.entries.get(reference) {
            Some(CacheEntry::Ready {
                texture,
                pixel_size,
                validated,
            }) => {
                let remaining = GUARDED_LEASE.saturating_sub(validated.elapsed());
                let guarded = self.scope.authorize.is_some();
                if !guarded || !remaining.is_zero() {
                    if guarded && ui.clip_rect().intersects(ui.available_rect_before_wrap()) {
                        ui.ctx().request_repaint_after(remaining);
                    }
                    return ImageStatus::Ready {
                        texture: texture.clone(),
                        pixel_size: *pixel_size,
                    };
                }
            }
            Some(CacheEntry::Loading { .. }) => return ImageStatus::Loading,
            Some(CacheEntry::RetryAt(due)) if Instant::now() < *due => {
                ui.ctx()
                    .request_repaint_after(due.saturating_duration_since(Instant::now()));
                return ImageStatus::Loading;
            }
            Some(CacheEntry::Unavailable) => return ImageStatus::Unavailable,
            None if is_obviously_external(reference) => return ImageStatus::Unavailable,
            _ => {}
        }
        self.entries.remove(reference);
        if let Err(status) = self.capacity() {
            return status;
        }
        let task = spawn_image_load(doc_path.clone(), reference.to_owned(), self.scope.clone());
        self.entries
            .insert(reference.to_owned(), CacheEntry::Loading { task });
        ui.ctx().request_repaint_after(Duration::from_millis(24));
        ImageStatus::Loading
    }
}

fn spawn_image_load(
    doc_path: PathBuf,
    reference: String,
    scope: MarkdownAssetScope,
) -> Task<Option<LoadedImage>> {
    Task::start(BackgroundJobs::global(), LOAD_TIMEOUT, move |cancel| {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        scope.verify_origin(&doc_path, cancel).ok()?;
        let resolved =
            little_clip_core::markdown_assets::resolve_document_asset(&doc_path, &reference)?;
        let check = scope.asset_check(doc_path, resolved.path()).ok()?;
        let thumb = little_clip_core::gallery_image::thumbnail::load_checked(
            resolved.path(),
            MARKDOWN_IMAGE_EDGE,
            1,
            Some(&resolved),
            &check,
            cancel,
        )?;
        if thumb.width == 0 || thumb.height == 0 {
            return None;
        }
        let expected_bytes = (thumb.width as usize)
            .checked_mul(thumb.height as usize)?
            .checked_mul(4)?;
        if thumb.premultiplied_rgba.len() != expected_bytes {
            return None;
        }
        let pixel_size = [thumb.width, thumb.height];
        let color_image = egui::ColorImage::from_rgba_premultiplied(
            [thumb.width as usize, thumb.height as usize],
            &thumb.premultiplied_rgba,
        );
        Some(LoadedImage {
            color_image,
            pixel_size,
        })
    })
}

fn is_obviously_external(reference: &str) -> bool {
    let trimmed = reference.trim().to_ascii_lowercase();
    trimmed.is_empty()
        || trimmed.starts_with('#')
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("data:")
        || trimmed.starts_with("file:")
        || trimmed.starts_with("javascript:")
        || trimmed.starts_with("vbscript:")
        || trimmed.starts_with("blob:")
        || trimmed.starts_with("mailto:")
        || trimmed.starts_with("//")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_asset_scope_is_checked_for_each_load_including_cache_reuse() {
        let fixture = tempfile::tempdir().unwrap();
        let document = fixture.path().join("page.md");
        let asset = fixture.path().join("chart.png");
        std::fs::write(&document, "![Chart](chart.png)").unwrap();
        image::RgbaImage::from_pixel(8, 4, image::Rgba([10, 80, 120, 255]))
            .save(&asset)
            .unwrap();
        let permitted = Arc::new(AtomicBool::new(true));
        let policy = permitted.clone();
        let scope = MarkdownAssetScope::for_source(FileSource::capture(&document).unwrap())
            .with_authorization(ReadCheck::default(), move |path| {
                assert_eq!(path, asset);
                let policy = policy.clone();
                Ok(ReadCheck::new(move |_| {
                    if policy.load(Ordering::Relaxed) {
                        Ok(())
                    } else {
                        Err("Image is outside the active preview scope".into())
                    }
                }))
            });
        let load = || {
            let task = spawn_image_load(document.clone(), "chart.png".into(), scope.clone());
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(result) = task.poll() {
                    break result.unwrap();
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
        };

        assert!(load().is_some());
        permitted.store(false, Ordering::Relaxed);
        assert!(load().is_none());
    }
}
