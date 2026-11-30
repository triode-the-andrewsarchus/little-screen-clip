//! Draws bounded EDA geometry directly in the current canvas.

use super::{RasterMapping, fit_preview};
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, epaint::Mesh};
use little_clip_core::eda::{
    Document, ScenePrimitive as Prim, VectorScene, comparison::visit_artwork_polygons,
    gerber::GerberDocument, raster_size,
};
use lyon_tessellation::{
    BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers,
    path::{Path, math::point},
};
use std::{
    collections::BTreeMap,
    f64::consts::TAU,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_VERTICES: usize = 180_000;
const MAX_POLYGON_VERTICES: usize = 24_000;
const MAX_ITEMS: usize = 32_000;
pub(super) const ARTWORK_SIZE: [u32; 2] = [1024, 1024];

pub(super) struct Drawing {
    bounds: [f64; 4],
    size: [u32; 2],
    y_down: bool,
    background: Color32,
    objects: Vec<Object>,
}

struct Object {
    bounds: [f64; 4],
    color: Color32,
    geometry: Geometry,
}

enum Geometry {
    Fill {
        origin: [f64; 2],
        vertices: VertexBuffers<[f32; 2], u32>,
    },
    Outline(Prim),
}

impl Drawing {
    pub(super) fn prepare(doc: &Document, cancel: &AtomicBool) -> Option<Result<Self, String>> {
        match doc {
            Document::Gerber(artwork) => Some(Self::artwork(artwork, cancel)),
            Document::KicadSchematic(sheet) => sheet
                .scene
                .as_deref()
                .filter(|scene| !scene.items.is_empty())
                .map(|scene| Self::schematic(scene, sheet.bounds_mm, cancel)),
            Document::LtspiceSchematic(sheet) => {
                Some(Self::schematic(&sheet.scene, sheet.bounds, cancel))
            }
            _ => None,
        }
    }

    fn artwork(doc: &GerberDocument, cancel: &AtomicBool) -> Result<Self, String> {
        let mut builder = Builder::default();
        visit_artwork_polygons(doc, cancel, |rings, [r, g, b]| {
            builder.fill(rings.iter().map(Vec::as_slice), Color32::from_rgb(r, g, b))
        })?;
        Self::new(doc.bounds_mm, ARTWORK_SIZE, false, [18, 22, 26], builder)
    }

    pub(super) fn schematic(
        scene: &VectorScene,
        bounds: [f64; 4],
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        if scene.items.len() > MAX_ITEMS {
            return Err(limit());
        }
        let layers: BTreeMap<_, _> = scene.layers.iter().map(|layer| (layer.id, layer)).collect();
        let mut visible: Vec<_> = scene
            .items
            .iter()
            .filter_map(|item| {
                let layer = layers.get(&item.layer)?;
                (layer.visible && layer.color[3] > 0).then_some((layer, &item.prim))
            })
            .collect();
        visible.sort_by_key(|(layer, _)| layer.z);
        let mut builder = Builder::default();
        for (layer, primitive) in visible {
            if cancel.load(Ordering::Relaxed) {
                return Err("Schematic preparation cancelled".into());
            }
            let [r, g, b, a] = layer.color;
            builder.primitive(primitive, Color32::from_rgba_unmultiplied(r, g, b, a))?;
        }
        Self::new(bounds, [1400, 1000], scene.y_down, [20, 24, 30], builder)
    }

    fn new(
        bounds: [f64; 4],
        max_size: [u32; 2],
        y_down: bool,
        [r, g, b]: [u8; 3],
        builder: Builder,
    ) -> Result<Self, String> {
        Ok(Self {
            bounds,
            size: raster_size(bounds, max_size).ok_or("Invalid drawing bounds")?,
            y_down,
            background: Color32::from_rgb(r, g, b),
            objects: builder.objects,
        })
    }

    pub(super) fn paint(
        &self,
        painter: &Painter,
        rect: Rect,
        zoom: f32,
        pan: Vec2,
    ) -> Option<RasterMapping> {
        let size = egui::vec2(self.size[0] as f32, self.size[1] as f32);
        let (drawn, _) = fit_preview(rect, size, zoom, pan);
        let mapping = RasterMapping::new(drawn, self.size, self.bounds, self.y_down)?;
        painter.rect_filled(rect, 3.0, self.background);
        let mut mesh = Mesh::default();
        for object in &self.objects {
            let [x, y, x1, y1] = object.bounds;
            let screen_bounds =
                Rect::from_two_pos(mapping.screen([x, y]), mapping.screen([x1, y1]));
            if !screen_bounds.expand(2.0).intersects(painter.clip_rect()) {
                continue;
            }
            match &object.geometry {
                Geometry::Fill { origin, vertices } => {
                    let base = mesh.vertices.len() as u32;
                    let anchor = mapping.screen(*origin);
                    for &[x, y] in &vertices.vertices {
                        mesh.colored_vertex(
                            anchor + mapping.offset([f64::from(x), f64::from(y)]),
                            object.color,
                        );
                    }
                    mesh.indices
                        .extend(vertices.indices.iter().map(|&idx| base + idx));
                }
                Geometry::Outline(primitive) => {
                    flush_mesh(painter, &mut mesh);
                    paint_outline(painter, &mapping, primitive, object.color);
                }
            }
        }
        flush_mesh(painter, &mut mesh);
        Some(mapping)
    }
}

#[derive(Default)]
struct Builder {
    objects: Vec<Object>,
    vertices: usize,
    fill: FillTessellator,
}

impl Builder {
    fn add(&mut self, object: Object, vertices: usize) -> Result<(), String> {
        self.vertices += vertices;
        if self.vertices > MAX_VERTICES || self.objects.len() >= MAX_ITEMS {
            return Err(limit());
        }
        self.objects.push(object);
        Ok(())
    }

    fn fill<'a>(
        &mut self,
        rings: impl Iterator<Item = &'a [[f64; 2]]>,
        color: Color32,
    ) -> Result<(), String> {
        let mut rings = rings.filter(|ring| ring.len() >= 3).peekable();
        let Some(&origin) = rings.peek().and_then(|ring| ring.first()) else {
            return Ok(());
        };
        let mut path = Path::builder();
        let mut bounds = [origin[0], origin[1], origin[0], origin[1]];
        let mut count = 0;
        for ring in rings {
            count += ring.len();
            if count > MAX_POLYGON_VERTICES {
                return Err(limit());
            }
            for (index, &[x, y]) in ring.iter().enumerate() {
                if !x.is_finite() || !y.is_finite() {
                    return Err("Nonfinite drawing coordinates".into());
                }
                bounds = [
                    bounds[0].min(x),
                    bounds[1].min(y),
                    bounds[2].max(x),
                    bounds[3].max(y),
                ];
                let local = [(x - origin[0]) as f32, (y - origin[1]) as f32];
                if !local.iter().all(|coordinate| coordinate.is_finite()) {
                    return Err("Drawing coordinates exceed the mesh range".into());
                }
                let point = point(local[0], local[1]);
                if index == 0 {
                    path.begin(point);
                } else {
                    path.line_to(point);
                }
            }
            path.end(true);
        }
        let mut vertices = VertexBuffers::new();
        self.fill
            .tessellate_path(
                &path.build(),
                &FillOptions::default().with_fill_rule(FillRule::EvenOdd),
                &mut BuffersBuilder::new(&mut vertices, |v: FillVertex<'_>| {
                    v.position().to_array()
                }),
            )
            .map_err(|error| format!("Drawing tessellation: {error:?}"))?;
        let count = count
            .max(vertices.vertices.len())
            .max(vertices.indices.len().div_ceil(3));
        self.add(
            Object {
                bounds,
                color,
                geometry: Geometry::Fill { origin, vertices },
            },
            count,
        )
    }

    fn primitive(&mut self, primitive: &Prim, color: Color32) -> Result<(), String> {
        let count = match primitive {
            Prim::Polyline { points, .. } => points.len(),
            Prim::Strokes { strokes, .. } => strokes.iter().map(Vec::len).sum(),
            Prim::Polygon {
                outer,
                holes,
                fill,
                stroke,
            } => {
                if *fill {
                    self.fill(
                        std::iter::once(outer.as_slice()).chain(holes.iter().map(Vec::as_slice)),
                        color,
                    )?;
                    if *stroke <= 0.0 {
                        return Ok(());
                    }
                }
                outer.len() + holes.iter().map(Vec::len).sum::<usize>()
            }
            Prim::Circle { .. } | Prim::Arc { .. } => 64,
            Prim::Hole { .. } => return Err("Schematic holes require viewport rendering".into()),
        };
        if self.vertices.saturating_add(count) > MAX_VERTICES {
            return Err(limit());
        }
        let b = primitive.bbox();
        if !b.is_empty() {
            let bounds = [b.min[0], b.min[1], b.max[0], b.max[1]];
            if !bounds.iter().all(|x| x.is_finite()) {
                return Err("Nonfinite drawing coordinates".into());
            }
            self.add(
                Object {
                    bounds,
                    color,
                    geometry: Geometry::Outline(primitive.clone()),
                },
                count,
            )?;
        }
        Ok(())
    }
}

