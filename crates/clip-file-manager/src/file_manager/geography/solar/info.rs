//! A left-hand field guide, shared by planets, the Sun and selected sky objects.
pub(super) mod planet;
use super::super::{
    finder,
    sky::{self, catalog::Star, profiles::Library},
};
use egui::{self, Color32, Rect, RichText, Stroke, Vec2, pos2};

const MUTED: Color32 = Color32::from_rgb(164, 181, 202);
const BRIGHT: Color32 = Color32::from_rgb(240, 245, 252);

#[derive(Default)]
pub(super) struct Panel {
    pub(super) info: Option<Info>,
}

#[derive(Default)]
pub(super) struct Info {
    pub title: String,
    pub subtitle: String,
    pub text: String,
    pub rows: Vec<(&'static str, String)>,
    pub credit: String,
    pub(super) strip: Option<(String, Vec<u8>)>,
}

impl Panel {
    pub fn deep(
        &mut self,
        ctx: &egui::Context,
        rect: Rect,
        object: &sky::deep_sky::Object,
        library: &Library,
    ) -> Option<&'static str> {
        let info = self
            .info
            .get_or_insert_with(|| super::deep_info::entry(object, library));
        let mut selected = None;
        info.show(
            ctx,
            rect,
            |ui| {
                let links: &[&str] = match object.names[0].as_str() {
                    "Milky Way" => &["Sagittarius A*"],
                    "Crab Nebula" => &["Crab Nebula · 3D"],
                    "Carina Nebula" | "Carina core" | "Keyhole Nebula" | "Finger of God" => &[
                        "Carina Nebula",
                        "Carina core",
                        "Keyhole Nebula",
                        "Finger of God",
                    ],
                    "Eagle Nebula" | "Pillars of Creation" => {
                        &["Eagle Nebula", "Pillars of Creation"]
                    }
                    "Omega Nebula" | "Omega Nebula front" => {
                        &["Omega Nebula", "Omega Nebula front"]
                    }
                    _ => return,
                };
                ui.horizontal_wrapped(|ui| {
                    for &name in links {
                        if name != object.names[0] && ui.button(name).clicked() {
                            selected = Some(name);
                        }
                    }
                });
            },
            |_| {},
        );
        selected
    }

    pub fn binary(
        &mut self,
        ctx: &egui::Context,
        rect: Rect,
        pair: &'static sky::binary::Pair,
        controls: impl FnOnce(&mut egui::Ui),
    ) {
        let info = self.info.get_or_insert_with(|| {
            let [a, b] = pair.components;
            let scale = pair.axis_au;
            let unit = if pair.period > 365.25 {
                format!("{:.2} years", pair.period / 365.25)
            } else {
                format!("{:.6} days", pair.period)
            };
            let range = |multiplier| format!("{:.4} AU", scale * multiplier);
            Info {
                title: pair.name.into(),
                subtitle: format!("Binary system   ·   {}   /   {}", a.class, b.class),
                text: pair.note.into(),
                rows: vec![
                    ("From Earth", quantity(Some(pair.distance * 3.26156), "ly")),
                    ("Orbital period", unit),
                    ("Closest separation", range(1. - pair.eccentricity)),
                    ("Widest separation", range(1. + pair.eccentricity)),
                    ("Mass A / B", format!("{:.3} / {:.3} M☉", a.mass, b.mass)),
                    (
                        "Temperature A / B",
                        format!("{:.0} / {:.0} K", a.temperature, b.temperature),
                    ),
                ],
                credit: format!(
                    "{}
Modeled two-body orbit · unresolved disks enlarged for visibility
Middle-drag to orbit · click a star to approach",
                    pair.source
                ),
                ..Default::default()
            }
        });
        info.show(ctx, rect, controls, |_| {});
    }

    pub fn star(
        &mut self,
        ctx: &egui::Context,
        rect: Rect,
        star: Option<&Star>,
        assets: Option<&sky::Assets>,
        extra: impl FnOnce(&mut egui::Ui),
    ) {
        let fallback;
        let info = if let Some(assets) = assets {
            self.info
                .get_or_insert_with(|| Info::star(star, &assets.profiles))
        } else {
            // Show the available facts while the optional sky library loads.
            fallback = Info::star(star, &Library::default());
            &fallback
        };
        if star.is_some_and(|s| s.hip == Some(91262)) {
            info.show(ctx, rect, extra, |_| {});
        } else {
            info.show(ctx, rect, |_| {}, extra);
        }
    }
}

