//! Cache only finished orbit images. Renderer resources belong to the current
//! job. Surveys record the exact companion revisions used to render the views.
use super::{
    Progress, SIZE, Work,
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
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::SyncSender,
    },
};

// Workers update this hint before importing. The UI never probes the host,
// starts conservatively and can fill the spare slots on its next paint.
static EXTRA: AtomicUsize = AtomicUsize::new(0);

pub(super) fn can_expand(path: &Path, size: u64, running: usize) -> bool {
    running < EXTRA.load(Ordering::Relaxed) && small_import(path, size)
}

fn small_import(path: &Path, size: u64) -> bool {
    path.extension().is_some_and(|ext| {
        ext.eq_ignore_ascii_case("scad") || (ext.eq_ignore_ascii_case("obj") && size <= 8 << 20)
    })
}

fn spare_slots(headroom: u64, cpus: usize) -> usize {
    // Leave room for rendering and the host alongside each two-thread
    // evaluator. Allow twice its 1.5 GiB address-space cap per active row.
    let by_memory = (headroom / (3 << 30)) as usize;
    (cpus / 3)
        .min(by_memory)
        .saturating_sub(super::ORDINARY)
        .min(super::EXTRA_IMPORTS)
}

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

struct Orbit {
    views: Vec<Progress>,
    companions: backend::Companions,
}

