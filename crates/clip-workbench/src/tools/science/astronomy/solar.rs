use super::{Datelike, Day, MOON, SUN, Sky, Ui, cos, map::Dome, sin, sky, time, value};
use egui::{Align2, Color32, FontId, Rect, Sense, vec2};
fn light(elevation: f64) -> (&'static str, Color32) {
    if elevation >= 6. {
        ("Day", Color32::from_rgb(216, 202, 154))
    } else if elevation >= -4. {
        ("Golden hour", SUN)
    } else if elevation >= -6. {
        ("Blue hour", Color32::from_rgb(45, 140, 234))
    } else if elevation >= -12. {
        ("Nautical twilight", MOON)
    } else if elevation >= -18. {
        ("Astronomical twilight", Color32::from_rgb(107, 73, 151))
    } else {
        ("Night", Color32::from_gray(70))
    }
}
impl Day {
    pub(super) fn light_bar(&self, ui: &mut Ui, minute: &mut f64) {
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 37.), Sense::click_and_drag());
        let p = ui.painter_at(r);
        for (i, s) in self.samples[..288].iter().enumerate() {
            let at = |t: usize| r.left() + r.width() * t as f32 / 288.;
            p.rect_filled(
                Rect::from_min_max(
                    egui::pos2(at(i), r.top() + 2.),
                    egui::pos2(at(i + 1) + 0.5, r.top() + 15.),
                ),
                0.,
                light(s.sun.altitude).1,
            );
        }
        for hour in (0..24).step_by(3) {
            p.text(
                r.left_bottom() + vec2(hour as f32 * r.width() / 24., 0.),
                Align2::LEFT_BOTTOM,
                format!("{hour:02}:00"),
                FontId::monospace(11.),
                ui.visuals().weak_text_color(),
            );
        }
        let hour = |x: f32| (1440. * ((x - r.left()) / r.width()) as f64).clamp(0., 1439.);
        if let Some(point) = response.interact_pointer_pos() {
            *minute = hour(point.x).round();
        }
        if let Some(point) = response.hover_pos() {
            let t = hour(point.x);
            response.on_hover_text(format!(
                "{} · {}",
                time(t),
                light(self.samples[(t / 5.) as usize].sun.altitude).0
            ));
        }
        let x = r.left() + r.width() * (*minute / 1440.) as f32;
        p.vline(x, r.top()..=r.top() + 17., (4., Color32::BLACK));
        p.vline(x, r.top()..=r.top() + 17., (2., Color32::WHITE));
    }
}
impl Sky {
    pub(super) fn solar(&mut self, ui: &mut Ui, day: &Day, height: f32) {
        let start = self.day();
        let lat = self.latitude;
        let lon = self.longitude;
        let now = sky(start + self.minute / 1440., lat, lon).sun;
        crate::tools::layout::split(ui, height, 360., |left, right| {
            left.heading(light(now.altitude).0);
            left.weak("Golden −4° to +6° · Blue −6° to −4°");
            value(left, "Sun altitude", format!("{:.2}°", now.altitude));
            value(left, "Azimuth", format!("{:.2}°", now.azimuth));
            super::super::field(
                left,
                "Stick height",
                &mut self.stick,
                0.001..=10000.,
                "m",
                0.01,
            );
            if now.altitude > 0. {
                value(
                    left,
                    "Shadow",
                    format!("{:.3} m", self.stick / now.altitude.to_radians().tan()),
                );
                value(
                    left,
                    "Bearing",
                    format!("{:.1}°", (180. + now.azimuth) % 360.),
                );
                let (r, _) =
                    left.allocate_exact_size(vec2(left.available_width(), 124.), Sense::hover());
                let center = r.center();
                let p = left.painter();
                let dir = vec2(-sin(now.azimuth) as f32, cos(now.azimuth) as f32);
                p.circle_stroke(center, 48., left.visuals().widgets.noninteractive.bg_stroke);
                p.arrow(center, dir * 46., (3., left.visuals().text_color()));
                p.circle_filled(center - dir * 46., 6., SUN);
                for (s, v) in [
                    ("N", vec2(0., -1.)),
                    ("E", vec2(1., 0.)),
                    ("W", vec2(-1., 0.)),
                    ("S", vec2(0., 1.)),
                ] {
                    p.text(
                        center + v * 56.,
                        Align2::CENTER_CENTER,
                        s,
                        FontId::proportional(12.),
                        left.visuals().text_color(),
                    );
                }
            } else {
                left.weak("No direct sunlight above the horizon.");
            }
            left.separator();
            for (color, text) in [
                (SUN, "Selected day"),
                (Color32::from_rgb(230, 104, 75), "June 21"),
                (MOON, "December 21"),
                (left.visuals().hyperlink_color, "March 20 & September 22"),
                (
                    left.visuals().text_color(),
                    "Analemma · same local time all year",
                ),
            ] {
                left.colored_label(crate::tools::view::trace_color(left, color), text);
            }
            left.weak(
                "Sky faces up. Shadow compass faces down. Click the selected day’s path to change time.",
            );
            let (d, response) = Dome::new(right, height, true);
            let year = self.date.year();
            let jan = start - f64::from(self.date.ordinal0());
            for (month, date, color) in [
                (6, 21, Color32::from_rgb(230, 104, 75)),
                (12, 21, MOON),
                (3, 20, left.visuals().hyperlink_color),
                (9, 22, left.visuals().hyperlink_color),
            ] {
                let t = jan
                    + f64::from(
                        chrono::NaiveDate::from_ymd_opt(year, month, date)
                            .unwrap()
                            .ordinal0(),
                    );
                d.path(
                    (0..=288).map(|i| sky(t + i as f64 / 288., lat, lon).sun),
                    color,
                    1.5,
                );
            }
            let days = chrono::NaiveDate::from_ymd_opt(year, 12, 31)
                .unwrap()
                .ordinal();
            let annual =
                (0..=days).map(|i| sky(jan + i as f64 + self.minute / 1440., lat, lon).sun);
            if !annual.clone().any(|s| s.altitude >= 0.) {
                left.weak(
                    "The analemma is below the horizon at this time. Choose solar noon to see it.",
                );
            }
            d.path(annual, left.visuals().text_color(), 2.);
            d.path(day.samples.iter().map(|s| s.sun), SUN, 2.5);
            d.body("Sun", now, SUN, 7.);
            if let Some(pt) = response.interact_pointer_pos() {
                let nearest = day
                    .samples
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| s.sun.altitude > 0.)
                    .min_by(|(_, a), (_, b)| {
                        d.project(a.sun)
                            .distance(pt)
                            .total_cmp(&d.project(b.sun).distance(pt))
                    });
                if let Some((i, _)) = nearest {
                    self.minute = (i * 5).min(1439) as f64;
                }
            }
        });
    }
}