pub(super) fn quantity(value: Option<f32>, unit: &str) -> String {
    let Some(n) = value.filter(|v| v.is_finite() && *v > 0.) else {
        return "—".into();
    };
    let number = if n >= 100. {
        format!("{n:.0}")
    } else if n < 0.01 {
        format!("{n:.2e}")
    } else {
        format!("{n:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    };
    format!("{number} {unit}")
}

fn variable(code: &str) -> &str {
    match code {
        "" => "—",
        "DCEP" | "DCEPS" => "Classical Cepheid",
        "DSCT" => "δ Scuti",
        "M" => "Mira",
        "L" => "Slow irregular",
        "EA" => "Algol eclipsing",
        "RRAB" | "RRC" => "RR Lyrae",
        "SR" | "SRB" | "SRC" => "Semiregular",
        other => other,
    }
}

fn description(star: &Star) -> String {
    if let Some(focus) = star.binary {
        return focus.pair.note.into();
    }
    match star.hip {
        Some(91262) => "We see Vega almost pole-on. Its rapid spin stretches the equator, where the surface is about 1,160 K cooler than at the poles.".into(),
        Some(32349) => "Sirius A shares its orbit with a white dwarf. Astronomers inferred the companion from the motion of the bright star before anyone could see it.".into(),
        Some(3419) => "Diphda, also called Beta Ceti, is a giant with a strong magnetic field. Its composition suggests helium is already burning in its core.".into(),
        Some(11767) => "Polaris is a pulsating star. Tracking its companion over decades has allowed astronomers to weigh the North Star.".into(),
        Some(27989) => "Betelgeuse is a red supergiant. Its pulsations help astronomers estimate its size and probe the layers beneath its surface.".into(),
        _ => {
            let visibility = if star.magnitude < 6.0 {
                "Within naked-eye range under dark skies"
            } else {
                "A faint target from Earth"
            };
            let time = star.distance_parsecs.map(|d| {
                let duration = quantity(Some(d * 3.26156), "years");
                format!(" Its light takes about {duration} to reach us.")
            }).unwrap_or_default();
            format!("{visibility} at apparent magnitude {:.2}.{time}", star.magnitude)
        }
    }
}

impl Info {
    fn star(star: Option<&Star>, library: &Library) -> Self {
        let mut info = if let Some(star) = star {
            let p = library.properties(star);
            let constellation = library
                .constellation(star.direction)
                .map(finder::constellation_name)
                .unwrap_or("—");
            let age = if p.age_gyr.is_some_and(|v| v < 1.) {
                quantity(p.age_gyr.map(|v| v * 1000.), "Myr")
            } else {
                quantity(p.age_gyr, "Gyr")
            };
            let hip = star.hip.map(|id| format!("HIP {id}"));
            let hr = star.hr.map(|id| format!("Yale HR {id}"));
            let subtitle = [
                Some(star.spectral_type.as_ref()),
                hip.as_deref(),
                hr.as_deref(),
            ]
            .into_iter()
            .flatten()
            .filter(|v| !v.is_empty() && *v != star.name.as_ref())
            .collect::<Vec<_>>()
            .join("   ·   ");
            let source = match (p.source, star.gaia_id) {
                ("", Some(_)) if star.parallax_mas.is_none() && star.distance_parsecs.is_some() => {
                    "Gaia DR3 · cluster distance or nearby parallax"
                }
                ("", Some(_)) => "Gaia DR3 photometry",
                ("", None) => "HYG photometry",
                (label, _) => label,
            };
            Self {
                title: star.name.to_string(),
                subtitle,
                text: description(star),
                rows: vec![
                    ("Constellation", constellation.into()),
                    (
                        "From Earth",
                        quantity(star.distance_parsecs.map(|pc| pc * 3.26156), "ly"),
                    ),
                    ("Mass", quantity(p.mass, "× Sun")),
                    ("Radius", quantity(p.radius, "× Sun")),
                    ("Luminosity", quantity(p.luminosity, "× Sun")),
                    ("Temperature", quantity(p.temperature, "K")),
                    ("Variable type", variable(p.variable).into()),
                    ("Age", age),
                ],
                credit: format!(
                    "Estimates · {source}\nVariability · Hipparcos   /   — unavailable"
                ),
                ..Default::default()
            }
        } else {
            Self {
                title: "Sol".into(),
                subtitle: "G2 V   ·   The Sun".into(),
                text: "Sunlight takes about eight minutes to reach Earth. The changing pattern of sunspots traces a magnetic cycle that lasts roughly eleven years.".into(),
                rows: vec![
                    ("From Earth", "1 AU · mean".into()),
                    ("Mass", "1 × Sun".into()),
                    ("Radius", "1 × Sun".into()),
                    ("Luminosity", "1 × Sun".into()),
                    ("Temperature", "5,772 K".into()),
                    ("Activity cycle", "≈ 11 years".into()),
                    ("Age", "≈ 4.6 Gyr".into()),
                ],
                credit: "NASA Solar System Exploration · IAU".into(),
                ..Default::default()
            }
        };
        if let Some(star) = star {
            if star.hip == Some(91262) {
                info.rows.extend([
                    ("Pole / equator", "10,070 / 8,910 K".into()),
                    ("Polar radius", "2.418 × Sun".into()),
                    ("Equator radius", "2.726 × Sun".into()),
                    ("Debris belt", "80–170 AU".into()),
                ]);
                info.credit
                    .push_str("\nDebris profile · Su et al. (2024), JWST/MIRI");
            }
            if star.binary.is_none()
                && let Some(curve) = star.hip.and_then(|id| library.periodic.get(&id))
            {
                info.rows
                    .push(("Period", format!("{:.5} days", curve.days)));
                info.rows.push((
                    "Hipparcos range",
                    format!("{:.2} – {:.2} mag", curve.bright, curve.faint),
                ));
            }
            if let Some(years) = sky::profiles::activity_period(star.hip) {
                info.rows
                    .push(("Activity cycle", format!("≈ {years} yr · modeled")));
            }
            info.catalog_details(star);
        }
        info.strip = library
            .spectrum(star)
            .filter(|(_, v)| v.len() == 401)
            .map(|(label, values)| (label, values.to_vec()));
        info
    }

    fn catalog_details(&mut self, star: &Star) {
        let band = if star.gaia_id.is_some() {
            "Gaia G"
        } else {
            "Visual magnitude"
        };
        self.rows.push((band, format!("{:.2}", star.magnitude)));
        if let Some(index) = star.color_index {
            self.rows.push(("B−V", format!("{index:+.2}")));
        }
        if let Some(color) = star.gaia_color {
            self.rows.push(("Gaia BP−RP", format!("{color:+.2}")));
        }
        if let Some(parallax) = star.parallax_mas {
            self.rows
                .push(("Gaia parallax", format!("{parallax:+.2} mas")));
        }
        if let [Some(ra), Some(dec)] = star.proper_motion_mas_yr {
            self.rows
                .push(("Proper motion", format!("{ra:+.1}, {dec:+.1} mas/yr")));
        }
        if star.binary.is_none()
            && let Some(radius) = star.estimated_radius_parsecs()
        {
            self.credit.push_str(&format!(
                "\nModeled photosphere · photometric radius ≈ {:.2} × Sun",
                radius / 2.2546e-8
            ));
        }
        if star.distance_parsecs.is_some() {
            self.credit
                .push_str("\nMiddle-drag to orbit · Shift-middle-drag to pan · Scroll to approach");
        }
        self.credit.push_str("\nEsc to return to the Solar System");
    }

    pub(super) fn show(
        &self,
        ctx: &egui::Context,
        canvas: Rect,
        before_table: impl FnOnce(&mut egui::Ui),
        extra: impl FnOnce(&mut egui::Ui),
    ) {
        let bounds = canvas.shrink(12.);
        if bounds.width() < 180. || bounds.height() < 90. {
            return;
        }
        let width = (bounds.width() * 0.29)
            .clamp(228., 342.)
            .min(bounds.width());
        egui::Area::new(egui::Id::unique(("sky-field-guide", &self.title)))
            .movable(false)
            .constrain_to(bounds)
            .pivot(egui::Align2::LEFT_CENTER)
            .fixed_pos(bounds.left_center())
            .default_size(Vec2::new(width, bounds.height()))
            .show(ctx, |ui| {
                ui.set_clip_rect(bounds);
                ui.set_max_height(bounds.height());
                egui::Frame::new()
                    .fill(Color32::from_black_alpha(210))
                    .corner_radius(8.)
                    .stroke(Stroke::new(1., Color32::from_white_alpha(38)))
                    .inner_margin(16)
                    .show(ui, |ui| {
                        ui.set_width(width - 34.);
                        ui.visuals_mut().override_text_color = Some(BRIGHT);
                        egui::ScrollArea::vertical()
                            .id_salt("properties")
                            .max_height(bounds.height() - 34.)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(&self.title).strong().size(24.))
                                        .wrap(),
                                );
                                if !self.subtitle.is_empty() {
                                    ui.label(RichText::new(&self.subtitle).color(MUTED));
                                }
                                ui.add_space(7.);
                                ui.separator();
                                ui.add_space(5.);
                                ui.label(RichText::new(&self.text).size(14.));
                                ui.add_space(10.);
                                if let Some((label, values)) = &self.strip {
                                    spectrum(ui, label, values);
                                }
                                before_table(ui);
                                for (label, value) in &self.rows {
                                    row(ui, label, value);
                                }
                                ui.add_space(9.);
                                ui.label(RichText::new(&self.credit).color(MUTED).size(11.));
                                extra(ui);
                            });
                    });
            });
    }
}

