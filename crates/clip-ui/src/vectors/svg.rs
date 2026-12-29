//! Retained canonical SVG paths painted directly at the current camera scale.
mod cutouts;
mod effects;
mod trace;
use super::{Canvas, OpenGl, femtovg as vg};
use egui::{Pos2, Rect};
use little_clip_core::diagram::MAX_PAINT_SEGMENTS;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Weak,
        atomic::{AtomicU64, Ordering},
    },
};
pub use trace::Trace;
use vg::{Color, FillRule, Paint, Path, Transform2D};

type ClipPaths = Vec<(usvg::tiny_skia_path::Path, usvg::FillRule)>;

static NEXT_SCENE: AtomicU64 = AtomicU64::new(1);
// Authored clip keys are non-null usvg object addresses.
const ROOT_CUTOUT: usize = 0;

/// Immutable SVG and decoded images prepared on a bounded worker.
pub struct Scene {
    id: u64,
    // A failed nested layer belongs to this artwork. Unrelated diagrams
    // can continue painting on the same healthy desktop context.
    paint_error: std::sync::OnceLock<String>,
    tree: usvg::Tree,
    images: HashMap<usize, Arc<image::RgbaImage>>,
    clips: HashMap<usize, ClipPaths>,
    workload: Workload,
    /// Groups whose opacity can be applied without a separate framebuffer.
    foldable_opacity: HashSet<usize>,
}

/// Worker-derived source-space geometry for named SVG groups.
pub struct Geometry {
    pub size: egui::Vec2,
    pub groups: HashMap<String, egui::Rect>,
    pub traces: HashMap<String, Trace>,
}
/// Per-frame transforms and ready replacement geometry for named SVG groups.
#[derive(Clone, Default)]
pub struct Changes {
    /// Local affine coefficients `[a, b, c, d, e, f]`: `x' = ax + cy + e`,
    /// `y' = bx + dy + f`. Applied after the canonical group transform, before
    /// clipping and any additional local translation or replacement artwork.
    pub transforms: HashMap<String, [f32; 6]>,
    pub translations: HashMap<String, [f32; 2]>,
    pub replacements: HashMap<String, Replacement>,
}

impl Changes {
    fn is_empty(&self) -> bool {
        self.transforms.is_empty() && self.translations.is_empty() && self.replacements.is_empty()
    }

    /// Map the visible paper back to the document for the whole pass. A
    /// motion may move any descendant outside its canonical group bounds.
    fn viewport(&self, clip: Rect, image: Rect, size: egui::Vec2, ppp: f32) -> Option<usvg::Rect> {
        if !self.is_empty() || !image.is_positive() {
            return None;
        }
        // Admit a one-pixel antialiasing fringe, strictly inside the two
        // device pixels of layer padding even on fractional-DPI monitors.
        let projected =
            egui::emath::RectTransform::from_to(image, Rect::from_min_size(Pos2::ZERO, size))
                .transform_rect(clip.expand(1.0 / ppp));
        usvg::Rect::from_ltrb(
            projected.left(),
            projected.top(),
            projected.right(),
            projected.bottom(),
        )
    }

    fn static_layer_bounds(&self, group: &usvg::Group) -> Option<usvg::Rect> {
        // An edit can move or replace a descendant outside its canonical ancestor.
        if !self.is_empty() {
            return None;
        }
        group.layer_bounding_box().map(|bounds| bounds.to_rect())
    }
}

/// Worker-prepared local geometry placed within the original group's clipping.
#[derive(Clone)]
pub struct Replacement {
    pub scene: Arc<Scene>,
    pub offset: [f32; 2],
}

impl Geometry {
    /// Collects transformed bounds for groups with a semantic ID prefix.
    ///
    /// Call once during worker preparation; the UI can then hit-test cached
    /// rectangles without traversing or reparsing SVG. Bounds share the source
    /// coordinate system used by [`Scene::paint`]. Geometry remains available
    /// when canonical SVG effects require the caller's raster paint fallback.
    pub fn from_tree(tree: &usvg::Tree, prefix: &str) -> Self {
        Self::collect(tree, prefix, None, |_| None)
    }
    /// Also retain limited stroke geometry for the requested subset of groups.
    pub fn with_traces(tree: &usvg::Tree, prefix: &str, traced: &str) -> Self {
        Self::collect(tree, prefix, Some(traced), |_| None)
    }
    /// Collect a diagram's semantic groups and optional stroke traces on
    /// the worker. The extra bounds callback can include parts whose visible
    /// handles occupy only a subset of the group, in absolute SVG coordinates.
    pub fn collect(
        tree: &usvg::Tree,
        prefix: &str,
        traced: Option<&str>,
        extra: impl Fn(&usvg::Group) -> Option<usvg::Rect>,
    ) -> Self {
        let mut groups = HashMap::new();
        let mut traces = HashMap::new();
        let mut remaining = 65_536;
        let mut pending = vec![tree.root()];
        while let Some(group) = pending.pop() {
            let bounds = if group.id().starts_with(prefix) {
                group
                    .abs_bounding_box()
                    .or_else(|| group.abs_stroke_bounding_box())
            } else {
                extra(group)
            };
            if !group.id().is_empty()
                && let Some(bounds) = bounds
            {
                if remaining > 0
                    && traced.is_some_and(|p| group.id().starts_with(p))
                    && let Some(trace) = Trace::collect(group, &mut remaining)
                {
                    traces.insert(group.id().to_owned(), trace);
                }
                groups.insert(
                    group.id().to_owned(),
                    egui::Rect::from_min_max(
                        egui::pos2(bounds.left(), bounds.top()),
                        egui::pos2(bounds.right(), bounds.bottom()),
                    ),
                );
            }
            pending.extend(group.children().iter().filter_map(|node| {
                if let usvg::Node::Group(group) = node {
                    Some(group.as_ref())
                } else {
                    None
                }
            }));
        }
        Self {
            size: egui::vec2(tree.size().width(), tree.size().height()),
            groups,
            traces,
        }
    }
}

