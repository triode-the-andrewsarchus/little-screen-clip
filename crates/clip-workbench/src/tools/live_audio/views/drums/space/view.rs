//! Orthographic room projections. A location is stored only in the kit.
//! Drag deltas invert the same projection used for the drawing.
use super::*;
use egui::{Align2, CursorIcon, FontId, Painter, Response, Sense, Vec2};
mod draw;
mod field;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum View {
    #[default]
    Orbit,
    Top,
    Front,
    Side,
}

impl View {
    fn plane(self) -> (usize, usize, usize) {
        match self {
            Self::Top | Self::Orbit => (0, 1, 2),
            Self::Front => (0, 2, 1),
            Self::Side => (1, 2, 0),
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Slice {
    #[default]
    Mic,
    Source,
    Fixed,
}

#[derive(Clone, Copy)]
struct Lens {
    view: View,
    yaw: f32,
    pitch: f32,
    zoom: f32,
    pan: Vec2,
    fit_kit: bool,
}
pub(super) struct Camera {
    lenses: [Lens; 3],
    active: usize,
    panes: Option<usize>,
    slice: Slice,
    depth: Point,
    spots: bool,
    show_all: bool,
    dragging: Option<Handle>,
}
impl Default for Lens {
    fn default() -> Self {
        Self {
            view: View::Orbit,
            yaw: -0.62,
            pitch: 0.61,
            zoom: 1.,
            pan: Vec2::ZERO,
            fit_kit: false,
        }
    }
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            lenses: [
                Lens::default(),
                Lens {
                    view: View::Top,
                    ..Lens::default()
                },
                Lens {
                    view: View::Side,
                    ..Lens::default()
                },
            ],
            active: 0,
            panes: None,
            slice: Slice::Mic,
            depth: Point::new(1., 1.5, 1.),
            spots: false,
            show_all: false,
            dragging: None,
        }
    }
}

impl Camera {
    fn depth(&self, s: &Study, view: View) -> f32 {
        let (_, _, axis) = view.plane();
        match self.slice {
            Slice::Mic => s.mic.position[axis],
            Slice::Source => s.origin[axis],
            Slice::Fixed => self.depth[axis].clamp(0., s.g.bounds.size[axis]),
        }
    }

    pub fn slice_controls(&mut self, ui: &mut Ui, s: &Study) {
        let view = self.lenses[self.active].view;
        let (_, _, axis) = view.plane();
        ui.horizontal_wrapped(|ui| {
            ui.label("Slice at");
            ui.selectable_value(&mut self.slice, Slice::Mic, "Mic");
            ui.selectable_value(&mut self.slice, Slice::Source, "Source");
            let prev = self.depth(s, view);
            if ui
                .selectable_value(&mut self.slice, Slice::Fixed, "Fixed")
                .clicked()
            {
                self.depth[axis] = prev;
            }
        });
        let mut d = self.depth(s, view);
        if controls::guided(
            ui,
            ["From left", "From back", "Above floor"][axis],
            &mut d,
            0.0..=s.g.bounds.size[axis],
            1.,
            " m",
            None,
        )
        .changed()
        {
            self.slice = Slice::Fixed;
            self.depth[axis] = d;
        }
        ui.horizontal(|ui| {
            ui.colored_label(trace_color(ui, BLUE), "− Pressure");
            ui.weak("0 · Node");
            ui.colored_label(trace_color(ui, GOLD), "+ Pressure");
        });
    }

    fn tools(&mut self, ui: &mut Ui, chart_height: f32) -> usize {
        let aspect = ui.available_width() / (ui.available_height() - chart_height - 64.).max(10.);
        let auto = if aspect >= 3.1 {
            3
        } else if aspect >= 2.10 {
            2
        } else {
            1
        };
        let count = self
            .panes
            .unwrap_or(auto)
            .min((ui.available_width() / 320.).floor().clamp(1., 3.) as usize);
        self.active = self.active.min(count - 1);
        let cam = &mut self.lenses[self.active];
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("room-panes")
                .width(95.)
                .selected_text(if count == 1 {
                    "1 view".to_string()
                } else {
                    format!("{count} views")
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.panes, None, "Automatic");
                    for n in 1..=3 {
                        ui.selectable_value(
                            &mut self.panes,
                            Some(n),
                            ["Single", "Two views", "Three views"][n - 1],
                        );
                    }
                });
            for (v, label) in [
                (View::Orbit, "3D"),
                (View::Top, "Top"),
                (View::Front, "Front"),
                (View::Side, "Side"),
            ] {
                if ui.selectable_value(&mut cam.view, v, label).changed() {
                    cam.reset(cam.fit_kit);
                }
            }
            ui.separator();
            if ui.button("Fit room").clicked() {
                cam.reset(false);
            }
            if ui.button("Fit kit").clicked() {
                cam.reset(true);
            }
            ui.separator();
            ui.toggle_value(&mut self.spots, "Close mics")
                .on_hover_text("Show every active spot mic. The selected mic stays visible.");
            ui.toggle_value(&mut self.show_all, "All paths")
                .on_hover_text("Show the quieter reflections along with the selected path.");
        });
        count
    }
}

