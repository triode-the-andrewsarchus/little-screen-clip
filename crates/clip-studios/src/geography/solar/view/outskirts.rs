//! Scale and orientation cues beyond the planetary chart.
use super::super::missions::{MISSIONS, Mission};
use super::*;
use sky::cosmos::AU_PER_PC;

pub(super) fn paint(
    painter: &egui::Painter,
    response: &egui::Response,
    sky: &world::Backdrop,
    mut projection: Projection,
    range: Option<f32>,
    oort: bool,
    tracks: Option<&clip_geography::solar::missions::Tracks>,
) -> Option<&'static Mission> {
    let range = range?;
    let mut hovered = None;
    let rect = painter.clip_rect();
    let view = sky.star_view(rect);
    let au = f64::from(range) * AU_PER_PC;
    projection.scale = f64::from(view.focal) / au;
    orbit_scale_bar(painter, rect, projection.scale);
    let offset = view.offset(sky.sun_ray()?)?;
    let sun = rect.center() + offset;
    let distance = f64::from(sky.distance_pc()) * AU_PER_PC;
    projection.center = [f64::from(sun.x), f64::from(sun.y)];
    if distance < 3000. && au > 40. {
        hovered = heliopause(painter, response, sky, projection, sun, distance, tracks);
    }
    if oort && (1500.0..900000.).contains(&distance) && au > 1000. {
        let fade = ((distance - 1500.) / 5000.).min(1.) * (1. - distance / 900000.);
        cloud(painter, projection, fade as f32);
    }
    if distance > 1800. {
        painter.circle_stroke(sun, 5., Stroke::new(1., Color32::from_rgb(244, 210, 146)));
        painter.text(
            sun + vec2(8., 0.),
            egui::Align2::LEFT_CENTER,
            if sky.distance_pc() >= 8e6 {
                "Sol · Local Group"
            } else {
                "Sol"
            },
            FontId::proportional(12.),
            Color32::from_rgb(255, 223, 168),
        );
    }
    hovered
}

fn heliopause(
    painter: &egui::Painter,
    response: &egui::Response,
    sky: &world::Backdrop,
    projection: Projection,
    sun: Pos2,
    distance: f64,
    tracks: Option<&clip_geography::solar::missions::Tracks>,
) -> Option<&'static Mission> {
    let mut guides = painter.clone();
    guides.multiply_opacity(((3000. - distance) / 1800.).min(1.) as f32);
    let radius = (120. * projection.scale) as f32;
    guides.circle_stroke(
        sun,
        radius,
        Stroke::new(1., Color32::from_rgb(71, 124, 156)),
    );
    let label = |p, text: &str| {
        guides.text(
            p,
            egui::Align2::LEFT_CENTER,
            text,
            FontId::proportional(12.),
            Color32::from_rgb(156, 206, 228),
        )
    };
    let ring_label = label(sun + vec2(radius + 5., 0.), "Heliopause · model");
    if let Some(tracks) = tracks.filter(|t| !t.is_empty()) {
        let chart = probes::Chart {
            tracks,
            projection,
            day: sky.day,
            center: SUN,
            distant: true,
            show_hubble: false,
        };
        return chart.paint(&guides, response, &[], &mut vec![ring_label], None);
    }
    let catalog = sky.assets.as_ref()?.star_catalog()?;
    let mut hovered = None;
    for (index, code) in [-31, -32].into_iter().enumerate() {
        let Some(point) = catalog.deep.volume.voyager(index, sky.day) else {
            continue;
        };
        let mission = MISSIONS.iter().find(|m| m.code == code)?;
        let p = projection.project(point).0;
        let bounds = label(p + vec2(6., 0.), mission.name)
            .union(Rect::from_center_size(p, Vec2::splat(12.)));
        let active = response
            .hover_pos()
            .is_some_and(|pos| bounds.expand(3.).contains(pos));
        if active {
            hovered = Some(mission);
        }
        guides.circle_filled(p, if active { 4. } else { 2.6 }, Color32::WHITE);
    }
    hovered
}

pub(super) fn galaxy_labels(
    painter: &egui::Painter,
    response: &egui::Response,
    sky: &world::Backdrop,
) -> Option<Sight> {
    if sky.distance_pc() < 40_000. {
        return None;
    }
    let catalog = sky.assets.as_ref()?.star_catalog()?;
    if sky.distance_pc() >= 8e6 {
        if !catalog.deep.volume.web.is_empty() {
            survey_labels(painter, sky);
        }
        return None;
    }
    let view = sky.star_view(response.rect);
    let center = response.rect.center();
    let mut occupied = Vec::new();
    if let Some(offset) = view.offset(sky.sun_ray()?) {
        occupied.push(Rect::from_center_size(
            center + offset + vec2(12., 0.),
            vec2(44., 24.),
        ));
    }
    let mut hit = None;
    for object in &catalog.deep.objects {
        let Some(g) = &object.galaxy else { continue };
        if !g.primary
            && !object
                .names
                .iter()
                .any(|s| matches!(s.as_str(), "M31" | "M33" | "SMC" | "LMC"))
        {
            continue;
        }
        let ray = sky.object_ray(object);
        let Some(offset) = view.offset(ray) else {
            continue;
        };
        let point = center + offset;
        if !response.rect.contains(point) {
            continue;
        }
        let [x, y, z] = ray;
        let size = (g.radius * view.focal / (object.pc * x.hypot(y).hypot(z))).clamp(3., 22.);
        let label = paint_label(
            painter,
            point,
            size,
            &object.names[0],
            Color32::from_rgb(173, 203, 239),
            &mut occupied,
        );
        if label
            .zip(response.hover_pos())
            .is_some_and(|(r, p)| r.contains(p))
        {
            response.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            hit = Some(Sight::deep(object));
        }
    }
    hit
}

