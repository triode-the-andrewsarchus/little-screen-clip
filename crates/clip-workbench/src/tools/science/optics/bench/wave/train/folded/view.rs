//! Small plan view of the same Section parts used by the propagator.
//! Separation of line colors on shared segments is purely for legibility.
use super::*;
use crate::tools::science::optics::bench::{
    canvas::normalize_angle,
    imaging::plots::{AQUA, GOLD},
};
use egui::{Pos2, Rect, Sense, Vec2, vec2};

fn coordinates(scene: &[Part], rect: Rect) -> impl Fn(V) -> Pos2 + use<> {
    let mut min = V::repeat(f64::INFINITY);
    let mut max = V::repeat(f64::NEG_INFINITY);
    for p in scene.iter().filter(|p| !p.muted) {
        min = min.inf(&p.pos);
        max = max.sup(&p.pos);
    }
    let span = max - min;
    let zoom =
        (rect.width() / (span.x as f32).max(1.)).min(rect.height() / (span.y as f32).max(1.));
    move |p| {
        let d = p - 0.5 * (min + max);
        rect.center() + vec2(d.x as f32, d.y as f32) * zoom
    }
}

fn draw_route(
    ui: &Ui,
    source: V,
    route: &Route,
    map: &impl Fn(V) -> Pos2,
    index: usize,
    drawn: &mut std::collections::HashSet<(usize, [i32; 4])>,
) {
    let (color, width, offset) = match index {
        0 => (AQUA, 2.3, -1.4),
        1 => (GOLD, 1.8, 1.4),
        _ => (ui.visuals().weak_text_color(), 1., 0.),
    };
    let mut a = map(source);
    for step in &route.0 {
        let b = map(step.ray.p);
        let d = b - a;
        // Many passes can retrace an identical segment. Paint it once per
        // line style and direction, without hiding distinct walk-off.
        let segment = [a.x, a.y, b.x, b.y].map(|x| (x * 4.).round() as i32);
        if d.length() > 1. && drawn.insert((index.min(2), segment)) {
            let tangent = d.normalized();
            let n = tangent.rot90() * offset;
            ui.painter().line_segment([a + n, b + n], (width, color));
            if d.length() > 42. {
                ui.painter().arrow(
                    a + 0.5 * d - 8. * tangent + n,
                    14. * tangent,
                    (width, color),
                );
            }
        }
        a = b;
    }
}

fn marker(ui: &Ui, part: &Part, center: Pos2, selected: bool, active: bool) {
    let tangent = part.tangent();
    let dy = vec2(tangent.x as f32, tangent.y as f32) * 9.;
    let color = if active {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    let painter = ui.painter();
    if selected {
        painter.circle_stroke(center, 12., (1.6, ui.visuals().selection.bg_fill));
    }
    match part.kind {
        Source => {
            painter.circle_filled(center, 4., color);
        }
        Splitter | PolarSplit | Dichroic => {
            painter.circle_filled(center, 7., ui.visuals().extreme_bg_color);
            painter.circle_stroke(center, 7., (1., color));
            painter.line_segment([center - dy, center + dy], (1.8, color));
        }
        _ => {
            let width = if matches!(part.kind, Plate | Flat) {
                4.
            } else {
                2.
            };
            painter.line_segment([center - dy, center + dy], (width, color));
        }
    }
}

impl Layout {
    fn choose(&self, p: &mut Project, id: usize) {
        let s = &mut p.wave.train;
        if self.routes.iter().any(|r| r.receiver() == id) {
            s.folded.receiver = Some(id);
            s.folded.arm = 0;
            return;
        }
        let Ok(receiver) = self.receiver(s.folded.receiver) else {
            return;
        };
        let choices = self
            .routes
            .iter()
            .filter(|route| route.receiver() == receiver)
            .enumerate()
            .filter_map(|(i, r)| Some((i, r.0.iter().position(|step| step.id == id)? + 1)));
        if let Some((arm, idx)) = choices.min_by_key(|(i, _)| *i != s.folded.arm) {
            s.folded.arm = arm;
            s.station = idx;
        }
    }

    fn sketch(&self, ui: &mut Ui, p: &mut Project, routes: &[&Route], width: f32) {
        let (bounds, _) = ui.allocate_exact_size(vec2(width, 106.), Sense::hover());
        ui.painter()
            .rect_filled(bounds, 5., ui.visuals().faint_bg_color);
        let map = coordinates(&p.scene, bounds.shrink(17.));
        let mut drawn = std::collections::HashSet::new();
        for (index, route) in routes.iter().enumerate().rev() {
            draw_route(ui, p.scene[self.source].pos, route, &map, index, &mut drawn);
        }
        let station = p.wave.train.station.clamp(1, routes[0].0.len());
        let selected = routes[0].0[station - 1].id;
        for id in 0..p.scene.len() {
            let part = &p.scene[id];
            if part.muted {
                continue;
            }
            let center = map(part.pos);
            let movable = controls::movable(part, &p.wave.train.folded);
            let sense = if movable {
                Sense::click_and_drag()
            } else {
                Sense::click()
            };
            let r = ui.interact(
                Rect::from_center_size(center, Vec2::splat(23.)),
                ui.scope_id().with(("wave-port", id)),
                sense,
            );
            let active = routes.iter().any(|r| r.0.iter().any(|s| s.id == id));
            marker(ui, part, center, selected == id, active || r.hovered());
            let tip = if movable {
                " · Drag across for travel, vertically for tilt"
            } else {
                ""
            };
            r.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    true,
                    format!("Select {} {}", part.name(), id + 1),
                )
            });
            let r = r.on_hover_text(format!("{} · {}{tip}", id + 1, part.name()));
            if r.clicked() || r.drag_started() {
                self.choose(p, id);
            }
            if r.dragged() {
                let delta = r.drag_delta();
                let part = &p.scene[id];
                let pitch = p.wave.reference_nm(p.nm);
                let target = part.pos + part.axis() * (pitch * 1e-6 * f64::from(delta.x) / 150.);
                let angle = normalize_angle(part.angle + (f64::from(delta.y) * 1e-5).to_degrees());
                p.move_component(id, target);
                p.scene[id].angle = angle;
            }
        }
    }
}