impl Scene {
    /// Logical SVG dimensions, independent of fallback raster resolution.
    pub fn size(&self) -> egui::Vec2 {
        egui::vec2(self.tree.size().width(), self.tree.size().height())
    }

    /// Collects semantic bounds from this scene's canonical source tree.
    pub fn geometry(&self, prefix: &str) -> Geometry {
        Geometry::from_tree(&self.tree, prefix)
    }
    /// Adopts a canonical, outlined tree and its admitted decoded PNG assets.
    ///
    /// # Errors
    ///
    /// Returns an error for effects not yet supported by this native backend.
    /// The caller can keep its existing raster preview with a visible notice.
    pub fn new(
        tree: usvg::Tree,
        images: HashMap<usize, Arc<image::RgbaImage>>,
    ) -> Result<Arc<Self>, String> {
        Self::new_with_cutout(tree, images, None)
    }

    /// Prepare a vector scene with a rectangular opening in its local SVG
    /// coordinates. A moving annotation can cover geometry without painting
    /// a solid background onto the objects underneath it.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid opening or unsupported scene effects.
    pub fn new_with_cutout(
        tree: usvg::Tree,
        images: HashMap<usize, Arc<image::RgbaImage>>,
        cutout: Option<egui::Rect>,
    ) -> Result<Arc<Self>, String> {
        if images.len() > 64
            || images
                .values()
                .map(|image| u64::from(image.width()) * u64::from(image.height()))
                .sum::<u64>()
                > 8 * 1024 * 1024
        {
            return Err("Native SVG raster assets exceed the preview budget.".into());
        }
        let mut workload = Workload::default();
        workload.validate_group(tree.root(), &images, 0)?;
        if workload.segments <= MAX_PAINT_SEGMENTS {
            workload.labels = Vec::new();
        }
        if workload.fills.len() <= COVERAGE_MASKS || cutout.is_some() {
            workload.fills = Vec::new();
        }

        let mut clips = tree
            .clip_paths()
            .iter()
            .map(|clip| {
                let mut paths = Vec::new();
                compile_clip(clip.root(), &mut paths)?;
                Ok((clip.as_ref() as *const usvg::ClipPath as usize, paths))
            })
            .collect::<Result<HashMap<_, _>, String>>()?;
        if let Some(hole) = cutout {
            clips.insert(
                ROOT_CUTOUT,
                cutouts::window(&tree, hole).ok_or("Invalid local SVG opening.")?,
            );
        }
        for mask in tree.masks() {
            let paths = cutouts::compile(mask)
                .ok_or("This drawing's masks still use the raster preview.")?;
            clips.insert(Arc::as_ptr(mask) as usize, paths);
        }
        // A plain blur has one composite of its own. Apply opacity there
        // even if its input path has both a fill and a stroke.
        let mut foldable_opacity = workload
            .effects
            .iter()
            .filter_map(|(&key, pass)| pass.offset.is_none().then_some(key))
            .collect();
        collect_foldable_opacity(tree.root(), &mut foldable_opacity);
        Ok(Arc::new(Self {
            id: NEXT_SCENE.fetch_add(1, Ordering::Relaxed),
            paint_error: Default::default(),
            tree,
            images,
            clips,
            foldable_opacity,
            workload,
        }))
    }

    /// Paints the scene with optional per-group live translations and geometry.
    ///
    /// `image_rect` places normalized SVG coordinates inside the clipped widget.
    /// Translations are in SVG units and keyed by retained SVG group IDs.
    ///
    /// # Errors
    ///
    /// Returns an error if this host has no healthy native vector renderer.
    pub fn paint(
        self: &Arc<Self>,
        ui: &egui::Ui,
        rect: egui::Rect,
        image_rect: egui::Rect,
        motion: Changes,
    ) -> Result<(), String> {
        if motion
            .transforms
            .values()
            .flatten()
            .any(|coefficient| !coefficient.is_finite())
        {
            return Err("Native drawing transforms must have finite coefficients.".into());
        }
        if let Some(error) = self.paint_error.get() {
            return Err(error.clone());
        }
        let ctx = ui.ctx().clone();
        let scene = self.clone();
        let ppp = ctx.pixels_per_point();
        let viewport = motion.viewport(
            rect.intersect(ui.clip_rect()),
            image_rect,
            scene.size(),
            ppp,
        );
        let pixels = image_rect.size() * ppp / scene.size();
        if !scene.workload.fits(viewport) || scene.workload.crowded(viewport, pixels) {
            return Err("Showing the overview. Zoom in to see detailed vector labels.".into());
        }
        super::paint_with(ui, rect, move |canvas, scenes| {
            let cached = scenes
                .entry(scene.id)
                .or_insert_with(|| Cached::new(&scene));
            canvas.save();
            canvas.translate(image_rect.left(), image_rect.top());
            canvas.scale(
                image_rect.width() / scene.tree.size().width(),
                image_rect.height() / scene.tree.size().height(),
            );
            let result = cached.group(
                canvas,
                PaintLayer {
                    group: scene.tree.root(),
                    scene: &scene,
                    motion: &motion,
                    viewport,
                    alpha: 1.0,
                },
            );
            canvas.restore();
            if let Err(error) = result {
                tracing::error!(%error,"Native vector artwork failed");
                let _ = scene.paint_error.set(error);
                ctx.request_repaint();
            }
        })
    }
}

// femtovg 0.28 can prepare 256 new thin-fill coverage masks per frame.
// Its ordinary antialiasing fringe can turn tiny glyphs into solid bars.
const COVERAGE_MASKS: usize = 256;