impl Lens {
    fn cursor(&mut self, ui: &Ui, res: &Response, over_handle: bool) {
        if res.hovered()
            && let Some(pt) = res.hover_pos()
        {
            let wheel = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
            if wheel != 0. {
                self.zoom_by(pt - res.rect.center(), (wheel * 0.003).exp());
            }
            ui.ctx().set_cursor_icon(if over_handle {
                CursorIcon::Grab
            } else {
                CursorIcon::Move
            });
        }
    }

    fn reset(&mut self, kit: bool) {
        self.zoom = 1.;
        self.pan = Vec2::ZERO;
        self.fit_kit = kit;
    }
    fn orbit(&mut self, delta: Vec2) {
        self.view = View::Orbit;
        self.yaw -= delta.x * 0.008;
        self.pitch = (self.pitch + delta.y * 0.008).clamp(0.16, 1.55);
    }
    fn zoom_by(&mut self, cursor: Vec2, factor: f32) {
        let next = (self.zoom * factor).clamp(0.42, 28.);
        self.pan = cursor - (cursor - self.pan) * (next / self.zoom);
        self.zoom = next;
    }
}

struct Projection {
    view: View,
    u: Point,
    v: Point,
    origin: Point,
    center: Pos2,
    scale: f32,
}

impl Projection {
    fn new(rect: Rect, c: &Lens, g: &Geometry) -> Self {
        let (u, v) = match c.view {
            View::Top => (Point::x(), Point::y()),
            View::Front => (Point::x(), Point::z()),
            View::Side => (Point::y(), Point::z()),
            View::Orbit => {
                let (s, t) = c.yaw.sin_cos();
                let (rise, run) = c.pitch.sin_cos();
                (Point::new(t, s, 0.), Point::new(-s * rise, t * rise, run))
            }
        };
        let (origin, size) = if c.fit_kit {
            (
                g.bounds.origin + Point::z() * 1.13,
                Point::new(2.65, 2., 2.45),
            )
        } else {
            (g.bounds.size * 0.5, g.bounds.size)
        };
        let w = (rect.width() - 105.).max(50.) / size.dot(&u.abs());
        let h = (rect.height() - 79.).max(50.) / size.dot(&v.abs());
        Self {
            view: c.view,
            u,
            v,
            origin,
            center: rect.center() + c.pan,
            scale: c.zoom * w.min(h),
        }
    }
    fn project(&self, p: Point) -> Pos2 {
        let d = p - self.origin;
        self.center + vec2(d.dot(&self.u), -d.dot(&self.v)) * self.scale
    }
    fn world_delta(&self, p: Vec2) -> Point {
        let horizontal = self.v.xy().norm_squared();
        let vertical = if horizontal < 0.0001 {
            self.v
        } else {
            Point::new(self.v.x, self.v.y, 0.) / horizontal
        };
        (self.u * p.x - vertical * p.y) / self.scale
    }
    fn depth(&self, p: Point) -> f32 {
        self.u.cross(&self.v).dot(&p)
    }
}

impl super::super::stage3d::render::Project3D for Projection {
    fn project_point(&self, world: Point) -> Option<(Pos2, f32, f32)> {
        Some((self.project(world), self.depth(world), self.scale))
    }

    fn camera_eye(&self) -> Point {
        self.origin + self.u.cross(&self.v) * 50.0
    }

    fn depth_of(&self, world: Point) -> f32 {
        self.depth(world)
    }
}

fn move_object(k: &mut Kit, g: &Geometry, h: Handle, delta: Point) {
    let room = g.bounds.size;
    match h {
        Handle::Mic(d) => d.move_to(k, g, d.mic(g).position + delta),
        Handle::Body(i) => {
            let to = g.instruments[i].anchor + delta;
            if delta.x != 0. || delta.y != 0. {
                g.bounds.place(k, i, to);
            }
            if delta.z != 0. {
                k.placement.stands[i].height = Some(to.z.clamp(0., room.z));
            }
        }
        Handle::Kit => {
            let m = &mut k.placement;
            m.kit_x = (m.kit_x + delta.x).clamp(-room.x * 0.5, room.x * 0.5);
            m.kit_y = (m.kit_y + delta.y).clamp(0., room.y);
        }
        Handle::Rug => {
            let r = &mut k.space.treatment.rug;
            for a in 0..2 {
                r.centre[a] = (r.centre[a] + delta[a]).clamp(0., room[a]);
            }
        }
    }
}

