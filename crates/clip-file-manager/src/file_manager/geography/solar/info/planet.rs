//! A planet's reference properties stay fixed while its observing geometry changes.
use super::{Info, MUTED, row};
use crate::file_manager::geography::solar::{self, Body, BodyColor, EARTH, Id, Kind, Orbit};
use chrono::{DateTime, Utc};
use egui::{Align2, FontId, Stroke, Ui, vec2};

pub(in crate::file_manager::geography) struct PlanetGuide {
    body: &'static Body,
    orbit: Orbit,
    info: Info,
}

// https://ssd.jpl.nasa.gov/planets/phys_par.html
// https://nssdc.gsfc.nasa.gov/planetary/factsheet/
// https://science.nasa.gov/solar-system/temperatures-across-our-solar-system/
const EARTH_MASS: f64 = 5.97217; // 10²⁴ kg

struct Properties {
    mass: f64,    // 10²⁴ kg
    gravity: f64, // equatorial, m/s²
    tilt: f64,
    temperature: i16,
    atmosphere: &'static str,
    // The giant planets use the viewer's conventional rotation periods.
    rocky_spin_days: Option<f64>,
}

fn properties(id: Id) -> Option<Properties> {
    let (mass, gravity, tilt, temperature, atmosphere, rocky_spin_days) = match id {
        199 => (0.330103, 3.70, 0.034, 167, "Thin exosphere", Some(58.6462)),
        299 => (4.86731, 8.87, 177.4, 464, "Carbon dioxide", Some(243.018)),
        EARTH => (
            EARTH_MASS,
            9.80,
            23.4,
            15,
            "Nitrogen, oxygen",
            Some(0.99726968),
        ),
        499 => (
            0.641691,
            3.71,
            25.2,
            -65,
            "Carbon dioxide",
            Some(1.02595676),
        ),
        599 => (1898.125, 24.79, 3.1, -110, "Hydrogen, helium", None),
        699 => (568.317, 10.44, 26.7, -140, "Hydrogen, helium", None),
        799 => (86.8099, 8.87, 97.8, -195, "Hydrogen, helium, methane", None),
        899 => (
            102.4092,
            11.15,
            28.3,
            -200,
            "Hydrogen, helium, methane",
            None,
        ),
        _ => return None,
    };
    Some(Properties {
        mass,
        gravity,
        tilt,
        temperature,
        atmosphere,
        rocky_spin_days,
    })
}

fn description(id: Id) -> (&'static str, &'static str) {
    match id {
        199 => (
            "Rocky planet",
            "Mercury turns three times in two trips around the Sun. At most places on the surface, two Mercury years pass between sunrises.",
        ),
        299 => (
            "Rocky planet",
            "Venus spins backward so slowly that one turn takes longer than its year. Watch the daylight move across the surface from west to east.",
        ),
        EARTH => (
            "Rocky planet",
            "Turn on day and night and compare June with December. The tilt of Earth’s axis shifts the boundary of daylight across the poles.",
        ),
        499 => (
            "Rocky planet",
            "A Martian solar day, or sol, lasts about 40 minutes longer than ours. Mars has a tilt much like Earth’s, but its seasons last nearly twice as long on average.",
        ),
        599 => (
            "Gas giant",
            "Look for the Great Red Spot south of the equator. Compare 1979 with 2024 to see how much the storm has shrunk in the cloud model.",
        ),
        699 => (
            "Gas giant",
            "Look down on the north pole to find a six-sided jet stream circling a storm. Compare it with the round vortex at the south pole.",
        ),
        799 => (
            "Ice giant",
            "Uranus spins on its side. Compare 1986 with 2028 to see the opposite poles face the Sun. Each season lasts about 21 Earth years.",
        ),
        899 => (
            "Ice giant",
            "In August 1989, look south of the equator for the modeled Great Dark Spot seen by Voyager 2. By 2019 a different dark storm was visible in the north.",
        ),
        2_000_001 => (
            "Dwarf planet",
            "Ceres orbits in the main asteroid belt. Compare its distance from the Sun with those of Mars and Jupiter.",
        ),
        999 => (
            "Dwarf planet",
            "Pluto’s elongated orbit sometimes brings it closer to the Sun than Neptune. Pluto completes two orbits for every three of Neptune’s.",
        ),
        2_090_482 => (
            "Dwarf planet candidate",
            "Orcus completes two orbits for every three of Neptune. Its faint brightness changes leave the rotation period uncertain.",
        ),
        2_050_000 => (
            "Dwarf planet candidate",
            "When Quaoar passes in front of a star, brief dips in starlight reveal two narrow rings far above its surface.",
        ),
        2_225_088 => (
            "Dwarf planet candidate",
            "Gonggong takes nearly two Earth days to rotate. Its tilted orbit carries it from just beyond Neptune to about three times that distance from the Sun.",
        ),
        2_090_377 => (
            "Dwarf planet candidate",
            "Even at its closest approach, Sedna stays more than twice as far from the Sun as Neptune. Its long orbit takes it beyond 1,000 AU.",
        ),
        2_136_108 => (
            "Dwarf planet",
            "Haumea spins in under four hours. Its three estimated diameters are 2,322, 1,704 and 1,026 km. The model uses an illustrative starting longitude.",
        ),
        2_136_472 => (
            "Dwarf planet",
            "Makemake moves slowly through the Kuiper belt. One orbit takes more than three centuries.",
        ),
        2_136_199 => (
            "Dwarf planet",
            "Eris travels far above and below the plane of the planets. Its distance from the Sun more than doubles over the course of its orbit.",
        ),
        _ => (
            "Dwarf planet",
            "Follow the distance marker as this world moves around the Sun.",
        ),
    }
}

