use super::super::filesystem;
use crate::file_source::{FileSource, ReadCheck};
use image::RgbaImage;
use little_clip_core::{
    kernel_interface::DocumentResources,
    palette::AppPalette,
    presentation::model3d::{Model3d, ModelFormat},
};
use little_clip_scene::{OrbitCamera, SplatRenderer, SplatScene};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

const MESH_TRIANGLES: usize = 10_000;
#[derive(Clone)]
pub(super) enum Metadata {
    Gaussian {
        points: usize,
        center: [f32; 3],
        radius: f32,
        linear: bool,
        cpu: bool,
    },
    Mesh {
        summary: String,
        preview_count: String,
        properties: String,
        dimensions: [f32; 3],
        units: &'static str,
        color: &'static str,
        z_up: bool,
    },
}
pub(super) enum Renderer {
    Gaussian(Box<SplatRenderer>),
    Mesh {
        model: Arc<Model3d>,
        rasterizer: Box<little_clip_render::ScreenRenderer>,
    },
}
pub(super) struct Frame {
    pub image: RgbaImage,
    pub render_ms: f32,
}
pub(super) struct Loaded {
    pub renderer: Renderer,
    pub frame: Frame,
}

pub(super) enum Asset {
    Gaussian(Arc<SplatScene>),
    Mesh(Arc<Model3d>, Companions),
}

/// COLMAP requests only the two fixed sibling names for the selected export.
/// Remember absent files too, so adding camera poses to a point set invalidates it.
#[derive(Default)]
pub(super) struct Companions(Vec<(String, Option<Vec<u8>>)>);

impl Companions {
    fn component(root: Option<&DocumentResources>, name: &str) -> Option<(std::fs::File, Vec<u8>)> {
        let file = root?.open_reference(name).ok()?;
        let revision = FileSource::capture_file(&file).ok()?.revision_key();
        Some((file, revision))
    }

    fn open(&mut self, root: Option<&DocumentResources>, name: &str) -> Option<std::fs::File> {
        let (file, revision) = Self::component(root, name).unzip();
        self.0.push((name.to_owned(), revision));
        file
    }

    pub(super) fn current(&self, path: &Path) -> bool {
        if self.0.is_empty() {
            return true;
        }
        let root = path
            .parent()
            .and_then(|dir| DocumentResources::in_directory(dir).ok());
        self.0.iter().all(|(name, old)| {
            Self::component(root.as_ref(), name).map(|(_, revision)| revision) == *old
        })
    }

    pub(super) fn cost(&self) -> usize {
        self.0.capacity() * size_of::<(String, Option<Vec<u8>>)>()
            + self
                .0
                .iter()
                .map(|(name, stamp)| name.capacity() + stamp.as_ref().map_or(0, Vec::capacity))
                .sum::<usize>()
    }
}

impl Asset {
    pub(super) fn open(
        path: &Path,
        source: &FileSource,
        token: &AtomicBool,
    ) -> Result<Self, String> {
        cancelled(token)?;
        if let Some(scene) = splat(path)? {
            return Ok(Self::Gaussian(Arc::new(scene)));
        }
        let mut companions = Companions::default();
        let mesh = load_mesh(path, source, token, &mut companions)?;
        Ok(Self::Mesh(mesh, companions))
    }

    pub(super) fn renderer(&self, palette: &AppPalette) -> Result<(Renderer, Metadata), String> {
        match self {
            Self::Gaussian(scene) => {
                let renderer =
                    SplatRenderer::new(scene.clone()).map_err(|error| error.to_string())?;
                Ok((
                    Renderer::Gaussian(Box::new(renderer)),
                    gaussian_metadata(scene, false),
                ))
            }
            Self::Mesh(mesh, _) => Ok(mesh_renderer(mesh, palette)),
        }
    }
}

pub(super) fn gaussian_metadata(scene: &SplatScene, cpu: bool) -> Metadata {
    let (center, radius) = scene.framing();
    Metadata::Gaussian {
        points: scene.len(),
        center,
        radius,
        linear: scene.has_linear_color(),
        cpu,
    }
}

pub(super) fn load(
    path: &Path,
    revision: u64,
    view: usize,
    size: [u32; 2],
    palette: &AppPalette,
    token: &AtomicBool,
) -> Result<Loaded, String> {
    let source = FileSource::capture(path)?;
    filesystem::check_revision(path, revision)?;
    cancelled(token)?;
    let asset = Asset::open(path, &source, token)?;
    cancelled(token)?;
    let (mut renderer, _) = asset.renderer(palette)?;
    cancelled(token)?;
    let frame = render(&mut renderer, view, 0., size, token)?;
    source.check()?;
    filesystem::check_revision(path, revision)?;
    Ok(Loaded { renderer, frame })
}

