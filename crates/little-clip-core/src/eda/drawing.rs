//! Common sheet and layout geometry. Readers use Cartesian coordinates.
//! Mirroring once on admission keeps overview, detail and comparison registered.
use super::{
    EdaFormat, RasterRegion, StripSummary, allocate_canvas_with_y_flip, check_cancelled,
    kicad::{PcbLayerBucket as Layer, PcbPrim, pcb, scene_render},
    pixmap_to_thumbnail,
    source_compare::{self, Geometry, Record},
};
use crate::ImageThumbnail;
use eda_view::strokes::{TextSpec, to_strokes};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, atomic::AtomicBool},
};
use tiny_skia::{Color, Pixmap, Transform};

type Point = [f64; 2];
const MAX_OBJECTS: usize = 100_000;
const MAX_VERTICES: usize = 500_000;
const COLORS: [Layer; 7] = [
    Layer::InnerCopper,
    Layer::EdgeCuts,
    Layer::BackCopper,
    Layer::FrontCopper,
    Layer::BackSilk,
    Layer::FrontSilk,
    Layer::FabAndCourtyard,
];

#[derive(Debug, Clone)]
pub struct Drawing {
    pub name: &'static str,
    pub title: String,
    pub units: &'static str,
    pub details: Vec<(String, String)>,
    pub notes: Vec<String>,
    pub source_excerpt: String,
    pub layers: BTreeMap<Arc<str>, usize>,
    pub bounds: [f64; 4],
    /// Initial framing when the board is much smaller than the full workspace.
    pub board_bounds: Option<[f64; 4]>,
    /// Selectable layouts in an EasyEDA Pro overview, in tile order.
    pub layouts: Vec<super::EasyEdaLayout>,
    shapes: Vec<(Arc<str>, PcbPrim)>,
    labels: Vec<(Arc<str>, Point, String)>,
    vertices: usize,
    limited: bool,
}

fn screen([x, y]: Point) -> Point {
    [x, -y]
}
fn valid(p: Point) -> bool {
    p.iter().all(|v| v.abs() <= 1e10)
}
fn bucket(name: &str) -> Layer {
    let hash = name
        .bytes()
        .fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize));
    COLORS[hash % COLORS.len()]
}

pub fn color(name: &str) -> [u8; 4] {
    match name {
        "Wires" | "Nets" | "Traces" => [92, 224, 180, 255],
        "Parts" | "Symbols" | "Symbol outlines" => [251, 193, 92, 245],
        "Pins" | "Junctions" => [95, 190, 255, 255],
        _ => bucket(name).rgba(),
    }
}

// Large areas go behind traces, followed by component artwork, with the
// actual drill on top of its annulus. The independent layers remain selectable.
fn layer_order(layer: &str) -> u8 {
    match layer {
        l if l.contains("pour") => 0,
        l if l.starts_with("Inner ") => 1,
        "Bottom copper" => 2,
        "Top copper" => 3,
        "Bottom pads" | "Top pads" | "Through pads" => 4,
        "Vias" => 5,
        "Drills" => 6,
        _ => 7,
    }
}

/// Join the exact endpoints using the turn nearest the signed sweep in radians.
pub(super) fn arc_path([cx, cy]: Point, a: Point, b: Point, expected: f64) -> Option<Vec<Point>> {
    let radius = (a[0] - cx).hypot(a[1] - cy);
    if radius <= 0. || (radius - (b[0] - cx).hypot(b[1] - cy)).abs() > 0.01 {
        return None;
    }
    let theta = |[x, y]: Point| (y - cy).atan2(x - cx);
    let angle = theta(a);
    let diff = theta(b) - angle;
    let turn = std::f64::consts::TAU;
    let sweep = diff + ((expected - diff) / turn).round() * turn;
    let steps = (sweep.abs() * 24.).ceil().max(1.) as usize;
    let mut points = Vec::with_capacity(steps + 1);
    points.push(a);
    for i in 1..steps {
        let phi = angle + sweep * i as f64 / steps as f64;
        points.push([cx + radius * phi.cos(), cy + radius * phi.sin()]);
    }
    points.push(b);
    Some(points)
}

