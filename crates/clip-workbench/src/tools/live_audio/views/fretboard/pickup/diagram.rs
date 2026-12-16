use super::*;
use egui::{Painter, Pos2};

fn endpoint(p: &Painter, center: Pos2, bridge: bool) {
    let width = if bridge { 20. } else { 9. };
    let plate = Rect::from_center_size(center, vec2(width, 33.));
    p.rect_filled(plate, 2., Color32::from_gray(117));
    p.rect_filled(plate.shrink(1.), 2., Color32::from_gray(195));
    p.vline(plate.left() + 3., plate.y_range(), (2., Color32::WHITE));
    if bridge {
        for dy in [-10., 10.] {
            let bolt = center + vec2(0., dy);
            p.circle_filled(bolt, 3., Color32::from_gray(77));
            p.hline(bolt.x - 2. ..=bolt.x + 2., bolt.y, (1., Color32::WHITE));
        }
    }
    p.hline(plate.x_range(), center.y, (2., Color32::from_gray(66)));
}

fn finger(p: &Painter, tip: Pos2) {
    let skin = Color32::from_rgb(240, 173, 121);
    let shade = Color32::from_rgb(174, 104, 79);
    // Curled fingers and palm behind the extended index finger.
    let palm = tip - vec2(10., 20.);
    p.rect_filled(Rect::from_center_size(palm, vec2(31., 18.)), 6., skin);
    for i in 1..=3 {
        let joint = tip - vec2(i as f32 * 7., 15. + i as f32 * 1.5);
        p.rect_filled(Rect::from_center_size(joint, vec2(7., 14.)), 3., shade);
        p.rect_filled(Rect::from_center_size(joint, vec2(6., 12.)), 3., skin);
    }
    p.rect_filled(
        Rect::from_center_size(tip - vec2(0., 13.), vec2(10., 27.)),
        5.,
        skin,
    );
    p.rect_filled(
        Rect::from_center_size(tip - vec2(0., 6.), vec2(6., 8.)),
        3.,
        Color32::from_rgb(255, 219, 187),
    );
}

impl Rig {
    pub(super) fn diagram(&mut self, ui: &mut Ui, string: StringModel, fret: i32) {
        let length = string.mm;
        let spacing = self.spacing(string.site.layout);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.), Sense::hover());
        let line = r.shrink2(vec2(79., 0.));
        let y = r.top() + 33.;
        let p = ui.painter();
        let ink = ui.visuals().text_color();
        p.hline(line.x_range(), y, (2., ink));
        let stop = pos2(line.left(), y);
        let label = if fret == 0 {
            endpoint(p, stop, false);
            "Open nut".to_owned()
        } else {
            finger(p, stop);
            format!("Fret {fret}")
        };
        let font = FontId::proportional(14.);
        p.text(
            pos2(r.left(), y + 5.),
            Align2::LEFT_CENTER,
            label,
            font.clone(),
            ink,
        );
        endpoint(p, pos2(line.right() + 10., y), true);
        p.text(
            pos2(r.right(), y),
            Align2::RIGHT_CENTER,
            "Bridge",
            font.clone(),
            ink,
        );
        let (at, align) = if self.pluck < 0.5 {
            (line.left_top() + vec2(15., 0.), Align2::LEFT_TOP)
        } else {
            (line.right_top() - vec2(15., 0.), Align2::RIGHT_TOP)
        };
        p.text(
            at,
            align,
            format!("{length:.0} mm vibrating"),
            font,
            ui.visuals().weak_text_color(),
        );

        let [n, m, b] = self.switch.active(self.middle.kind != 0);
        let x = |mm: f32| line.right() - (mm / length).clamp(0., 1.) * line.width();
        let marker = |name: &str, distance: f32, color: Color32, center: Pos2| {
            let rect = Rect::from_center_size(center, vec2(22., 19.));
            p.line_segment([pos2(x(distance), y), center], (2., color));
            p.rect_filled(rect, 4., color);
            p.text(
                center,
                Align2::CENTER_CENTER,
                &name[..1],
                FontId::monospace(14.),
                Color32::BLACK,
            );
            let response = ui
                .interact(rect, ui.scope_id().with(("pickup", name)), Sense::drag())
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
                .on_hover_text(format!(
                    "{name} · {distance:.1} mm from bridge. Drag to move."
                ));
            response
                .dragged()
                .then(|| distance - response.drag_delta().x * length / line.width())
        };
        let pick = self.pluck * length;
        if let Some(d) = marker("Pluck", pick, BLUE, pos2(x(pick), y - 17.)) {
            self.pluck = (d / length).clamp(0.01, 0.99);
        }
        // Preserve separate hit targets even at coincident pickup positions.
        let mut pickups = [
            ("Neck", &mut self.neck, AQUA, n),
            ("Middle", &mut self.middle, MIDDLE, m),
            ("Bridge", &mut self.bridge, GOLD, b),
        ];
        pickups.sort_by(|a, b| b.1.distance.total_cmp(&a.1.distance));
        let mut remaining = pickups.iter().filter(|v| v.1.kind != 0).count();
        let mut left = line.left() + 12.;
        for (name, pickup, color, active) in pickups {
            if pickup.kind == 0 {
                continue;
            }
            remaining -= 1;
            let right = line.right() - 12. - remaining as f32 * 24.;
            let distance = pickup.at(string.site, spacing);
            let center = pos2(x(distance).min(right).max(left), y + 13.);
            left = center.x + 24.;
            let ink = if active && (0.0..=length).contains(&distance) {
                color
            } else {
                Color32::GRAY
            };
            if let Some(d) = marker(name, distance, ink, center) {
                pickup.distance = (pickup.distance + d - distance).clamp(5., 320.);
            }
        }
    }
}