// The worker may retain extra label outlines for zoomed views. Measure
// them once. An overview uses its ready PNG whenever the visible paths
// exceed one frame, without disabling vectors for subsequent camera moves.
#[derive(Default)]
struct Workload {
    segments: usize,
    labels: Vec<(usvg::Rect, usize)>,
    fills: Vec<usvg::Rect>,
    effects: HashMap<usize, effects::Pass>,
}

impl Workload {
    // Includes text exported as ordinary paths. At five physical pixels a
    // typical glyph stem is already narrower than a pixel. Count only the
    // current viewport, leaving live edits and full-size detail in vectors.
    fn crowded(&self, viewport: Option<usvg::Rect>, pixels: egui::Vec2) -> bool {
        let Some(viewport) = viewport else {
            return false;
        };
        self.fills
            .iter()
            .filter(|r| {
                (r.height() * pixels.y).min(r.width() * pixels.x) <= 5.0
                    && viewport.intersect(r).is_some()
            })
            .nth(COVERAGE_MASKS)
            .is_some()
    }

    fn fits(&self, viewport: Option<usvg::Rect>) -> bool {
        if self.segments <= MAX_PAINT_SEGMENTS {
            return true;
        }
        let Some(viewport) = viewport else {
            return false;
        };
        let mut visible = self.segments;
        for (bounds, count) in &self.labels {
            if viewport.intersect(bounds).is_none() {
                visible -= count;
                if visible <= MAX_PAINT_SEGMENTS {
                    return true;
                }
            }
        }
        false
    }

    fn validate_path(&mut self, path: &usvg::Path) -> Result<(), String> {
        self.segments += path.data().verbs().len();
        if let Some(fill) = path.fill() {
            validate_brush(fill.paint())?;
            if path.is_visible() {
                self.fills.extend(path.abs_bounding_box());
            }
        }
        if let Some(stroke) = path.stroke() {
            validate_brush(stroke.paint())?;
        }
        Ok(())
    }

    fn validate_group(
        &mut self,
        group: &usvg::Group,
        images: &HashMap<usize, Arc<image::RgbaImage>>,
        shadow_depth: u8,
    ) -> Result<(), String> {
        if group.blend_mode() != usvg::BlendMode::Normal {
            return Err(
                "This drawing's masks, filters or blend effects still use the raster preview."
                    .into(),
            );
        }
        // A hard shadow paints source alpha and source artwork. Bound nesting so
        // an authored chain cannot multiply UI-thread work exponentially.
        let shadow_depth = if group.filters().is_empty() {
            shadow_depth
        } else {
            if shadow_depth == 2 {
                return Err(
                    "Nested shadows exceed the native preview budget; using the raster preview."
                        .into(),
                );
            }
            let pass = effects::Pass::compile(group)
                .ok_or("This SVG filter graph still uses the raster preview.")?;
            self.effects.insert(group as *const _ as usize, pass);
            shadow_depth + 1
        };
        for node in group.children() {
            match node {
                usvg::Node::Group(child) => self.validate_group(child, images, shadow_depth)?,
                usvg::Node::Path(path) => self.validate_path(path)?,
                usvg::Node::Image(image) => {
                    let usvg::ImageKind::PNG(bytes) = image.kind() else {
                        return Err("Native SVG images need worker-decoded PNG assets.".into());
                    };
                    if !images.contains_key(&(Arc::as_ptr(bytes) as usize)) {
                        return Err(
                            "Native SVG image pixels were not prepared on the worker.".into()
                        );
                    }
                }
                usvg::Node::Text(text) => {
                    let before = self.segments;
                    self.validate_group(text.flattened(), images, shadow_depth)?;
                    // A translated shadow may draw from beyond the viewport.
                    if shadow_depth == 0 {
                        self.labels
                            .push((text.abs_stroke_bounding_box(), self.segments - before));
                    }
                }
            }
        }
        Ok(())
    }
}

fn validate_brush(paint: &usvg::Paint) -> Result<(), String> {
    let supported = match paint {
        usvg::Paint::Color(_) => true,
        usvg::Paint::LinearGradient(g) => g.spread_method() == usvg::SpreadMethod::Pad,
        usvg::Paint::RadialGradient(g) => g.spread_method() == usvg::SpreadMethod::Pad,
        usvg::Paint::Pattern(_) => false,
    };
    if supported {
        Ok(())
    } else {
        Err("SVG patterns and repeating gradients still use the raster preview.".into())
    }
}

// Resolve clip-local transforms once on the worker, instead of allocating
// and rewalking clip geometry for every pointer or camera frame.
fn compile_clip(group: &usvg::Group, output: &mut ClipPaths) -> Result<(), String> {
    if group.clip_path().is_some() {
        return Err("Nested SVG clip unions still use the raster preview.".into());
    }
    for node in group.children() {
        match node {
            usvg::Node::Group(group) => compile_clip(group, output)?,
            usvg::Node::Path(path) => {
                if path.is_visible()
                    && let Some(data) = path.data().clone().transform(path.abs_transform())
                {
                    output.push((
                        data,
                        path.fill()
                            .map_or(usvg::FillRule::NonZero, |fill| fill.rule()),
                    ));
                }
            }
            _ => return Err("Unsupported SVG clip content.".into()),
        }
    }
    Ok(())
}

fn collect_foldable_opacity(group: &usvg::Group, foldable: &mut HashSet<usize>) {
    if group.opacity().get() != 1.0 && group.filters().is_empty() {
        let mut leaves = Vec::new();
        if collect_non_overlapping_leaves(group, &mut leaves) && rects_pairwise_disjoint(&leaves) {
            foldable.insert(group as *const usvg::Group as usize);
        }
    }
    for node in group.children() {
        if let usvg::Node::Group(child) = node {
            collect_foldable_opacity(child, foldable);
        }
    }
}