/// A single framed view for an already isolated attachment.
pub(in crate::file_manager) fn thumbnail(
    path: &Path,
    edge: u32,
    token: &AtomicBool,
) -> Result<egui::ColorImage, String> {
    let source = FileSource::capture(path)?;
    let camera = camera(0, 0.);
    let image = match Asset::open(path, &source, token)? {
        Asset::Gaussian(scene) => scene
            .thumbnail(camera, edge, token)
            .map_err(|error| error.to_string())?,
        Asset::Mesh(mesh, _) => {
            let (mut renderer, _) = mesh_renderer(&mesh, &AppPalette::default());
            render(&mut renderer, 0, 0., [edge, edge], token)?.image
        }
    };
    source.check()?;
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as _, image.height() as _],
        image.as_raw(),
    ))
}

fn splat(path: &Path) -> Result<Option<SplatScene>, String> {
    if !little_clip_scene::is_splat_file(path) {
        return Ok(None);
    }
    match SplatScene::load(path) {
        Ok(scene) => Ok(Some(scene)),
        Err(little_clip_scene::SceneError::MeshGlb) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn load_mesh(
    path: &Path,
    source: &FileSource,
    token: &AtomicBool,
    companions: &mut Companions,
) -> Result<Arc<Model3d>, String> {
    let (mut input, _) = ReadCheck::default().open(path, Some(source), token)?;
    let mesh = if little_clip_core::model3d::is_survey(path) {
        let root = path
            .parent()
            .filter(|_| little_clip_core::model3d::is_colmap(path))
            .and_then(|folder| DocumentResources::in_directory(folder).ok());
        Arc::new(Model3d::load_spatial_input(
            path,
            &mut input,
            true,
            token,
            |name| companions.open(root.as_ref(), name),
        )?)
    } else {
        Model3d::load_cached_input_cancellable(path, input, 256 * 1024 * 1024, token)?
    };
    cancelled(token)?;
    // The viewer can still open and inspect the script. Empty projections
    // would hide the diagnostic and report four successful strip images.
    if let Some(error) = &mesh.details.scad_error {
        return Err(format!("OpenSCAD source only\n{error}"));
    }
    Ok(mesh)
}

pub(in crate::file_manager) fn spatial_thumbnail(
    mesh: Model3d,
    edge: u32,
    token: &AtomicBool,
) -> Result<egui::ColorImage, String> {
    let (mut renderer, _) = mesh_renderer(&Arc::new(mesh), &AppPalette::default());
    let frame = render(&mut renderer, 0, 0., [edge, edge], token)?;
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [edge as usize; 2],
        frame.image.as_raw(),
    ))
}

// Thin whole camera glyphs rather than discarding individual frustum edges.
fn preview_marks(mesh: &Model3d) -> Vec<little_clip_core::model3d::Mark> {
    let src = &mesh.details.marks;
    let cameras = mesh.details.cloud.as_ref().filter(|cloud| cloud.cameras);
    let points = cameras.map_or(src.len(), |c| c.sample_count());
    let mut result = Vec::new();
    if let Some(cloud) = cameras {
        // Reserve most of the strip budget for the point cloud.
        let stride = cloud.stations.len().div_ceil(128).max(1);
        for station in cloud.stations.iter().step_by(stride) {
            result.extend_from_slice(&src[station.marks.clone()]);
        }
    }
    let step = points.div_ceil(MESH_TRIANGLES - result.len()).max(1);
    result.extend(src[..points].iter().step_by(step).copied());
    result
}
fn preview_mesh(mesh: &Arc<Model3d>) -> Arc<Model3d> {
    // BVH has at most 2,048 joints. Keep the parsed motion channels shared
    // so the hover worker can pose it without reopening the file.
    if mesh.format == ModelFormat::Bvh {
        return mesh.clone();
    }
    // Every pure triangle importer can share the depth raster. Sampling
    // disconnected faces punches holes in FBX meshes and CAD assemblies.
    if (1..=little_clip_render::ScreenRenderer::SURFACE_TRIANGLE_LIMIT)
        .contains(&mesh.triangles.len())
        && mesh.details.marks.is_empty()
    {
        return mesh.clone();
    }
    Arc::new(line_preview(mesh, preview_marks(mesh)))
}

fn line_preview(mesh: &Model3d, marks: Vec<little_clip_core::model3d::Mark>) -> Model3d {
    let step = mesh.triangles.len().div_ceil(MESH_TRIANGLES).max(1);
    Model3d {
        name: mesh.name.clone(),
        format: mesh.format,
        details: little_clip_core::model3d::Details {
            marks,
            ..Default::default()
        },
        triangles: Vec::new(),
        thumbnail_triangles: mesh.triangles.iter().step_by(step).copied().collect(),
        min_bounds: mesh.min_bounds,
        max_bounds: mesh.max_bounds,
        center: mesh.center,
        size: mesh.size,
        max_dimension: mesh.max_dimension,
    }
}

