//! Navigation and guide for systems sharing the ordinary stellar camera.
use super::super::info::{Info, Panel, quantity};
use super::{sky, world::Backdrop};
use egui::{Align2, Color32, Context, FontId, Painter, Rect, Response, Stroke, Ui, vec2};
use sky::{
    catalog::Star,
    stellar::{self, Body, Focus, Kind, Scene},
};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Clock {
    pub day: Option<f64>,
    pub phase: Option<f32>,
    running: bool,
    previous: f64,
}
impl Clock {
    pub fn advance(&mut self, ctx: &Context, now: f64) {
        if self.running {
            let f = self.phase.get_or_insert(0.);
            *f = (*f + ((now - self.previous).clamp(0., 0.1) / 6.) as f32).fract();
            ctx.request_repaint();
        }
        self.previous = now;
    }
    fn rotation(&mut self, ui: &mut Ui, body: &Body, day: f64) {
        let phase = self.phase.get_or_insert_with(|| {
            self.running = true;
            body.spin_phase(day)
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.running, "Slow rotation");
            ui.small("6 s per turn");
        });
        let mut micros = f64::from(*phase) * body.spin * 1e6;
        if ui
            .add(
                egui::Slider::new(&mut micros, 0.0..=body.spin * 1e6)
                    // Rounding every incoming frame to two decimals would report an
                    // edit and stop playback even when the slider was untouched.
                    .clamping(egui::SliderClamping::Edits)
                    .suffix(" µs")
                    .max_decimals(2),
            )
            .changed()
        {
            self.running = false;
            *phase = (micros / (body.spin * 1e6)) as f32;
        }
        ui.horizontal(|ui| {
            for delta in [-1000., -1., 1., 1000.] {
                if ui.small_button(format!("{delta:+} µs")).clicked() {
                    self.running = false;
                    *phase = ((*phase as f64 + delta / (body.spin * 1e6)).rem_euclid(1.)) as f32;
                }
            }
        });
        ui.small("One modeled spin · independent of the timeline");
    }
    fn history(&mut self, ui: &mut Ui, b: &Body, day: f64) {
        let birth = b.profile as f64;
        let year = 2000. + day / 365.25;
        let mut age = (year - birth).max(0.);
        if year < birth - 0.0001 {
            ui.small("Before the explosion");
        } else {
            ui.small(format!("Shell age   {age:.1} years"));
        }
        if ui
            .add(egui::Slider::new(&mut age, 0.0..=(2050. - birth)).suffix(" yr"))
            .changed()
        {
            self.day = Some((age + birth - 2000.) * 365.25);
        }
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Explosion").clicked() {
                self.day = Some((birth - 2000.) * 365.25);
            }
            if ui.small_button("First year").clicked() {
                self.day = Some((birth - 1999.) * 365.25);
            }
            if ui
                .selectable_label(self.day.is_none(), "Follow timeline")
                .clicked()
            {
                self.day = None;
            }
        });
    }
}

pub(super) fn related<'a>(star: &Star, sky: &'a Backdrop) -> Option<&'a Arc<stellar::System>> {
    let id = star.hip?;
    if matches!(id, 71681 | 71683) {
        return stellar::FEATURED
            .iter()
            .find(|s| s.category == "Hierarchical triple");
    }
    sky.assets
        .as_ref()?
        .star_catalog()?
        .systems
        .iter()
        .find(|s| s.hip == Some(id))
}
pub(super) fn link(
    ui: &mut Ui,
    system: Option<&Arc<stellar::System>>,
    selected: &mut Option<Star>,
) {
    if let Some(sys) = system
        && ui.button(format!("Explore {}", sys.name)).clicked()
    {
        *selected = Some(sys.target(None));
    }
}

fn facts(focus: &Focus) -> Info {
    let sys = &focus.system;
    let mut info = Info {
        title: focus.body().map_or(&sys.name, |b| &b.name).clone(),
        subtitle: sys.category.clone(),
        text: sys.note.clone(),
        rows: vec![(
            "Distance",
            quantity(Some(sys.location[2] as f32 * 3.26156), "ly"),
        )],
        credit: sys.source.clone(),
        ..Default::default()
    };
    let Some(b) = focus.body() else {
        info.rows.push(("Members", sys.bodies.len().to_string()));
        return info;
    };
    if !b.detail.is_empty() {
        info.text = format!("{}\n\n{}", b.detail, info.text);
    }
    let radius = b.radius * 149597870.7;
    let (label, size) = match b.kind {
        Kind::BlackHole | Kind::Dark | Kind::Jet => {
            ("Horizon radius", quantity(Some(radius), "km"))
        }
        Kind::Shell => ("Radius in 2025", quantity(Some(b.radius / 63241.), "ly")),
        Kind::Nursery => ("Disk radius", quantity(Some(b.radius), "AU")),
        _ => ("Radius", quantity(Some(radius), "km")),
    };
    info.rows.push((label, size));
    if b.mass > 0. {
        info.rows.push(("Mass", quantity(Some(b.mass), "M☉")));
    }
    if b.temp > 0. {
        info.rows.push((
            if b.kind == Kind::Planet {
                "Thermal estimate"
            } else {
                "Temperature"
            },
            quantity(Some(b.temp), "K"),
        ));
    }
    if b.spin > 0. {
        info.rows.push(("Rotation", format!("{:.6} s", b.spin)));
    }
    if let Some([a, e, p, _, inc, _, _]) = b.orbit {
        info.rows.extend([
            ("Period", format!("{p:.4} days")),
            ("Semimajor axis", format!("{:.5} AU", a.abs())),
            ("Eccentricity", format!("{e:.4}")),
            ("Inclination", format!("{inc:.2}°")),
        ]);
    }
    info
}