fn collect_non_overlapping_leaves(group: &usvg::Group, leaves: &mut Vec<usvg::Rect>) -> bool {
    for node in group.children() {
        match node {
            usvg::Node::Group(child) => {
                if !child.filters().is_empty() || !collect_non_overlapping_leaves(child, leaves) {
                    return false;
                }
            }
            usvg::Node::Path(path) => {
                if !path.is_visible() {
                    continue;
                }
                if path.fill().is_some() && path.stroke().is_some() {
                    return false;
                }
                if leaves.len() >= 64 {
                    return false;
                }
                if let Some(bounds) = path.abs_stroke_bounding_box() {
                    leaves.push(bounds);
                }
            }
            usvg::Node::Image(_) | usvg::Node::Text(_) => return false,
        }
    }
    true
}

fn rects_pairwise_disjoint(rects: &[usvg::Rect]) -> bool {
    for (i, a) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            if a.left() < b.right()
                && b.left() < a.right()
                && a.top() < b.bottom()
                && b.top() < a.bottom()
            {
                return false;
            }
        }
    }
    true
}

fn tighten_layer_scissor(canvas: &mut Canvas<OpenGl>, local_rect: usvg::Rect, padding_px: f32) {
    let xf = canvas.transform();
    let corners = [
        (local_rect.left(), local_rect.top()),
        (local_rect.right(), local_rect.top()),
        (local_rect.left(), local_rect.bottom()),
        (local_rect.right(), local_rect.bottom()),
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (x, y) in corners {
        let (dx, dy) = xf.transform_point(x, y);
        if !dx.is_finite() || !dy.is_finite() {
            return;
        }
        min_x = min_x.min(dx);
        min_y = min_y.min(dy);
        max_x = max_x.max(dx);
        max_y = max_y.max(dy);
    }
    // Reset to device identity while intersecting so rotated subtrees keep an
    // axis-aligned scissor rect that femtovg's Scissor::device_bounds accepts.
    canvas.reset_transform();
    canvas.intersect_scissor(
        min_x - padding_px,
        min_y - padding_px,
        (max_x - min_x + padding_px * 2.0).max(1.0),
        (max_y - min_y + padding_px * 2.0).max(1.0),
    );
    canvas.set_transform(&xf);
}

struct CachedPath {
    path: Path,
    fill: Option<Paint>,
    stroke: Option<Paint>,
    paint_order: usvg::PaintOrder,
}

impl CachedPath {
    fn from_usvg(path: &usvg::Path) -> Self {
        let fill = path.fill().map(|fill| {
            brush(fill.paint(), fill.opacity().get()).with_fill_rule(rule(fill.rule()))
        });
        let stroke = path.stroke().map(|stroke| {
            brush(stroke.paint(), stroke.opacity().get())
                .with_line_width(stroke.width().get())
                .with_miter_limit(stroke.miterlimit().get())
                .with_line_cap(match stroke.linecap() {
                    usvg::LineCap::Butt => vg::LineCap::Butt,
                    usvg::LineCap::Round => vg::LineCap::Round,
                    usvg::LineCap::Square => vg::LineCap::Square,
                })
                .with_line_join(match stroke.linejoin() {
                    usvg::LineJoin::Round => vg::LineJoin::Round,
                    usvg::LineJoin::Bevel => vg::LineJoin::Bevel,
                    _ => vg::LineJoin::Miter,
                })
                .with_line_dash(stroke.dasharray().unwrap_or_default())
                .with_line_dash_offset(stroke.dashoffset())
        });
        Self {
            path: path_data(path.data()),
            fill,
            stroke,
            paint_order: path.paint_order(),
        }
    }

    fn paint(&self, canvas: &mut Canvas<OpenGl>) {
        let fill_path = |canvas: &mut Canvas<OpenGl>| {
            if let Some(fill) = &self.fill {
                canvas.fill_path(&self.path, fill);
            }
        };
        let stroke_path = |canvas: &mut Canvas<OpenGl>| {
            if let Some(stroke) = &self.stroke {
                canvas.stroke_path(&self.path, stroke);
            }
        };
        match self.paint_order {
            usvg::PaintOrder::FillAndStroke => {
                fill_path(canvas);
                stroke_path(canvas);
            }
            usvg::PaintOrder::StrokeAndFill => {
                stroke_path(canvas);
                fill_path(canvas);
            }
        }
    }
}

pub(super) struct Cached {
    scene: Weak<Scene>,
    paths: HashMap<usize, CachedPath>,
    textures: HashMap<usize, vg::ImageId>,
    clips: HashMap<usize, Vec<(Path, FillRule)>>,
    replacements: HashMap<(usize, u64), Cached>,
}
/// The effective artwork and folded opacity of a subtree. Mask clips,
/// shadows and replacements must all see the same transformations.
#[derive(Clone, Copy)]
struct PaintLayer<'a> {
    group: &'a usvg::Group,
    scene: &'a Scene,
    motion: &'a Changes,
    viewport: Option<usvg::Rect>,
    alpha: f32,
}

impl Cached {
    fn new(scene: &Arc<Scene>) -> Self {
        Self {
            scene: Arc::downgrade(scene),
            paths: HashMap::new(),
            textures: HashMap::new(),
            clips: HashMap::new(),
            replacements: HashMap::new(),
        }
    }

    pub(super) fn alive(&self) -> bool {
        self.scene.strong_count() > 0
    }
    pub(super) fn release(&self, canvas: &mut Canvas<OpenGl>) {
        for image in self.textures.values() {
            canvas.delete_image(*image);
        }
        for replacement in self.replacements.values() {
            replacement.release(canvas);
        }
    }

