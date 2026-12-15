use super::{Horizon, Ui, cos, map::Dome, sin, time};
use chrono::DateTime;
use sgp4::{Constants, Elements, MinutesSinceEpoch};

#[derive(Default)]
pub(super) struct Satellite {
    input: String,
    forecast: Option<Result<Forecast, String>>,
    location: Option<[f64; 3]>,
}
struct Forecast {
    epoch: chrono::NaiveDateTime,
    passes: Vec<Pass>,
    age: f64,
}
struct Pass {
    points: Vec<(f64, Horizon)>,
    peak: usize,
}
const SECONDS: usize = 20;
fn from_teme(pos: [f64; 3], days: f64, lat: f64, lon: f64) -> Horizon {
    let theta = 280.46061837 + 360.98564736629 * days + lon;
    let e2 = 0.00669437999014;
    let n = 6378.137 / (1. - e2 * sin(lat).powi(2)).sqrt();
    let x = pos[0] * cos(theta) + pos[1] * sin(theta) - n * cos(lat);
    let z = pos[2] - n * (1. - e2) * sin(lat);
    let east = -pos[0] * sin(theta) + pos[1] * cos(theta);
    let north = z * cos(lat) - x * sin(lat);
    let up = z * sin(lat) + x * cos(lat);
    Horizon {
        altitude: up.atan2(north.hypot(east)).to_degrees(),
        azimuth: east.atan2(north).to_degrees().rem_euclid(360.),
    }
}
fn orbit_at_midnight(
    text: &str,
    start: f64,
) -> Result<(Constants, chrono::NaiveDateTime, f64), String> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let a = lines
        .find(|s| s.starts_with("1 "))
        .ok_or("Paste both numbered TLE lines.")?;
    let b = lines.next().ok_or("Missing second orbital element line.")?;
    let el = Elements::from_tle(None, a.as_bytes(), b.as_bytes())
        .map_err(|e| format!("Check TLE · {e}"))?;
    let model = Constants::from_elements(&el).map_err(|e| e.to_string())?;
    let midnight = DateTime::from_timestamp(((start + 10957.5) * 86400.).round() as i64, 0)
        .ok_or("Unsupported date")?;
    let age = el
        .datetime_to_minutes_since_epoch(&midnight.naive_utc())
        .map_err(|e| e.to_string())?
        .0;
    if age.abs() > 43200. {
        return Err(format!(
            "TLE epoch {} UTC · choose a date within 30 days.",
            el.datetime.date()
        ));
    }
    Ok((model, el.datetime, age))
}

fn predict(text: &str, start: f64, lat: f64, lon: f64) -> Result<Forecast, String> {
    let (model, epoch, age) = orbit_at_midnight(text, start)?;
    let mut passes = vec![];
    let mut active = None;
    for i in (0..=86400).step_by(SECONDS) {
        let t = i as f64 / 60.;
        let pos = model
            .propagate(MinutesSinceEpoch(age + t))
            .map_err(|e| e.to_string())?
            .position;
        let h = from_teme(pos, start + t / 1440., lat, lon);
        if h.altitude >= 0. {
            let pass = active.get_or_insert_with(|| Pass {
                points: vec![],
                peak: 0,
            });
            if pass.points.is_empty() || pass.points[pass.peak].1.altitude < h.altitude {
                pass.peak = pass.points.len();
            }
            pass.points.push((t, h));
        } else if let Some(pass) = active.take() {
            passes.push(pass);
        }
    }
    if let Some(pass) = active {
        passes.push(pass);
    }
    Ok(Forecast {
        epoch,
        passes,
        age: age / 1440.,
    })
}
impl Satellite {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        start: f64,
        lat: f64,
        lon: f64,
        minute: &mut f64,
        height: f32,
    ) {
        crate::tools::layout::split(ui, height, 565., |left, right| {
            let here = [start, lat, lon];
            left.strong("Two-line elements · SGP4");
            if left
                .add(
                    egui::TextEdit::multiline(&mut self.input)
                        .code_editor()
                        .font(egui::FontId::monospace(11.))
                        .desired_width(f32::INFINITY)
                        .desired_rows(3)
                        .char_limit(1024)
                        .hint_text("Paste ISS or other satellite TLE lines 1 and 2"),
                )
                .changed()
                || self.location != Some(here)
            {
                self.forecast = None;
            }
            if left
                .add_enabled(
                    !self.input.trim().is_empty(),
                    egui::Button::new("Predict passes"),
                )
                .clicked()
            {
                self.forecast = Some(predict(&self.input, start, lat, lon));
                self.location = Some(here);
            }
            left.weak("Local day · geometric horizon at sea level · 20 s steps. Passes include daylight and eclipsed satellites.");
            let (d, _) = Dome::new(right, height, true);
            let Some(result) = &self.forecast else { return };
            match result {
                Err(msg) => {
                    left.colored_label(left.visuals().warn_fg_color, msg);
                }
                Ok(f) => {
                    left.label(format!("Epoch {} UTC", f.epoch.format("%Y-%m-%d %H:%M")));
                    if f.age.abs() > 3. {
                        left.colored_label(
                            left.visuals().warn_fg_color,
                            "Epoch more than 3 days away. Check with newer elements.",
                        );
                    }
                    if f.passes.is_empty() {
                        left.label("No passes on this local date.");
                    }
                    let clock = |minute: f64| {
                        let s = (minute * 60.).round() as usize;
                        format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
                    };
                    for pass in &f.passes {
                        let (time_peak, h) = pass.points[pass.peak];
                        let start = pass.points[0].0;
                        let end = pass.points[pass.points.len() - 1].0;
                        let current = (start..=end).contains(minute);
                        let label = format!(
                            "{} – {}     peak {}   {:.1}°",
                            clock(start),
                            clock(end),
                            clock(time_peak),
                            h.altitude
                        );
                        if left.selectable_label(current, label).clicked() {
                            *minute = time_peak;
                        }
                        let ink = if current {
                            left.visuals().hyperlink_color
                        } else {
                            left.visuals().weak_text_color()
                        };
                        d.path(
                            pass.points.iter().map(|p| p.1),
                            ink,
                            if current { 3. } else { 1. },
                        );
                        d.body(&time(time_peak), h, ink, 3.);
                        if current {
                            let i = (((*minute - start) * 60. / SECONDS as f64).round() as usize)
                                .min(pass.points.len() - 1);
                            d.body("", pass.points[i].1, super::SUN, 6.);
                        }
                    }
                }
            }
        });
    }
}
#[test]
fn iss_over_greenwich() {
    let tle = "1 25544U 98067A   20194.88612269 -.00002218  00000-0 -31515-4 0  9992\n2 25544  51.6461 221.2784 0001413  89.1723 280.4612 15.49507896236008";
    let f = predict(tle, 7497.5, 51.4779, 0.).unwrap();
    assert!(!f.passes.is_empty());
    assert!(predict(tle, 0., 0., 0.).is_err());
}