pub(super) fn guide(
    panel: &mut Panel,
    ctx: &Context,
    rect: Rect,
    scene: &Scene,
    sky: &Backdrop,
    clock: &mut Clock,
) -> Option<Star> {
    let focus = &scene.focus;
    let sys = &focus.system;
    let info = panel.info.get_or_insert_with(|| facts(focus));
    let mut selected = None;
    info.show(
        ctx,
        rect,
        |ui| {
            if sys.bodies.len() > 1 {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(focus.member.is_none(), "System")
                        .clicked()
                    {
                        selected = Some(sys.target(None));
                    }
                    for (i, b) in sys.bodies.iter().enumerate() {
                        let label = b
                            .name
                            .strip_prefix(&sys.name)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(&b.name);
                        if ui
                            .selectable_label(focus.member == Some(i), label)
                            .clicked()
                        {
                            selected = Some(sys.target(Some(i)));
                        }
                    }
                });
                if let Some(i) = focus.member
                    && sys.bodies[i].orbit.is_some()
                {
                    let [x, y, z] = sys.position(i, scene.day);
                    ui.small(format!("From center   {:.5} AU", x.hypot(y).hypot(z)));
                }
            }
            if let Some(b) = focus.body() {
                match b.kind {
                    Kind::Pulsar | Kind::Magnetar => clock.rotation(ui, b, scene.day),
                    Kind::Shell => clock.history(ui, b, scene.day),
                    _ => {}
                }
            }
            let destination = match sys.name.as_str() {
                "Crab Pulsar" => Some("Crab Nebula · 3D"),
                "Crab Nebula · 3D" => Some("Crab Pulsar"),
                "Alpha Centauri triple" => Some("Proxima Cen"),
                _ => None,
            };
            if let Some(name) = destination {
                let targets = sky
                    .assets
                    .as_ref()
                    .and_then(|a| a.star_catalog())
                    .into_iter()
                    .flat_map(|c| &c.systems);
                link(
                    ui,
                    stellar::FEATURED
                        .iter()
                        .chain(targets)
                        .find(|s| s.name == name),
                    &mut selected,
                );
            }
            ui.add_space(8.);
        },
        |_| {},
    );
    selected
}

pub(super) fn paint(
    painter: &Painter,
    response: &Response,
    sky: &Backdrop,
    scene: &Scene,
) -> Option<usize> {
    let sys = &scene.focus.system;
    if sys.bodies.len() == 1 {
        return None;
    }
    let rect = response.rect;
    let view = sky.star_view(rect);
    let project = |ray| view.offset(ray).map(|v| rect.center() + v);
    let [x, y, z] = scene.center;
    let d = x.hypot(y).hypot(z);
    if scene.focus.member.is_none() && d < sys.extent() * 50. {
        for (i, b) in sys.bodies.iter().enumerate() {
            let Some([_, _, period, ..]) = b.orbit else {
                continue;
            };
            let mut previous = None;
            for step in 0..=144 {
                let p = sys.position(i, step as f64 * period / 144.);
                let next = project(std::array::from_fn(|k| scene.center[k] + p[k] as f32))
                    .filter(|p| rect.expand(150.).contains(*p));
                if let (Some(a), Some(b)) = (previous, next) {
                    painter.line_segment(
                        [a, b],
                        Stroke::new(1., Color32::from_rgba_unmultiplied(154, 205, 239, 95)),
                    );
                }
                previous = next;
            }
        }
    }
    let mut occupied = Vec::new();
    for i in scene.nearest() {
        let Some(pos) = project(scene.rays[i]).filter(|p| rect.contains(*p)) else {
            continue;
        };
        let b = &sys.bodies[i];
        let r = scene.angular(i) * view.focal;
        if b.kind == Kind::Nursery {
            continue;
        }
        if response
            .hover_pos()
            .is_some_and(|p| p.distance(pos) < r.max(9.))
        {
            egui::Tooltip::for_widget(response)
                .at_pointer()
                .show(|ui| ui.label(&b.name));
            if response.clicked() {
                return Some(i);
            }
        }
        if r > rect.height() * 0.09 || d > sys.extent() * 90. {
            continue;
        }
        let text = painter.layout_no_wrap(
            b.name.clone(),
            FontId::proportional(12.),
            Color32::from_rgb(192, 218, 238),
        );
        let offset = (r + 14.) * if i % 2 == 0 { -1. } else { 1. };
        let area = Align2::CENTER_CENTER.anchor_size(pos + vec2(0., offset), text.size());
        if !occupied.iter().any(|r: &Rect| r.intersects(area)) {
            painter.galley(area.min, text, Color32::WHITE);
            occupied.push(area.expand(3.));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn slow_rotation_survives_redraws_and_resumes_after_manual_steps() {
        for (kind, spin) in [("Magnetar", 7.547), ("Pulsar", 0.03352)] {
            let body: Body = serde_json::from_value(serde_json::json!({
                "name": kind, "kind": kind, "radius": 8e-8, "spin": spin
            }))
            .unwrap();
            let mut harness = Harness::builder()
                .with_size(vec2(330., 180.))
                .build_ui_state(
                    |ui, clock: &mut Clock| {
                        clock.advance(ui.ctx(), clock.previous + 0.016);
                        clock.rotation(ui, &body, 100.1);
                    },
                    Clock::default(),
                );
            harness.step();
            assert!(harness.state().running);
            harness.get_by_label("+1 µs").click();
            harness.step();
            harness.step();
            assert!(!harness.state().running);
            let paused = harness.state().phase;
            harness.step();
            assert_eq!(harness.state().phase, paused);
            harness.get_by_label("Slow rotation").click();
            for _ in 0..8 {
                harness.step();
            }
            assert!(harness.state().running);
            assert_ne!(harness.state().phase, paused);
        }
    }
}