    fn group_geometry(
        &mut self,
        canvas: &mut Canvas<OpenGl>,
        group: &usvg::Group,
        scene: &Scene,
        motion: &Changes,
    ) {
        apply_transform(canvas, group.transform());
        if let Some(coefficients) = motion.transforms.get(group.id()) {
            canvas.set_transform(&Transform2D(*coefficients));
        }
        if let Some([x, y]) = motion.translations.get(group.id()) {
            canvas.translate(*x, *y);
        }
        if std::ptr::eq(group, scene.tree.root()) && scene.clips.contains_key(&ROOT_CUTOUT) {
            self.apply_clip(canvas, ROOT_CUTOUT, usvg::Transform::default(), scene);
        }
        if let Some(clip) = group.clip_path() {
            self.clip(canvas, clip, scene);
        }
        if let Some(mask) = group.mask() {
            self.apply_clip(
                canvas,
                mask as *const usvg::Mask as usize,
                usvg::Transform::default(),
                scene,
            );
        }
    }

    fn group(&mut self, canvas: &mut Canvas<OpenGl>, paint: PaintLayer<'_>) -> Result<(), String> {
        let PaintLayer {
            group,
            scene,
            motion,
            viewport,
            alpha,
        } = paint;
        // A scissor completely outside the view has no backing store.
        // Skip it before calling begin_layer, which also returns false
        // for genuine allocation failures that need the raster fallback.
        if let (Some(clip), Some(bounds)) = (viewport, group.abs_layer_bounding_box())
            && clip.intersect(&bounds.to_rect()).is_none()
        {
            return Ok(());
        }
        canvas.save();
        self.group_geometry(canvas, group, scene, motion);
        let has_replacement = motion.replacements.contains_key(group.id());
        let opacity = group.opacity().get();
        let has_opacity = opacity != 1.0;
        let single_leaf =
            group.children().len() == 1 && matches!(group.children()[0], usvg::Node::Path(_));
        let can_fold = has_opacity
            && !has_replacement
            && scene
                .foldable_opacity
                .contains(&(group as *const usvg::Group as usize))
            && (single_leaf || motion.is_empty());
        // Skip isolation-only groups when opacity == 1.0 because validate_group
        // already rejects all non-Normal blend modes.
        let layer = has_opacity && !can_fold;
        let child_alpha = if layer {
            if let Some(bounds) = motion.static_layer_bounds(group) {
                tighten_layer_scissor(canvas, bounds, 2.0);
            }
            1.0
        } else if can_fold {
            let next_alpha = alpha * opacity;
            canvas.set_global_alpha(next_alpha);
            next_alpha
        } else {
            alpha
        };
        let captured = !layer || canvas.begin_layer(&vg::LayerEffects::new().with_opacity(opacity));
        let result = if captured {
            self.filtered_contents(
                canvas,
                PaintLayer {
                    alpha: child_alpha,
                    ..paint
                },
            )
        } else {
            Err("Native SVG opacity layer allocation failed.".into())
        };
        if layer {
            canvas.end_layer();
        }
        canvas.restore();
        result
    }

    fn filtered_contents(
        &mut self,
        canvas: &mut Canvas<OpenGl>,
        paint: PaintLayer<'_>,
    ) -> Result<(), String> {
        let group = paint.group;
        let key = group as *const _ as usize;
        let Some(pass) = paint.scene.workload.effects.get(&key) else {
            return self.children(canvas, paint);
        };
        let bounds = group.filters()[0].rect();
        let mut clip = Path::new();
        clip.rect(bounds.x(), bounds.y(), bounds.width(), bounds.height());
        canvas.clip_paths(&[(&clip, FillRule::NonZero)]);
        canvas.save();
        if paint.viewport.is_some() {
            tighten_layer_scissor(canvas, bounds.to_rect(), 2.0);
        }
        if let Some([x, y]) = pass.offset {
            canvas.translate(x, y);
        }
        let captured = canvas.begin_layer(&pass.layer(canvas.transform()));
        let result = if captured {
            self.children(
                canvas,
                PaintLayer {
                    // Filter inputs can contribute from outside the viewport.
                    viewport: None,
                    alpha: 1.0,
                    ..paint
                },
            )
        } else {
            Err("Native SVG filter layer allocation failed.".into())
        };
        canvas.end_layer();
        canvas.restore();
        result?;
        if pass.offset.is_some() {
            self.children(canvas, paint)?;
        }
        Ok(())
    }

    fn replacement(
        &mut self,
        canvas: &mut Canvas<OpenGl>,
        slot_key: usize,
        replacement: &Replacement,
        alpha: f32,
    ) -> Result<(), String> {
        self.replacements.retain(|_, cached| {
            if cached.alive() {
                true
            } else {
                cached.release(canvas);
                false
            }
        });
        let cached = self
            .replacements
            .entry((slot_key, replacement.scene.id))
            .or_insert_with(|| Cached::new(&replacement.scene));
        canvas.translate(replacement.offset[0], replacement.offset[1]);
        cached.group(
            canvas,
            PaintLayer {
                group: replacement.scene.tree.root(),
                scene: &replacement.scene,
                motion: &Changes::default(),
                viewport: None,
                alpha,
            },
        )
    }

    fn children(
        &mut self,
        canvas: &mut Canvas<OpenGl>,
        paint: PaintLayer<'_>,
    ) -> Result<(), String> {
        let group = paint.group;
        if let Some(replacement) = paint.motion.replacements.get(group.id()) {
            return self.replacement(
                canvas,
                group as *const usvg::Group as usize,
                replacement,
                paint.alpha,
            );
        }
        for node in group.children() {
            match node {
                usvg::Node::Group(group) => self.group(canvas, PaintLayer { group, ..paint })?,
                usvg::Node::Path(path) => self.path(canvas, path),
                usvg::Node::Image(image) => {
                    canvas.save();
                    // Image fitting/cropping is normalized into its absolute
                    // transform. Retain the caller's camera and current layer
                    // origin by applying only the transform relative to its group.
                    if let Some(inverse) = group.abs_transform().invert() {
                        apply_transform(canvas, inverse.pre_concat(image.abs_transform()));
                        let result = self.image(canvas, image, paint.scene);
                        canvas.restore();
                        result?;
                    } else {
                        canvas.restore();
                    }
                }
                usvg::Node::Text(text) => {
                    // The flattened spans are already in the parent's local
                    // coordinates. Cull using the text's document-space bounds.
                    if paint
                        .viewport
                        .is_none_or(|v| v.intersect(&text.abs_stroke_bounding_box()).is_some())
                    {
                        self.children(
                            canvas,
                            PaintLayer {
                                group: text.flattened(),
                                ..paint
                            },
                        )?;
                    }
                }
            }
        }
        Ok(())
    }