fn mics(k: &Kit, s: &Study, all: bool) -> impl Iterator<Item = Destination> + use<> {
    let pair = [
        Destination::Room(0),
        Destination::Room(1),
        Destination::Overhead(0),
        Destination::Overhead(1),
    ];
    let id = s.id;
    let extra = k
        .bank(percussion(id))
        .filter(move |&i| all || i == id)
        .flat_map(|i| [Destination::Close(i, false), Destination::Close(i, true)])
        .filter(|d| matches!(d,Destination::Close(i,b) if k.pieces[*i].mic(*b).level>0.))
        .collect::<Vec<_>>();
    let target = s.target;
    pair.into_iter()
        .chain(extra)
        .filter(move |&d| d != target)
        .chain([target])
}

fn rug_handle(k: &Kit) -> Point {
    let r = k.space.treatment.rug;
    Point::new(
        (r.centre[0] - r.size[0] * 0.5).clamp(0., k.space.width),
        (r.centre[1] - r.size[1] * 0.5).clamp(0., k.space.depth),
        0.,
    )
}

fn hit(k: &Kit, s: &Study, e: &Editor, q: &Projection, pt: Pos2) -> Option<Handle> {
    let mut best = 18.;
    let mut handle = None;
    let mut consider = |h, anchor, reach: f32| {
        let d = pt.distance(q.project(anchor));
        let score = if e.focus == h { d - 2. } else { d };
        if d < reach && score < best {
            handle = Some(h);
            best = score;
        }
    };
    for d in mics(k, s, e.camera.spots) {
        consider(Handle::Mic(d), d.mic(&s.g).position, 13.);
    }
    if k.space.treatment.rug.enabled {
        consider(Handle::Rug, rug_handle(k), 11.);
    }
    consider(Handle::Kit, s.g.bounds.origin, 11.);
    for i in k.bank(percussion(s.id)) {
        let b = s.g.instruments[i];
        let anchor = b.anchor;
        let reach = b.radius * q.scale;
        consider(Handle::Body(i), anchor, reach.max(9.));
    }
    handle.or_else(|| {
        k.bank(percussion(s.id))
            .filter(|&i| {
                let b = s.g.instruments[i];
                pt.distance(q.project(b.anchor)) < b.radius * q.scale
            })
            .max_by(|&i, &j| {
                q.depth(s.g.instruments[i].anchor)
                    .total_cmp(&q.depth(s.g.instruments[j].anchor))
            })
            .map(Handle::Body)
    })
}

fn gesture(
    ui: &Ui,
    res: &Response,
    k: &mut Kit,
    s: &Study,
    e: &mut Editor,
    q: &Projection,
    slot: usize,
) -> Option<Handle> {
    if res.clicked() || res.drag_started() {
        e.camera.active = slot;
    }
    let pointer = res.interact_pointer_pos().or_else(|| res.hover_pos());
    let hot = pointer.and_then(|pt| hit(k, s, e, q, pt));
    if res.drag_started() {
        let drag_origin = ui.input(|i| i.pointer.press_origin());
        e.camera.dragging = drag_origin.and_then(|pt| hit(k, s, e, q, pt));
    }
    if res.double_clicked() && hot.is_none() {
        e.camera.lenses[slot].reset(false);
    }
    let vertical = ui.input(|i| i.modifiers.ctrl);
    if res.dragged_by(egui::PointerButton::Secondary) {
        e.camera.lenses[slot].orbit(res.drag_delta());
    } else if res.dragged_by(egui::PointerButton::Primary) {
        if let Some(h) = e.camera.dragging {
            e.focus(h);
            let delta = if vertical && matches!(e.camera.lenses[slot].view, View::Orbit | View::Top)
            {
                Point::new(0., 0., -res.drag_delta().y / q.scale)
            } else {
                q.world_delta(res.drag_delta())
            };
            move_object(k, &s.g, h, delta);
        } else {
            e.camera.lenses[slot].pan += res.drag_delta();
        }
    } else if res.clicked()
        && let Some(h) = hot
    {
        e.focus(h);
    }
    if res.drag_stopped() {
        e.camera.dragging = None;
    }
    e.camera.lenses[slot].cursor(ui, res, hot.is_some());
    hot
}