fn duration(hours: f64) -> String {
    if hours >= 48. {
        return format!("{:.2} d", hours / 24.);
    }
    let minutes = (hours * 60.).round() as u64;
    format!("{} h {:02} min", minutes / 60, minutes % 60)
}

impl PlanetGuide {
    pub fn new(id: Id) -> Option<Self> {
        let body = solar::body(id)?;
        if !matches!(body.kind(), Kind::Planet | Kind::DwarfPlanet) {
            return None;
        }
        let orbit = body.orbit?;
        let (class, text) = description(id);
        let year = if orbit.6 < 1000. {
            format!("{:.2} d", orbit.6)
        } else {
            format!("{:.2} yr", orbit.6 / 365.25)
        };
        let mut rows = vec![
            ("Orbital period", year),
            ("Mean radius", format!("{} km", body.radius?)),
        ];
        let hours = solar::mean_day_hours(body)?;
        if let Some(p) = properties(id) {
            let spin = p.rocky_spin_days.map_or(hours, |days| days * 24.);
            let rotation = if p.tilt > 90. {
                format!("{} · retrograde", duration(spin))
            } else {
                duration(spin)
            };
            rows.push(("Rotation", rotation));
            if p.rocky_spin_days.is_some() {
                rows.push(("Solar day", duration(hours)));
            }
            let temp = if p.rocky_spin_days.is_some() {
                "Surface temp."
            } else {
                "Temp. at 1 bar"
            };
            rows.extend([
                ("Axial tilt", format!("{}°", p.tilt)),
                ("Mass", format!("{:.3} × Earth", p.mass / EARTH_MASS)),
                ("Equatorial gravity", format!("{:.2} m/s²", p.gravity)),
                (temp, format!("{} °C", p.temperature)),
                ("Atmosphere", p.atmosphere.into()),
            ]);
        } else {
            rows.push(("Rotation", duration(hours)));
        }
        rows.push(("Moons in viewer", solar::satellites(id).count().to_string()));
        let mut info = Info {
            title: body.name.into(),
            subtitle: class.into(),
            text: text.into(),
            rows,
            credit: "NASA · JPL   /   Earth time units\nDistances use approximate orbits.".into(),
            ..Default::default()
        };
        if let Some(d) = solar::surface::dwarf(id) {
            info.subtitle.push_str("   ·   Modeled surface");
            info.text.push_str("\n\n");
            info.text.push_str(d.evidence);
            info.rows
                .push(("Geometric albedo", format!("≈ {:.2}", d.albedo)));
            info.credit = format!(
                "JPL orbit · {}\nTerrain and local colors are illustrative.",
                d.credit
            );
            if body.dwarf_candidate {
                info.credit.push_str(" Size and rotation are estimates.");
            }
        }
        Some(Self { body, orbit, info })
    }

    pub fn show(&self, ctx: &egui::Context, rect: egui::Rect, time: DateTime<Utc>) {
        self.info.show(
            ctx,
            rect,
            |ui| {
                ui.label(
                    egui::RichText::new(format!("Modeled · {}", time.format("%-d %b %Y")))
                        .color(self.body.color())
                        .strong(),
                );
                self.observing_geometry(ui, solar::scene_day(time));
                ui.add_space(8.);
                ui.label(
                    egui::RichText::new("Reference values")
                        .color(self.body.color())
                        .strong(),
                );
            },
            |_| {},
        );
    }

    fn observing_geometry(&self, ui: &mut Ui, day: f64) {
        let position = self.body.at(day);
        let length = |[x, y, z]: [f64; 3]| (x * x + y * y + z * z).sqrt();
        let radius = length(position);
        row(ui, "From Sun", &format!("{radius:.3} AU"));
        self.orbit_range(ui, radius);
        let (label, distance) = if self.body.id == EARTH {
            ("Sunlight travel", radius)
        } else {
            let Some(earth) = solar::body(EARTH) else {
                return;
            };
            let earth = earth.at(day);
            let distance = length(std::array::from_fn(|i| position[i] - earth[i]));
            row(ui, "From Earth", &format!("{distance:.3} AU"));
            ("Light to Earth", distance)
        };
        let seconds = (distance * solar::AU_KM / 299_792.458).round() as u64;
        let travel = if seconds < 3600 {
            format!("{} min {:02} s", seconds / 60, seconds % 60)
        } else {
            duration(seconds as f64 / 3600.)
        };
        row(ui, label, &travel);
        if self.body.kind() == Kind::Planet {
            let sun = self
                .body
                .surface_axes(day)
                .to_surface(position.map(|x| -x / radius));
            let latitude = sun[2].clamp(-1., 1.).asin().to_degrees();
            let hemisphere = if latitude < 0. { "S" } else { "N" };
            row(
                ui,
                "Sun overhead",
                &format!("{:.1}° {hemisphere}", latitude.abs()),
            );
        }
    }

