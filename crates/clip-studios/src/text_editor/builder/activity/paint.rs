use super::*;
use canvas::{Scene, Shape, Tip};
use clip_ui::ui_ext::trace_ink;
use map::{Face, Slot, Symbol};

pub(super) struct Paint<'a> {
    pub scene: Scene<'a>,
    pub palette: &'a AppPalette,
    pub source: &'a str,
    pub hover: Option<Target>,
    pub gap: Option<Gap>,
}

impl Activity {
    pub(super) fn paint(&self, env: &Paint<'_>) {
        let sc = &env.scene;
        let c = sc.colors;
        sc.background();
        for frame in &self.map.frames {
            sc.paint.rect_stroke(
                sc.rect(*frame),
                9.,
                Stroke::new(1.6, c.text_muted),
                StrokeKind::Inside,
            );
        }
        for link in &self.map.links {
            let tip = if link.arrow { Tip::Arrow } else { Tip::Line };
            sc.line(&link.points, [Tip::Line, tip], false, false, None);
        }
        for face in &self.map.faces {
            let r = sc.rect(face.rect);
            if sc.r.intersects(r) {
                self.draw_face(env, face, r);
            }
        }
        for &slot in &self.map.slots {
            if self.accepts(slot.gap) {
                self.marker(env, slot);
            }
        }
    }

    fn draw_face(&self, env: &Paint<'_>, face: &Face, r: Rect) {
        let sc = &env.scene;
        let c = sc.colors;
        let focus = Some(face.target);
        let active = self.tools.selected == focus || env.hover == focus;
        let stroke = if active { c.accent } else { c.text_secondary };
        match &face.symbol {
            Symbol::Step => {
                if let Target::Step(id) = face.target {
                    self.draw_step(env, id, r, active);
                }
            }
            Symbol::Path(n, caption) => {
                let color = match caption.as_str() {
                    "yes" | "true" => c.success,
                    "no" | "false" => c.danger,
                    _ => drawing::series(env.palette, n + 1),
                };
                let ink = trace_ink(c.recessed, color);
                let fill = c
                    .recessed
                    .lerp_to_gamma(ink, if active { 0.26 } else { 0.13 });
                let destination = matches!((self.tools.drag,face.target),
                    (Some(Target::Path(a)),Target::Path(b)) if self.flow.can_exchange(a,b));
                let border = if active || destination {
                    Stroke::new(1.6, c.accent)
                } else {
                    Stroke::new(1., ink.gamma_multiply(0.55))
                };
                sc.paint.rect(r, 12., fill, border, StrokeKind::Inside);
                sc.fitted_text(
                    r.center(),
                    caption.clone(),
                    trace_ink(fill, ink),
                    14.,
                    r.width() * 0.88,
                );
            }
            Symbol::Label(text) => sc.line_label(face.rect, text, active),
            Symbol::Task(text) => {
                sc.paint.rect(
                    r,
                    8.,
                    c.raised,
                    Stroke::new(1.4, stroke),
                    StrokeKind::Inside,
                );
                sc.fitted_text(
                    r.center(),
                    text.clone(),
                    c.text_primary,
                    15.,
                    r.width() * 0.9,
                );
            }
            Symbol::Join => sc.body(r, Shape::Diamond, c.recessed, Stroke::new(1.7, stroke)),
            Symbol::Bar => {
                sc.paint.rect_filled(r, 3., stroke);
            }
        }
    }

