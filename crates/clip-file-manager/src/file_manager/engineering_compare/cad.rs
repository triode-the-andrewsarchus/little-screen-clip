//! Compare the admitted display geometry, without guessing a registration
//! transform or recovering a CAD feature tree. Keys ignore record order.
use super::{AppPalette, Arc, AtomicBool, Facts, File, Input, Ordering, Path, Ui};
use crate::{
    file_manager::read_job::{self, Job},
    model3d_view::InlineModel3dPreview,
};
use little_clip_core::model3d::{
    Details, Mark, Model3d, ModelFormat, SceneFormat, Triangle, Vec3, saved,
};
use std::{cmp::Ordering as Order, time::Duration};

const MAX_ELEMENTS: usize = 300_000;
const SAMPLES: usize = 1800;
const REMOVED: [u8; 3] = [255, 145, 65];
const ADDED: [u8; 3] = [44, 213, 226];

pub(super) fn load(
    path: &Path,
    handle: &File,
    cancel: &AtomicBool,
    facts: &mut Facts,
) -> (Option<Snapshot>, bool) {
    let mut cad = None;
    let saved_cad = saved_document(path, handle);
    if model(path) {
        match Snapshot::load(path, handle, cancel, facts) {
            Ok(snapshot) => cad = Some(snapshot),
            Err(message) => facts.add("Model preview unavailable", message),
        }
    } else if saved_cad && let Err(e) = saved_fields(path, handle, cancel, facts) {
        facts.add("Model metadata unavailable", e);
    }
    (cad, saved_cad)
}

pub(super) fn model(path: &Path) -> bool {
    use ModelFormat::*;
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("prt"))
    {
        return little_clip_core::model3d::recognize_nx(path);
    }
    matches!(
        ModelFormat::from_path(path),
        Some(
            Step | StepZip
                | Parasolid
                | Brep
                | Iges
                | Dxf
                | Dwg
                | Scad
                | Stl
                | ThreeMf
                | Amf
                | Scene(
                    SceneFormat::Dgn
                        | SceneFormat::Jt
                        | SceneFormat::Ifc
                        | SceneFormat::IfcZip
                        | SceneFormat::Rhino
                        | SceneFormat::SolidPart
                        | SceneFormat::SolidAssembly
                )
        )
    )
}

pub(super) fn saved_document(path: &Path, handle: &File) -> bool {
    use std::os::unix::fs::FileExt;
    if !saved::candidate(path) {
        return false;
    }
    let mut prefix = [0; 8192];
    handle
        .read_at(&mut prefix, 0)
        .is_ok_and(|n| saved::detect(path, &prefix[..n]).is_some())
}

pub(super) fn saved_fields(
    path: &Path,
    handle: &File,
    cancel: &AtomicBool,
    facts: &mut Facts,
) -> Result<(), String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    handle
        .take(saved::MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let preview = saved::read(path, &bytes, cancel)?;
    facts.add("Document type", preview.title);
    super::eda_fields::grouped(facts, preview.details.into_iter());
    Ok(())
}