impl Drawing {
    /// The list swatch and the physical drawing use the same colors.
    pub fn layer_color(&self, layer: &str) -> [u8; 4] {
        if !matches!(
            self.name,
            "PADS binary PCB" | "EasyEDA Pro PCB" | super::strip::ROUTING
        ) {
            return color(layer);
        }
        match layer {
            "Board outline" => [241, 220, 131, 255],
            "Top copper" => Layer::FrontCopper.rgba(),
            "Bottom copper" => Layer::BackCopper.rgba(),
            "Top pads" => [255, 162, 106, 255],
            "Bottom pads" => [101, 208, 255, 255],
            "Through pads" => [253, 212, 105, 255],
            "Top silk" => [245, 243, 213, 215],
            "Bottom silk" => [154, 231, 212, 200],
            "Vias" => [239, 194, 90, 255],
            "Drills" => [12, 16, 25, 255],
            "Top" | "Bottom" => [230, 239, 252, 255],
            name if name.contains("pour") => {
                let mut c = if name.starts_with("Top") {
                    Layer::FrontCopper
                } else if name.starts_with("Bottom") {
                    Layer::BackCopper
                } else {
                    Layer::InnerCopper
                }
                .rgba();
                c[3] = if name.ends_with("outlines") { 164 } else { 88 };
                c
            }
            name if name.starts_with("Inner ") => [111, 220, 151, 192],
            _ => color(layer),
        }
    }