    fn draw_step(&self, env: &Paint<'_>, i: usize, r: Rect, active: bool) {
        let sc = &env.scene;
        let c = sc.colors;
        let step = &self.flow.steps[i];
        let k = sc.scale();
        if self.tools.selected == Some(Target::Step(i)) {
            sc.paint.rect_stroke(
                r.expand(4. * k),
                10.,
                Stroke::new(1.6, c.accent),
                StrokeKind::Outside,
            );
        }
        if matches!(step.kind, Start | Stop | End) {
            draw_terminal(sc, r, step.kind, active);
            return;
        }
        let decision = matches!(step.kind, Decision | Switch | While | Repeat);
        let style = step.style.as_ref();
        let shape = style.map_or("", |style| style.shape(env.source));
        let color = style
            .and_then(|style| style.color.as_ref())
            .and_then(|span| Color32::from_hex(&env.source[span.clone()]).ok());
        let theme = if decision {
            c.warning
        } else {
            color.unwrap_or(c.accent)
        };
        let ink = trace_ink(c.recessed, theme);
        let fill = color.unwrap_or_else(|| {
            c.raised
                .lerp_to_gamma(ink, if active { 0.21 } else { 0.085 })
        });
        let stroke = if active {
            Stroke::new(2., c.accent)
        } else {
            Stroke::new(1.4, ink.gamma_multiply(0.72))
        };
        if decision {
            let d = vec2(17. * k, 0.);
            let points = vec![
                r.left_center(),
                r.left_top() + d,
                r.right_top() - d,
                r.right_center(),
                r.right_bottom() - d,
                r.left_bottom() + d,
            ];
            sc.paint
                .add(egui::Shape::convex_polygon(points, fill, stroke));
        } else {
            appearance::outline(sc, r, shape, fill, stroke);
        }
        let w = r.width()
            - if decision || !shape.is_empty() {
                40. * k
            } else {
                14. * k
            };
        let mut center = r.center();
        if let Some(lane) = step.lane.filter(|_| decision || step.kind == Action) {
            let name = &env.source[self.flow.lanes[lane].clone()];
            sc.fitted_text(
                center - vec2(0., 11. * k),
                short(name, 22),
                trace_ink(fill, ink),
                12.,
                w,
            );
            center.y += 9. * k;
        }
        let label = self.flow.label(env.source, Target::Step(i));
        sc.fitted_text(
            center,
            short(label, 26).replace(['\n', '\r'], " "),
            trace_ink(fill, c.text_primary),
            16.,
            w,
        );
    }

    fn marker(&self, env: &Paint<'_>, slot: Slot) {
        let active = env.gap == Some(slot.gap);
        let forced = self.tools.drag.is_some() || self.tools.place.is_some();
        let append = slot.gap.path == 0 && slot.gap.index == self.flow.paths[0].items.len();
        if !active && !forced && !slot.empty && !append {
            return;
        }
        let sc = &env.scene;
        let c = sc.colors;
        let k = sc.scale();
        let center = sc.xy(slot.rect.center());
        let r = if active || slot.empty {
            10.5 * k
        } else {
            7.5 * k
        };
        if active {
            let d = vec2(48. * k, 0.);
            sc.paint
                .line_segment([center - d, center + d], Stroke::new(2., c.accent));
        }
        let fill = if active { c.accent } else { c.recessed };
        sc.paint.circle(center, r, fill, Stroke::new(1.5, c.accent));
        for axis in [Vec2::X, Vec2::Y] {
            let d = axis * r * 0.59;
            sc.paint.line_segment(
                [center - d, center + d],
                Stroke::new(1.65, trace_ink(fill, c.accent)),
            );
        }
    }
}

fn draw_terminal(sc: &Scene<'_>, r: Rect, kind: Kind, active: bool) {
    let c = sc.colors;
    let color = if active { c.accent } else { c.text_primary };
    let k = sc.scale();
    let center = r.center();
    let edge = Stroke::new(1.7, color);
    if kind != Start {
        sc.paint.circle(center, 10. * k, c.recessed, edge);
    }
    if kind == End {
        for direction in [-1., 1.] {
            let d = vec2(direction, 1.) * 6.8 * k;
            sc.paint.line_segment([center - d, center + d], edge);
        }
    } else {
        let radius = if kind == Start { 9. } else { 5.7 };
        sc.paint.circle_filled(center, radius * k, color);
    }
    sc.fitted_text(
        r.right_center() + vec2(29. * k, 0.),
        kind.name().into(),
        c.text_secondary,
        13.,
        52. * k,
    );
}