fn flush_mesh(painter: &Painter, mesh: &mut Mesh) {
    if !mesh.indices.is_empty() {
        painter.add(Shape::mesh(std::mem::take(mesh)));
    }
}

fn paint_outline(painter: &Painter, map: &RasterMapping, prim: &Prim, color: Color32) {
    let scale = map.points_per_mm[0];
    let width = |width: f64| Stroke::new((width * scale) as f32, color);
    let line = |points: &[[f64; 2]], w: f64, close| {
        if points.len() < 2 {
            return;
        }
        let points: Vec<_> = points.iter().map(|&p| map.screen(p)).collect();
        let stroke = Stroke::new(width(w).width.max(0.75), color);
        painter.add(if close {
            Shape::closed_line(points, stroke)
        } else {
            Shape::line(points, stroke)
        });
    };
    match prim {
        Prim::Polyline { points, width } => line(points, *width, false),
        Prim::Strokes { strokes, width } => {
            for stroke in strokes {
                line(stroke, *width, false);
            }
        }
        Prim::Polygon {
            outer,
            holes,
            stroke,
            ..
        } => {
            line(outer, *stroke, true);
            for hole in holes {
                line(hole, *stroke, true);
            }
        }
        Prim::Circle {
            center,
            radius,
            fill,
            stroke,
        } => {
            let stroke = if *stroke > 0.0 || !fill {
                Stroke::new(width(*stroke).width.max(0.75), color)
            } else {
                Stroke::NONE
            };
            painter.circle(
                map.screen(*center),
                (*radius * scale).abs() as f32,
                if *fill { color } else { Color32::TRANSPARENT },
                stroke,
            );
        }
        Prim::Arc {
            center,
            radius,
            start,
            end,
            width,
        } => {
            let sweep = (end - start).clamp(-TAU, TAU);
            let steps = (sweep.abs() * (radius.abs() * scale).sqrt())
                .ceil()
                .clamp(4.0, 384.0) as usize;
            let points: Vec<Pos2> = (0..=steps)
                .map(|index| {
                    let angle = start + sweep * index as f64 / steps as f64;
                    map.screen([
                        center[0] + radius * angle.cos(),
                        center[1] + radius * angle.sin(),
                    ])
                })
                .collect();
            painter.add(Shape::line(
                points,
                Stroke::new((*width * scale).max(0.75) as f32, color),
            ));
        }
        Prim::Hole { .. } => {}
    }
}