type Key = [u32; 3];
fn key(p: Vec3) -> Key {
    [p.x, p.y, p.z].map(|n| if n == 0.0 { 0 } else { n.to_bits() })
}
fn point(k: Key) -> Vec3 {
    let [x, y, z] = k.map(f32::from_bits);
    Vec3::new(x, y, z)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Element {
    Face([Key; 3]),
    Segment([Key; 2]),
    Point(Key),
}

impl Element {
    fn face(t: &Triangle) -> Self {
        let mut v = [t.v1, t.v2, t.v3].map(key);
        v.sort_unstable();
        Self::Face(v)
    }
    fn mark(m: &Mark) -> Self {
        if let Some(end) = m.end {
            let mut v = [key(m.start), key(end)];
            v.sort_unstable();
            Self::Segment(v)
        } else {
            Self::Point(key(m.start))
        }
    }
    fn draw(self, mesh: &mut Model3d, color: [u8; 3]) {
        match self {
            Self::Face(v) => {
                let [a, b, c] = v.map(point);
                let [r, g, b0] = color.map(|n| n as f32 / 255.);
                mesh.triangles.push(
                    Triangle::new(b.sub(a).cross(c.sub(a)).normalize(), a, b, c)
                        .with_color([r, g, b0, 1.]),
                );
            }
            Self::Segment([start, end]) => mesh.details.marks.push(Mark {
                start: point(start),
                end: Some(point(end)),
                color: Some(color),
            }),
            Self::Point(start) => mesh.details.marks.push(Mark {
                start: point(start),
                end: None,
                color: Some(color),
            }),
        }
    }
}

pub(super) struct Snapshot {
    format: ModelFormat,
    bounds: [Vec3; 2],
    geometry: Vec<Element>,
}

impl Snapshot {
    pub(super) fn load(
        path: &Path,
        handle: &File,
        cancel: &AtomicBool,
        facts: &mut Facts,
    ) -> Result<Self, String> {
        let m = Model3d::load_cached_input_cancellable(
            path,
            handle.try_clone().map_err(|e| e.to_string())?,
            96 << 20,
            cancel,
        )?;
        facts.add("Format", m.format.badge_label());
        facts.add("Coordinate units", m.format.units());
        facts.add("Faces", m.triangles.len());
        facts.add("Lines and points", m.details.marks.len());
        for (label, v) in [
            ("Dimensions", m.size),
            ("Minimum", m.min_bounds),
            ("Maximum", m.max_bounds),
        ] {
            facts.add(label, format!("{} × {} × {}", v.x, v.y, v.z));
        }
        super::eda_fields::grouped(facts, m.details.properties.iter().cloned());
        if let Some(scene) = &m.details.scene {
            super::eda_fields::grouped(
                facts,
                scene
                    .groups
                    .iter()
                    .map(|(k, v)| (format!("Part · {k}"), format!("{} faces", v.len()))),
            );
        }
        let count = m.triangles.len() + m.details.marks.len();
        if count == 0 || count > MAX_ELEMENTS {
            return Err(
                "Geometry comparison requires 1–300,000 imported faces, lines or points per file"
                    .into(),
            );
        }
        let mut geometry = m
            .triangles
            .iter()
            .map(Element::face)
            .chain(m.details.marks.iter().map(Element::mark))
            .collect::<Vec<_>>();
        geometry.sort_unstable();
        Ok(Self {
            format: m.format,
            bounds: [m.min_bounds, m.max_bounds],
            geometry,
        })
    }
}

pub(super) fn available(sources: &[Input], a: usize, b: usize) -> bool {
    matches!((&sources[a].cad,&sources[b].cad),(Some(x),Some(y)) if x.format==y.format ||
        x.format.units()==y.format.units() && x.format.units()!="model units")
}

struct Delta {
    meshes: [Arc<Model3d>; 3],
    counts: [usize; 2],
    common: usize,
}

fn difference(
    a: &[Element],
    b: &[Element],
    cancel: &AtomicBool,
) -> Result<[Vec<Element>; 2], String> {
    let mut out = [vec![], vec![]];
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Model comparison cancelled".into());
        }
        match a[i].cmp(&b[j]) {
            Order::Equal => {
                i += 1;
                j += 1;
            }
            Order::Less => {
                out[0].push(a[i]);
                i += 1;
            }
            Order::Greater => {
                out[1].push(b[j]);
                j += 1;
            }
        }
    }
    out[0].extend_from_slice(&a[i..]);
    out[1].extend_from_slice(&b[j..]);
    Ok(out)
}

