use super::*;
use egui::{PointerButton::Primary, Response};

mod feedback;
mod route;
use drawing::plane::{Element, Plane, Sheet};
pub(super) use route::Route;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(in crate::text_editor::builder::graph) enum Drag {
    Pan,
    Move(usize, Pos2, Option<usize>),
    Draw(Pos2),
    Join(usize),
    Bend(usize),
    Attach(usize, usize, Pos2),
    Radius(usize, usize),
}

fn snap_cm(delta: Vec2, snap: bool) -> Vec2 {
    let steps = if snap { 4. } else { 100. };
    (delta * steps).round() / steps
}

impl Picture {
    pub(in crate::text_editor::builder::graph) fn show(
        &mut self,
        ui: &mut Ui,
        view: &mut View,
        page: drawing::plane::Page<'_>,
    ) -> Option<String> {
        let s = page.source;
        self.toolbar(ui);
        ui.add_space(4.);
        let sheet = page.open(ui, view, &mut self.input, &self.items)?;
        sheet.render(ui, Default::default());
        let Sheet {
            plane,
            response,
            paint,
            snap,
            pointer: here,
            ..
        } = sheet;
        if let Some(i) = view.take_index(self.items.len()) {
            self.select(s, Some(i));
        }
        let hit = here.and_then(|pt| plane.pick(pt));
        let draft = self.interact(ui, s, view, &plane, &response, snap);
        if draft.is_some() && self.input.tool != Tool::Connect {
            view.manual = true;
        }
        if self.input.drag == Some(Drag::Pan) {
            view.pan(response.drag_delta());
        }
        self.highlight(&plane, &paint, hit);
        if let Some(pt) = here {
            self.preview(s, &plane, &paint, pt, snap);
        }
        self.footer(ui, &plane, here, snap);
        draft
    }

    fn interact(
        &mut self,
        ui: &Ui,
        s: &str,
        view: &mut View,
        plane: &Plane<'_>,
        response: &Response,
        snap: bool,
    ) -> Option<String> {
        if response.clicked_by(Primary) || response.drag_started_by(Primary) {
            let pt = drawing::press(ui, response)?;
            if !response.rect.contains(pt) {
                return None;
            }
            let i = plane.pick(pt);
            let clicked = response.clicked_by(Primary);
            match self.input.tool {
                Tool::Select => self.press(s, plane, i, pt, clicked),
                Tool::Connect => {
                    let Some(i) = i.filter(|&j| self.items[j].name().is_some()) else {
                        self.input.note = Some("Choose a named node.");
                        return None;
                    };
                    self.input.note = None;
                    if let Some(from) = self.input.start.take() {
                        return self.connect(s, view, from, i, self.angle(s, plane, from, i)?);
                    }
                    self.input.start = Some(i);
                    if !clicked {
                        self.input.drag = Some(Drag::Join(i));
                    }
                }
                Tool::Node => {
                    let p = plane.cm(pt, self.mapping?, snap);
                    return self.place(s, view, p, p);
                }
                _ if !clicked => self.input.drag = Some(Drag::Draw(pt)),
                _ => {}
            }
        }
        if response.drag_stopped_by(Primary) {
            let drag = self.input.drag.take()?;
            self.input.start = None;
            let pt = clip_ui::ui_ext::drag_position(ui, response)
                .filter(|p| response.rect.contains(*p))?;
            return self.finish(s, view, plane, snap, drag, pt);
        }
        None
    }

    fn press(&mut self, s: &str, plane: &Plane<'_>, hit: Option<usize>, pt: Pos2, clicked: bool) {
        if let Some(i) = self.selected
            && let Some(ends) = self.grips(plane, i)
            && let Some(slot) = ends.iter().position(|p| p.distance(pt) <= 10.)
        {
            if !clicked {
                self.input.drag = Some(Drag::Attach(i, slot, ends[1 - slot]));
            }
            return;
        }
        if !clicked
            && let Some(i) = self.selected
            && let Some(handle) = plane
                .handles(&self.items[i])
                .iter()
                .position(|p| pt.distance(*p) <= 10.)
        {
            self.input.drag = Some(if self.items[i].has_radial_handles() {
                Drag::Radius(i, handle)
            } else {
                Drag::Move(i, pt, Some(handle))
            });
            return;
        }
        self.select(s, hit);
        if clicked {
            return;
        }
        let Some(i) = hit else {
            self.input.drag = Some(Drag::Pan);
            return;
        };
        let item = &self.items[i];
        if item.mapping.is_some() && !item.points.is_empty() {
            self.input.drag = Some(Drag::Move(i, pt, None));
        } else if item.kind == Command::Connect && item.route.is_some() {
            self.input.drag = Some(Drag::Bend(i));
        } else {
            self.input.note =
                Some("This placement uses a relative or computed position. Edit it in Source.");
        }
    }

