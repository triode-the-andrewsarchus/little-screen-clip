//! Gestures operate on the same physical geometry as the numeric controls.
//! The project undoer captures one continuous stroke as one edit.
use super::{controls::Units, *};
use clip_optics::mask::paint::{Ink, Point, Shape};
use egui::{ComboBox, Slider};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Tool {
    #[default]
    Draw,
    Select,
    Block,
    Move,
    Center,
    Radius,
    Inspect,
    Plate,
}

impl Tool {
    const ALL: [(Self, &'static str); 7] = [
        (Self::Draw, "Paint"),
        (Self::Move, "Move drawing"),
        (Self::Select, "Isolate"),
        (Self::Block, "Reject"),
        (Self::Center, "Move filter"),
        (Self::Radius, "Size filter"),
        (Self::Inspect, "Inspect"),
    ];
}

const SHAPES: [(Shape, &str); 7] = [
    (Shape::Brush, "Brush"),
    (Shape::Disk, "Circle"),
    (Shape::Ring, "Annulus"),
    (Shape::Rectangle, "Rectangle"),
    (Shape::Line, "Line"),
    (Shape::Wedge, "Wedge"),
    (Shape::Polygon, "Polygon"),
];

#[derive(Default)]
pub(super) struct Editor {
    pub tool: Tool,
    pub pen: Stroke,
    pub selected: Option<usize>,
    origin: Option<Point>,
    last: Option<Point>,
    polygon: Option<usize>,
    reflected: bool,
}

fn length([x, y]: Point, [a, b]: Point) -> f64 {
    (x - a).hypot(y - b)
}
fn point([x, y]: Point) -> Point {
    [x.clamp(-1e5, 1e5), y.clamp(-1e5, 1e5)]
}

fn style(ui: &mut Ui, pen: &mut Stroke, units: Units) {
    ui.horizontal_wrapped(|ui| {
        for (v, label) in [
            (Ink::Amplitude, "Amplitude"),
            (Ink::Phase, "Phase"),
            (Ink::Restore, "Erase"),
        ] {
            ui.selectable_value(&mut pen.ink, v, label);
        }
    });
    match pen.ink {
        Ink::Amplitude => {
            ui.add(Slider::new(&mut pen.amplitude, 0.0..=1.).text("Amplitude"));
        }
        Ink::Phase => {
            ui.add(Slider::new(&mut pen.phase_deg, -180.0..=180.).text("Phase °"));
        }
        Ink::Restore => {
            ui.weak("Restores the base mask beneath drawings.");
        }
    }
    if matches!(pen.shape, Shape::Brush | Shape::Ring | Shape::Line) {
        units.length(ui, "Pen radius", &mut pen.radius_mm, false);
    }
    if pen.shape == Shape::Wedge {
        ui.add(Slider::new(&mut pen.sector_deg, 1.0..=360.).text("Arc °"));
    }
    units.length(ui, "Soft edge", &mut pen.feather_mm, true);
    ui.checkbox(&mut pen.conjugate, "Conjugate pair")
        .on_hover_text(
            "Match amplitudes and reverse phase at the point opposite the optical axis.",
        );
}

fn room(m: &Mask) -> usize {
    8192usize.saturating_sub(m.strokes.iter().map(|s| s.points.len()).sum())
}

impl Editor {
    pub fn can_add(&self, m: &Mask, count: usize) -> bool {
        room(m) >= count && m.strokes.len() + count <= 128
    }

    pub fn block_peaks(&mut self, m: &mut Mask, stops: Vec<Stroke>) {
        if stops.is_empty() || !self.can_add(m, stops.len()) {
            return;
        }
        self.finish();
        self.tool = Tool::Move;
        self.selected = Some(m.strokes.len());
        m.strokes.extend(stops);
    }

