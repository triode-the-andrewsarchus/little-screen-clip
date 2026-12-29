use super::*;
use clip_file_formats::canvas::{Background, Side};
use egui::{Align2, Color32, FontId, Painter, Shape, Stroke, StrokeKind, epaint::CubicBezierShape};

pub(super) struct Layer<'a> {
    pub web: Option<&'a web::Page>,
    pub assets: &'a Assets,
    pub palette: &'a AppPalette,
    pub maps: &'a mut crate::file_manager::geography::Strips,
}

pub(super) struct Tile {
    pub rect: Rect,
    pub kind: &'static str,
    pub title: String,
    text: String,
    pub tint: Option<Color32>,
    group: bool,
    pub(super) resource: Option<String>,
    style: Background,
}
pub(super) struct Line {
    nodes: [usize; 2],
    points: [Pos2; 4],
    arrows: [bool; 2],
    tint: Option<Color32>,
    label: String,
}
pub(super) struct Scene {
    pub tiles: Vec<Tile>,
    pub lines: Vec<Line>,
    bounds: Rect,
    compact: bool,
}
fn color(value: &str) -> Option<Color32> {
    Some(match value {
        "1" => Color32::from_rgb(232, 91, 95),
        "2" => Color32::from_rgb(240, 147, 66),
        "3" => Color32::from_rgb(215, 176, 55),
        "4" => Color32::from_rgb(77, 174, 117),
        "5" => Color32::from_rgb(52, 172, 192),
        "6" => Color32::from_rgb(156, 113, 225),
        _ if value.len() == 7 => Color32::from_hex(value).ok()?,
        _ => return None,
    })
}

fn port(rect: Rect, side: Option<Side>, toward: Pos2) -> (Pos2, Vec2) {
    let delta = toward - rect.center();
    let side = side.unwrap_or_else(|| {
        if delta.x.abs() >= delta.y.abs() {
            if delta.x > 0. {
                Side::Right
            } else {
                Side::Left
            }
        } else if delta.y > 0. {
            Side::Bottom
        } else {
            Side::Top
        }
    });
    match side {
        Side::Top => (rect.center_top(), -Vec2::Y),
        Side::Bottom => (rect.center_bottom(), Vec2::Y),
        Side::Left => (rect.left_center(), -Vec2::X),
        Side::Right => (rect.right_center(), Vec2::X),
    }
}

