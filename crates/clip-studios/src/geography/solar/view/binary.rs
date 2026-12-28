//! Overlays use the same inertial rays as the photosphere pass.
use super::{
    sky,
    world::{Backdrop, BinaryScene},
};
use egui::{Align2, Color32, FontId, Painter, Response, Stroke, Ui, vec2};

const COLORS: [Color32; 2] = [
    Color32::from_rgb(145, 202, 246),
    Color32::from_rgb(255, 204, 137),
];

pub(super) fn controls(
    ui: &mut Ui,
    focus: sky::binary::Focus,
    day: f64,
) -> Option<sky::catalog::Star> {
    let pair = focus.pair;
    let mut selected = None;
    ui.horizontal_wrapped(|ui| {
        for (i, title) in ["System", "A", "B"].into_iter().enumerate() {
            let member = i.checked_sub(1);
            if ui.selectable_label(focus.member == member, title).clicked() {
                selected = Some(pair.star(member));
            }
        }
    });
    let [a, b] = pair.positions(day);
    let distance = a
        .into_iter()
        .zip(b)
        .map(|(x, y)| (x - y).powi(2))
        .sum::<f32>()
        .sqrt();
    ui.label(format!("Separation now   {distance:.4} AU"));
    if focus.member.is_some() {
        return selected;
    }
    ui.add_space(6.);
    ui.small("Relative radii · same scale");
    let [a, b] = pair.components;
    let scale = 36. / a.radius.max(b.radius);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 108.), egui::Sense::hover());
    for (i, c) in pair.components.iter().enumerate() {
        let center = rect.center() + vec2((i as f32 - 0.5) * rect.width() * 0.5, -12.);
        let [r, g, b] = sky::catalog::display_color(Some(c.bv)).map(|v| (255. * v.sqrt()) as u8);
        let radius = c.radius * scale;
        ui.painter()
            .circle_filled(center, radius, Color32::from_rgb(r, g, b));
        if radius < 2. {
            ui.painter()
                .circle_stroke(center, 6., Stroke::new(1., Color32::from_gray(100)));
        }
        ui.painter().text(
            center + vec2(0., 42.),
            Align2::CENTER_TOP,
            format!("{}  {:.4} R☉", ["A", "B"][i], c.radius),
            FontId::proportional(12.),
            COLORS[i],
        );
    }
    selected
}

pub(super) fn paint(
    painter: &Painter,
    response: &Response,
    sky: &Backdrop,
    scene: BinaryScene,
) -> Option<usize> {
    let rect = response.rect;
    let view = sky.star_view(rect);
    let center = rect.center();
    let pair = scene.focus.pair;
    let project = |ray| view.offset(ray).map(|v| center + v);
    let [x, y, z] = scene.center;
    let distance = x.hypot(y).hypot(z);
    if scene.focus.member.is_none() && (0.95..60.).contains(&(distance / pair.axis_au as f32)) {
        let mut previous = [None; 2];
        for step in 0..=144 {
            let positions = pair.positions(pair.period * step as f64 / 144.);
            for i in 0..2 {
                let point = project(std::array::from_fn(|k| scene.center[k] + positions[i][k]))
                    .filter(|p| rect.expand(200.).contains(*p));
                if let (Some(a), Some(b)) = (previous[i], point) {
                    painter.line_segment([a, b], Stroke::new(1., COLORS[i].gamma_multiply(0.42)));
                }
                previous[i] = point;
            }
        }
        if let Some(point) = project(scene.center) {
            painter.circle_stroke(point, 3., Stroke::new(1., Color32::from_gray(165)));
        }
    }
    let near = scene.near();
    for i in [near, 1 - near] {
        let Some(point) = project(scene.rays[i]) else {
            continue;
        };
        let radius = view.focal * scene.angular[i];
        if response
            .hover_pos()
            .is_some_and(|p| p.distance(point) < radius.max(10.))
        {
            egui::Tooltip::for_widget(response)
                .at_pointer()
                .show(|ui| ui.label(pair.star(Some(i)).name.as_ref()));
            if response.clicked() {
                return Some(i);
            }
        }
        if radius < rect.height() * 0.11 && distance < pair.axis_au as f32 * 80. {
            let sign = if i == 0 { -1. } else { 1. };
            painter.text(
                point + vec2(0., sign * (radius + 14.)),
                Align2::CENTER_CENTER,
                format!("{} {}", pair.name, ["A", "B"][i]),
                FontId::proportional(13.),
                COLORS[i],
            );
        }
    }
    None
}
