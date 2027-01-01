use super::*;

const NAMES: [&str; 3] = ["sRGB", "Display P3", "Adobe RGB"];

pub(super) fn strip(
    ui: &Ui,
    rect: Rect,
    profile: &Profile,
    doc: &super::super::Report,
    c: WorkbenchColors,
) {
    if rect.width() < 48. || rect.height() < 20. {
        return;
    }
    let p = ui.painter_at(rect);
    let mut details = rect;
    let data = &profile.source;
    if data.primaries.is_some() {
        let (thumb, rest) = crate::file_manager::ui::split_image_strip(details);
        let side = thumb.width().min(thumb.height());
        gamut(
            &p,
            Rect::from_center_size(thumb.center(), vec2(side, side)),
            profile,
            0,
            c,
        );
        details = rest;
    }
    if data.curves.iter().any(Option::is_some) && details.width() >= 72. {
        let (plot, rest) = details
            .split_left_right_at_x(details.left() + (rect.height() * 2.2).min(details.width()));
        tone(&p, plot, profile, 0, c);
        details = rest;
    }
    if details.width() < 64. {
        return;
    }
    let summary = doc
        .rows
        .iter()
        .find(|r| r.name == "Description")
        .map_or("ICC profile", |r| r.value.as_str());
    let mut at = details.left_top() + vec2(10., 2.);
    for (text, color) in [(summary, c.link), (&doc.summary[..], c.text_primary)] {
        p.text(at, Align2::LEFT_TOP, text, FontId::proportional(13.), color);
        at.y += 20.;
    }
    let description = readout(profile, 0);
    p.text(
        at,
        Align2::LEFT_TOP,
        description,
        FontId::proportional(12.),
        c.text_secondary,
    );
}

fn readout(profile: &Profile, index: usize) -> String {
    let mut parts = Vec::new();
    if let Some(ratio) = profile.source.area_ratio(profile.references[index]) {
        parts.push(format!("xy area {:.1}% of {}", ratio * 100., NAMES[index]));
    }
    if let Some([x, y]) = profile.source.white {
        parts.push(format!("White xy {x:.3}, {y:.3}"));
    }
    if let Some(levels) = midpoint(&profile.source) {
        parts.push(format!("50% input → {levels}"));
    }
    parts.join("   ·   ")
}

fn midpoint(data: &ColorDiagram) -> Option<String> {
    let mut samples = data
        .curves
        .iter()
        .flatten()
        .map(|c| format!("{:.3}", c[32]))
        .collect::<Vec<_>>();
    samples.dedup();
    (!samples.is_empty()).then(|| samples.join(" / "))
}

pub(super) fn show(
    ui: &mut Ui,
    profile: &Profile,
    reference: &mut usize,
    height: f32,
    c: WorkbenchColors,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Compare with");
        for (i, name) in NAMES.iter().enumerate() {
            ui.selectable_value(reference, i, *name);
        }
        ui.weak("Dashed line shows the reference");
    });
    ui.label(readout(profile, *reference));
    let rect = area(ui, height);
    if rect.width() < 80. || rect.height() < 48. {
        return;
    }
    let p = ui.painter_at(rect);
    let (left, right) = rect.split_left_right_at_fraction(0.5);
    let plot = |r: Rect, title: &str| {
        p.text(
            r.center_top(),
            Align2::CENTER_TOP,
            title,
            FontId::proportional(13.),
            c.text_secondary,
        );
        let b = Rect::from_min_max(r.min + vec2(4., 21.), r.max - vec2(4., 0.));
        let side = b.width().min(b.height());
        Rect::from_center_size(b.center(), vec2(side, side))
    };
    gamut(
        &p,
        plot(left, "Gamut · ICC xy (PCS)"),
        profile,
        *reference,
        c,
    );
    tone(
        &p,
        plot(right, "Tone response · input → linear"),
        profile,
        *reference,
        c,
    );
}

fn gamut(p: &egui::Painter, r: Rect, profile: &Profile, index: usize, c: WorkbenchColors) {
    let Some(tri) = profile.source.primaries else {
        return unavailable(p, r, "No RGB matrix", c);
    };
    let p = p.with_clip_rect(r);
    let xy = |[x, y]: [f32; 2]| point(r, x / 0.86, y / 0.86);
    p.add(egui::Shape::mesh(locus(r)));
    let vertices = tri.map(xy);
    p.add(egui::Shape::closed_line(
        vertices.to_vec(),
        (2.5, Color32::BLACK),
    ));
    p.add(egui::Shape::closed_line(
        vertices.to_vec(),
        (1., Color32::WHITE),
    ));
    if let Some(reference) = profile.references[index].primaries {
        let [r, g, b] = reference.map(xy);
        p.extend(egui::Shape::dashed_line(
            &[r, g, b, r],
            (1., Color32::BLACK),
            4.,
            3.,
        ));
    }
    for (pos, color) in vertices.into_iter().zip(COLORS) {
        p.circle(pos, 3., color, (1., Color32::BLACK));
    }
    if let Some(white) = profile.source.white {
        p.circle(xy(white), 2.5, Color32::WHITE, (1., Color32::BLACK));
    }
}

