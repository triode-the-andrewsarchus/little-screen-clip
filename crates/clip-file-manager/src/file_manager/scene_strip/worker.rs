//! Cache only finished orbit images. Renderer resources belong to the current
//! job, and the model loader continues to own all dependency validation.
use super::{
    Progress, SIZE,
    backend::{self, Asset},
};
use crate::{
    file_manager::filesystem,
    file_source::{FileSource, ReadCheck},
};
use little_clip_core::{memory, model3d::Model3d, palette::AppPalette, preview_cache::Cache};
use little_clip_scene::SplatScene;
use std::{
    path::Path,
    sync::{Arc, Mutex, Weak, atomic::AtomicBool, mpsc::SyncSender},
};

// A fresh import (including one caused by a changed texture) gets a new
// allocation. Holding a weak reference prevents address reuse without keeping
// the geometry or external resources alive.
struct MeshId(Weak<Model3d>);
impl PartialEq for MeshId {
    fn eq(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for MeshId {}

static VIEWS: Cache<(Option<MeshId>, AppPalette), Vec<Progress>> = Cache::new(16 << 20);

struct Request<'a> {
    source: FileSource,
    revision: u64,
    check: ReadCheck,
    cancel: &'a AtomicBool,
    tx: SyncSender<Progress>,
}

pub(super) fn run(
    path: &Path,
    revision: u64,
    palette: AppPalette,
    check: ReadCheck,
    cancel: &AtomicBool,
    tx: SyncSender<Progress>,
) -> Result<(), String> {
    // Two ordinary rows may render together. Keep the single-import limit
    // for large assets or when host/cgroup headroom is low or unknown.
    static HEAVY: Mutex<()> = Mutex::new(());
    backend::cancelled(cancel)?;
    let source = check.read(cancel, || FileSource::capture(path))?;
    let heavy =
        source.observed_size() > 32 << 20 || memory::cache_headroom().unwrap_or(0) < 6 << 30;
    let _serial = heavy.then(|| HEAVY.lock().unwrap_or_else(|e| e.into_inner()));
    let request = Request {
        source,
        revision,
        check,
        cancel,
        tx,
    };
    request.validate()?;
    request.preview(palette)
}

impl Request<'_> {
    fn validate(&self) -> Result<(), String> {
        backend::cancelled(self.cancel)?;
        self.check.validate(self.cancel)?;
        self.source.check()?;
        filesystem::check_revision(self.source.path(), self.revision)
    }

    fn publish(&self, frame: &Progress) -> Result<(), String> {
        self.validate()?;
        self.tx
            .send(frame.clone())
            .map_err(|_| "Scene preview retired".to_owned())
    }