    pub fn controls(&mut self, ui: &mut Ui, m: &mut Mask, units: Units, object: bool) {
        ui.strong(if object {
            "Edit the object"
        } else {
            "Edit the spectrum"
        });
        let before = self.tool;
        ui.horizontal_wrapped(|ui| {
            for (v, title) in Tool::ALL {
                if !object || matches!(v, Tool::Draw | Tool::Move | Tool::Inspect) {
                    ui.selectable_value(&mut self.tool, v, title);
                }
            }
        });
        if self.tool != before {
            self.finish();
        }
        match self.tool {
            Tool::Draw => self.pen_controls(ui, units),
            Tool::Select | Tool::Block => {
                ui.weak("Drag from a peak to set the radius of a symmetric pair. Output shows the result.");
            }
            Tool::Center | Tool::Radius => {
                ui.weak("Drag on a spectrum or mask. A clear plane becomes a circular aperture.");
            }
            Tool::Plate => {
                ui.weak("Drag the image to move it. Drag a corner to rotate and scale around its center.");
            }
            Tool::Inspect => {
                ui.weak("Click a sample and choose Inspect to measure or export its field.");
            }
            Tool::Move => {
                ui.weak("Drag a drawing or its reflected copy. Choose a layer below to adjust its settings.");
            }
        }
        self.layers(ui, m, units);
    }

