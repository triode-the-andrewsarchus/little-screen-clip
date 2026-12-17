//! Solar coordinates from USNO, approximate lunar orbit, NASA eclipse catalog.
mod map;
mod satellite;
mod solar;
use super::{accent, value};
use crate::tools::view::number_size;
use chrono::{Datelike, NaiveDate, NaiveDateTime, TimeDelta, Timelike, Utc};
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use std::sync::LazyLock;

const SUN: Color32 = Color32::from_rgb(247, 169, 46);
const MOON: Color32 = Color32::from_rgb(139, 152, 223);

pub(super) const PAGES: &[&str] = &[
    "Day & eclipses",
    "Sky map",
    "Sun & shadow",
    "Satellite passes",
];

pub(super) struct Sky {
    pub(super) page: crate::tools::standalone::Page,
    map: map::Map,
    satellite: satellite::Satellite,
    stick: f64,
    date: NaiveDate,
    latitude: f64,
    longitude: f64,
    offset: f64,
    minute: f64,
    filter: usize,
    total: bool,
    past: bool,
}

impl Default for Sky {
    fn default() -> Self {
        let now = Utc::now().naive_utc();
        Self {
            page: Default::default(),
            map: Default::default(),
            satellite: Default::default(),
            stick: 1.,
            date: now.date(),
            latitude: 51.4779,
            longitude: 0.,
            offset: 0.,
            minute: (now.hour() * 60 + now.minute()) as f64,
            filter: 0,
            total: false,
            past: false,
        }
    }
}

struct Eclipse {
    instant: NaiveDateTime,
    kind: &'static str,
    solar: bool,
    saros: &'static str,
    location: &'static str,
}

static ECLIPSES: LazyLock<Vec<Eclipse>> = LazyLock::new(|| {
    include_str!("eclipses.tsv")
        .lines()
        .map(|line| {
            let c: Vec<_> = line.split('\t').collect();
            Eclipse {
                instant: NaiveDateTime::parse_from_str(c[0], "%Y-%m-%d %H:%M:%S").unwrap(),
                solar: c[1] == "solar",
                kind: c[2],
                saros: c[3],
                location: c[4],
            }
        })
        .collect()
});

#[derive(Clone, Copy)]
struct Horizon {
    altitude: f64,
    azimuth: f64,
}

fn sin(angle: f64) -> f64 {
    angle.to_radians().sin()
}
fn cos(angle: f64) -> f64 {
    angle.to_radians().cos()
}

fn horizontal(ecliptic: f64, beta: f64, days: f64, lat: f64, lon: f64) -> Horizon {
    let tilt = 23.439 - 0.00000036 * days;
    let x = cos(ecliptic) * cos(beta);
    let y = sin(ecliptic) * cos(beta) * cos(tilt) - sin(beta) * sin(tilt);
    let z = sin(ecliptic) * cos(beta) * sin(tilt) + sin(beta) * cos(tilt);
    equatorial(
        y.atan2(x).to_degrees(),
        z.clamp(-1., 1.).asin().to_degrees(),
        days,
        lat,
        lon,
    )
}
fn equatorial(ra: f64, dec: f64, days: f64, lat: f64, lon: f64) -> Horizon {
    let hour = 280.46061837 + 360.98564736629 * days + lon - ra;
    let height = sin(lat) * sin(dec) + cos(lat) * cos(dec) * cos(hour);
    let azimuth =
        (-sin(hour) * cos(dec)).atan2(sin(dec) * cos(lat) - cos(dec) * sin(lat) * cos(hour));
    Horizon {
        altitude: height.clamp(-1., 1.).asin().to_degrees(),
        azimuth: azimuth.to_degrees().rem_euclid(360.),
    }
}

#[derive(Clone, Copy)]
struct Sample {
    sun: Horizon,
    moon: Horizon,
    phase: f64,
}

