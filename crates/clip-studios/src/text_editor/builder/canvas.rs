//! Shared working graph. Semantic panels own edits and decide which gestures
//! have source equivalents. Only view state survives a source replacement.
use super::*;
use crate::diagram_preview::Camera;
use clip_ui::{icons::Icon, ui_appearance::WorkbenchColors};
use egui::{Color32, Pos2, Vec2};
use little_clip_render::diagram::DrawingLayout;
mod arrange;
mod groups;
pub(super) use arrange::clear_segment;
mod links;
pub(super) use links::{HandleGesture, Handles};
mod matrix;
mod paint;
pub(super) use paint::Scene;
const HEADER: f32 = 42.;
const ROW: f32 = 24.;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::text_editor) enum Shape {
    #[default]
    Box,
    Round,
    Diamond,
    Ellipse,
    Storage,
    File,
    Actor,
    Component,
    Start,
    End,
}

#[derive(Default, Clone)]
pub(super) struct Card {
    pub title: String,
    pub detail: String,
    pub rows: Vec<(String, String)>,
    pub color: Option<Color32>,
    pub stroke: Option<Color32>,
    pub shape: Shape,
    pub position: Option<Pos2>,
    pub section: bool,
}

impl Card {
    pub fn new(title: &str) -> Self {
        Self {
            title: title.to_string(),
            ..Default::default()
        }
    }
    fn size(&self) -> Vec2 {
        if !self.rows.is_empty() {
            return vec2(236., HEADER + ROW * self.rows.len() as f32 + 6.);
        }
        let width = (self.title.chars().take(24).count() as f32 * 8.2 + 30.).clamp(112., 212.);
        match self.shape {
            Shape::Start | Shape::End => Vec2::splat(32.),
            Shape::Diamond => vec2(width + 54., 110.),
            Shape::Ellipse => vec2(width + 16., 78.),
            Shape::Storage | Shape::Actor | Shape::Component => vec2(width + 22., 86.),
            _ => vec2(width, 62.),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(super) struct Port {
    pub node: usize,
    pub row: Option<usize>,
}
impl From<usize> for Port {
    fn from(node: usize) -> Self {
        Self { node, row: None }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tip {
    Line,
    Arrow,
    Inheritance,
    Diamond(bool),
    Cardinality { many: bool, optional: bool },
}
#[derive(Clone)]
pub(super) struct Wire {
    pub from: Port,
    pub to: Port,
    pub label: String,
    pub dashed: bool,
    pub stroke: Option<Color32>,
    pub tips: [Tip; 2],
}
impl Wire {
    fn field_link(&self) -> bool {
        self.from.row.is_some() || self.to.row.is_some()
    }
    pub fn new(from: usize, to: usize, label: &str) -> Self {
        Self {
            from: from.into(),
            to: to.into(),
            label: label.into(),
            dashed: false,
            stroke: None,
            tips: [Tip::Line, Tip::Arrow],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(super) enum Pick {
    Port(Port),
    Link(usize),
}

impl From<usize> for Pick {
    fn from(node: usize) -> Self {
        Self::Port(node.into())
    }
}

#[derive(Debug)]
pub(super) enum Gesture {
    Select(Option<Pick>),
    Join(Port, Port),
    Reconnect(usize, usize, Port),
    Move(usize, Vec2, Option<usize>),
}

#[derive(Default)]
pub(super) struct View {
    pub focus: Option<String>,
    /// Stable named page across source replacements such as Undo. Resolve
    /// against the current document and refit when a page disappears.
    pub page_key: Option<String>,
    pub field_focus: Option<Port>,
    pub matrix: bool,
    matrix_cursor: [usize; 2],
    pub snap: bool,
    pub steps: i8,
    pub docked: bool,
    pub moving: bool,
    pub schematic: bool,
    camera: Camera,
    /// Keep the authored origin under the pointer after a direct manipulation.
    pub manual: bool,
}

impl View {
    /// Consume the requested row after a proposal was accepted.
    pub fn take_index(&mut self, count: usize) -> Option<usize> {
        self.focus
            .take()?
            .parse::<usize>()
            .ok()
            .filter(|&i| i < count)
    }
    pub fn reset(&mut self) {
        self.manual = false;
        self.camera.fitted = false;
    }
    pub fn controls(&mut self, ui: &mut Ui, p: &AppPalette) {
        match Self::scale_controls(ui, p) {
            Some(-1) => self.zoom(0.8),
            Some(0) => self.reset(),
            Some(_) => self.zoom(1.25),
            None => {}
        }
    }
    pub fn scale_controls(ui: &mut Ui, p: &AppPalette) -> Option<i8> {
        let mut delta = None;
        for (icon, tip, step) in [
            (Icon::ZoomOut, "Zoom out", -1),
            (Icon::ZoomFit, "Fit to view", 0),
            (Icon::ZoomIn, "Zoom in", 1),
        ] {
            if ui
                .add(
                    ButtonRole::Secondary
                        .button_with_icon(Some(icon), "", p)
                        .compact(),
                )
                .on_hover_text(tip)
                .clicked()
            {
                delta = Some(step);
            }
        }
        delta
    }
    fn zoom(&mut self, factor: f64) {
        if self.camera.fitted {
            self.camera.scale = (self.camera.scale * factor).clamp(0.02, 8.);
            self.manual = true;
        }
    }
    pub fn update(&mut self, ui: &Ui, response: &egui::Response, layout: DrawingLayout, max: f64) {
        if !self.manual {
            self.camera.fit(layout, response.rect);
            self.camera.scale = self.camera.scale.min(max);
        }
        let before = self.camera.scale;
        self.camera.input(ui, response, response.rect);
        if before != self.camera.scale || response.dragged_by(egui::PointerButton::Middle) {
            self.manual = true;
        }
    }
    pub fn update_rect(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        bounds: Rect,
    ) -> DrawingLayout {
        let layout = DrawingLayout {
            origin: [bounds.min.x.into(), bounds.min.y.into()],
            size: [bounds.width().into(), bounds.height().into()],
        };
        self.update(ui, response, layout, 1.35);
        layout
    }
    pub fn scene(&self, ui: &Ui, r: Rect, p: &AppPalette) -> Scene<'_> {
        Scene {
            camera: &self.camera,
            paint: ui.painter_at(r),
            r,
            colors: WorkbenchColors::from_palette(p),
        }
    }
    /// Bring outline selections back into view without disturbing an
    /// already readable placement.
    pub fn reveal(&mut self, bounds: Rect, r: Rect) {
        if self.camera.scale < 0.66
            || !r
                .shrink(10.)
                .contains_rect(self.camera.screen_rect(bounds, r))
        {
            self.camera.scale = self.camera.scale.max(1.);
            self.pan(r.center() - self.camera.screen_rect(bounds, r).center());
        }
    }

    pub fn world(&self, pt: Pos2, r: Rect) -> Pos2 {
        world(&self.camera, pt, r)
    }
    pub fn pan(&mut self, delta: Vec2) {
        self.manual = true;
        self.camera.pan(delta);
    }
    pub fn image(&self, layout: DrawingLayout, rect: Rect) -> Rect {
        self.camera.image_rect(layout, rect)
    }
}

#[derive(Default)]
pub(super) struct Board {
    cards: Vec<Card>,
    wires: Vec<Wire>,
    boxes: Vec<Rect>,
    groups: Vec<(usize, Rect)>,
    paths: Vec<Vec<Pos2>>,
    labels: Vec<Option<Rect>>,
    drag: Option<(Port, Pos2)>,
    pub editable_ends: [bool; 2],
    /// A read-only path walk highlights available departures. Drag to pan.
    pub outgoing: Option<usize>,
    handle_drag: Option<usize>,
    pub reveal: bool,
    pub moving: bool,
    pub selected: Option<Pick>,
    pub undirected: bool,
    pub connect: Option<Port>,
}

fn world(camera: &Camera, pt: Pos2, r: Rect) -> Pos2 {
    let [x, y] = camera.world(pt, r);
    pos2(x as f32, y as f32)
}

impl Board {
    pub fn new(cards: Vec<Card>, wires: Vec<Wire>, vertical: bool) -> Self {
        let boxes = arrange::layout(&cards, &wires, vertical);
        let paths = arrange::paths(&cards, &boxes, &wires, vertical);
        Self::placed(cards, wires, boxes, paths)
    }
    fn placed(cards: Vec<Card>, wires: Vec<Wire>, boxes: Vec<Rect>, paths: Vec<Vec<Pos2>>) -> Self {
        let labels = arrange::labels(&wires, &boxes, &paths);
        Self {
            labels,
            cards,
            wires,
            boxes,
            paths,
            ..Default::default()
        }
    }
    /// Read the resolved style and caption used by the drawing.
    pub fn card(&self, index: usize) -> Option<&Card> {
        self.cards.get(index)
    }

    /// Bounds of the displayed card, in the same coordinates as move gestures.
    pub fn card_rect(&self, node: usize) -> Option<Rect> {
        self.boxes.get(node).copied()
    }

    /// Update probe feedback in place. Neither the secondary caption nor
    /// the outline participates in card sizing or connection routing.
    pub fn node_feedback(&mut self, node: usize, detail: String, stroke: Option<Color32>) {
        if let Some(card) = self.cards.get_mut(node) {
            card.detail = detail;
            card.stroke = stroke;
        }
    }
    /// Only restore targets that are still present in the new revision.
    pub fn take_field_focus(&mut self, view: &mut View) -> Option<Pick> {
        let port = view.field_focus.take()?;
        let card = self.cards.get(port.node)?;
        if port.row.is_some_and(|row| row >= card.rows.len()) {
            return None;
        }
        self.reveal = true;
        Some(Pick::Port(port))
    }

    pub fn cancel(&mut self) {
        self.handle_drag = None;
        self.drag = None;
        self.connect = None;
    }
    fn bounds(&self) -> Rect {
        let mut bounds = self.boxes.iter().copied().fold(Rect::NOTHING, Rect::union);
        for (_, frame) in &self.groups {
            bounds = bounds.union(*frame);
        }
        for &pt in self.paths.iter().flatten() {
            bounds.extend_with(pt);
        }
        for label in self.labels.iter().flatten() {
            bounds = bounds.union(*label);
        }
        bounds.expand(20.)
    }
    fn pick(&self, pt: Pos2, scale: f32) -> Option<Pick> {
        if let Some(node) = self.boxes.iter().rposition(|r| r.expand(3.).contains(pt)) {
            let y = pt.y - self.boxes[node].top() - HEADER;
            let row = (y / ROW) as usize;
            return Some(Pick::Port(Port {
                node,
                row: (y >= 0. && row < self.cards[node].rows.len()).then_some(row),
            }));
        }
        let mut closest = 7. / scale;
        let mut hit = None;
        for (i, path) in self.paths.iter().enumerate() {
            let d = path
                .windows(2)
                .map(|s| clip_ui::ui_ext::segment_hit(pt, s[0], s[1]).1.sqrt())
                .fold(f32::INFINITY, f32::min);
            if scale > 0.4 && self.label_rect(i).is_some_and(|r| r.contains(pt)) {
                return Some(Pick::Link(i));
            }
            if d < closest {
                closest = d;
                hit = Some(Pick::Link(i));
            }
        }
        hit
    }
    fn label_rect(&self, index: usize) -> Option<Rect> {
        self.labels[index]
    }
    pub fn mirror(&mut self, vertical: bool) {
        let flip = |p: Pos2| {
            if vertical {
                pos2(p.x, -p.y)
            } else {
                pos2(-p.x, p.y)
            }
        };
        for b in self
            .boxes
            .iter_mut()
            .chain(self.labels.iter_mut().flatten())
            .chain(self.groups.iter_mut().map(|(_, area)| area))
        {
            *b = Rect::from_two_pos(flip(b.min), flip(b.max));
        }
        for p in self.paths.iter_mut().flatten() {
            *p = flip(*p);
        }
        // Reversing the table order doesn't reverse its members.
        if vertical && self.wires.iter().any(Wire::field_link) {
            self.paths = arrange::paths(&self.cards, &self.boxes, &self.wires, true);
            self.labels = arrange::labels(&self.wires, &self.boxes, &self.paths);
        }
    }

    fn reveal_selection(&mut self, view: &mut View, r: Rect) {
        if !std::mem::take(&mut self.reveal) {
            return;
        }
        let bounds = match self.selected {
            Some(Pick::Port(port)) => self.boxes[port.node],
            Some(Pick::Link(i)) => self
                .label_rect(i)
                .unwrap_or_else(|| Rect::from_points(&self.paths[i])),
            None => return,
        };
        self.reveal_target(view, bounds, r);
    }

    pub fn reveal_target(&self, view: &mut View, bounds: Rect, r: Rect) {
        if self.connect.is_some() {
            // A zoom to each candidate can hide the starting node. Pan only
            // when needed, leaving a fitted page fitted across the edit.
            view.manual |= view.camera.reveal(bounds, r);
        } else {
            view.reveal(bounds, r);
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &mut View,
        height: f32,
        p: &AppPalette,
    ) -> Option<Gesture> {
        self.show_with_response(ui, view, height, p).0
    }

    /// Let the active diagram handle focus, double clicks and keyboard
    /// navigation on this same input region without a competing widget.
    pub fn show_with_response(
        &mut self,
        ui: &mut Ui,
        view: &mut View,
        height: f32,
        p: &AppPalette,
    ) -> (Option<Gesture>, egui::Response) {
        let (r, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(1.), height.max(116.)),
            Sense::click_and_drag(),
        );
        let colors = WorkbenchColors::from_palette(p);
        if self.cards.is_empty() {
            ui.painter().rect_filled(r, 5., colors.recessed);
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                "Add a node to begin",
                FontId::proportional(15.),
                colors.text_secondary,
            );
            return (None, response);
        }
        let bounds = self.bounds();
        let layout = view.update_rect(ui, &response, bounds);
        self.reveal_selection(view, r);
        let navigator = view.camera.overview(ui, r, layout);
        let navigating = navigator.as_ref().is_some_and(|m| m.captured);
        view.manual |= navigating;
        let hit = |pt| self.pick(world(&view.camera, pt, r), view.camera.scale as f32);
        let pt = clip_ui::ui_ext::drag_position(ui, &response).or_else(|| response.hover_pos());
        let hover = pt.filter(|pt| !navigating && r.contains(*pt)).and_then(hit);
        let origin = ui.input(|i| i.pointer.press_origin());
        let handles = self.handles(view, r);
        let event = if navigating {
            self.cancel();
            None
        } else {
            self.pointer(ui, &response, view, hover, handles)
        };
        let scene = paint::Scene {
            camera: &view.camera,
            r,
            colors,
            paint: ui.painter_at(r),
        };
        self.draw(&scene, hover, pt, origin);
        if let Some(handles) = handles {
            handles.paint(
                &scene.paint,
                colors.accent,
                colors.recessed,
                pt,
                self.handle_drag,
            );
        }
        if self.handle_drag.is_none() {
            self.hover_hint(&response, hover);
        }
        if let Some(map) = navigator {
            map.paint(&scene.paint, scene.camera, r, &colors, |paint, region| {
                let transform = egui::emath::RectTransform::from_to(bounds, region);
                for &rect in &self.boxes {
                    paint.rect_filled(transform.transform_rect(rect), 1., colors.text_muted);
                }
            });
        }
        (event, response)
    }

    fn gesture(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        view: &mut View,
        hover: Option<Pick>,
    ) -> Option<Gesture> {
        use egui::PointerButton::Primary;
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.cancel();
            return None;
        }
        if response.dragged_by(Primary) && self.drag.is_none() {
            view.pan(response.drag_delta());
        }
        if response.drag_stopped_by(Primary) {
            // egui clears press_origin on the release frame.
            let (from, start) = self.drag.take()?;
            if self.moving {
                let at = clip_ui::ui_ext::drag_position(ui, response)?;
                if !response.rect.contains(at) {
                    return None;
                }
                let delta = at - start;
                let target = self.section_at(view.world(at, response.rect));
                return Some(Gesture::Move(
                    from.node,
                    delta / view.camera.scale as f32,
                    target,
                ));
            }
            if let Some(Pick::Port(to)) = hover
                && from != to
            {
                self.connect = None;
                return Some(Gesture::Join(from, to));
            }
            return None;
        }
        if response.clicked() {
            if let (Some(from), Some(Pick::Port(to))) = (self.connect.take(), hover)
                && from != to
            {
                return Some(Gesture::Join(from, to));
            }
            self.selected = hover;
            return Some(Gesture::Select(hover));
        }
        None
    }
}

impl Board {
    pub fn connect_button(&mut self, ui: &mut Ui, port: Port) {
        let selected = self.connect.is_some();
        if ui
            .selectable_label(
                selected,
                if selected {
                    "Choose target…"
                } else {
                    "Connect…"
                },
            )
            .clicked()
        {
            self.connect = (!selected).then_some(port);
        }
    }
}

pub(super) fn link_label(text: &str, path: &[Pos2]) -> Option<Rect> {
    if text.is_empty() {
        return None;
    }
    let seg = path
        .windows(2)
        .max_by_key(|p| ((p[1].x - p[0].x).abs() * 1.5 + (p[1].y - p[0].y).abs()) as i32)?;
    let width = 18. + text.chars().take(17).count() as f32 * 7.;
    let center = seg[0].lerp(seg[1], 0.5);
    Some(Rect::from_center_size(center, vec2(width, 24.)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choosing_a_link_target_preserves_zoom_and_only_pans_if_needed() {
        let paper = DrawingLayout {
            origin: [0., 0.],
            size: [1040., 260.],
        };
        let r = Rect::from_min_size(pos2(96., 266.), vec2(726., 464.));
        let mut view = View::default();
        view.camera.fit(paper, r);
        let zoom = view.camera.scale;
        let original = view.image(paper, r);
        let board = Board {
            connect: Some(0.into()),
            ..Default::default()
        };
        let dest = Rect::from_min_size(pos2(804., 100.), vec2(140., 60.));
        board.reveal_target(&mut view, dest, r);
        assert_eq!(view.image(paper, r), original);
        assert!(!view.manual);

        view.pan(vec2(400., 0.));
        board.reveal_target(&mut view, dest, r);
        assert!(r.contains_rect(view.camera.screen_rect(dest, r)));
        assert_eq!(view.camera.scale, zoom);
        board.reveal_target(&mut view, dest, r);
        assert!(view.manual);
    }
}