fn row(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.separator();
    ui.columns(2, |columns| {
        columns[0].label(RichText::new(label).color(MUTED));
        columns[1].with_layout(egui::Layout::top_down(egui::Align::RIGHT), |ui| {
            ui.add(egui::Label::new(RichText::new(value).strong()).wrap());
        });
    });
}

// Narrow absorption features remain legible against a locally normalized continuum.
fn spectrum(ui: &mut egui::Ui, label: &str, flux: &[u8]) {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.), egui::Sense::hover());
    let mut mesh = egui::Mesh::default();
    for (i, &sample) in flux.iter().enumerate() {
        let local = flux[i.saturating_sub(10)..(i + 11).min(flux.len())]
            .iter()
            .copied()
            .max()
            .unwrap_or(1)
            .max(1);
        let power = (sample as f32 / local as f32).powf(3.) * (sample as f32 / 255.).powf(0.22);
        let x = rect.left() + rect.width() * i as f32 / 400.;
        let color =
            egui::epaint::Hsva::new((0.76 - i as f32 / 382.).max(0.), 0.87, power, 1.).into();
        mesh.colored_vertex(pos2(x, rect.top()), color);
        mesh.colored_vertex(pos2(x, rect.bottom()), color);
        let n = i as u32 * 2;
        if n > 0 {
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n, n - 1, n + 1);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
    if let Some(pos) = response.hover_pos() {
        let nm = 380. + 400. * (pos.x - rect.left()) / rect.width();
        response.on_hover_text(format!("{nm:.0} nm · contrast enhanced"));
    }
    ui.label(
        RichText::new(format!("{label} · 380–780 nm"))
            .color(MUTED)
            .size(11.),
    );
    ui.add_space(8.);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn constellation_value_stays_on_the_first_row_in_tall_views() {
        for (width, name) in [(1600., "Lyra"), (740., "Corona Australis")] {
            let mut data = Info::star(None, &Library::default());
            data.rows.insert(0, ("Constellation", name.into()));
            let mut harness = Harness::builder()
                .with_size(egui::vec2(width, 1200.))
                .build_ui(|ui| data.show(ui.ctx(), ui.clip_rect(), |_| {}, |_| {}));
            harness.run();
            let label = harness.get_by_label("Constellation").rect();
            let value = harness.get_by_label(name).rect();
            let next = harness.get_by_label("From Earth").rect();
            assert!(
                (label.top() - value.top()).abs() < 2.,
                "{label:?} {value:?}"
            );
            let gap = next.top() - label.bottom().max(value.bottom());
            assert!((0.0..24.0).contains(&gap), "{label:?} {value:?} {next:?}");
        }
    }

    #[test]
    fn guide_stays_visible_without_close_controls_in_a_short_viewport() {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(740., 360.))
            .build_ui_state(
                |ui, panel| panel.star(ui.ctx(), ui.clip_rect(), None, None, |_| {}),
                Panel::default(),
            );
        harness.run();
        harness.get_by_label("Sol");
        assert!(harness.query_by_label("×").is_none());
        assert!(harness.query_by_label("Show info").is_none());
    }

    #[test]
    fn guide_includes_astrometry_for_a_star_without_a_resolved_disk() {
        let star = sky::gaia::Source {
            source_id: 42,
            ra: 0.,
            dec: 0.,
            phot_g_mean_mag: 12.45,
            bp_rp: Some(0.95),
            parallax: Some(-0.2),
            parallax_error: Some(0.4),
            pmra: Some(1.5),
            pmdec: Some(-3.2),
            has_xp_sampled: true,
        }
        .star();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1300., 1000.))
            .build_ui_state(
                |ui, panel| panel.star(ui.ctx(), ui.clip_rect(), Some(&star), None, |_| {}),
                Panel::default(),
            );
        harness.run();
        for label in [
            "Gaia DR3 42",
            "12.45",
            "+0.95",
            "-0.20 mas",
            "+1.5, -3.2 mas/yr",
        ] {
            harness.get_by_label(label);
        }
        assert!(harness.query_by_label_contains("Middle-drag").is_none());
    }

    #[test]
    #[ignore = "installed stellar profile pack"]
    fn installed_stars_have_identified_spectra_and_constellations() {
        let dir = std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").unwrap();
        let assets = sky::Assets::load(std::path::Path::new(&dir)).unwrap();
        let stars = assets.star_catalog().unwrap();
        for (hip, name, source) in [
            (91262, "Lyra", "CALSPEC"),
            (3419, "Cetus", "Pickles"),
            (32349, "Canis Major", "CALSPEC"),
        ] {
            let star = stars.stars().find(|s| s.hip == Some(hip)).unwrap();
            let info = Info::star(Some(star), &assets.profiles);
            if hip == 91262 {
                assert!(info.subtitle.contains("HIP 91262"));
                assert!(info.subtitle.contains("Yale HR 7001"));
                assert!(info.rows.iter().any(|(label, _)| *label == "B−V"));
                assert!(info.credit.contains("Modeled photosphere"));
            }
            assert_eq!(info.rows[0].1, name);
            assert_ne!(info.rows[2].1, "—");
            assert!(info.strip.unwrap().0.starts_with(source));
        }
        assert!(Info::star(None, &assets.profiles).strip.is_some());
    }

    #[test]
    #[ignore = "installed HYG and Hipparcos periodic stars"]
    fn installed_binary_results_replace_unresolved_entries_and_load_periods() {
        let dir = std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").unwrap();
        let assets = sky::Assets::load(std::path::Path::new(&dir)).unwrap();
        let stars = assets.star_catalog().unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        for pair in sky::binary::PAIRS {
            let hits = finder::search(
                &pair.name.to_lowercase(),
                Some(stars),
                None,
                None,
                &[],
                &cancel,
            );
            for (hit, index) in hits[..3].iter().zip([None, Some(0), Some(1)]) {
                let finder::Target::CatalogStar(star) = &hit.target else {
                    panic!("{}", hit.label)
                };
                let focus = star.binary.unwrap();
                assert_eq!(focus.pair.name, pair.name);
                assert_eq!(focus.member, index);
            }
            assert_eq!(
                hits.iter()
                    .filter(|hit| hit.label.as_ref() == pair.name)
                    .count(),
                1
            );
        }
        let sirius_b = sky::binary::PAIRS[0].star(Some(1));
        assert_eq!(assets.profiles.properties(&sirius_b).radius, Some(0.008098));
        assert!(assets.profiles.spectrum(Some(&sirius_b)).is_none());
        assert!(assets.profiles.periodic.len() > 2600);
        assert_eq!(assets.profiles.periodic[&10826].days, 333.8);
        assert!(assets.profiles.periodic[&14576].eclipsing);
    }

    #[test]
    #[ignore = "installed deep sky packs"]
    fn find_frames_clusters_and_nebulae_with_their_guide() {
        let dir = std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").unwrap();
        let assets = sky::Assets::load(std::path::Path::new(&dir)).unwrap();
        let stars = assets.star_catalog().unwrap();
        assert!(stars.deep.member_ids.len() > 100_000);
        assert_eq!(stars.deep.atlas.as_ref().unwrap().size, [6144, 6144]);
        assert_eq!(
            stars
                .deep
                .objects
                .iter()
                .filter(|o| o.galaxy.is_none())
                .count(),
            83
        );
        for (query, name, constellation) in [
            ("m42", "Orion Nebula", "Orion"),
            ("keyhole", "Keyhole Nebula", "Carina"),
            ("finger of god", "Finger of God", "Carina"),
            ("pillars of creation", "Pillars of Creation", "Serpens"),
            ("horsehead", "Horsehead Nebula", "Orion"),
            ("m45", "Pleiades", "Taurus"),
            ("m13", "Hercules Cluster", "Hercules"),
            ("ngc 6720", "Ring Nebula", "Lyra"),
        ] {
            let hits = finder::search(
                query,
                Some(stars),
                None,
                None,
                &[],
                &std::sync::atomic::AtomicBool::new(false),
            );
            let sight = finder::Sight::from_hit(&hits[0]).unwrap();
            let object = sight.object.as_ref().unwrap();
            assert!(object.half_span() / sight.aperture() > 0.8);
            let info = super::super::deep_info::entry(object, &assets.profiles);
            assert_eq!(info.title, name);
            assert_eq!(info.rows[0].1, constellation);
            assert_ne!(info.rows[1].1, "—");
        }
    }
}