fn sky(days: f64, lat: f64, lon: f64) -> Sample {
    // Days since J2000. The largest periodic terms model elongation and latitude.
    let anomaly = 357.529 + 0.98560028 * days;
    let solar = 280.459 + 0.98564736 * days + 1.915 * sin(anomaly) + 0.020 * sin(2. * anomaly);
    let l = 218.31645 + 13.17639648 * days;
    let m = 134.9634 + 13.06499295 * days;
    let d = 297.8502 + 12.19074912 * days;
    let f = 93.2721 + 13.22935024 * days;
    let lunar =
        l + 6.289 * sin(m) + 1.274 * sin(2. * d - m) + 0.658 * sin(2. * d) + 0.214 * sin(2. * m)
            - 0.186 * sin(anomaly)
            - 0.114 * sin(2. * f);
    let beta = 5.128 * sin(f) + 0.280 * sin(m + f) + 0.277 * sin(m - f) + 0.173 * sin(2. * d - f);
    Sample {
        sun: horizontal(solar, 0., days, lat, lon),
        moon: horizontal(lunar, beta, days, lat, lon),
        phase: (lunar - solar).rem_euclid(360.),
    }
}

fn time(minute: f64) -> String {
    let m = minute.round().clamp(0., 1439.) as u32;
    format!("{:02}:{:02}", m / 60, m % 60)
}

fn phase(angle: f64) -> &'static str {
    let names = [
        "New moon",
        "Waxing crescent",
        "First quarter",
        "Waxing gibbous",
        "Full moon",
        "Waning gibbous",
        "Last quarter",
        "Waning crescent",
    ];
    names[((angle + 22.5) / 45.) as usize % 8]
}

struct Day {
    samples: Vec<Sample>,
}

impl Day {
    fn crossings(&self, level: f64) -> [Option<f64>; 2] {
        let mut out = [None; 2];
        for (i, w) in self.samples.windows(2).enumerate() {
            let (a, b) = (w[0].sun.altitude, w[1].sun.altitude);
            if (a < level) != (b < level) {
                out[usize::from(a > b)] = Some((i as f64 + (level - a) / (b - a)) * 5.);
            }
        }
        out
    }

    fn chart(&self, ui: &mut Ui, minute: &mut f64) {
        let (outer, response) = ui.allocate_exact_size(
            vec2(
                ui.available_width(),
                (ui.clip_rect().height() - 383.).clamp(125., 355.),
            ),
            Sense::click_and_drag(),
        );
        let rect = Rect::from_min_max(outer.min + vec2(38., 8.), outer.max - vec2(12., 23.));
        let p = ui.painter_at(outer);
        p.rect_filled(rect, 4., ui.visuals().extreme_bg_color);
        if let Some(pos) = response.interact_pointer_pos() {
            *minute = (1440. * ((pos.x - rect.left()) / rect.width()) as f64)
                .round()
                .clamp(0., 1439.);
        }
        let point = |index: usize, alt: f64| {
            pos2(
                rect.left() + rect.width() * index as f32 / 288.,
                rect.center().y - rect.height() * alt as f32 / 180.,
            )
        };
        for (i, s) in self.samples.iter().take(288).enumerate() {
            let tint = if s.sun.altitude >= -0.833 {
                SUN.gamma_multiply(0.12)
            } else if s.sun.altitude >= -18. {
                MOON.gamma_multiply(0.14)
            } else {
                continue;
            };
            p.rect_filled(
                Rect::from_two_pos(point(i, 90.), point(i + 1, -90.)),
                0.,
                tint,
            );
        }
        let ink = ui.visuals().weak_text_color();
        for deg in [-60, 0, 60] {
            let y = point(0, f64::from(deg)).y;
            p.hline(
                rect.x_range(),
                y,
                (1., ink.gamma_multiply(if deg == 0 { 0.64 } else { 0.2 })),
            );
            p.text(
                pos2(rect.left() - 5., y),
                Align2::RIGHT_CENTER,
                format!("{deg}°"),
                FontId::monospace(11.),
                ink,
            );
        }
        for hour in (0..=24).step_by(4) {
            p.text(
                point(hour * 12, -90.) + vec2(0., 4.),
                Align2::CENTER_TOP,
                format!("{hour:02}"),
                FontId::monospace(12.),
                ink,
            );
        }
        for (sun, color) in [(true, SUN), (false, MOON)] {
            let line: Vec<Pos2> = self
                .samples
                .iter()
                .enumerate()
                .map(|(i, s)| point(i, if sun { s.sun.altitude } else { s.moon.altitude }))
                .collect();
            p.add(egui::Shape::line(
                line,
                Stroke::new(2., crate::tools::view::trace_color(ui, color)),
            ));
        }
        let x = rect.left() + rect.width() * (*minute / 1440.) as f32;
        p.vline(x, rect.y_range(), (1.5, ui.visuals().text_color()));
        response
            .on_hover_text("Drag to change the local time")
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    }
}