impl Scene {
    pub fn new(doc: &Document, compact: bool) -> Self {
        let mut bounds = Rect::NOTHING;
        let tiles: Vec<_> = doc
            .nodes
            .iter()
            .take(if compact { 384 } else { doc.nodes.len() })
            .map(|n| {
                let rect = Rect::from_min_size(
                    pos2(n.x as f32, n.y as f32),
                    vec2(n.width as f32, n.height as f32),
                );
                bounds = bounds.union(rect);
                let kind = n.body.kind();
                let text: String = n
                    .body
                    .content()
                    .trim_start_matches(['#', ' ', '\n'])
                    .chars()
                    .take(if compact { 96 } else { 512 })
                    .collect();
                let title = text
                    .lines()
                    .next()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(kind)
                    .chars()
                    .take(96)
                    .collect();
                let group = matches!(n.body, Body::Group { .. });
                let style = match &n.body {
                    Body::Group { style, .. } => *style,
                    _ => Background::Ratio,
                };
                let resource = if compact {
                    None
                } else {
                    n.body.resource().map(String::from)
                };
                Tile {
                    rect,
                    title,
                    kind,
                    group,
                    text,
                    tint: color(&n.color),
                    resource,
                    style,
                }
            })
            .collect();
        let lines = doc
            .edges
            .iter()
            .take(if compact { 768 } else { doc.edges.len() })
            .filter_map(|e| {
                let a = tiles.get(e.from.node)?.rect;
                let b = tiles.get(e.to.node)?.rect;
                let (start, ds) = port(a, e.from.side, b.center());
                let (end, de) = port(b, e.to.side, a.center());
                let distance = (start.distance(end) * 0.45).clamp(24., 300.);
                Some(Line {
                    nodes: [e.from.node, e.to.node],
                    points: [start, start + ds * distance, end + de * distance, end],
                    arrows: [e.from.arrow, e.to.arrow],
                    label: e.label.chars().take(64).collect(),
                    tint: color(&e.color),
                })
            })
            .collect();
        if tiles.is_empty() {
            bounds = Rect::from_center_size(Pos2::ZERO, Vec2::splat(100.));
        }
        Self {
            tiles,
            lines,
            bounds,
            compact,
        }
    }
    pub fn preview_notes(&mut self, assets: &Assets) {
        for tile in &mut self.tiles {
            if !tile.group
                && let Some(note) = tile.resource.as_ref().and_then(|key| assets.notes.get(key))
            {
                tile.text = note
                    .trim_start_matches(['#', ' ', '\n'])
                    .chars()
                    .take(512)
                    .collect();
            }
        }
    }
    pub fn heap_bytes(&self) -> usize {
        self.tiles.capacity() * size_of::<Tile>()
            + self.lines.capacity() * size_of::<Line>()
            + self
                .tiles
                .iter()
                .map(|t| t.title.capacity() + t.text.capacity())
                .sum::<usize>()
            + self.lines.iter().map(|e| e.label.capacity()).sum::<usize>()
    }
    pub fn fit(&self, rect: Rect) -> CanvasTransform {
        let scale = (rect.width() / self.bounds.width())
            .min(rect.height() / self.bounds.height())
            .clamp(0.000001, 4.);
        CanvasTransform {
            world: self.bounds.center(),
            screen: rect.center(),
            scale,
        }
    }
    pub fn at(&self, view: CanvasTransform, p: Pos2) -> Option<usize> {
        let world = view.world + (p - view.screen) / view.scale;
        self.tiles.iter().rposition(|n| n.rect.contains(world))
    }
    pub fn paint(
        &self,
        ui: &mut Ui,
        rect: Rect,
        view: CanvasTransform,
        c: WorkbenchColors,
        hit: Option<usize>,
        mut layer: Option<Layer<'_>>,
    ) {
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 4., c.recessed);
        if self.tiles.is_empty() {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Empty canvas",
                FontId::proportional(14.),
                c.text_secondary,
            );
            return;
        }
        // Layers retain file order. Group backgrounds can span several edges.
        for (i, tile) in self.tiles.iter().enumerate() {
            let area = Rect::from_min_max(view.point(tile.rect.min), view.point(tile.rect.max));
            if !area.intersects(rect) {
                continue;
            }
            if !self.compact
                && !tile.group
                && view.scale >= 0.5
                && area.width() >= 96.
                && let Some(name) = tile.resource.as_deref().and_then(|s| s.rsplit('/').next())
            {
                let label = Rect::from_min_max(area.left_top() - vec2(0., 21.), area.right_top());
                p.with_clip_rect(label).text(
                    label.left_center(),
                    Align2::LEFT_CENTER,
                    name,
                    FontId::proportional(13.),
                    c.text_secondary,
                );
            }
            let active = hit == Some(i);
            if let Some(current) = &mut layer
                && current.paint_content(ui, area, tile, i)
            {
                if active || tile.tint.is_some() {
                    p.rect_stroke(area, 3., tile.stroke(active, c), StrokeKind::Inside);
                }
            } else {
                tile.paint(&p, area, active, c, layer.as_ref().map(|l| l.assets));
            }
        }
        for edge in &self.lines {
            edge.paint(
                &p,
                view,
                hit.is_some_and(|i| edge.nodes.contains(&i)),
                c,
                !self.compact,
            );
        }
    }
}

impl Line {
    fn paint(
        &self,
        p: &Painter,
        view: CanvasTransform,
        active: bool,
        c: WorkbenchColors,
        detail: bool,
    ) {
        let pts = self.points.map(|pt| view.point(pt));
        if !Rect::from_points(&pts).intersects(p.clip_rect()) {
            return;
        }
        let color = if active {
            c.accent
        } else {
            self.tint.unwrap_or(c.text_secondary)
        };
        let width = if active {
            2.5
        } else if detail {
            1.6
        } else {
            1.
        };
        // Far-away ends can be many millions of pixels outside the viewport.
        // Bound tessellation cost even at the largest allowed zoom.
        if pts[0].distance(pts[3]) > 8192. {
            p.line_segment([pts[0], pts[3]], Stroke::new(width, color));
        } else {
            p.add(CubicBezierShape::from_points_stroke(
                pts,
                false,
                Color32::TRANSPARENT,
                Stroke::new(width, color),
            ));
        }
        for (enabled, a, b) in [
            (self.arrows[0], pts[0], pts[1]),
            (self.arrows[1], pts[3], pts[2]),
        ] {
            if enabled {
                let v = (b - a).normalized() * if detail { 9. } else { 4. };
                let d = v.rot90() * 0.5;
                p.add(Shape::convex_polygon(
                    vec![a, a + v - d, a + v + d],
                    color,
                    Stroke::NONE,
                ));
            }
        }
        if detail && !self.label.is_empty() && (view.scale > 0.32 || active) {
            let mid =
                pts[0] + ((pts[1] - pts[0]) * 3. + (pts[2] - pts[0]) * 3. + (pts[3] - pts[0])) / 8.;
            let text = p.layout_no_wrap(
                self.label.clone(),
                FontId::proportional(12.),
                c.text_primary,
            );
            let area = Rect::from_center_size(mid, text.size());
            p.rect_filled(area.expand(3.), 3., c.panel);
            p.galley(area.min, text, c.text_primary);
        }
    }
}

