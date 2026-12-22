//! Compare the response to a neighbour with the response on axis.
//! Use the same signed pattern and 3D paths as the live mixer.
use super::*;
use controls::slider;
use placement::{Geometry, Point, milliseconds};

pub(super) fn kick_pair(ui: &mut Ui, id: usize, p: &mut Piece, geometry: &Geometry) {
    ui.horizontal_wrapped(|ui| {
        ui.label("First mic");
        let mut inside = p.inside.is_some();
        ui.selectable_value(&mut inside, false, "Beater side");
        ui.selectable_value(&mut inside, true, "Inside");
        if inside != p.inside.is_some() {
            // The batter face reverses. Preserve the user's relative
            // phase choice for the pair when crossing the head.
            p.invert = !p.invert;
            p.inside = inside.then_some(0.5);
        }
        ui.separator();
        if p.bottom == 0. {
            if ui.button("Add outside mic").clicked() {
                p.bottom = 0.45;
            }
        } else {
            let body=geometry.instruments[id];
            let [a,b]=[0,1].map(|n| (body.faces[n]-body.close(&geometry.bounds,p.mic(n==1),n==1).position).norm());
            let delta=milliseconds(b-a);
            ui.monospace(format!("Outside {delta:+.2} ms")).on_hover_text(
                "Air travel from each head to its capsule. Resonance and port motion add their own phase shift.");
        }
    });
}

pub(super) fn pick_spill_source(
    ui: &mut Ui,
    id: usize,
    (present, names): (u32, &[&str; N]),
    target: &mut Option<usize>,
) -> Option<usize> {
    let other =
        |&src: &usize| src != id && present & (1 << src) != 0 && percussion(src) == percussion(id);
    let preferred = match id {
        SNARE => HAT,
        TIMP => TAIKO,
        TAIKO | ROTO => TIMP,
        _ => SNARE,
    };
    let mut source = target
        .filter(other)
        .or_else(|| other(&preferred).then_some(preferred))
        .or_else(|| (0..N).find(other));
    if let Some(src) = &mut source {
        ui.horizontal_wrapped(|ui| {
            ui.label("Spill from");
            let previous = *src;
            egui::ComboBox::from_id_salt("spill-source")
                .selected_text(names[*src])
                .show_ui(ui, |ui| {
                    for i in (0..N).filter(other) {
                        ui.selectable_value(src, i, names[i]);
                    }
                });
            if previous != *src {
                *target = Some(*src);
            }
        });
    }
    source
}

pub(super) fn controls(
    ui: &mut Ui,
    id: usize,
    p: &mut Piece,
    default: &Piece,
    geometry: &Geometry,
    (present, names): (u32, &[&str; N]),
    target: &mut Option<usize>,
) {
    if p.role(id) == KICK {
        kick_pair(ui, id, p, geometry);
    }
    let source = pick_spill_source(ui, id, (present, names), target);
    if source.is_some() {
        ui.weak("Drag the mics on the kit or in the side view");
    }
    for bottom in [false, true] {
        let title = p.mic_names(id)[usize::from(bottom)];
        let ink = if bottom { GOLD } else { AQUA };
        let initial = p.mic(bottom);
        let summary = if initial.level == 0.0 {
            "Off".to_string()
        } else {
            let polar_name = Polar::ALL
                .iter()
                .find(|(pat, _)| *pat == initial.polar)
                .map_or("", |(_, n)| *n);
            format!("{:.0}% · {polar_name}", initial.level * 100.0)
        };
        controls::section(
            ui,
            ("pickup-mic", id, bottom),
            title,
            &summary,
            ink,
            !bottom || initial.level > 0.0,
            |ui| {
                let mut mic = p.mic(bottom);
                let base = default.mic(bottom);
                slider(ui, "Level", &mut mic.level, 0., 1., base.level, "");
                ui.horizontal_wrapped(|ui| {
                    polar(ui, &mut mic.polar, ink);
                    ui.add_enabled_ui(mic.polar != Polar::Omni, |ui| {
                        ui.checkbox(&mut mic.proximity, "Proximity").on_hover_text(
                            "Add bass lift for nearby sources. Strongest on axis with a figure 8.",
                        );
                    });
                    if bottom {
                        ui.checkbox(&mut p.invert, "Reverse polarity");
                    }
                });
                placement_controls(ui, &mut mic, base);
                if let Some(s) = source {
                    rejection(ui, geometry, id, (s, names[s]), &mut mic, bottom);
                }
                p.position_mic(mic, bottom);
            },
        );
    }
}