impl Sky {
    fn delta(&self) -> TimeDelta {
        TimeDelta::minutes((self.offset * 60.).round() as i64)
    }
    fn set_time(&mut self, utc: NaiveDateTime) {
        let local = utc + self.delta();
        self.date = local.date();
        self.minute = (local.hour() * 60 + local.minute()) as f64;
    }
    fn day(&self) -> f64 {
        let start = self.date.and_hms_opt(0, 0, 0).unwrap() - self.delta();
        start.and_utc().timestamp() as f64 / 86400. - 10957.5
    }
    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Today").clicked() {
                self.set_time(Utc::now().naive_utc());
            }
            if ui.button("−1 day").clicked() {
                self.date -= TimeDelta::days(1);
            }
            let (mut y, mut m, mut d) = (self.date.year(), self.date.month(), self.date.day());
            ui.add(
                egui::DragValue::new(&mut y)
                    .min_size(number_size(ui, "8888"))
                    .range(1900..=2100),
            )
            .on_hover_text("Year");
            ui.add(
                egui::DragValue::new(&mut m)
                    .min_size(number_size(ui, "88 mo"))
                    .range(1..=12)
                    .suffix(" mo"),
            );
            ui.add(
                egui::DragValue::new(&mut d)
                    .min_size(number_size(ui, "88 d"))
                    .range(1..=31)
                    .suffix(" d"),
            );
            self.date = (1..=d)
                .rev()
                .find_map(|day| NaiveDate::from_ymd_opt(y, m, day))
                .unwrap();
            if ui.button("+1 day").clicked() {
                self.date += TimeDelta::days(1);
            }
            ui.separator();
            ui.label("Latitude");
            ui.add(
                egui::DragValue::new(&mut self.latitude)
                    .min_size(number_size(ui, "−888.8888°"))
                    .range(-90.0..=90.)
                    .speed(0.05)
                    .suffix("°"),
            );
            ui.label("Longitude");
            ui.add(
                egui::DragValue::new(&mut self.longitude)
                    .min_size(number_size(ui, "−888.8888°"))
                    .range(-180.0..=180.)
                    .speed(0.05)
                    .suffix("°"),
            )
            .on_hover_text("West is negative");
            ui.label("UTC");
            ui.add(
                egui::DragValue::new(&mut self.offset)
                    .min_size(number_size(ui, "−88.88 h"))
                    .range(-12.0..=14.)
                    .speed(0.25)
                    .suffix(" h"),
            )
            .on_hover_text("Fixed offset. Include daylight saving for the chosen date.");
        });
    }

    pub(super) fn show(&mut self, ui: &mut Ui) {
        if !self.page.fixed {
            super::choices(ui, &mut self.page.index, PAGES);
        }
        self.controls(ui);
        ui.separator();
        let start = self.day();
        let day = Day {
            samples: (0..=288)
                .map(|i| sky(start + f64::from(i) / 288., self.latitude, self.longitude))
                .collect(),
        };
        if self.page.index != 0 {
            ui.horizontal_wrapped(|ui| {
                ui.label("Local time");
                ui.add(
                    egui::DragValue::new(&mut self.minute)
                        .range(0.0..=1439.)
                        .min_size(number_size(ui, "88:88"))
                        .custom_formatter(|m, _| time(m))
                        .custom_parser(|s| {
                            chrono::NaiveTime::parse_from_str(s, "%H:%M")
                                .ok()
                                .map(|t| (t.hour() * 60 + t.minute()) as f64)
                        }),
                );
                ui.weak(format!("UTC{:+}", self.offset));
                ui.separator();
                let [rise, set] = day.crossings(-0.833);
                let peak = day
                    .samples
                    .iter()
                    .enumerate()
                    .max_by(|(_, a), (_, b)| a.sun.altitude.total_cmp(&b.sun.altitude))
                    .map(|(i, _)| i as f64 * 5.);
                for (label, t) in [("Sunrise", rise), ("Solar noon", peak), ("Sunset", set)] {
                    if let Some(t) = t
                        && ui
                            .selectable_label(
                                (self.minute - t).abs() < 0.51,
                                format!("{label}  {}", time(t)),
                            )
                            .clicked()
                    {
                        self.minute = t.min(1439.);
                    }
                }
                ui.separator();
                ui.weak("Drag the daylight strip to change time");
            });
            day.light_bar(ui, &mut self.minute);
            let height = (ui.clip_rect().bottom() - ui.cursor().top() - 8.).max(355.);
            match self.page.index {
                1 => self.map.show(
                    ui,
                    &day,
                    start,
                    (self.latitude, self.longitude),
                    &mut self.minute,
                    height,
                ),
                2 => self.solar(ui, &day, height),
                _ => self.satellite.show(
                    ui,
                    start,
                    self.latitude,
                    self.longitude,
                    &mut self.minute,
                    height,
                ),
            }
            return;
        }
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.spacing_mut().item_spacing.y = 4.;
            ui.horizontal_wrapped(|ui| {
                ui.heading(self.date.format("%a, %d %b %Y").to_string());
                ui.strong(time(self.minute));
                ui.weak(format!("UTC{:+}", self.offset));
            });
            day.chart(ui, &mut self.minute);
            let now = sky(start + self.minute / 1440., self.latitude, self.longitude);
            for (name, color, h) in [("Sun", SUN, now.sun), ("Moon", MOON, now.moon)] {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(crate::tools::view::trace_color(ui, color), name);
                    value(ui, "Altitude", format!("{:.1}°", h.altitude));
                    value(ui, "Azimuth", format!("{:.1}°", h.azimuth));
                });
            }
            ui.strong(format!(
                "{} · {:.1}% illuminated",
                phase(now.phase),
                50. * (1. - cos(now.phase))
            ));
            ui.separator();
            crossings(ui, &day, &mut self.minute);
            ui.weak("Approximate · geocentric Moon · fixed UTC offset");
            self.eclipse_ui(&mut cols[1]);
        });
    }

    fn eclipse_ui(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Eclipses");
            super::choices(ui, &mut self.filter, &["All", "Solar", "Lunar"]);
            ui.checkbox(&mut self.total, "Total only");
            ui.checkbox(&mut self.past, "Earlier");
        });
        ui.weak("Worldwide · 2001–2100 · peak in selected time zone");
        let delta = self.delta();
        let mut events: Vec<_> = ECLIPSES
            .iter()
            .filter(|e| {
                let date = (e.instant + delta).date();
                (self.filter == 0 || self.filter == if e.solar { 1 } else { 2 })
                    && (!self.total || e.kind == "Total")
                    && if self.past {
                        date < self.date
                    } else {
                        date >= self.date
                    }
            })
            .collect();
        if self.past {
            events.reverse();
        }
        if events.is_empty() {
            ui.label("No events in this direction. Change the year or filters.");
        }
        egui::ScrollArea::vertical()
            .id_salt((self.date, self.filter, self.total, self.past))
            .max_height((ui.clip_rect().height() - 205.).max(145.))
            .show_rows(ui, 32., events.len(), |ui, rows| {
                for i in rows {
                    let e = events[i];
                    let instant = e.instant + delta;
                    let body = if e.solar { "solar" } else { "lunar" };
                    let text = format!(
                        "{}    {} {body}",
                        instant.format("%Y-%m-%d   %H:%M"),
                        e.kind
                    );
                    let description = if e.solar {
                        "Greatest eclipse"
                    } else {
                        "Sublunar point"
                    };
                    let button = egui::Button::selectable(
                        instant.date() == self.date,
                        egui::RichText::new(text).monospace(),
                    );
                    if ui
                        .add(button)
                        .on_hover_text(format!(
                            "{description} · {}\nSaros {}\nSelect to explore this date",
                            e.location, e.saros
                        ))
                        .clicked()
                    {
                        self.set_time(e.instant);
                        self.past = false;
                    }
                }
            });
        ui.label("Worldwide events may not be visible locally.");
        ui.weak("Eclipse predictions by Fred Espenak, NASA GSFC.");
    }
}