fn cloud(painter: &egui::Painter, projection: Projection, fade: f32) {
    static CLOUD: LazyLock<Vec<[f64; 3]>> = LazyLock::new(|| {
        (1..5200)
            .map(|i| {
                let r = 2000. * 50_f64.powf(noise(i * 3));
                let z = noise(i * 3 + 1) * 2. - 1.;
                let (s, c) = (noise(i * 3 + 2) * TAU).sin_cos();
                let xy = r * (1. - z * z).sqrt();
                [xy * c, xy * s, z * r * (r / 18000.).min(1.)]
            })
            .collect()
    });
    let mut mesh = egui::Mesh::default();
    let color = Color32::from_rgba_unmultiplied(163, 197, 236, (fade * 93.) as u8);
    for &point in CLOUD.iter() {
        let p = projection.project(point).0;
        if painter.clip_rect().contains(p) {
            mesh.add_colored_rect(Rect::from_center_size(p, Vec2::splat(1.25)), color);
        }
    }
    painter.add(mesh);
    painter.text(
        painter.clip_rect().center_bottom() - vec2(0., 65.),
        egui::Align2::CENTER_BOTTOM,
        "Oort Cloud · modeled population",
        FontId::proportional(13.),
        Color32::LIGHT_GRAY.gamma_multiply(fade),
    );
}

/// At survey distances the catalog is static. Use the clock strip to
/// distinguish the two overlapping surveys and the SDSS footprint.
pub(super) fn survey_key(ui: &mut egui::Ui, rect: Rect, range: f32, web: Option<bool>) {
    let installed = web.is_some();
    let modeled = web == Some(true);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 5., ui.visuals().panel_fill);
    let title = if range < 35e6 {
        "Local volume"
    } else if range < 230e6 {
        "Laniakea region"
    } else {
        "Cosmic web"
    };
    let caption = if !installed {
        "Open Assets & Licenses → Astronomy to download Laniakea and the cosmic web."
    } else if range < 55e6 {
        "Nearby galaxies and groups · Redshift distances are approximate."
    } else if modeled {
        "Blue traces Sloan data. Violet filaments outside the survey are simulated."
    } else if range < 230e6 {
        "The surrounding superclusters overlap this view. Laniakea’s boundary is uncertain."
    } else {
        "The blue cone marks Sloan’s coverage. The web continues beyond it."
    };
    let left = rect.left_center() + vec2(12., 0.);
    painter.text(
        left - vec2(0., 11.),
        egui::Align2::LEFT_CENTER,
        title,
        FontId::proportional(14.),
        ui.visuals().strong_text_color(),
    );
    painter.text(
        left + vec2(0., 11.),
        egui::Align2::LEFT_CENTER,
        caption,
        FontId::proportional(11.),
        ui.visuals().text_color(),
    );
    if installed && rect.width() > 690. {
        let mut x = rect.right() - 12.;
        for (label, color) in [
            ("Modeled filaments", Color32::from_rgb(191, 153, 255)),
            ("SDSS filaments", Color32::from_rgb(130, 183, 255)),
            ("Cosmicflows-4 groups", Color32::from_rgb(254, 193, 125)),
            ("2MRS galaxies", Color32::from_rgb(224, 229, 241)),
        ] {
            if (range < 55e6 && label.ends_with("filaments"))
                || (label == "Modeled filaments" && !modeled)
            {
                continue;
            }
            let r = painter.text(
                pos2(x, left.y - 11.),
                egui::Align2::RIGHT_CENTER,
                label,
                FontId::proportional(11.),
                color,
            );
            painter.circle_filled(r.left_center() - vec2(7., 0.), 3., color);
            x = r.left() - 24.;
        }
    }
}

// Approximate positions for orientation only. The named clusters are
// landmarks across this volume, not a list of members of Laniakea.
fn survey_labels(painter: &egui::Painter, sky: &world::Backdrop) {
    let Some(eye) = sky.star_eye else { return };
    let rect = painter.clip_rect();
    let view = sky.star_view(rect);
    let mut occupied = Vec::new();
    if let Some(offset) = view.offset(eye.map(|v| -v)) {
        occupied.push(Rect::from_center_size(
            rect.center() + offset + vec2(50., 0.),
            vec2(130., 28.),
        ));
    }
    let range = sky.distance_pc() / 1e6;
    for (name, ra, dec, mpc) in [
        ("Virgo Cluster", 187.71_f32, 12.39_f32, 16.5),
        ("Fornax Cluster", 54.62, -35.45, 20.),
        ("Norma Cluster", 243.80, -61.05, 63.1),
        ("Perseus Cluster", 49.61, 41.50, 67.5),
        ("Coma Cluster", 194.76, 27.93, 92.9),
        ("Shapley concentration", 202.12, -31.77, 180.9),
    ] {
        if range < mpc * 0.85 || range > mpc * 14. {
            continue;
        }
        let (s, c) = ra.to_radians().sin_cos();
        let (z, r) = dec.to_radians().sin_cos();
        let dir = [c * r, s * r, z];
        let Some(offset) = view.offset(std::array::from_fn(|i| dir[i] * mpc - eye[i] / 1e6)) else {
            continue;
        };
        let p = rect.center() + offset;
        if !rect.contains(p) {
            continue;
        }
        let tint = Color32::from_rgb(199, 216, 243);
        if paint_label(painter, p, 4., name, tint, &mut occupied).is_some() {
            painter.circle_stroke(p, 4., Stroke::new(1., tint));
        }
    }
}