pub(super) fn placement_controls(ui: &mut Ui, mic: &mut Piece, base: Piece) {
    slider(ui, "Radius", &mut mic.radial, 0., 1., base.radial, "");
    slider(
        ui,
        "Azimuth",
        &mut mic.azimuth,
        -180.,
        180.,
        base.azimuth,
        "°",
    );
    let [near, far] = mic.mic_limits();
    let (label, reset) = if mic.inside.is_some() {
        ("From batter", mic.shell_cm() * 0.5)
    } else {
        ("Distance", base.close)
    };
    slider(ui, label, &mut mic.close, near, far, reset, " cm");
    slider(ui, "Angle", &mut mic.angle, 0., 90., base.angle, "°");
}

pub(super) fn polar(ui: &mut Ui, pattern: &mut Polar, ink: Color32) {
    let (rect, response) = ui.allocate_exact_size(vec2(62., 46.), egui::Sense::hover());
    let center = rect.center() - vec2(6., 0.);
    let points = (0..=80)
        .map(|i| {
            let d = egui::Vec2::angled(i as f32 * std::f32::consts::TAU / 80.);
            center + d * (pattern.response(d.x).abs() * 21.)
        })
        .collect();
    ui.painter()
        .hline(rect.x_range(), center.y, (1., plot_grid(ui)));
    ui.painter()
        .add(egui::Shape::line(points, (1.7, trace_color(ui, ink))));
    ui.painter()
        .circle_filled(center, 2., ui.visuals().text_color());
    response.on_hover_text("Front faces right. A rear lobe has reversed polarity on supercardioid, hypercardioid and figure 8 mics.");
    let title = Polar::ALL.iter().find(|(p, _)| p == pattern).unwrap().1;
    egui::ComboBox::from_id_salt("pattern")
        .width(148.)
        .selected_text(title)
        .show_ui(ui, |ui| {
            for (item, name) in Polar::ALL {
                ui.selectable_value(pattern, item, name);
            }
        });
}

pub(super) fn rejection(
    ui: &mut Ui,
    geometry: &Geometry,
    id: usize,
    (source, label): (usize, &str),
    mic: &mut Piece,
    bottom: bool,
) {
    ui.horizontal_wrapped(|ui|{
        if ui.add_enabled(mic.polar!=Polar::Omni, egui::Button::new("Reduce spill")).on_hover_text("Move around the drum and tilt toward the best rejection while keeping the drum center within 3 dB of on axis.").clicked(){
            *mic=aim(geometry,id,source,*mic,bottom);
        }
        let capsule=geometry.instruments[id].close(&geometry.bounds,*mic,bottom);
        let gain=capsule.gain(geometry.instruments[source].anchor).abs();
        if capsule.limit.is_some() {ui.colored_label(ui.visuals().warn_fg_color,"Mic at room or shell limit");}
        let text = if gain < 0.001 {"< −60".to_string()} else { format!("{:.1}",20.*gain.log10()) };
        ui.label(format!("{}  {text} dB",label)).on_hover_text("Off-axis response relative to the same sound directly in front. Excludes distance loss and mixer settings.");
        let lift = geometry.instruments[id].footprint(*mic,bottom,capsule).lift;
        if lift > 0. { ui.weak(format!("Bass +{:.1} dB",20.*(1.+lift).log10())); }
    });
}

pub(super) fn aim(
    geometry: &Geometry,
    id: usize,
    source: usize,
    mic: Piece,
    bottom: bool,
) -> Piece {
    let body = geometry.instruments[id];
    let score = |p: Piece| {
        let capsule = body.close(&geometry.bounds, p, bottom);
        let direct = capsule.gain(body.faces[usize::from(bottom)]);
        if direct < 0.708 {
            return f32::INFINITY;
        }
        let spill = capsule.gain(geometry.instruments[source].anchor).abs();
        spill + 0.002 * (1. - direct)
    };
    let mut best = mic;
    let mut minimum = score(best);
    for azimuth in (-180..180).step_by(5) {
        for angle in 0..=90 {
            let p = Piece {
                azimuth: azimuth as f32,
                angle: angle as f32,
                ..mic
            };
            let value = score(p);
            if value < minimum {
                minimum = value;
                best = p;
            }
        }
    }
    best
}