pub(super) fn show(ui: &mut Ui, k: &mut Kit, e: &mut Editor, s: &Study, chart_height: f32) {
    let count = e.camera.tools(ui, chart_height);
    let h = (ui.available_height() - chart_height - 32.).max(210.);
    ui.columns(count, |panes| {
        for (slot, pane) in panes.iter_mut().enumerate() {
            viewport(pane, k, e, s, h, slot, count > 1);
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.weak(match e.camera.lenses[e.camera.active].view {
            View::Orbit | View::Top => "Drag across floor · Ctrl+drag for height",
            View::Front | View::Side => "Drag stands to change height and position",
        });
        ui.separator();
        ui.weak("Scroll to zoom · drag background to pan · right-drag to orbit");
    });
}
fn viewport(ui: &mut Ui, k: &mut Kit, e: &mut Editor, s: &Study, h: f32, slot: usize, multi: bool) {
    let (area, res) =
        ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click_and_drag());
    let q = Projection::new(area, &e.camera.lenses[slot], &s.g);
    let hot = gesture(ui, &res, k, s, e, &q, slot);
    let drawing = draw::Drawing::new(ui, &q, area);
    drawing.scene(k, s, e, hot);
    if res.dragged_by(egui::PointerButton::Primary)
        && ui.input(|i| i.modifiers.ctrl)
        && matches!(e.camera.lenses[slot].view, View::Orbit | View::Top)
        && let Some(h) = e.camera.dragging
    {
        let pos = match h {
            Handle::Mic(d) => Some(d.mic(&s.g).position),
            Handle::Body(i) => Some(s.g.instruments[i].anchor),
            Handle::Kit | Handle::Rug => None,
        };
        if let Some(pos) = pos {
            let floor_pt = q.project(Point::new(pos.x, pos.y, 0.));
            let obj_pt = q.project(pos);
            drawing.p.add(egui::Shape::dashed_line(
                &[floor_pt, obj_pt],
                (1.4, drawing.gold),
                4.,
                4.,
            ));
            drawing.p.text(
                obj_pt + vec2(12., -10.),
                Align2::LEFT_BOTTOM,
                format!("{:.1} cm high", pos.z * 100.0),
                FontId::monospace(12.),
                drawing.gold,
            );
        }
    }
    if multi && slot == e.camera.active {
        drawing
            .p
            .rect_stroke(area, 7., (1., drawing.blue), egui::StrokeKind::Inside);
    }
    if let Some(h) = hot {
        let title = match h {
            Handle::Rug => "Move the rug".to_string(),
            Handle::Kit => "Move the entire kit".to_string(),
            Handle::Mic(d) => studio::mic_name(d, k),
            Handle::Body(i) => k.label(i).to_string(),
        };
        res.on_hover_text_at_pointer(title);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    #[test]
    fn every_camera_drag_preserves_the_selected_screen_point_and_zoom_pivot() {
        let g = Geometry::new(&Kit::preset(1));
        let r = Rect::from_min_size(pos2(23., 141.), vec2(900., 630.));
        let pivot = g.overhead[1].position;
        for view in [View::Orbit, View::Top, View::Side, View::Front] {
            let mut c = Lens {
                view,
                ..Lens::default()
            };
            let q = Projection::new(r, &c, &g);
            let delta = vec2(117., -90.);
            let d = q.world_delta(delta);
            assert!((q.project(pivot + d) - q.project(pivot) - delta).length() < 0.001);
            assert!(d[c.view.plane().2].abs() < 1e-6);
            c.zoom_by(q.project(pivot) - r.center(), 1.6);
            assert!(
                Projection::new(r, &c, &g)
                    .project(pivot)
                    .distance(q.project(pivot))
                    < 0.001
            );
        }
    }

    #[test]
    fn dragging_a_room_mic_changes_its_path_but_does_not_move_the_opposite_stand() {
        #[derive(Default)]
        struct Test {
            kit: Kit,
            editor: Editor,
            initial: Option<(Pos2, f32)>,
        }
        let mut test = Test::default();
        let g = Geometry::new(&test.kit);
        Pair::Room.unlink(&mut test.kit, &g);
        test.editor.camera.lenses[0].view = View::Top;
        let mut h = Harness::builder().with_size([1200., 860.]).build_ui_state(
            |ui, t: &mut Test| {
                let s = Study::new(&t.kit, SNARE, t.editor.target, false, Arc::default());
                let (r, res) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
                let q = Projection::new(r, &t.editor.camera.lenses[0], &s.g);
                t.initial
                    .get_or_insert((q.project(s.mic.position), q.scale));
                gesture(ui, &res, &mut t.kit, &s, &mut t.editor, &q, 0);
            },
            test,
        );
        let (start, scale) = h.state().initial.unwrap();
        h.hover_at(start);
        h.run_steps(2);
        h.drag_at(start);
        h.step();
        let end = start + vec2(37., 44.);
        h.hover_at(end);
        h.step();
        h.drop_at(end);
        h.run_steps(2);
        let final_kit = &h.state().kit;
        assert!(final_kit.valid());
        let moved = Geometry::new(final_kit);
        assert_eq!(moved.room[1], g.room[1]);
        let delta = moved.room[0].position - g.room[0].position;
        assert!(
            (delta * scale - Point::new(37., -44., 0.)).norm() < 0.001,
            "{delta:?}"
        );
    }
}