    fn finish(
        &self,
        s: &str,
        view: &mut View,
        plane: &Plane<'_>,
        snap: bool,
        drag: Drag,
        pt: Pos2,
    ) -> Option<String> {
        let next = match drag {
            Drag::Pan => return None,
            Drag::Draw(start) => {
                let mapping = self.mapping?;
                return self.place(
                    s,
                    view,
                    plane.cm(start, mapping, snap),
                    plane.cm(pt, mapping, snap),
                );
            }
            Drag::Join(from) => {
                let to = plane.pick(pt)?;
                return self.connect(s, view, from, to, self.angle(s, plane, from, to)?);
            }
            Drag::Move(i, start, part) => {
                let item = &self.items[i];
                let delta = snap_cm((pt - start) / plane.unit / item.mapping?.scale, snap);
                item.shifted(s, delta, part)
            }
            Drag::Radius(i, axis) => {
                let item = &self.items[i];
                let size = plane.radial_size(item, axis, pt, snap)?;
                item.radii[axis]
                    .change(size.radii[axis])
                    .map(|patch| patches(s, vec![patch]))
            }
            Drag::Attach(i, slot, _) => {
                let target = self.landing(plane, i, slot, pt)?;
                self.attach(s, i, slot, target.index, Some(target.anchor))
            }
            Drag::Bend(i) => {
                let (_, _, angle) = self.bow(s, plane, i, pt)?;
                self.items[i].bend(s, angle)
            }
        }?;
        self.request(view);
        Some(next)
    }
}

impl Element for Item {
    const GRID: f32 = 0.25;
    const UNITS: f32 = 72. / 2.54;
    fn span(&self) -> &Range<usize> {
        &self.range
    }
    fn trace(&self) -> bool {
        self.kind != Command::Node
    }
}
struct RadialSize {
    center: Pos2,
    radii: Vec2,
    unit: Vec2,
}

impl Item {
    pub(super) fn has_radial_handles(&self) -> bool {
        !self.radii.is_empty()
    }
}
impl Plane<'_> {
    fn radial(&self, item: &Item) -> Option<RadialSize> {
        if !item.has_radial_handles() {
            return None;
        }
        let map = item.mapping?;
        let x = item.radii.first()?.value;
        let y = item.radii.last()?.value;
        Some(RadialSize {
            center: self.screen(item.points[0].value(), map),
            radii: vec2(x, y),
            unit: (self.unit * map.scale).abs(),
        })
    }

    fn radial_size(&self, item: &Item, axis: usize, pt: Pos2, snap: bool) -> Option<RadialSize> {
        let mut shape = self.radial(item)?;
        let motion = (pt - shape.center) / shape.unit;
        let round = item.radii.len() == 1;
        let radius = if round {
            motion.length()
        } else {
            motion[axis].abs()
        };
        let value = snap_cm(Vec2::splat(radius), snap);
        if !(0.001..=1000.).contains(&value.x) {
            return None;
        }
        if round {
            shape.radii = value;
        } else {
            shape.radii[axis] = value.x;
        }
        Some(shape)
    }
    fn cm(&self, pos: Pos2, mapping: Mapping, snap: bool) -> Vec2 {
        let delta = ((pos - self.origin) / self.unit - mapping.offset) / mapping.scale;
        snap_cm(delta, snap)
    }
    fn screen(&self, p: Vec2, mapping: Mapping) -> Pos2 {
        self.origin + (mapping.offset + p * mapping.scale) * self.unit
    }
    fn handles(&self, item: &Item) -> Vec<Pos2> {
        let Some(mapping) = item.mapping else {
            return Vec::new();
        };
        if let Some(radial) = self.radial(item) {
            let extent = radial.unit * radial.radii;
            let mut handles = vec![radial.center + vec2(extent.x, 0.)];
            if item.radii.len() == 2 {
                handles.push(radial.center - vec2(0., extent.y));
            }
            return handles;
        }
        if item.points.len() < 2 {
            return Vec::new();
        }
        item.points
            .iter()
            .map(|q| self.screen(q.value(), mapping))
            .collect()
    }
}