/// Front elevation. The trace lengths and pattern gains use the actual
/// 3D paths, including displacement along the stage depth.
pub(super) fn bar_view(ui: &mut Ui, k: &mut Kit, id: usize) {
    let geometry = Geometry::new(k);
    let paths = geometry.overhead_paths(id);
    let (r, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 168.), egui::Sense::drag());
    let p = ui.painter_at(r);
    p.rect_filled(r, 6., plot_bg(ui));
    let base = pos2(r.center().x, r.bottom() - 20.);
    let half_width = geometry
        .overhead
        .iter()
        .map(|c| (c.position.x - geometry.bounds.origin.x).abs())
        .fold(2.1_f32, f32::max);
    let unit = ((r.width() - 26.) / (half_width * 2.))
        .min((r.height() - 55.) / k.space.ceiling.max(k.overhead_height()));
    let pos = |v: Point| base + vec2(v.x - geometry.bounds.origin.x, -v.z) * unit;
    let source = pos(geometry.instruments[id].anchor);
    p.hline(r.shrink(9.).x_range(), base.y, (1., plot_grid(ui)));
    if k.placement.overhead_stands.is_none() {
        p.line_segment(
            geometry.overhead.map(|c| pos(c.position)),
            (3., ui.visuals().weak_text_color()),
        );
    }
    for (i, side) in [-1., 1.].into_iter().enumerate() {
        let capsule = geometry.overhead[i];
        let mic = pos(capsule.position);
        let ink = trace_color(ui, [AQUA, GOLD][i]);
        let axis = (-capsule.axis.z).atan2(capsule.axis.x);
        let outline = (0..=64)
            .map(|n| {
                let a = n as f32 * std::f32::consts::TAU / 64.;
                mic + egui::Vec2::angled(a + axis) * k.bar.pattern.response(a.cos()).abs() * 30.
            })
            .collect();
        p.add(egui::Shape::line(outline, (1., ink.gamma_multiply(0.65))));
        p.line_segment([mic, source], (1.5, ink));
        p.circle_filled(mic + vec2(3. * side, 0.), 4., ink);
        let anchor = geometry.instruments[id].anchor;
        if let Some(ray) = placement::Ray::reflected(
            &geometry.bounds,
            anchor,
            capsule.position,
            placement::Wall::Floor,
            None,
        ) && let Some(bounce) = ray.bounces[0].filter(|b| b.wall == placement::Wall::Floor)
        {
            let floor = pos(bounce.point);
            p.add(egui::Shape::dashed_line(
                &[source, floor, mic],
                (1., ink.gamma_multiply(0.58)),
                3.,
                4.,
            ));
        }
        let path = paths[i];
        let level = if path.response.abs() < 0.001 {
            "null".into()
        } else {
            format!(
                "{:.1} dB{}",
                db(path.response.abs()),
                if path.response < 0. { " Ø" } else { "" }
            )
        };
        let (label, anchor, align) = if i == 0 {
            ("L", r.left_top() + vec2(6., 5.), Align2::LEFT_TOP)
        } else {
            ("R", r.right_top() + vec2(-6., 5.), Align2::RIGHT_TOP)
        };
        p.text(
            anchor,
            align,
            format!("{label}  {:.2} ms  {level}", milliseconds(path.distance)),
            FontId::monospace(11.),
            ink,
        );
    }
    p.circle_filled(source, 4., ui.visuals().text_color());
    p.text(
        base + vec2(0., 4.),
        Align2::CENTER_TOP,
        format!(
            "{}   Δ {:.2} ms",
            k.label(id),
            milliseconds((paths[0].distance - paths[1].distance).abs())
        ),
        FontId::proportional(12.),
        ui.visuals().text_color(),
    );
    if k.placement.overhead_stands.is_some() {
        return;
    }
    let response = response.on_hover_cursor(egui::CursorIcon::Grab).on_hover_text("Drag the pair sideways or up and down. Times are acoustic arrivals before alignment. Gain shows directional pickup alone. Ø marks a reversed rear lobe.");
    if response.dragged() {
        let delta = response.drag_delta() / unit;
        k.bar.offset = (k.bar.offset + 100. * delta.x).clamp(-90., 90.);
        k.set_overhead_height(k.overhead_height() - delta.y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn avoiding_the_hat_retains_the_snare_and_improves_rejection() {
        let mut p = Kit::default().pieces[SNARE];
        p.polar = Polar::Super;
        let geometry = Geometry::new(&Kit::default());
        let pickup = |mic: Piece| {
            geometry.instruments[SNARE]
                .close(&geometry.bounds, mic, false)
                .gain(geometry.instruments[HAT].anchor)
                .abs()
        };
        let tilted = aim(&geometry, SNARE, HAT, p, false);
        assert!(pickup(tilted) < pickup(p) && pickup(tilted) < 0.01);
        assert!(tilted.polar.response(tilted.axis_cosine()) >= 0.708);
        assert_eq!(tilted.radial, p.radial);
        assert_eq!(tilted.close, p.close);
    }
}