    fn layers(&mut self, ui: &mut Ui, m: &mut Mask, units: Units) {
        if self.selected.is_some_and(|i| i >= m.strokes.len()) {
            self.selected = None;
        }
        ui.horizontal_wrapped(|ui| {
            let n = m.strokes.len();
            let picker_label = ui.label(format!("{n} drawings"));
            if n > 0 {
                ComboBox::from_id_salt("layer")
                    .width(70.)
                    .selected_text(
                        self.selected
                            .map_or("Layer".into(), |i| format!("#{}", i + 1)),
                    )
                    .show_ui(ui, |ui| {
                        for i in (0..n).rev() {
                            if ui
                                .selectable_value(
                                    &mut self.selected,
                                    Some(i),
                                    format!("#{} · {:?}", i + 1, m.strokes[i].shape),
                                )
                                .clicked()
                            {
                                self.tool = Tool::Move;
                                self.finish();
                            }
                        }
                    })
                    .response
                    .labelled_by(picker_label.id);
                if let Some(i) = self.selected
                    && ui.small_button("Delete").clicked()
                {
                    m.strokes.remove(i);
                    self.selected = None;
                    self.finish();
                }
                if ui.small_button("Clear drawings").clicked() {
                    m.strokes.clear();
                    self.selected = None;
                    self.finish();
                }
            }
        });
        if self.tool == Tool::Move
            && let Some(stroke) = self.selected.and_then(|i| m.strokes.get_mut(i))
        {
            ui.push_id("layer-properties", |ui| {
                style(ui, stroke, units);
                ui.collapsing("Coordinates of drawing", |ui| {
                    stroke_geometry(ui, stroke, units)
                });
            });
        }
        if room(m) == 0 || m.strokes.len() >= 128 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Drawing limit reached. Remove a layer to continue.",
            );
        }
    }

    fn pen_controls(&mut self, ui: &mut Ui, units: Units) {
        ui.horizontal_wrapped(|ui| {
            for (shape, name) in SHAPES {
                if ui
                    .selectable_value(&mut self.pen.shape, shape, name)
                    .clicked()
                {
                    self.finish();
                }
            }
        });
        if self.pen.shape == Shape::Polygon {
            ui.weak("Click to place vertices. Double-click the last point to close.");
            if self.polygon.is_some() && ui.button("Finish polygon").clicked() {
                self.finish();
            }
        }
        style(ui, &mut self.pen, units);
    }

    pub fn finish(&mut self) {
        self.origin = None;
        self.last = None;
        self.polygon = None;
    }

    fn hit(&mut self, m: &Mask, p: Point, tolerance: f64) {
        self.selected = None;
        for (i, s) in m.strokes.iter().enumerate().rev() {
            let a = s.distance(p);
            let b = if s.conjugate {
                s.distance(p.map(|x| -x))
            } else {
                f64::INFINITY
            };
            if a.min(b) <= tolerance {
                self.reflected = b < a;
                self.selected = Some(i);
                break;
            }
        }
    }

    pub fn begin(&mut self, m: &mut Mask, p: Point, pitch: f64) {
        let p = point(p);
        self.origin = Some(p);
        self.last = Some(p);
        match self.tool {
            Tool::Draw => {
                let space = room(m);
                if self.pen.shape == Shape::Polygon
                    && let Some(s) = self.polygon.and_then(|i| m.strokes.get_mut(i))
                    && s.shape == Shape::Polygon
                    && s.points.len() < 128
                    && space > 0
                {
                    if s.points
                        .last()
                        .is_none_or(|&last| length(last, p) > 0.25 * pitch)
                    {
                        s.points.push(p);
                    }
                    return;
                }
                self.selected = None;
                if m.strokes.len() >= 128 || space == 0 {
                    return;
                }
                self.selected = Some(m.strokes.len());
                self.polygon = if self.pen.shape == Shape::Polygon {
                    self.selected
                } else {
                    None
                };
                m.strokes.push(Stroke {
                    points: vec![p],
                    ..self.pen.clone()
                });
            }
            Tool::Move => self.hit(m, p, pitch * 2.),
            Tool::Block | Tool::Select => {
                m.select_peak(p, self.pen.radius_mm.max(pitch), self.tool == Tool::Block)
            }
            Tool::Center | Tool::Radius => {
                if m.preset == Preset::Clear {
                    m.preset = Preset::LowPass;
                }
                self.update(m, p, pitch);
            }
            Tool::Inspect | Tool::Plate => {}
        }
    }
    pub fn update(&mut self, m: &mut Mask, p: Point, pitch: f64) {
        let p = point(p);
        let Some(origin) = self.origin else {
            return;
        };
        let last = self.last.replace(p).unwrap_or(origin);
        match self.tool {
            Tool::Inspect | Tool::Plate => {}
            Tool::Select | Tool::Block => m.radius_mm = length(origin, p).clamp(1e-7, 1e4),
            Tool::Center => m.center_mm = p,
            Tool::Radius => m.radius_mm = length(m.center_mm, p).clamp(1e-7, 1e4),
            Tool::Move | Tool::Draw => {
                let space = room(m);
                let Some(s) = self.selected.and_then(|i| m.strokes.get_mut(i)) else {
                    return;
                };
                if self.tool == Tool::Move {
                    let sign = if self.reflected { -1. } else { 1. };
                    let delta = std::array::from_fn(|i| sign * (p[i] - last[i]));
                    if s.points
                        .iter()
                        .all(|v| (0..2).all(|k| (v[k] + delta[k]).abs() <= 1e5))
                    {
                        s.translate(delta);
                    }
                } else if s.shape == Shape::Brush {
                    let prev = s.points.last().copied().unwrap_or(origin);
                    if space > 0 && s.points.len() < 2048 && length(prev, p) >= 0.25 * pitch {
                        s.points.push(p);
                    }
                } else if s.shape != Shape::Polygon {
                    if s.points.len() == 1 && space > 0 {
                        s.points.push(p);
                    } else if let Some(q) = s.points.get_mut(1) {
                        *q = p;
                    }
                }
            }
        }
    }
}

/// Long painted paths move as a unit. Short parametric drawings expose
/// their defining points for exact keyboard placement.
fn stroke_geometry(ui: &mut Ui, stroke: &mut Stroke, units: Units) {
    if stroke.shape == Shape::Brush {
        let Some(&start) = stroke.points.first() else {
            return;
        };
        let mut to = start;
        ui.label("Start");
        units.coordinate(ui, &mut to);
        let delta = [to[0] - start[0], to[1] - start[1]];
        if stroke
            .points
            .iter()
            .all(|v| (0..2).all(|k| (v[k] + delta[k]).abs() <= 1e5))
        {
            stroke.translate(delta);
        }
    } else {
        for (i, point) in stroke.points.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                ui.weak(format!("Point {}", i + 1));
                units.coordinate(ui, point);
            });
        }
    }
}