impl Layer<'_> {
    fn paint_content(&mut self, ui: &mut Ui, area: Rect, tile: &Tile, index: usize) -> bool {
        if let Some(tex) = self
            .web
            .filter(|page| page.index == index)
            .and_then(|page| page.texture.as_ref())
        {
            ui.painter().image(
                tex.id(),
                area,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
            return true;
        }
        if !tile.group
            && area.width() >= 100.
            && area.height() >= 55.
            && let Some(note) = tile
                .resource
                .as_deref()
                .and_then(|key| self.assets.markdown.get(key))
        {
            ui.painter_at(area).rect_filled(
                area,
                3.,
                WorkbenchColors::from_palette(self.palette).recessed,
            );
            let body = area.shrink(6.);
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(("canvas-note", index))
                    .max_rect(body)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            child.set_clip_rect(body.intersect(ui.clip_rect()));
            note.show(&mut child, self.palette, body.height());
            return true;
        }
        if !tile.group
            && let Some(card) = tile
                .resource
                .as_deref()
                .and_then(|key| self.assets.cards.get(key))
        {
            card.paint(ui, area, self.palette, self.maps);
            return true;
        }
        false
    }
}

impl Tile {
    fn stroke(&self, active: bool, c: WorkbenchColors) -> Stroke {
        let border = if active {
            c.accent
        } else {
            self.tint.unwrap_or(c.border)
        };
        Stroke::new(if active { 3. } else { 1.5 }, border)
    }

    fn paint(
        &self,
        p: &Painter,
        area: Rect,
        active: bool,
        c: WorkbenchColors,
        assets: Option<&Assets>,
    ) {
        let stroke = self.stroke(active, c);
        let attachment = self.resource.as_deref().zip(assets);
        let texture = attachment.and_then(|(name, assets)| assets.texture(name));
        if !self.group
            && let Some((_, assets)) = attachment
        {
            match texture {
                Some(tex) => {
                    // Keep edges and transparency intact for adjoining images.
                    self.image(p, area, tex);
                    if active || self.tint.is_some() {
                        p.rect_stroke(area, 0., stroke, StrokeKind::Inside);
                    }
                    return;
                }
                None if !active && assets.loading() => {
                    // Avoid wrapping hundreds of temporary filenames per frame.
                    p.rect_filled(area, 0., self.tint.unwrap_or(c.raised));
                    return;
                }
                None => {}
            }
        }
        let content = match (self.group, assets) {
            (true, None) => None,
            (true, _) | (_, None) => Some(self.title.as_str()),
            _ => Some(self.text.as_str()),
        };
        self.frame(p, area, stroke, c, texture, content);
    }

    fn frame(
        &self,
        p: &Painter,
        area: Rect,
        stroke: Stroke,
        c: WorkbenchColors,
        texture: Option<&TextureHandle>,
        content: Option<&str>,
    ) {
        let bg = if self.group { c.panel } else { c.raised };
        let tint = self.tint.unwrap_or(bg);
        p.rect_filled(
            area,
            4.,
            bg.lerp_to_gamma(tint, if self.group { 0.12 } else { 0.24 }),
        );
        let tile = p.with_clip_rect(area.shrink(1.));
        if let Some(tex) = texture {
            self.image(&tile, area, tex);
        }
        p.rect_stroke(area, 4., stroke, StrokeKind::Inside);
        if area.height() >= 15.
            && area.width() >= 32.
            && let Some(content) = content
        {
            self.caption(&tile, area, content, c);
        }
    }

    fn caption(&self, tile: &Painter, area: Rect, content: &str, c: WorkbenchColors) {
        let font = FontId::proportional(if area.height() < 46. { 11. } else { 14. });
        let galley = tile.layout(
            content.to_owned(),
            font,
            c.text_primary,
            (area.width() - 14.).max(1.),
        );
        let pos = area.min + vec2(7., 5.);
        if self.group {
            tile.rect_filled(
                Rect::from_min_size(pos, galley.size()).expand(3.),
                3.,
                c.panel,
            );
        }
        tile.galley(pos, galley, c.text_primary);
    }

    fn image(&self, p: &Painter, area: Rect, texture: &TextureHandle) {
        let size = texture.resolution_vec2();
        let ratio = area.size() / size;
        let tint = if self.group {
            Color32::from_white_alpha(136)
        } else {
            Color32::WHITE
        };
        let unit = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
        if self.style == Background::Repeat && ratio.x.ceil() * ratio.y.ceil() <= 64. {
            for y in 0..ratio.y.ceil() as usize {
                for x in 0..ratio.x.ceil() as usize {
                    p.image(
                        texture.id(),
                        Rect::from_min_size(area.min + size * vec2(x as f32, y as f32), size),
                        unit,
                        tint,
                    );
                }
            }
        } else {
            let scale = if self.style == Background::Ratio {
                ratio.x.min(ratio.y)
            } else {
                ratio.x.max(ratio.y)
            };
            p.image(
                texture.id(),
                Rect::from_center_size(area.center(), size * scale),
                unit,
                tint,
            );
        }
    }
}