fn crossings(ui: &mut Ui, day: &Day, minute: &mut f64) {
    ui.spacing_mut().interact_size.y = 23.;
    egui::Grid::new("rise_set")
        .striped(true)
        .min_col_width(ui.available_width() * 0.30)
        .spacing([8., 2.])
        .show(ui, |ui| {
            for text in ["Sun", "Morning", "Evening"] {
                ui.strong(text);
            }
            ui.end_row();
            for (label, level) in [
                ("Rise / set", -0.833),
                ("Civil", -6.),
                ("Nautical", -12.),
                ("Astronomical", -18.),
            ] {
                ui.label(label);
                let times = day.crossings(level);
                if times == [None, None] {
                    ui.colored_label(
                        accent(ui),
                        if day.samples[0].sun.altitude >= level {
                            "Above all day"
                        } else {
                            "Below all day"
                        },
                    );
                } else {
                    for t in times {
                        if let Some(t) = t {
                            if ui
                                .selectable_label((*minute - t).abs() < 0.5, time(t))
                                .on_hover_text("Jump to this time")
                                .clicked()
                            {
                                *minute = t.min(1439.);
                            }
                        } else {
                            ui.weak("—");
                        }
                    }
                }
                ui.end_row();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn equinox_sunrise_and_polar_night() {
        let date = NaiveDate::from_ymd_opt(2024, 3, 20).unwrap();
        let start = Sky {
            date,
            ..Default::default()
        }
        .day();
        let day = Day {
            samples: (0..=288)
                .map(|i| sky(start + f64::from(i) / 288., 0., 0.))
                .collect(),
        };
        let [rise, set] = day.crossings(-0.833);
        assert!((rise.unwrap() - 364.).abs() < 3.);
        assert!((set.unwrap() - 1091.).abs() < 3.);
        assert!(sky(start + 276.5, 89., 0.).sun.altitude < -20.);
    }
    #[test]
    fn eclipse_times_and_new_moon_align() {
        assert_eq!(ECLIPSES.len(), 452);
        let mut state = Sky {
            offset: -5.,
            ..Default::default()
        };
        state.set_time(
            ECLIPSES
                .iter()
                .find(|e| e.instant.to_string().starts_with("2024-04-08"))
                .unwrap()
                .instant,
        );
        assert_eq!(time(state.minute), "13:17");
        assert!(cos(sky(state.day() + state.minute / 1440., 0., 0.).phase) > 0.999);
    }
}