fn motion_pose(model: &Model3d, elapsed: f64) -> Option<Model3d> {
    let rig = model.details.rig.as_ref()?;
    if model.format != ModelFormat::Bvh || rig.frames < 2 {
        return None;
    }
    // Advance by source time even when rendering has to skip frames.
    let frame = (elapsed * f64::from(rig.fps)) as usize % rig.frames;
    let pose = rig.pose(frame, &[], false, false, None);
    let mut display = line_preview(model, pose.marks);
    // Follow the root across the floor so a walk doesn't leave the viewport.
    // Preserve vertical motion and the original scale throughout the loop.
    let delta = *pose.positions.first()? - model.details.marks.first()?.start;
    display.center.x += delta.x;
    display.center.z += delta.z;
    Some(display)
}

pub(super) fn preview_elements(mesh: &Model3d) -> usize {
    mesh.triangles.len().max(mesh.thumbnail_triangles.len()) + mesh.details.marks.len()
}

fn mesh_renderer(mesh: &Arc<Model3d>, palette: &AppPalette) -> (Renderer, Metadata) {
    let preview = preview_mesh(mesh);
    let marks = &preview.details.marks;
    let (preview_count, color) = if let Some(cloud) = &mesh.details.cloud {
        let points = marks.iter().filter(|m| m.end.is_none()).count();
        let count = if cloud.cameras {
            format!("{points} points · {} camera edges", marks.len() - points)
        } else {
            format!("{points} points")
        };
        let label = if cloud.channels(None).0 {
            "Point RGB"
        } else if cloud.has_rgb {
            "RGB + elevation"
        } else {
            "Elevation"
        };
        (count, label)
    } else {
        let colored = mesh.triangles.iter().any(|t| t.color.is_some())
            || mesh.details.marks.iter().any(|m| m.color.is_some());
        let label = if !colored {
            "Single color"
        } else if mesh.triangles.is_empty() {
            "Source colors"
        } else {
            "Material colors"
        };
        (preview_elements(&preview).to_string(), label)
    };
    let metadata = Metadata::Mesh {
        summary: mesh.summary(),
        preview_count,
        properties: mesh
            .details
            .properties
            .iter()
            .take(4)
            .map(|(name, value)| format!("{name}  {value}"))
            .collect::<Vec<_>>()
            .join("\n"),
        dimensions: [mesh.size.x, mesh.size.y, mesh.size.z],
        units: mesh.format.units(),
        color,
        z_up: mesh.format.z_up(),
    };
    let mut rasterizer = little_clip_render::ScreenRenderer::fallback(Default::default());
    // After a full surface exceeded its overdraw limit, bound the fallback
    // too. Repeated viewport-sized triangles make the painter costly.
    rasterizer.config.model3d.preview_triangle_limit = if preview.triangles.is_empty() {
        MESH_TRIANGLES
    } else {
        128
    };
    rasterizer.palette = palette.clone();
    (
        Renderer::Mesh {
            model: preview,
            rasterizer: Box::new(rasterizer),
        },
        metadata,
    )
}

pub(super) fn render(
    renderer: &mut Renderer,
    view: usize,
    elapsed: f64,
    size: [u32; 2],
    token: &AtomicBool,
) -> Result<Frame, String> {
    cancelled(token)?;
    let started = Instant::now();
    let orbit = camera(view, elapsed as f32);
    let image = match renderer {
        Renderer::Gaussian(renderer) => renderer
            .render(orbit, size[0], size[1])
            .map_err(|error| error.to_string())?,
        Renderer::Mesh { model, rasterizer } => {
            if let Some(pose) = motion_pose(model, elapsed) {
                draw_mesh(&pose, rasterizer, camera(view, 0.), size, token)?
            } else {
                draw_mesh(model, rasterizer, orbit, size, token)?
            }
        }
    };
    cancelled(token)?;
    Ok(Frame {
        image,
        render_ms: started.elapsed().as_secs_f32() * 1000.0,
    })
}
pub(super) fn draw_mesh(
    model: &Model3d,
    rasterizer: &little_clip_render::ScreenRenderer,
    camera: OrbitCamera,
    size: [u32; 2],
    token: &AtomicBool,
) -> Result<RgbaImage, String> {
    let mut pixels = tiny_skia::Pixmap::new(size[0], size[1]).ok_or("Invalid mesh preview size")?;
    let background = rasterizer.color_from_hex(&rasterizer.palette.colors.surface_recessed);
    pixels.fill(background);
    if !background.is_opaque()
        || !rasterizer.draw_model_surface(&mut pixels, model, camera.yaw, token)
    {
        cancelled(token)?;
        rasterizer.draw_model3d_viewport(
            &mut pixels,
            model,
            [0.0, 0.0, size[0] as f32, size[1] as f32],
            camera.yaw,
        );
    }
    // tiny-skia stores premultiplied pixels; Frame images use straight RGBA.
    let bytes = if background.is_opaque() {
        pixels.take()
    } else {
        pixels
            .pixels()
            .iter()
            .flat_map(|pixel| {
                let color = pixel.demultiply();
                [color.red(), color.green(), color.blue(), color.alpha()]
            })
            .collect()
    };
    RgbaImage::from_raw(size[0], size[1], bytes).ok_or_else(|| "Invalid mesh raster".into())
}