fn compare([a, b]: [&Snapshot; 2], cancel: &AtomicBool) -> Result<Delta, String> {
    let delta = difference(&a.geometry, &b.geometry, cancel)?;
    let counts = delta.each_ref().map(Vec::len);
    let common = a.geometry.len() - counts[0];
    let [min, max] = std::array::from_fn(|i| {
        let v = a.bounds[i];
        let w = b.bounds[i];
        let op = if i == 0 { f32::min } else { f32::max };
        Vec3::new(op(v.x, w.x), op(v.y, w.y), op(v.z, w.z))
    });
    let size = max.sub(min);
    let meshes = std::array::from_fn(|index| {
        let mut mesh = Model3d {
            name: "CAD comparison".into(),
            format: a.format,
            details: Details::default(),
            triangles: vec![],
            thumbnail_triangles: vec![],
            min_bounds: min,
            max_bounds: max,
            center: min.add(size.scale(0.5)),
            size,
            max_dimension: size.x.max(size.y).max(size.z).max(1e-6),
        };
        let mut add = |list: &[Element], color: [u8; 3], limit: usize| {
            for item in list.iter().step_by(list.len().div_ceil(limit).max(1)) {
                item.draw(&mut mesh, color)
            }
        };
        if index == 0 {
            add(&delta[0], REMOVED, SAMPLES / 2);
            add(&delta[1], ADDED, SAMPLES / 2);
        } else {
            add(&[a, b][index - 1].geometry, [175, 199, 228], SAMPLES);
        }
        Arc::new(mesh)
    });
    Ok(Delta {
        counts,
        common,
        meshes,
    })
}

#[derive(Default)]
pub(super) struct View {
    pending: Option<Job<Delta>>,
    result: Option<Result<Delta, String>>,
    camera: Option<InlineModel3dPreview>,
    selected: usize,
}
impl View {
    pub(super) fn ui(
        &mut self,
        ui: &mut Ui,
        palette: &AppPalette,
        sources: &Arc<Vec<Input>>,
        pair: [usize; 2],
    ) {
        if self.result.is_none() {
            if self.pending.is_none() {
                let sources = sources.clone();
                self.pending = Some(read_job::start(
                    &super::artwork::GEOMETRY_JOBS,
                    ui.ctx(),
                    Duration::from_secs(30),
                    move |cancel| {
                        let [a, b] = pair.map(|i| sources[i].cad.as_ref().ok_or("Missing model"));
                        compare([a?, b?], cancel)
                    },
                ));
            }
            self.result =
                read_job::poll_waiting(ui.ctx(), &mut self.pending, read_job::RASTER_REPAINT);
        }
        let delta = match &self.result {
            Some(Ok(d)) => d,
            Some(Err(e)) => {
                ui.label(e);
                return;
            }
            None => {
                ui.label("Comparing model geometry…");
                return;
            }
        };
        ui.horizontal_wrapped(|ui| {
            for (i, label) in ["Changes", "A", "B"].iter().enumerate() {
                ui.selectable_value(&mut self.selected, i, *label);
            }
            for ([r, g, b], count, what) in [
                (REMOVED, delta.counts[0], "removed"),
                (ADDED, delta.counts[1], "added"),
            ] {
                ui.colored_label(egui::Color32::from_rgb(r, g, b), format!("{count} {what}"));
            }
            ui.label(format!("{} unchanged", delta.common));
            if ui.button("Reset view").clicked() {
                self.camera = None
            }
        });
        ui.weak("Exact imported faces, lines and points at the saved origin. Tessellation changes count. The view samples large sets. Drag to orbit, right-drag to pan and scroll to zoom.");
        if self.selected == 0 && delta.counts == [0, 0] {
            ui.label("No geometry changes. Select A or B to inspect the model.");
            return;
        }
        let mesh = &delta.meshes[self.selected];
        let size = ui.available_size().max(egui::Vec2::splat(1.));
        let camera = self
            .camera
            .get_or_insert_with(|| InlineModel3dPreview::new(mesh.clone(), size));
        camera.set_view(mesh.clone(), size);
        camera.show(ui, palette);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reordered_faces_ignore_winding_and_retain_multiplicity() {
        let a = Vec3::new(1., 0., 0.);
        let b = Vec3::new(2., 1., 0.);
        let c = Vec3::new(0., 1., 0.);
        let x = Element::face(&Triangle::new(a, a, b, c));
        let y = Element::face(&Triangle::new(a, c, b, a));
        let z = Element::Point(key(c));
        assert_eq!(
            difference(&[x, x], &[y, z], &AtomicBool::new(false)).unwrap(),
            [vec![x], vec![z]]
        );
        assert!(difference(&[x], &[y], &AtomicBool::new(true)).is_err());
    }
}
