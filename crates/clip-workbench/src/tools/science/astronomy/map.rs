use super::{Day, Horizon, LazyLock, MOON, SUN, Ui, cos, equatorial, horizontal, sin, sky};
use egui::{Align2, Color32, FontId, Painter, Pos2, Sense, Shape, vec2};
use vsop87::vsop87c;

struct Star {
    name: &'static str,
    ra: f64,
    dec: f64,
    mag: f32,
    ci: f32,
}
static STARS: LazyLock<Vec<Star>> = LazyLock::new(|| {
    include_str!("bright.tsv")
        .lines()
        .map(|line| {
            let mut f = line.split('\t');
            Star {
                name: f.next().unwrap(),
                ra: f.next().unwrap().parse::<f64>().unwrap() * 15.,
                dec: f.next().unwrap().parse().unwrap(),
                mag: f.next().unwrap().parse().unwrap(),
                ci: f.next().unwrap().parse().unwrap(),
            }
        })
        .collect()
});
pub(super) struct Map {
    limit: f32,
    tracks: bool,
    band: bool,
    names: bool,
    selected: Option<usize>,
}
impl Default for Map {
    fn default() -> Self {
        Self {
            limit: 4.7,
            tracks: true,
            band: true,
            names: true,
            selected: None,
        }
    }
}
fn planets(day: f64, lat: f64, lon: f64) -> [(&'static str, Horizon); 7] {
    let jd = day + 2451545.;
    let earth = vsop87c::earth(jd);
    [
        ("Mercury", vsop87c::mercury(jd)),
        ("Venus", vsop87c::venus(jd)),
        ("Mars", vsop87c::mars(jd)),
        ("Jupiter", vsop87c::jupiter(jd)),
        ("Saturn", vsop87c::saturn(jd)),
        ("Uranus", vsop87c::uranus(jd)),
        ("Neptune", vsop87c::neptune(jd)),
    ]
    .map(|(name, p)| {
        let (x, y, z) = (p.x - earth.x, p.y - earth.y, p.z - earth.z);
        (
            name,
            horizontal(
                y.atan2(x).to_degrees(),
                z.atan2(x.hypot(y)).to_degrees(),
                day,
                lat,
                lon,
            ),
        )
    })
}
pub(super) struct Dome {
    pub p: Painter,
    pub center: Pos2,
    pub radius: f32,
    ink: Color32,
}
impl Dome {
    pub fn new(ui: &mut Ui, h: f32, look_up: bool) -> (Self, egui::Response) {
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click_and_drag());
        let radius = (r.height().min(r.width()) * 0.5 - 25.).max(5.);
        let p = ui.painter_at(r);
        let ink = ui.visuals().text_color();
        let center = r.center();
        p.circle_filled(center, radius, crate::tools::view::plot_bg(ui));
        for angle in [0., 30., 60.] {
            let d = radius * (1. - angle / 90.);
            p.circle_stroke(center, d, (1., ink.gamma_multiply(0.28)));
            if angle > 0. {
                p.text(
                    center + vec2(3., -d),
                    Align2::LEFT_BOTTOM,
                    format!("{angle}°"),
                    FontId::proportional(11.),
                    ink,
                );
            }
        }
        for (i, s) in ["N", "NE", "E", "SE", "S", "SW", "W", "NW"]
            .into_iter()
            .enumerate()
        {
            let a = i as f32 * std::f32::consts::FRAC_PI_4;
            let dir = vec2(if look_up { -a.sin() } else { a.sin() }, -a.cos());
            p.line_segment(
                [center, center + dir * radius],
                (1., ink.gamma_multiply(0.16)),
            );
            p.text(
                center + dir * (radius + 14.),
                Align2::CENTER_CENTER,
                s,
                FontId::proportional(13.),
                ink,
            );
        }
        (
            Self {
                p,
                center,
                radius,
                ink,
            },
            response,
        )
    }
    pub fn project(&self, point: Horizon) -> Pos2 {
        self.center
            + vec2(-sin(point.azimuth) as f32, -cos(point.azimuth) as f32)
                * self.radius
                * (1. - point.altitude as f32 / 90.)
    }
    pub fn path(&self, points: impl Iterator<Item = Horizon>, color: Color32, width: f32) {
        let mut line = vec![];
        for pos in points {
            if pos.altitude >= 0. {
                line.push(self.project(pos));
            } else if !line.is_empty() {
                self.p
                    .add(Shape::line(std::mem::take(&mut line), (width, color)));
            }
        }
        self.p.add(Shape::line(line, (width, color)));
    }
    pub fn body(&self, name: &str, h: Horizon, color: Color32, r: f32) {
        if h.altitude < 0. {
            return;
        }
        let pos = self.project(h);
        self.p
            .circle(pos, r, color, (1., self.ink.gamma_multiply(0.5)));
        if !name.is_empty() {
            let left = pos.x > self.center.x + self.radius * 0.5;
            self.p.text(
                pos + vec2(if left { -r - 3. } else { r + 3. }, 0.),
                if left {
                    Align2::RIGHT_CENTER
                } else {
                    Align2::LEFT_CENTER
                },
                name,
                FontId::proportional(13.),
                self.ink,
            );
        }
    }
}
fn precess(ra: f64, dec: f64, days: f64) -> (f64, f64) {
    let t = days / 36525.;
    let zeta = (2306.2181 + 0.30188 * t + 0.017998 * t * t) * t / 3600.;
    let z = (2306.2181 + 1.09468 * t + 0.018203 * t * t) * t / 3600.;
    let q = (2004.3109 - 0.42665 * t - 0.041833 * t * t) * t / 3600.;
    let x = cos(dec) * cos(ra + zeta);
    let a = cos(dec) * sin(ra + zeta);
    let b = cos(q) * x - sin(q) * sin(dec);
    let c = sin(q) * x + cos(q) * sin(dec);
    (
        a.atan2(b).to_degrees() + z,
        c.atan2(a.hypot(b)).to_degrees(),
    )
}
// The altitude and azimuth of the north galactic pole fix the plane.
// Evaluate latitude on a polar mesh so the band ends exactly at the horizon.
fn milky_way(d: &Dome, pole: Horizon) {
    let mut mesh = egui::Mesh::default();
    let (sp, cp) = pole.altitude.to_radians().sin_cos();
    let steps = 120;
    for ring in 0..=30 {
        let alt = 90. - 3. * ring as f64;
        let (s, c) = alt.to_radians().sin_cos();
        for sector in 0..=steps {
            let az = sector as f64 * 360. / steps as f64;
            let latitude = s * sp + c * cp * cos(az - pole.azimuth);
            let density = 0.18 * (-0.5 * (latitude / 0.095).powi(2)).exp() as f32;
            let at = d.project(Horizon {
                altitude: alt,
                azimuth: az,
            });
            mesh.colored_vertex(at, MOON.gamma_multiply(density));
            if ring > 0 && sector > 0 {
                let i = ring * (steps + 1) + sector;
                let j = i - steps - 1;
                mesh.add_triangle(j - 1, i - 1, i);
                mesh.add_triangle(j - 1, i, j);
            }
        }
    }
    d.p.add(Shape::mesh(mesh));
}
impl Map {
    fn stars(&mut self, d: &Dome, response: &egui::Response, day: f64, lat: f64, lon: f64) {
        let sky_at = |ra, dec| {
            let (a, b) = precess(ra, dec, day);
            equatorial(a, b, day, lat, lon)
        };
        if self.band {
            milky_way(d, sky_at(192.85948, 27.12825));
        }
        let mut nearest = None;
        let mut best = 13.;
        for (i, s) in STARS
            .iter()
            .enumerate()
            .filter(|(_, s)| s.mag <= self.limit)
        {
            let h = sky_at(s.ra, s.dec);
            if h.altitude < 0. {
                continue;
            }
            let pos = d.project(h);
            let color = if s.ci > 1. {
                Color32::from_rgb(228, 151, 68)
            } else {
                d.ink
            };
            d.p.circle_filled(pos, (2.5 - 0.39 * s.mag).max(0.7), color);
            if self.names && s.mag < 1.15 {
                d.p.text(
                    pos + vec2(0., 4.),
                    Align2::CENTER_TOP,
                    s.name,
                    FontId::proportional(11.),
                    color,
                );
            }
            if let Some(mouse) = response.hover_pos()
                && mouse.distance(pos) < best
            {
                best = mouse.distance(pos);
                nearest = Some((i, h));
            }
        }
        if response.clicked() {
            self.selected = nearest.map(|(i, _)| i);
        }
        if let Some((i, h)) = nearest {
            let s = &STARS[i];
            response.clone().on_hover_text(format!(
                "{} · mag {:.2}\nAz {:.1}°   Alt {:.1}°",
                s.name, s.mag, h.azimuth, h.altitude
            ));
        }
    }
    pub fn show(
        &mut self,
        ui: &mut Ui,
        day: &Day,
        start: f64,
        site: (f64, f64),
        minute: &mut f64,
        height: f32,
    ) {
        let (lat, lon) = site;
        crate::tools::layout::split(ui, height, 325., |left, right| {
            left.strong("Looking up · north at top");
            left.spacing_mut().interact_size.y = 26.;
            crate::tools::view::value_slider(left, "8.8", &mut self.limit, 4.7, |v| {
                egui::Slider::new(v, 0.0..=5.5).text("Magnitude")
            });
            left.checkbox(&mut self.names, "Bright star names");
            left.checkbox(&mut self.band, "Milky Way plane");
            left.checkbox(&mut self.tracks, "Daily Sun and Moon tracks");
            left.separator();
            let (d, response) = Dome::new(right, height, true);
            let now = start + *minute / 1440.;
            self.stars(&d, &response, now, lat, lon);
            if let Some(i) = self.selected {
                let s = &STARS[i];
                let (a, b) = precess(s.ra, s.dec, now);
                let h = equatorial(a, b, now, lat, lon);
                let color = left.visuals().hyperlink_color;
                d.path(
                    (0..=288).map(|i| equatorial(a, b, start + i as f64 / 288., lat, lon)),
                    color,
                    1.,
                );
                if h.altitude >= 0. {
                    d.p.circle_stroke(d.project(h), 7., (1.5, color));
                }
                left.strong(format!("{} · mag {:.2}", s.name, s.mag));
                left.label(format!("Az {:.1}°   Alt {:.1}°", h.azimuth, h.altitude));
            } else {
                left.weak("Click a star to trace its daily path.");
            }
            if self.tracks {
                d.path(day.samples.iter().map(|s| s.sun), SUN, 1.6);
                d.path(day.samples.iter().map(|s| s.moon), MOON, 1.6);
            }
            let s = sky(now, lat, lon);
            egui::Grid::new("solar_system")
                .min_col_width(88.)
                .striped(true)
                .show(left, |ui| {
                    ui.weak("Body");
                    ui.weak("Azimuth");
                    ui.weak("Altitude");
                    ui.end_row();
                    for (name, h) in [("Sun", s.sun), ("Moon", s.moon)]
                        .into_iter()
                        .chain(planets(now, lat, lon))
                    {
                        let color = match name {
                            "Sun" => SUN,
                            "Moon" => MOON,
                            _ => ui.visuals().hyperlink_color,
                        };
                        d.body(
                            name,
                            h,
                            color,
                            if name == "Sun" || name == "Moon" {
                                6.
                            } else {
                                3.7
                            },
                        );
                        if h.altitude >= 0. {
                            ui.colored_label(color, name);
                        } else {
                            ui.weak(name);
                        }
                        ui.monospace(format!("{:5.1}°", h.azimuth));
                        ui.monospace(format!("{:+5.1}°", h.altitude));
                        ui.end_row();
                    }
                });
            left.weak("Geometric horizon · stars to mag 5.5 from HYG 4.1 (CC BY-SA 4.0). Geocentric Moon.");
        });
    }
}
#[test]
fn catalog_and_transforms() {
    assert_eq!(STARS.len(), 2848);
    let (ra, dec) = precess(80., 45., 0.);
    assert!((ra - 80.).abs() < 1e-10 && (dec - 45.).abs() < 1e-10);
    for (_, pos) in planets(0., 0., 0.) {
        assert!(pos.altitude.is_finite())
    }
}