    pub(super) fn new(name: &'static str, title: String, units: &'static str) -> Self {
        Self {
            name,
            title,
            units,
            details: vec![],
            notes: vec![],
            source_excerpt: String::new(),
            layers: BTreeMap::new(),
            bounds: [0.; 4],
            board_bounds: None,
            layouts: Vec::new(),
            shapes: vec![],
            labels: vec![],
            vertices: 0,
            limited: false,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.shapes.is_empty() && self.labels.is_empty()
    }

    fn admit(&mut self, layer: &str, n: usize) -> Option<Arc<str>> {
        if self.shapes.len() >= MAX_OBJECTS
            || self.vertices.saturating_add(n) > MAX_VERTICES
            || layer.len() > 160
        {
            self.limited = true;
            return None;
        }
        if !self.layers.contains_key(layer) {
            if self.layers.len() >= 256 {
                self.limited = true;
                return None;
            }
            self.layers.insert(layer.into(), 0);
        }
        self.vertices += n;
        *self.layers.get_mut(layer)? += 1;
        Some(self.layers.get_key_value(layer)?.0.clone())
    }

    pub(super) fn line(&mut self, layer: &str, a: Point, b: Point, width: f64) {
        if valid(a)
            && valid(b)
            && (0.0..=1e9).contains(&width)
            && let Some(key) = self.admit(layer, 2)
        {
            self.shapes.push((
                key,
                PcbPrim::Segment {
                    layer: bucket(layer),
                    a: screen(a),
                    b: screen(b),
                    width,
                },
            ));
        }
    }

    /// Elliptical or rectangular land rotated in degrees about its centre.
    pub(super) fn land(
        &mut self,
        layer: &str,
        [x, y]: Point,
        [w, h]: Point,
        angle: f64,
        round: bool,
    ) {
        let (s, c) = angle.to_radians().sin_cos();
        let rotate = |[dx, dy]: Point| [x + c * dx - s * dy, y + s * dx + c * dy];
        let (w, h) = (w * 0.5, h * 0.5);
        if round {
            let points: Vec<_> = (0..24)
                .map(|i| {
                    let (s, c) = (f64::from(i) * std::f64::consts::TAU / 24.).sin_cos();
                    rotate([w * c, h * s])
                })
                .collect();
            self.polygon(layer, &points);
        } else {
            self.polygon(layer, &[[-w, -h], [w, -h], [w, h], [-w, h]].map(rotate));
        }
    }

    pub(super) fn polygon(&mut self, layer: &str, points: &[Point]) {
        self.closed_path(layer, points, true, 0.);
    }

    pub(super) fn closed_path(&mut self, layer: &str, points: &[Point], fill: bool, stroke: f64) {
        if (0.0..=1e9).contains(&stroke)
            && points.len() >= 3
            && points.iter().copied().all(valid)
            && let Some(key) = self.admit(layer, points.len())
        {
            self.shapes.push((
                key,
                PcbPrim::Polygon {
                    layer: bucket(layer),
                    points: points.iter().copied().map(screen).collect(),
                    fill,
                    stroke,
                },
            ));
        }
    }

    pub(super) fn circle(&mut self, layer: &str, center: Point, radius: f64, fill: bool) {
        if valid(center)
            && radius > 0.
            && radius <= 1e9
            && let Some(key) = self.admit(layer, 1)
        {
            self.shapes.push((
                key,
                PcbPrim::Circle {
                    layer: bucket(layer),
                    center: screen(center),
                    radius,
                    fill,
                    stroke: 0.,
                },
            ));
        }
    }

    pub(super) fn rect(&mut self, layer: &str, [x, y]: Point, [x2, y2]: Point) {
        for (a, b) in [
            ([x, y], [x2, y]),
            ([x2, y], [x2, y2]),
            ([x2, y2], [x, y2]),
            ([x, y2], [x, y]),
        ] {
            self.line(layer, a, b, 0.);
        }
    }

    pub(super) fn label(&mut self, layer: &str, at: Point, text: &str) {
        if self.labels.len() >= 4096 {
            self.limited = true;
            return;
        }
        if valid(at)
            && !text.trim().is_empty()
            && let Some(key) = self.admit(layer, 1)
        {
            self.labels
                .push((key, screen(at), text.chars().take(96).collect()));
        }
    }

    /// Preserve the input draw order within a layer, including composite apertures.
    pub(super) fn order_board_layers(&mut self) {
        self.shapes.sort_by_key(|(layer, _)| layer_order(layer));
    }

    pub(super) fn finish(mut self, bytes: &[u8]) -> Result<Self, String> {
        let mut bounds = None;
        let mut board = None;
        for (layer, prim) in &self.shapes {
            prim.extend_bounds(&mut bounds);
            if matches!(self.name, "PADS binary PCB" | super::strip::ROUTING)
                && layer.as_ref() == "Board outline"
            {
                prim.extend_bounds(&mut board);
            }
        }
        for (_, [x, y], _) in &self.labels {
            super::update_bounds(&mut bounds, *x, *y)
        }
        self.bounds = bounds.ok_or("No supported drawing objects found")?;
        self.board_bounds = board.filter(|[x, y, right, bottom]| {
            let [a, b, c, d] = self.bounds;
            let (w, h) = (right - x, bottom - y);
            w > 0. && h > 0. && (c - a > w * 1.1 || d - b > h * 1.1)
        });
        if !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok() {
            self.source_excerpt = super::bounded_source_text(bytes);
        }
        if self.limited {
            self.notes
                .push("Partial drawing · preview limits reached".into());
        }
        self.details.truncate(4096);
        Ok(self)
    }

    pub fn format(&self) -> EdaFormat {
        EdaFormat::Drawing(self.name, self.units)
    }

    pub fn summary_line(&self) -> String {
        if self.layouts.len() > 1 {
            return format!(
                "{} · {} layouts · {} layers{}",
                self.name,
                self.layouts.len(),
                self.layers.len(),
                if self.limited { " · limited" } else { "" }
            );
        }
        let [x, y, x2, y2] = self.board_bounds.unwrap_or(self.bounds);
        format!(
            "{} · {} layers · {} objects · {:.2} × {:.2} {}{}",
            self.name,
            self.layers.len(),
            self.shapes.len() + self.labels.len(),
            x2 - x,
            y2 - y,
            self.units,
            if self.limited { " · limited" } else { "" }
        )
    }

    pub(super) fn strip_summary(&self) -> StripSummary {
        StripSummary {
            format: self.format(),
            headline: self.title.clone(),
            specs: self.summary_line(),
            detail: self.summary_line(),
        }
    }

    pub fn render(
        &self,
        region: Option<RasterRegion>,
        size: [u32; 2],
        hidden: &BTreeSet<Arc<str>>,
        cancel: &AtomicBool,
    ) -> Result<ImageThumbnail, String> {
        let Some(region) = region else {
            return self.render_fit(self.bounds, size, hidden, cancel);
        };
        let canvas = region.canvas(Color::from_rgba8(18, 22, 26, 255))?;
        self.paint(canvas, Some(region), hidden, cancel)
    }

    pub(super) fn render_fit(
        &self,
        bounds: [f64; 4],
        size: [u32; 2],
        hidden: &BTreeSet<Arc<str>>,
        cancel: &AtomicBool,
    ) -> Result<ImageThumbnail, String> {
        let canvas =
            allocate_canvas_with_y_flip(bounds, size, Color::from_rgba8(18, 22, 26, 255), true)
                .ok_or("Invalid drawing dimensions")?;
        self.paint(canvas, None, hidden, cancel)
    }

    fn paint(
        &self,
        (mut pix, transform, scale): (Pixmap, Transform, f32),
        region: Option<RasterRegion>,
        hidden: &BTreeSet<Arc<str>>,
        cancel: &AtomicBool,
    ) -> Result<ImageThumbnail, String> {
        for (i, (layer, primitive)) in self.shapes.iter().enumerate() {
            if i.is_multiple_of(256) {
                check_cancelled(cancel, "Drawing cancelled")?;
            }
            if hidden.contains(layer) || region.is_some_and(|r| !primitive.visible_in(r)) {
                continue;
            }
            pcb::draw_pcb_prim(
                &mut pix,
                primitive,
                self.layer_color(layer),
                transform,
                1.35 / f64::from(scale),
                region.is_none(),
            );
        }
        self.paint_labels(&mut pix, transform, hidden, cancel)?;
        Ok(pixmap_to_thumbnail(pix))
    }

    fn paint_labels(
        &self,
        pix: &mut Pixmap,
        transform: Transform,
        hidden: &BTreeSet<Arc<str>>,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let [x, y, x2, y2] = self.board_bounds.unwrap_or(self.bounds);
        let size = ((x2 - x).max(y2 - y) / 100.).max(0.001);
        let scale = transform.sx;
        if size * f64::from(scale) < 4.
            && (self.labels.len() > 128 || self.name == "PADS binary PCB")
            && !self.shapes.is_empty()
        {
            return Ok(());
        }
        let mut drawn = 0;
        let mut occupied: Vec<[f32; 4]> = Vec::new();
        for (layer, pos, text) in &self.labels {
            check_cancelled(cancel, "Label rendering cancelled")?;
            let mut p = tiny_skia::Point::from_xy(pos[0] as f32, pos[1] as f32);
            transform.map_point(&mut p);
            if hidden.contains(layer)
                || !(-100.0..=pix.width() as f32 + 100.).contains(&p.x)
                || !(-30.0..=pix.height() as f32 + 30.).contains(&p.y)
            {
                continue;
            }
            let height = (size as f32 * scale).clamp(7., 18.);
            let half = height * 0.51 * text.chars().count() as f32;
            let bounds = [
                p.x - half,
                p.y - height * 0.8,
                p.x + half,
                p.y + height * 0.8,
            ];
            if occupied.iter().any(|r| {
                bounds[0] < r[2] && bounds[2] > r[0] && bounds[1] < r[3] && bounds[3] > r[1]
            }) {
                continue;
            }
            occupied.push(bounds);
            let spec = TextSpec {
                pos: *pos,
                text: text.clone(),
                size: [f64::from(height / scale); 2],
                ..Default::default()
            };
            scene_render::draw_scene_prim(
                pix,
                &to_strokes(&spec).into_prim(),
                [230, 239, 252, 255],
                transform,
                scale,
            );
            drawn += 1;
            if drawn >= 1024 {
                break;
            }
        }
        Ok(())
    }

    pub(super) fn comparison(self, cancel: &AtomicBool) -> Result<source_compare::Drawing, String> {
        use eda_view::vector::Prim;
        if !self.layouts.is_empty() {
            return Err("Compare individual PCB layouts at their original scale.".into());
        }
        let mut drawing = source_compare::Drawing::default();
        drawing.warnings.extend(self.notes);
        for (layer, shape) in self.shapes {
            check_cancelled(cancel, "Layout comparison cancelled")?;
            drawing.push(Record::new(
                layer.to_string(),
                (),
                vec![Geometry::Board(shape, vec![layer])],
            ))?;
        }
        for (layer, center, text) in self.labels {
            drawing.push(Record::new(
                format!("{layer} · {text}"),
                (&layer, &text),
                vec![Geometry::Scene(Prim::Circle {
                    center,
                    radius: 0.2,
                    fill: false,
                    stroke: 0.1,
                })],
            ))?;
        }
        Ok(drawing)
    }
}

// An atlas uses cells, not physical coordinates. Normalize each library item
// independently so a large connector doesn't obscure a small passive part.
impl Drawing {
    pub(super) fn append_tile(
        &mut self,
        tile: Self,
        index: usize,
        columns: usize,
    ) -> Result<(), String> {
        let tile = tile.finish(&[])?;
        let [x, y, right, bottom] = tile.bounds;
        let scale = (0.86 / (right - x).max(1e-6)).min(0.70 / (bottom - y).max(1e-6));
        let columns = columns.max(1);
        let cx = (index % columns) as f64 + 0.5;
        let cy = -((index / columns) as f64) - 0.40;
        let map = |[px, py]: Point| {
            [
                cx + (px - (x + right) * 0.5) * scale,
                cy - (py - (y + bottom) * 0.5) * scale,
            ]
        };
        self.label("Library", [cx - 0.42, cy - 0.45], &tile.title);
        self.limited |= tile.limited;
        for (layer, primitive) in tile.shapes {
            match primitive {
                PcbPrim::Segment { a, b, width, .. } => {
                    self.line(&layer, map(a), map(b), width * scale)
                }
                PcbPrim::Circle {
                    center,
                    radius,
                    fill,
                    ..
                } => self.circle(&layer, map(center), radius * scale, fill),
                PcbPrim::Polygon { points, .. } => {
                    self.polygon(&layer, &points.into_iter().map(map).collect::<Vec<_>>())
                }
                _ => self.limited = true,
            }
        }
        for (layer, point, text) in tile.labels {
            self.label(&layer, map(point), &text);
        }
        Ok(())
    }
}