    fn path(&mut self, canvas: &mut Canvas<OpenGl>, path: &usvg::Path) {
        if !path.is_visible() {
            return;
        }
        let cached = self
            .paths
            .entry(path as *const usvg::Path as usize)
            .or_insert_with(|| CachedPath::from_usvg(path));
        cached.paint(canvas);
    }

    fn clip(&mut self, canvas: &mut Canvas<OpenGl>, clip: &usvg::ClipPath, scene: &Scene) {
        if let Some(parent) = clip.clip_path() {
            self.clip(canvas, parent, scene);
        }
        let key = clip as *const usvg::ClipPath as usize;
        self.apply_clip(canvas, key, clip.transform(), scene);
    }

    fn apply_clip(
        &mut self,
        canvas: &mut Canvas<OpenGl>,
        key: usize,
        transform: usvg::Transform,
        scene: &Scene,
    ) {
        let paths = self.clips.entry(key).or_insert_with(|| {
            scene
                .clips
                .get(&key)
                .into_iter()
                .flatten()
                .map(|(path, fill)| (path_data(path), rule(*fill)))
                .collect()
        });
        let before = canvas.transform();
        apply_transform(canvas, transform);
        if let [(only_path, only_fill)] = paths.as_slice() {
            canvas.clip_paths(&[(only_path, *only_fill)]);
        } else {
            let refs: Vec<_> = paths.iter().map(|(path, fill)| (path, *fill)).collect();
            canvas.clip_paths(&refs);
        }
        canvas.reset_transform();
        canvas.set_transform(&before);
    }

    fn image(
        &mut self,
        canvas: &mut Canvas<OpenGl>,
        image: &usvg::Image,
        scene: &Scene,
    ) -> Result<(), String> {
        use vg::rgb::FromSlice;
        if !image.is_visible() {
            return Ok(());
        }
        let usvg::ImageKind::PNG(bytes) = image.kind() else {
            return Err("Missing native SVG image.".into());
        };
        let key = Arc::as_ptr(bytes) as usize;
        let texture = if let Some(texture) = self.textures.get(&key) {
            *texture
        } else {
            let pixels = scene
                .images
                .get(&key)
                .ok_or("Missing worker-decoded SVG raster.")?;
            let source = vg::imgref::Img::new(
                pixels.as_raw().as_rgba(),
                pixels.width() as usize,
                pixels.height() as usize,
            );
            let texture = canvas
                .create_image(vg::ImageSource::Rgba(source), vg::ImageFlags::empty())
                .map_err(|error| error.to_string())?;
            self.textures.insert(key, texture);
            texture
        };
        let mut path = Path::new();
        path.rect(0.0, 0.0, image.size().width(), image.size().height());
        canvas.fill_path(
            &path,
            &Paint::image(
                texture,
                0.0,
                0.0,
                image.size().width(),
                image.size().height(),
                0.0,
                1.0,
            ),
        );
        Ok(())
    }
}

fn apply_transform(canvas: &mut Canvas<OpenGl>, transform: usvg::Transform) {
    // FemtoVG's set_transform concatenates, despite its name.
    canvas.set_transform(&matrix(transform));
}
fn matrix(t: usvg::Transform) -> Transform2D {
    Transform2D([t.sx, t.ky, t.kx, t.sy, t.tx, t.ty])
}
fn rule(rule: usvg::FillRule) -> FillRule {
    match rule {
        usvg::FillRule::NonZero => FillRule::NonZero,
        usvg::FillRule::EvenOdd => FillRule::EvenOdd,
    }
}
fn path_data(path: &usvg::tiny_skia_path::Path) -> Path {
    let mut output = Path::new();
    for segment in path.segments() {
        use usvg::tiny_skia_path::PathSegment;
        match segment {
            PathSegment::MoveTo(p) => output.move_to(p.x, p.y),
            PathSegment::LineTo(p) => output.line_to(p.x, p.y),
            PathSegment::QuadTo(a, b) => output.quad_to(a.x, a.y, b.x, b.y),
            PathSegment::CubicTo(a, b, c) => output.bezier_to(a.x, a.y, b.x, b.y, c.x, c.y),
            PathSegment::Close => output.close(),
        }
    }
    output
}

fn rgba(color: usvg::Color, alpha: f32) -> Color {
    Color::rgbaf(
        f32::from(color.red) / 255.0,
        f32::from(color.green) / 255.0,
        f32::from(color.blue) / 255.0,
        alpha,
    )
}
fn gradient_stops(stops: &[usvg::Stop], opacity: f32) -> impl Iterator<Item = (f32, Color)> + '_ {
    stops.iter().map(move |stop| {
        (
            stop.offset().get(),
            rgba(stop.color(), opacity * stop.opacity().get()),
        )
    })
}