    fn preview(&self, palette: AppPalette) -> Result<(), String> {
        let path = self.source.path();
        // Standalone splats need no second decode on a hit. A GLB can also
        // contain a mesh, so keep the normal guarded importer in charge.
        let standalone = little_clip_scene::is_splat_file(path)
            && !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("glb"));
        let open = || {
            self.check
                .read(self.cancel, || Asset::open(path, &self.source, self.cancel))
        };
        let prepared = (!standalone).then(open).transpose()?;
        let key = match &prepared {
            Some(asset @ Asset::Mesh(mesh)) if Arc::strong_count(mesh) == 1 => {
                // An uncached mesh (e.g. a survey) can never get a hit.
                return self.render(asset, &palette).map(drop);
            }
            Some(Asset::Mesh(mesh)) => Some(MeshId(Arc::downgrade(mesh))),
            _ => None,
        };
        let mut generated = false;
        let frames = VIEWS.load(&self.source, (key, palette.clone()), self.cancel, || {
            generated = true;
            let asset = match prepared {
                Some(asset) => asset,
                None => open()?,
            };
            self.cache_entry(&asset, &palette)
        })?;
        if !generated {
            for frame in frames.iter() {
                self.publish(frame)?;
            }
        }
        Ok(())
    }

    fn cache_entry(
        &self,
        asset: &Asset,
        palette: &AppPalette,
    ) -> Result<(Vec<Progress>, usize), String> {
        let views = self.render(asset, palette)?;
        let bytes = views
            .iter()
            .map(|v| v.image.as_raw().capacity())
            .sum::<usize>();
        // All four views share metadata.
        let extra = match views.first().map(|v| v.metadata.as_ref()) {
            Some(backend::Metadata::Mesh {
                summary,
                preview_count,
                properties,
                ..
            }) => summary.capacity() + preview_count.capacity() + properties.capacity(),
            _ => 0,
        };
        Ok((views, bytes + extra))
    }

    fn render(&self, asset: &Asset, palette: &AppPalette) -> Result<Vec<Progress>, String> {
        let mut frames = Vec::with_capacity(4);
        if let Asset::Gaussian(scene) = asset {
            let first = self.cpu_view(scene, 0)?;
            self.publish(&first)?;
            frames.push(first);
        }
        self.validate()?;
        let (mut renderer, metadata) = match asset.renderer(palette) {
            Ok(loaded) => loaded,
            Err(error) => {
                // Keep all four views usable on machines without a GPU backend.
                let Asset::Gaussian(scene) = asset else {
                    return Err(error);
                };
                for view in 1..4 {
                    let frame = self.cpu_view(scene, view)?;
                    self.publish(&frame)?;
                    frames.push(frame);
                }
                return Ok(frames);
            }
        };
        frames.clear();
        let metadata = Arc::new(metadata);
        for view in 0..4 {
            let frame = self.check.read(self.cancel, || {
                backend::render(&mut renderer, backend::camera(view, 0.), SIZE, self.cancel)
            })?;
            let progress = Progress {
                metadata: metadata.clone(),
                view,
                image: Arc::new(frame.image),
            };
            self.publish(&progress)?;
            frames.push(progress);
        }
        Ok(frames)
    }

    fn cpu_view(&self, scene: &SplatScene, view: usize) -> Result<Progress, String> {
        let image = scene
            .strip_thumbnail(backend::camera(view, 0.), SIZE, self.cancel)
            .map_err(|error| error.to_string())?;
        Ok(Progress {
            metadata: Arc::new(backend::gaussian_metadata(scene, true)),
            image: Arc::new(image),
            view,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, sync::mpsc};

    #[test]
    fn orbit_cache_replays_all_views_and_revalidates_companions_and_access() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("face.obj");
        let mtl = temp.path().join("face.mtl");
        fs::write(
            &path,
            "mtllib face.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl paint\nf 1 2 3\n",
        )
        .unwrap();
        let revision = filesystem::read_entry(
            fs::read_dir(temp.path()).unwrap().next().unwrap().unwrap(),
            false,
        )
        .revision;
        fs::write(&mtl, "newmtl paint\nKd 1 0 0\n").unwrap();
        let views = |palette, check, cancelled| {
            let (tx, rx) = mpsc::sync_channel(5);
            run(
                &path,
                revision,
                palette,
                check,
                &AtomicBool::new(cancelled),
                tx,
            )?;
            let views = rx.try_iter().collect::<Vec<_>>();
            assert_eq!(
                views.iter().map(|v| v.view).collect::<Vec<_>>(),
                [0, 1, 2, 3]
            );
            Ok::<_, String>(views)
        };
        let render = || views(AppPalette::default(), ReadCheck::default(), false).unwrap();
        let first = render();
        let cached = render();
        for (a, b) in first.iter().zip(cached.iter()) {
            assert!(Arc::ptr_eq(&a.image, &b.image));
        }
        let denied = ReadCheck::new(|_| Err("retired search source".into()));
        assert!(views(AppPalette::default(), denied, false).is_err());
        assert!(views(AppPalette::default(), ReadCheck::default(), true).is_err());
        let mut palette = AppPalette::default();
        palette.colors.surface_recessed = "#12ab34".into();
        let changed = views(palette, ReadCheck::default(), false).unwrap();
        assert_ne!(
            first[0].image.get_pixel(0, 0),
            changed[0].image.get_pixel(0, 0)
        );
        fs::write(&mtl, "newmtl paint\nKd 0 0 1\n\n").unwrap();
        let blue = render();
        assert!(
            first
                .iter()
                .zip(blue.iter())
                .any(|(a, b)| a.image != b.image)
        );
        fs::write(&path, "v 0 0 0\n").unwrap();
        assert!(views(AppPalette::default(), ReadCheck::default(), false).is_err());
    }

    #[test]
    fn interim_splat_image_precedes_renderer_creation_and_obeys_source_revision() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("small.splat");
        let mut bytes = [0f32, 0., 0., 0.1, 0.2, 0.3]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>();
        bytes.extend([255, 30, 10, 255, 255, 128, 128, 128]);
        fs::write(&path, bytes).unwrap();
        let revision = filesystem::read_entry(
            fs::read_dir(temp.path()).unwrap().next().unwrap().unwrap(),
            false,
        )
        .revision;
        let (tx, rx) = mpsc::sync_channel(5);
        let cancel = AtomicBool::new(false);
        let request = Request {
            source: FileSource::capture(&path).unwrap(),
            revision,
            check: ReadCheck::default(),
            cancel: &cancel,
            tx,
        };
        let scene = SplatScene::load(&path).unwrap();
        let frame = request.cpu_view(&scene, 0).unwrap();
        request.publish(&frame).unwrap();
        let received = rx.try_recv().unwrap();
        assert_eq!(received.image.dimensions(), (SIZE[0], SIZE[1]));
        assert!(matches!(
            *received.metadata,
            backend::Metadata::Gaussian { cpu: true, .. }
        ));
        fs::write(&path, b"changed").unwrap();
        assert!(request.publish(&frame).is_err());
        assert!(rx.try_recv().is_err());
    }
}