fn lengths(ui: &mut Ui, p: &Project, routes: &[&Route], wide: bool) {
    let mut projections = routes.iter().map(|r| r.projection(&p.scene));
    let Some(a) = projections.next() else {
        return;
    };
    if wide {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(AQUA, format!("A  {:.6} mm", a.length_mm));
            if let Some(b) = routes.get(1) {
                ui.colored_label(
                    GOLD,
                    format!("B  {:.6} mm", b.projection(&p.scene).length_mm),
                );
            }
        });
    }
    if let Some(b) = projections.next() {
        let opd = a.path(0.) - b.path(0.);
        let nm = p.wave.reference_nm(p.nm);
        let gamma = p.wave.train.folded.coherence.degree(opd);
        ui.monospace(if wide{format!("ΔL {:+.4} µm · |γ| {:.3}",opd*1000.,gamma)}else{format!("ΔL {:+.4} µm",opd*1000.)}).on_hover_text("Signed A − B at detector center. The free-space delay excludes phase shifts from optical elements.");
        if (a.slope - b.slope).abs() > 1e-8 {
            ui.label(format!(
                "Carrier spacing {:.1} µm",
                nm * 0.001 / (a.slope - b.slope).abs()
            ));
        }
    }
}

impl Layout {
    pub(super) fn budget(&self, ui: &mut Ui, p: &Project, count: usize, width: f32) {
        if !self.stopped.is_empty() {
            let nm = p.wave.reference_nm(p.nm);
            let percent = 100. * self.remaining_power(&p.scene, nm);
            let text = if width >= 470. {
                format!("{count} paths · at limit ≤ {percent:.2e}%")
            } else {
                format!("{count} · ≤ {percent:.1e}% left")
            };
            let color = if percent >= 0.01 {
                ui.visuals().warn_fg_color
            } else {
                ui.visuals().weak_text_color()
            };
            ui.colored_label(color,text).on_hover_text(format!(
                "{count} paths reach the selected port. {} reached the visit limit at {nm:.1} nm. This bounds the sum of their individual powers relative to the input. Interference can amplify the error. Try more visits.",
                self.stopped.len()
            ));
        } else if count > 2 {
            ui.weak(format!("All {count} arrivals contribute."));
        } else if width > 655. {
            ui.weak("Drag a mirror horizontally for travel or vertically for tilt.");
        }
    }
}

impl Lab {
    pub(in super::super) fn folded_strip(&mut self, ui: &mut Ui, p: &mut Project) {
        let Ok(layout) = Layout::new(&p.scene, p.wave.train.folded.visits) else {
            return;
        };
        let Ok(output) = layout.receiver(p.wave.train.folded.receiver) else {
            return;
        };
        let mut routes = layout
            .routes
            .iter()
            .filter(|r| r.receiver() == output)
            .collect::<Vec<_>>();
        let n = routes.len();
        routes.rotate_left(p.wave.train.folded.arm.min(n - 1));
        let width = ui.available_width();
        let wide = width >= 470.;
        let panel = if width < 280. {
            width
        } else {
            (width * 0.39).min(220.)
        };
        ui.horizontal(|ui|{
            layout.sketch(ui,p,&routes,panel);
            if panel>=width{return;}
            ui.vertical(|ui|{
                ui.horizontal_wrapped(|ui|{
                    let port=if output==layout.source{"Return"}else{p.scene[output].name()};
                    ui.strong(format!("{} · {port}",output+1));
                    if let Some(r)=&self.job.result && let Some(f)=r.port_fraction{
                        let label=if wide{format!("Wave {:.3}% at {:.1} nm",100.*f,r.central_nm)}else{format!("{:.2}%",100.*f)};
                        ui.label(label).on_hover_text("Fraction of incident field power reaching this port, integrated over the sampled window.");
                    }
                });
                lengths(ui,p,&routes,wide);
                layout.budget(ui,p,n,width);
            });
        });
    }
}