static VIEWS: Cache<(Option<MeshId>, AppPalette), Orbit> = Cache::new(16 << 20);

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
    work: Work,
) -> Result<bool, String> {
    // Keep the single-import limit for large assets or when host/cgroup
    // headroom is low or unknown, even if a prior sample allowed more.
    static HEAVY: Mutex<()> = Mutex::new(());
    backend::cancelled(cancel)?;
    let headroom = memory::cache_headroom().unwrap_or(0);
    if small_import(path, 0) {
        let cpus = std::thread::available_parallelism().map_or(1, usize::from);
        let slots = spare_slots(headroom, cpus);
        EXTRA.store(slots, Ordering::Relaxed);
        if matches!(work, Work::Extra(earlier) if earlier >= slots) {
            return Ok(false);
        }
    }
    let (mut file, source) = check.open(path, None, cancel)?;
    if matches!(work, Work::Extra(_)) && !small_import(path, source.observed_size()) {
        return Ok(false);
    }
    let heavy = source.observed_size() > 32 << 20 || headroom < 6 << 30;
    let _serial = heavy.then(|| HEAVY.lock().unwrap_or_else(|e| e.into_inner()));
    let request = Request {
        source,
        revision,
        check,
        cancel,
        tx,
    };
    request.validate()?;
    let complete = if work == Work::Step {
        request.step(path, &mut file, palette)?
    } else {
        request.preview(palette, None)?;
        true
    };
    request.source.check_file(&file)?;
    Ok(complete)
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

    fn step(
        &self,
        path: &Path,
        file: &mut std::fs::File,
        palette: AppPalette,
    ) -> Result<bool, String> {
        let model = self.check.read(self.cancel, || {
            Model3d::step_preview_input(path, file, self.cancel)
        })?;
        let Some(mesh) = model else { return Ok(false) };
        let interim = mesh.is_step_outline();
        let asset = Asset::Mesh(mesh, Default::default());
        if interim {
            self.render(&asset, &palette)?;
        } else {
            self.preview(palette, Some(asset))?;
        }
        Ok(!interim)
    }

    fn can_defer_import(path: &Path) -> bool {
        // Survey inputs can be checked without sampling any points. A GLB
        // can also contain a mesh, so keep the guarded importer in charge.
        little_clip_core::model3d::is_survey(path)
            || little_clip_scene::is_splat_file(path)
                && !path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("glb"))
    }

    fn preview(&self, palette: AppPalette, prepared: Option<Asset>) -> Result<(), String> {
        let path = self.source.path();
        let open = || {
            self.check
                .read(self.cancel, || Asset::open(path, &self.source, self.cancel))
        };
        let prepared = match prepared {
            None if !Self::can_defer_import(path) => Some(open()?),
            other => other,
        };
        let key = match &prepared {
            Some(asset @ Asset::Mesh(mesh, _)) if Arc::strong_count(mesh) == 1 => {
                // An uncached mesh with unknown dependencies can never get a hit.
                return self.render(asset, &palette).map(drop);
            }
            Some(Asset::Mesh(mesh, _)) => Some(MeshId(Arc::downgrade(mesh))),
            _ => None,
        };
        let mut generated = false;
        let orbit = VIEWS.load_checked(
            &self.source,
            (key, palette.clone()),
            self.cancel,
            |orbit| self.check.validate(self.cancel).is_ok() && orbit.companions.current(path),
            || {
                generated = true;
                let asset = prepared.map_or_else(open, Ok)?;
                self.cache_entry(asset, &palette)
            },
        )?;
        if !generated {
            for frame in &orbit.views {
                self.publish(frame)?;
            }
        }
        Ok(())
    }

    fn cache_entry(&self, asset: Asset, palette: &AppPalette) -> Result<(Orbit, usize), String> {
        let views = self.render(&asset, palette)?;
        let companions = match asset {
            Asset::Mesh(_, companions) => companions,
            Asset::Gaussian(_) => backend::Companions::default(),
        };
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
        let cost = bytes + extra + companions.cost() + views.capacity() * size_of::<Progress>();
        Ok((Orbit { views, companions }, cost))
    }

    fn render(&self, asset: &Asset, palette: &AppPalette) -> Result<Vec<Progress>, String> {
        let fallback = if let Asset::Gaussian(scene) = asset {
            let first = self.cpu_view(scene, 0)?;
            self.publish(&first)?;
            Some((scene, first))
        } else {
            None
        };
        self.validate()?;
        match (asset.renderer(palette), fallback) {
            (Ok((renderer, metadata)), _) => self.render_views(renderer, metadata),
            (Err(error), None) => Err(error),
            (Err(_), Some((scene, first))) => {
                // Keep all four views usable on machines without a GPU backend.
                let mut frames = vec![first];
                for view in 1..4 {
                    let frame = self.cpu_view(scene, view)?;
                    self.publish(&frame)?;
                    frames.push(frame);
                }
                Ok(frames)
            }
        }
    }

    fn render_views(
        &self,
        mut renderer: backend::Renderer,
        metadata: backend::Metadata,
    ) -> Result<Vec<Progress>, String> {
        let mut frames = Vec::with_capacity(4);
        let metadata = Arc::new(metadata);
        if let backend::Renderer::Mesh { model, rasterizer } = &renderer
            && backend::preview_elements(model) >= 2_000
        {
            return self.mesh_views(model, rasterizer, metadata);
        }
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

    // Each projection reads the same immutable, bounded display geometry.
    // Publish face zero immediately, then use the shared CPU pool for the
    // other three. GPU-backed splats keep their sequential renderer.
    fn mesh_views(
        &self,
        model: &Model3d,
        rasterizer: &little_clip_render::ScreenRenderer,
        metadata: Arc<backend::Metadata>,
    ) -> Result<Vec<Progress>, String> {
        use rayon::prelude::*;
        let draw = |view| {
            backend::cancelled(self.cancel)?;
            let image = backend::draw_mesh(
                model,
                rasterizer,
                backend::camera(view, 0.),
                SIZE,
                self.cancel,
            )?;
            Ok(Progress {
                metadata: metadata.clone(),
                view,
                image: Arc::new(image),
            })
        };
        let first = self.check.read(self.cancel, || draw(0))?;
        self.publish(&first)?;
        let rest = self.check.read(self.cancel, || {
            (1..4)
                .into_par_iter()
                .map(draw)
                .collect::<Result<Vec<_>, String>>()
        })?;
        for frame in &rest {
            self.publish(frame)?;
        }
        Ok(std::iter::once(first).chain(rest).collect())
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
    fn step_boundary_views_are_temporary_and_planar_views_are_reusable() {
        use little_clip_core::zip_content;
        let fixture = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../little-clip-core/tests/fixtures/models/box-cad.zip"
        ));
        let mut zip = zip_content::archive(fixture).unwrap();
        let part = zip_content::entry(&mut zip, "box.step", 32 << 10).unwrap();
        let text = std::str::from_utf8(&part).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model.stp");
        let prepare = || {
            let entry = fs::read_dir(dir.path()).unwrap().next().unwrap().unwrap();
            filesystem::read_entry(entry, false).revision
        };
        let views = |revision| {
            let (tx, rx) = mpsc::sync_channel(5);
            let complete = run(
                &path,
                revision,
                AppPalette::default(),
                ReadCheck::default(),
                &false.into(),
                tx,
                Work::Step,
            )?;
            Ok::<_, String>((complete, rx.try_iter().collect::<Vec<_>>()))
        };
        // The surface model still has the box's edges, but lacks an
        // unambiguous closed solid for the planar tessellator.
        fs::write(
            &path,
            text.replace(
                "MANIFOLD_SOLID_BREP('',#16)",
                "SHELL_BASED_SURFACE_MODEL('',(#16))",
            ),
        )
        .unwrap();
        let old = prepare();
        let (done, edges) = views(old).unwrap();
        assert!(!done);
        assert_eq!(edges.len(), 4);
        for frame in edges {
            let backend::Metadata::Mesh { summary, .. } = frame.metadata.as_ref() else {
                panic!()
            };
            assert!(summary.contains("edges"));
            assert!(
                frame
                    .image
                    .pixels()
                    .any(|p| p != frame.image.get_pixel(0, 0))
            );
        }
        fs::write(&path, &part).unwrap();
        assert!(views(old).is_err());
        let revision = prepare();
        let (done, solid) = views(revision).unwrap();
        assert!(done);
        assert_eq!(solid.len(), 4);
        let (_, cached) = views(revision).unwrap();
        assert!(Arc::ptr_eq(&solid[0].image, &cached[0].image));
        fs::write(&path, "not a STEP file").unwrap();
        let (done, frames) = views(prepare()).unwrap();
        assert!(!done && frames.is_empty());
    }

    #[test]
    fn extra_import_jobs_require_both_memory_and_cpu_headroom() {
        assert!(small_import(Path::new("row.OBJ"), 8 << 20));
        assert!(!small_import(Path::new("huge.obj"), (8 << 20) + 1));
        assert_eq!(spare_slots(0, 32), 0);
        assert_eq!(spare_slots(8 << 30, 32), 0);
        assert_eq!(spare_slots(64 << 30, 8), 0);
        assert_eq!(spare_slots(9 << 30, 32), 1);
        assert_eq!(spare_slots(64 << 30, 12), 2);
        assert_eq!(spare_slots(64 << 30, 32), 3);
    }

    #[test]
    fn stale_extra_slot_defers_before_opening_another_project() {
        let (tx, rx) = mpsc::sync_channel(5);
        let rendered = run(
            Path::new("pending.SCAD"),
            0,
            AppPalette::default(),
            ReadCheck::new(|_| Err("must not open".into())),
            &false.into(),
            tx,
            Work::Extra(super::super::EXTRA_IMPORTS),
        )
        .unwrap();
        assert!(!rendered);
        assert_eq!(rx.try_iter().count(), 0);
        for name in [
            "model.stl",
            "assembly.step",
            "survey.splat",
            "board.scad.bak",
        ] {
            assert!(!small_import(Path::new(name), 0));
        }
    }

    #[test]
    fn source_only_scad_reports_the_reason_without_publishing_empty_views() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.scad");
        fs::write(&path, "include <../outside.scad>\ncube();").unwrap();
        let entry = fs::read_dir(dir.path()).unwrap().next().unwrap().unwrap();
        let revision = filesystem::read_entry(entry, false).revision;
        let (tx, rx) = mpsc::sync_channel(5);
        let result = run(
            &path,
            revision,
            AppPalette::default(),
            ReadCheck::default(),
            &false.into(),
            tx,
            Work::Ordinary,
        );
        assert!(
            result
                .unwrap_err()
                .contains("Unavailable external OpenSCAD reference")
        );
        assert_eq!(rx.try_iter().count(), 0);
    }

    fn row_views(path: &Path) -> Vec<Progress> {
        let entry = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(Result::unwrap)
            .find(|item| item.path() == path)
            .unwrap();
        let revision = filesystem::read_entry(entry, false).revision;
        let (tx, rx) = mpsc::sync_channel(5);
        run(
            path,
            revision,
            AppPalette::default(),
            ReadCheck::default(),
            &false.into(),
            tx,
            Work::Ordinary,
        )
        .unwrap();
        let views = rx.try_iter().collect::<Vec<_>>();
        assert_eq!(views.len(), 4);
        views
    }

    #[test]
    fn dense_mesh_workers_match_the_serial_orbit_in_publication_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dense.obj");
        let faces = "f 1 2 3\nf 4 1 3\n".repeat(1_100);
        fs::write(
            &path,
            format!("v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\n{faces}"),
        )
        .unwrap();
        let views = row_views(&path);
        let mesh = Model3d::load_cached(&path).unwrap();
        let asset = Asset::Mesh(mesh, Default::default());
        let (mut renderer, _) = asset.renderer(&AppPalette::default()).unwrap();
        for (i, view) in views.iter().enumerate() {
            let serial =
                backend::render(&mut renderer, backend::camera(i, 0.), SIZE, &false.into())
                    .unwrap();
            assert_eq!(view.view, i);
            assert_eq!(*view.image, serial.image);
        }
    }

    #[test]
    fn survey_orbits_replay_all_views_and_follow_the_exact_colmap_export() {
        let fixtures =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../little-clip-core/tests/fixtures/models");
        for name in ["survey.las", "survey.laz", "atrium.e57"] {
            let path = fixtures.join(name);
            let first = row_views(&path);
            let cached = row_views(&path);
            for (a, b) in first.iter().zip(cached) {
                assert!(Arc::ptr_eq(&a.image, &b.image), "{name}");
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("images.txt");
        for name in ["images.txt", "cameras.txt"] {
            fs::copy(fixtures.join("colmap").join(name), dir.path().join(name)).unwrap();
        }
        let cameras = row_views(&path);
        let points = dir.path().join("points3D.txt");
        fs::copy(fixtures.join("colmap/points3D.txt"), &points).unwrap();
        let complete = row_views(&path);
        assert_ne!(cameras[0].image, complete[0].image);
        let replay = row_views(&path);
        assert!(Arc::ptr_eq(&complete[0].image, &replay[0].image));
        fs::write(&points, "1 1.2 0.0 0.0 255 184 65 0.5\n").unwrap();
        let reduced = row_views(&path);
        assert_ne!(complete[0].image, reduced[0].image);
        fs::remove_file(points).unwrap();
        let removed = row_views(&path);
        assert_eq!(removed[0].image, cameras[0].image);
        assert!(!Arc::ptr_eq(&removed[0].image, &reduced[0].image));
    }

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
                Work::Ordinary,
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