fn brush(paint: &usvg::Paint, opacity: f32) -> Paint {
    match paint {
        usvg::Paint::Color(color) => Paint::color(rgba(*color, opacity)),
        usvg::Paint::LinearGradient(g) => Paint::linear_gradient_stops(
            g.x1(),
            g.y1(),
            g.x2(),
            g.y2(),
            gradient_stops(g.stops(), opacity),
        )
        .with_gradient_transform(matrix(g.transform())),
        usvg::Paint::RadialGradient(g) => Paint::two_point_radial_gradient_stops(
            g.fx(),
            g.fy(),
            0.0,
            g.cx(),
            g.cy(),
            g.r().get(),
            gradient_stops(g.stops(), opacity),
        )
        .with_gradient_transform(matrix(g.transform())),
        usvg::Paint::Pattern(_) => Paint::color(Color::black()), // rejected on worker
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dense_fills_use_the_overview_only_at_tiny_visible_scales() {
        let mut paths = String::new();
        for x in 0..=COVERAGE_MASKS {
            paths.push_str(&format!(r#"<path d="M{} 0h8v10h-8Z"/>"#, x * 10));
        }
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="3000" height="100">
                <g transform="translate(100 20)">{paths}</g>
                <path fill="none" stroke="black" d="M0 0h20v20Z"/></svg>"#
        );
        let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).unwrap();
        let scene = Scene::new(tree, HashMap::new()).unwrap();
        let view = usvg::Rect::from_xywh(0., 0., 3000., 100.);
        let small = egui::Vec2::splat(0.5);
        let work = &scene.workload;
        assert_eq!(work.fills.len(), COVERAGE_MASKS + 1);
        assert!(work.fits(view));
        assert!(work.crowded(view, small));
        assert!(!work.crowded(view, small * 2.0));
        assert!(!work.crowded(usvg::Rect::from_xywh(111., 0., 2889., 100.), small));
        assert!(!work.crowded(None, small));
    }

    #[test]
    fn only_visible_label_outlines_count_toward_a_zoomed_frame() {
        let tree = usvg::Tree::from_str(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="120">
            <g transform="translate(10,10)"><text x="0" y="40">North</text></g>
            <g transform="translate(800,10)"><text x="0" y="40">South</text></g></svg>"#,
            &usvg::Options {
                fontdb: little_clip_core::font_assets::svg_fonts().clone(),
                font_family: "Arimo".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let mut work = Workload::default();
        work.validate_group(tree.root(), &HashMap::new(), 0)
            .unwrap();
        assert_eq!(work.labels.len(), 2);
        assert!(work.labels.iter().all(|(_, segments)| *segments > 1));
        assert!(work.fits(None));
        // Account for a dense diagram behind both labels. The viewport's
        // position is in document coordinates after ancestor transforms.
        work.segments = MAX_PAINT_SEGMENTS + 1;
        assert!(!work.fits(None));
        assert!(!work.fits(usvg::Rect::from_xywh(0., 0., 1000., 120.)));
        assert!(work.fits(usvg::Rect::from_xywh(0., 0., 200., 120.)));
        assert!(work.fits(usvg::Rect::from_xywh(750., 0., 200., 120.)));
        assert!(!work.fits(usvg::Rect::from_xywh(0., 0., 1000., 120.)));
    }

    #[test]
    fn semantic_geometry_keeps_nested_transforms_in_the_painted_coordinate_system() {
        let tree = usvg::Tree::from_str(r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="80"><g id="terminal-one" transform="translate(10 20) scale(2)"><path d="M0 0h10v8h-10Z"/></g><g id="other"><path d="M50 50h10v8h-10Z"/></g></svg>"#, &usvg::Options::default()).unwrap();
        let scene = Scene::new(tree, HashMap::new()).unwrap();
        let geometry = scene.geometry("terminal-");
        assert_eq!(geometry.size, egui::vec2(100.0, 80.0));
        assert_eq!(geometry.groups.len(), 1);
        assert_eq!(
            geometry.groups["terminal-one"],
            egui::Rect::from_min_max(egui::pos2(10.0, 20.0), egui::pos2(30.0, 36.0))
        );
    }

    #[test]
    fn semantic_geometry_survives_effects_that_require_raster_paint() {
        let tree = usvg::Tree::from_str(r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="80"><defs><mask id="m"><rect width="100" height="80" fill="white"/></mask></defs><g id="node-one" transform="translate(10 20) scale(2)"><g mask="url(#m)"><path d="M0 0h10v8h-10Z"/></g></g></svg>"##, &usvg::Options::default()).unwrap();
        let geometry = Geometry::from_tree(&tree, "node-");
        assert_eq!(geometry.size, egui::vec2(100.0, 80.0));
        assert_eq!(
            geometry.groups["node-one"],
            egui::Rect::from_min_max(egui::pos2(10.0, 20.0), egui::pos2(30.0, 36.0))
        );
        assert!(Scene::new(tree, HashMap::new()).is_err());
    }

    #[test]
    fn drop_shadows_retain_native_geometry_and_filter_bounds() {
        for (blur, supported) in [("0", true), ("3", true), ("3 7", false)] {
            let source = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="80"><defs><filter id="shadow" x="0" y="0" width="100" height="80" filterUnits="userSpaceOnUse"><feDropShadow dx="4" dy="4" stdDeviation="{blur}" flood-opacity="0.06"/></filter></defs><g id="node" filter="url(#shadow)"><path d="M10 10h40v30h-40Z" fill="#abcdef"/></g></svg>"##
            );
            let tree = usvg::Tree::from_str(&source, &usvg::Options::default()).unwrap();
            let result = Scene::new(tree, HashMap::new());
            assert_eq!(result.is_ok(), supported);
            if let Ok(scene) = result {
                assert_eq!(scene.size(), egui::vec2(100.0, 80.0));
                assert!(scene.tree.node_by_id("node").is_some());
            }
        }
    }

    #[test]
    fn nested_shadow_work_is_bounded_before_reaching_the_ui_thread() {
        for depth in [2, 3, 20] {
            let source = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="80"><defs><filter id="s"><feDropShadow dx="2" dy="2" stdDeviation="0"/></filter></defs>{}<path d="M10 10h40v30h-40Z"/>{}</svg>"##,
                r##"<g filter="url(#s)">"##.repeat(depth),
                "</g>".repeat(depth)
            );
            let tree = usvg::Tree::from_str(&source, &usvg::Options::default()).unwrap();
            let scene = Scene::new(tree, HashMap::new());
            assert_eq!(scene.is_ok(), depth <= 2);
            if let Err(error) = scene {
                assert!(error.contains("Nested shadows"));
            }
        }
    }

    #[test]
    fn unsupported_effects_select_an_explicit_fallback_instead_of_disappearing() {
        for (definitions, paint) in [
            (
                r##"<mask id="m"><rect width="10" height="10" fill="white"/></mask>"##,
                r##"<g mask="url(#m)"><path d="M0 0h10v10h-10Z"/></g>"##,
            ),
            (
                r##"<linearGradient id="g" spreadMethod="repeat"><stop stop-color="red"/><stop offset="1" stop-color="blue"/></linearGradient>"##,
                r##"<path d="M0 0h10v10h-10Z" fill="url(#g)"/>"##,
            ),
        ] {
            let source = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><defs>{definitions}</defs>{paint}</svg>"#
            );
            let tree = usvg::Tree::from_str(&source, &usvg::Options::default()).unwrap();
            assert!(
                Scene::new(tree, HashMap::new())
                    .err()
                    .unwrap()
                    .contains("raster preview")
            );
        }
        let tree = usvg::Tree::from_str(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><g id="live" opacity="0.4"><path d="M0 0h8v8h-8Z"/><path d="M2 2h8v8h-8Z"/></g></svg>"#, &usvg::Options::default()).unwrap();
        let scene = Scene::new(tree, HashMap::new()).unwrap();
        assert!(
            scene.tree.node_by_id("live").is_some(),
            "group opacity retains its own compositing boundary"
        );
    }

    #[test]
    fn foldable_opacity_eliminates_non_overlapping_layers_while_preserving_overlapping_groups() {
        let overlap = usvg::Tree::from_str(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><g id="ov" opacity="0.4"><path d="M0 0h8v8h-8Z"/><path d="M2 2h8v8h-8Z"/></g></svg>"#,
            &usvg::Options::default(),
        )
        .unwrap();
        let overlap_scene = Scene::new(overlap, HashMap::new()).unwrap();
        assert!(overlap_scene.foldable_opacity.is_empty());

        let single = usvg::Tree::from_str(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><g id="s" opacity="0.4"><path d="M0 0h8v8h-8Z"/></g></svg>"#,
            &usvg::Options::default(),
        )
        .unwrap();
        let single_scene = Scene::new(single, HashMap::new()).unwrap();
        assert_eq!(single_scene.foldable_opacity.len(), 1);

        let disjoint = usvg::Tree::from_str(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><g id="d" opacity="0.4"><path d="M0 0h8v8h-8Z"/><path d="M12 0h8v8h-8Z"/></g></svg>"#,
            &usvg::Options::default(),
        )
        .unwrap();
        let disjoint_scene = Scene::new(disjoint, HashMap::new()).unwrap();
        assert_eq!(disjoint_scene.foldable_opacity.len(), 1);
    }

    #[test]
    fn fractional_dpi_culls_layers_beyond_the_device_pixel_fringe() {
        let size = egui::vec2(832., 280.);
        let paper = Rect::from_min_size(egui::Pos2::ZERO, size);
        let clip = Rect::from_min_size(egui::pos2(206.86, 0.), egui::vec2(416., 280.));
        let shadow = usvg::Rect::from_xywh(56.92, 35.92, 148.16, 60.16).unwrap();
        let motion = Changes::default();
        let viewport = motion.viewport(clip, paper, size, 1.4).unwrap();
        assert!(viewport.intersect(&shadow).is_none());
        let closer = paper.translate(egui::vec2(1.5, 0.));
        let viewport = motion.viewport(clip, closer, size, 1.4).unwrap();
        assert!(viewport.intersect(&shadow).is_some());
    }

    #[test]
    fn zoomed_layers_outside_the_visible_paper_are_skipped_until_panned_back() {
        let mut motion = Changes::default();
        let paper = Rect::from_min_size(egui::pos2(-700., -400.), egui::vec2(1800., 1000.));
        let clip = Rect::from_min_size(egui::pos2(100., 100.), egui::vec2(300., 240.));
        let size = egui::vec2(900., 500.);
        let shadow = usvg::Rect::from_xywh(90., 300., 60., 60.).unwrap();
        let visible = motion.viewport(clip, paper, size, 1.).unwrap();
        assert!(visible.intersect(&shadow).is_none());
        let panned = paper.translate(egui::vec2(630., 0.));
        assert!(
            motion
                .viewport(clip, panned, size, 1.)
                .unwrap()
                .intersect(&shadow)
                .is_some()
        );
        motion.translations.insert("child".into(), [320., 0.]);
        assert!(motion.viewport(clip, paper, size, 1.).is_none());
    }

    #[test]
    fn moving_descendants_disable_canonical_layer_bounds() {
        let tree = usvg::Tree::from_str(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="20"><g opacity="0.5"><g id="child"><rect width="8" height="8"/></g></g></svg>"#,
            &usvg::Options::default(),
        )
        .unwrap();
        let usvg::Node::Group(ancestor) = &tree.root().children()[0] else {
            panic!("expected opacity layer");
        };
        let mut changes = Changes::default();
        assert!(changes.static_layer_bounds(ancestor).is_some());
        changes.translations.insert("child".into(), [30.0, 0.0]);
        assert!(changes.static_layer_bounds(ancestor).is_none());
        changes.translations.clear();
        changes.replacements.insert(
            "child".into(),
            Replacement {
                scene: Scene::new(tree.clone(), HashMap::new()).unwrap(),
                offset: [30.0, 0.0],
            },
        );
        assert!(changes.static_layer_bounds(ancestor).is_none());
    }
}