fn limit() -> String {
    "Drawing exceeds the direct-rendering budget".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prepare(name: &str, source: &str) -> Drawing {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, source).unwrap();
        let token = AtomicBool::new(false);
        let (document, _) = little_clip_core::eda::read_viewer_document(&path, &token).unwrap();
        Drawing::prepare(&document, &token).unwrap().unwrap()
    }

    fn color_at(drawing: &Drawing, [x, y]: [f64; 2]) -> Option<Color32> {
        drawing.objects.iter().rev().find_map(|object| {
            let Geometry::Fill { origin, vertices } = &object.geometry else {
                return None;
            };
            let [x, y] = [(x - origin[0]) as f32, (y - origin[1]) as f32];
            let inside = vertices.indices.as_chunks::<3>().0.iter().any(|triangle| {
                let [a, b, c] = triangle.map(|index| vertices.vertices[index as usize]);
                let side = |a: [f32; 2], b: [f32; 2]| {
                    (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])
                };
                let signs = [side(a, b), side(b, c), side(c, a)];
                signs.iter().all(|s| *s <= 0.0) || signs.iter().all(|s| *s >= 0.0)
            });
            inside.then_some(object.color)
        })
    }

    #[test]
    fn artwork_mesh_preserves_clear_regions_and_later_dark_islands() {
        let drawing = prepare(
            "layer.gbr",
            "%FSLAX46Y46*%\n%MOMM*%\n%ADD10R,10X10*%\n%ADD11R,4X4*%\n%ADD12R,1X1*%\nD10*\nX0Y0D03*\n%LPC*%\nD11*\nX0Y0D03*\n%LPD*%\nD12*\nX0Y0D03*\nM02*\n",
        );
        assert!(color_at(&drawing, [4.0, 0.25]).is_some());
        assert!(color_at(&drawing, [1.0, 0.25]).is_none());
        assert!(color_at(&drawing, [0.25, 0.1]).is_some());
    }

    #[test]
    fn drill_mesh_preserves_tool_colors_and_order_at_overlaps() {
        let drawing = prepare(
            "tools.xln",
            "M48\nMETRIC,TZ\nT1C2.0\nT2C1.0\n%\nT1\nX5.0Y5.0\nT2\nX5.0Y5.0\nM30\n",
        );
        let large = color_at(&drawing, [5.8, 5.15]).unwrap();
        let small = color_at(&drawing, [5.1, 5.1]).unwrap();
        assert_ne!(large, small);
        assert!(color_at(&drawing, [6.1, 5.0]).is_none());
    }
}