pub(super) fn camera(view: usize, elapsed: f32) -> OrbitCamera {
    OrbitCamera {
        yaw: OrbitCamera::default().yaw
            + view as f32 * std::f32::consts::TAU / 4.0
            + elapsed * std::f32::consts::TAU / 12.0,
        ..Default::default()
    }
}
pub(super) fn cancelled(token: &AtomicBool) -> Result<(), String> {
    if token.load(Ordering::Relaxed) {
        Err("Scene preview cancelled".into())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Arc<Model3d> {
        Model3d::load_cached(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../little-clip-core/tests/fixtures/models")
                .join(name),
        )
        .unwrap()
    }

    #[test]
    fn camera_edges_are_separate_from_preview_points() {
        let (_, metadata) = mesh_renderer(&fixture("colmap/images.txt"), &AppPalette::default());
        let Metadata::Mesh {
            preview_count,
            color,
            ..
        } = metadata
        else {
            panic!()
        };
        assert_eq!(preview_count, "1680 points · 72 camera edges");
        assert_eq!(color, "Point RGB");
    }

    #[test]
    fn full_orbit_includes_material_faces_between_thumbnail_samples() {
        let mut mesh = Model3d::load_bytes(
            b"v -1 -1 0\nv 1 -1 0\nv 0 1 0\nf 1 2 3\n",
            "obj",
            "triangle".into(),
        )
        .unwrap();
        let face = mesh.triangles[0].with_color([1., 0., 0., 1.]);
        let mut empty = face;
        empty.v2 = empty.v1;
        empty.v3 = empty.v1;
        // The previous stride-2 renderer only saw the even faces.
        mesh.triangles = vec![empty; 12_000];
        mesh.triangles[11_999] = face;
        mesh.thumbnail_triangles = vec![empty; 6_000];
        use little_clip_core::model3d::SceneFormat;
        let mut mesh = Arc::new(mesh);
        for format in [
            ModelFormat::Obj,
            ModelFormat::Fbx,
            ModelFormat::Scene(SceneFormat::SolidAssembly),
        ] {
            Arc::get_mut(&mut mesh).unwrap().format = format;
            let (mut renderer, metadata) = mesh_renderer(&mesh, &AppPalette::default());
            let Renderer::Mesh { model, .. } = &renderer else {
                panic!()
            };
            assert!(Arc::ptr_eq(model, &mesh));
            assert!(matches!(metadata,Metadata::Mesh{preview_count,..} if preview_count=="12000"));
            for view in 0..4 {
                let image = render(&mut renderer, view, 0., [192, 108], &false.into())
                    .unwrap()
                    .image;
                let coverage = image
                    .pixels()
                    .filter(|pixel| pixel[0] > 40 && pixel[1] == 0 && pixel[2] == 0)
                    .count();
                assert!(coverage > 400, "view {view} only covered {coverage} pixels");
            }
        }
    }

    #[test]
    fn hover_poses_bvh_at_source_speed_and_loops_without_rotating_the_camera() {
        let mesh = fixture("walk.bvh");
        let rig = mesh.details.rig.as_ref().unwrap();
        let mut renderer = mesh_renderer(&mesh, &AppPalette::default()).0;
        let mut image = |frame: f64| {
            let elapsed = (frame + 0.25) / f64::from(rig.fps);
            render(&mut renderer, 1, elapsed, [320, 180], &false.into())
                .unwrap()
                .image
        };
        let start = image(0.);
        assert_ne!(start, image(6.));
        assert_eq!(start, image(rig.frames as f64));
        assert_eq!(image(6.), image(rig.frames as f64 * 3. + 6.));
    }

    #[test]
    fn all_four_views_show_a_single_sided_face() {
        let (mut renderer, _) = mesh_renderer(&fixture("face.ply"), &AppPalette::default());
        for view in 0..4 {
            let image = render(&mut renderer, view, 0., [192, 108], &false.into())
                .unwrap()
                .image;
            let bg = image.get_pixel(0, 0);
            assert!(image.pixels().any(|pixel| pixel != bg), "angle {view}");
        }
    }
}