    fn orbit_range(&self, ui: &mut Ui, radius: f64) {
        let (a, e) = (self.orbit.0, self.orbit.1);
        let near = a * (1. - e);
        let far = a * (1. + e);
        let fraction = egui::remap_clamp(radius, near..=far, 0.0..=1.0) as f32;
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 31.), egui::Sense::hover());
        let painter = ui.painter();
        let line = rect.shrink(5.);
        let start = line.left_top();
        let end = line.right_top();
        let marker = start.lerp(end, fraction);
        painter.line_segment([start, end], Stroke::new(2., MUTED.gamma_multiply(0.4)));
        painter.line_segment([start, marker], Stroke::new(2., self.body.color()));
        painter.circle_filled(marker, 4., self.body.color());
        for (point, align, value) in [
            (rect.left_bottom(), Align2::LEFT_BOTTOM, near),
            (rect.right_bottom(), Align2::RIGHT_BOTTOM, far),
        ] {
            painter.text(
                point,
                align,
                format!("{value:.3} AU"),
                FontId::proportional(11.),
                MUTED,
            );
        }
        response.on_hover_text("Distance from the Sun, from closest (perihelion) to farthest (aphelion). One astronomical unit (AU) is about 150 million km.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn guides_cover_the_solar_catalog_without_claiming_surfaces_for_giants() {
        for body in solar::bodies() {
            let guide = PlanetGuide::new(body.id);
            if body.parent != Some(solar::SUN) {
                assert!(guide.is_none(), "{}", body.name);
                continue;
            }
            let info = guide.unwrap().info;
            assert_eq!(info.title, body.name);
            let has = |key| info.rows.iter().any(|(label, _)| *label == key);
            assert!(has("Rotation") && has("Mean radius") && has("Orbital period"));
            if body.kind() == Kind::Planet {
                assert!(has("Mass") && has("Atmosphere") && has("Equatorial gravity"));
                let rocky = body.id < 599;
                assert_eq!(has("Surface temp."), rocky);
                assert_eq!(has("Solar day"), rocky);
                assert_eq!(has("Temp. at 1 bar"), !rocky);
            }
        }
    }

    #[test]
    fn unmapped_dwarfs_explain_surface_evidence_in_the_guide() {
        for body in solar::bodies()
            .iter()
            .filter(|b| b.kind() == Kind::DwarfPlanet)
        {
            let info = PlanetGuide::new(body.id).unwrap().info;
            let unmapped = !matches!(body.id, 999 | 2_000_001);
            assert_eq!(info.subtitle.contains("Modeled surface"), unmapped);
            assert_eq!(
                info.rows.iter().any(|(k, _)| *k == "Geometric albedo"),
                unmapped
            );
        }
    }

    #[test]
    fn earth_guide_follows_the_timeline_between_solstices() {
        let earth = PlanetGuide::new(EARTH).unwrap();
        let mut harness = Harness::builder()
            .with_size(vec2(1200., 1000.))
            .build_ui_state(
                |ui, time| earth.show(ui.ctx(), ui.clip_rect(), *time),
                "2024-06-21T00:00:00Z".parse().unwrap(),
            );
        harness.run();
        harness.get_by_label("Sunlight travel");
        harness.get_by_label("23.4° N");
        harness.get_by_label("8 min 27 s");
        assert!(harness.query_by_label("From Earth").is_none());
        *harness.state_mut() = "2024-12-21T00:00:00Z".parse().unwrap();
        harness.run();
        harness.get_by_label("23.4° S");
        harness.get_by_label("8 min 11 s");
    }

    #[test]
    fn compact_guide_scrolls_inside_its_canvas() {
        let guide = PlanetGuide::new(299).unwrap();
        let time = DateTime::UNIX_EPOCH;
        let mut harness = Harness::builder()
            .with_size(vec2(740., 400.))
            .build_ui(|ui| {
                let mut canvas = ui.clip_rect();
                canvas.set_bottom(340.);
                guide.show(ui.ctx(), canvas, time);
            });
        harness.run();
        let title = harness.get_by_label("Venus").rect();
        assert!(title.left() < 70. && title.top() > 0.);
        harness.get_by_label("Moons in viewer").scroll_to_me();
        harness.run();
        let last = harness.get_by_label("Moons in viewer").rect();
        assert!(last.top() > 0. && last.bottom() <= 340., "{last:?}");
    }
}