// The optical bench tabulates the CIE 1931 observer at 10 nm intervals.
// End at 700 nm before rounding dominates the red tail. The mesh colors
// illustrate hue, with out-of-display colors clipped to the screen gamut.
fn locus(r: Rect) -> egui::Mesh {
    use little_clip_core::color::{CIE_XYZ, xyz_to_raw_linear_rgb};
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(point(r, 0.3127 / 0.86, 0.329 / 0.86), Color32::WHITE);
    for &xyz in &CIE_XYZ[..=32] {
        let sum = xyz.iter().sum::<f64>();
        let pos = point(
            r,
            (xyz[0] / sum) as f32 / 0.86,
            (xyz[1] / sum) as f32 / 0.86,
        );
        let rgb = xyz_to_raw_linear_rgb(xyz);
        let peak = rgb.into_iter().fold(f64::EPSILON, f64::max);
        let [r, g, b] =
            rgb.map(|v| egui::ecolor::gamma_u8_from_linear_f32((v / peak).max(0.) as f32));
        mesh.colored_vertex(pos, Color32::from_rgb(r, g, b));
    }
    let last = mesh.vertices.len() as u32 - 1;
    for i in 1..=last {
        mesh.add_triangle(0, i, i % last + 1);
    }
    mesh
}

fn unavailable(p: &egui::Painter, rect: Rect, text: &str, c: WorkbenchColors) {
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(12.),
        c.text_secondary,
    );
}

fn tone(p: &egui::Painter, r: Rect, profile: &Profile, index: usize, c: WorkbenchColors) {
    let p = p.with_clip_rect(r);
    p.rect_filled(r, 2., c.recessed);
    for i in 1..5 {
        let d = i as f32 / 5.;
        p.vline(
            r.left() + d * r.width(),
            r.y_range(),
            (0.7, c.border_subtle),
        );
        p.hline(
            r.x_range(),
            r.top() + d * r.height(),
            (0.7, c.border_subtle),
        );
    }
    let data = &profile.source;
    if data.curves.iter().all(Option::is_none) {
        return unavailable(&p, r, "No tone curves", c);
    }
    let points = |curve: &[f32; 65]| {
        curve
            .iter()
            .enumerate()
            .map(|(i, v)| point(r, i as f32 / 64., v.clamp(0., 1.)))
            .collect::<Vec<_>>()
    };
    let same = data.curves[..3].windows(2).all(|w| w[0] == w[1]);
    for (i, curve) in data.curves.iter().enumerate() {
        let Some(curve) = curve else {
            continue;
        };
        let color = if same {
            c.accent
        } else {
            COLORS.get(i).copied().unwrap_or(c.accent)
        };
        p.add(egui::Shape::line(points(curve), (2., color)));
        if same {
            break;
        }
    }
    if let Some(curve) = profile.references[index].curves[0].as_ref() {
        p.extend(egui::Shape::dashed_line(
            &points(curve),
            (1., c.text_primary),
            4.,
            3.,
        ));
    }
}

fn point(rect: Rect, x: f32, y: f32) -> egui::Pos2 {
    pos2(
        rect.left() + x * rect.width(),
        rect.bottom() - y * rect.height(),
    )
}

const COLORS: [Color32; 3] = [
    Color32::from_rgb(225, 80, 69),
    Color32::from_rgb(25, 170, 105),
    Color32::from_rgb(66, 138, 235),
];

#[test]
fn chromaticity_mesh_stays_in_the_plot_and_closes_the_purple_line() {
    let area = Rect::from_min_size(pos2(12., 30.), vec2(120., 120.));
    let mesh = locus(area);
    assert!(mesh.is_valid());
    assert_eq!(mesh.indices.len(), (mesh.vertices.len() - 1) * 3);
    assert!(mesh.vertices.iter().all(|v| area.contains(v.pos)));
    assert_eq!(mesh.indices.last(), Some(&1));
}
