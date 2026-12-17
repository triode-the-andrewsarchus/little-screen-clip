//! Compare the response to a neighbour with the response on axis.
//! Use the same signed pattern and 3D paths as the live mixer.
use super::*;
use controls::slider;
use sound::Incidence;

pub(super) fn kick_pair(ui: &mut Ui, p: &mut Piece) {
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
            let delta = (p.shell_cm() + p.under.distance - p.close_mic().close) / 34.3;
            ui.monospace(format!("Outside {delta:+.2} ms")).on_hover_text(
                "Direct path difference from the batter head. Positive means the outside mic receives the hit later.");
        }
    });
}

pub(super) fn controls(
    ui: &mut Ui,
    id: usize,
    p: &mut Piece,
    default: &Piece,
    positions: &Positions,
    present: u32,
    target: &mut Option<usize>,
) {
    if kind(id) == KICK {
        kick_pair(ui, p);
    }
    let other =
        |&src: &usize| src != id && present & (1 << src) != 0 && percussion(src) == percussion(id);
    let mut source = target.filter(other).unwrap_or(match id {
        SNARE => HAT,
        TIMP => TAIKO,
        TAIKO | ROTO => TIMP,
        _ => SNARE,
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Spill from");
        let previous = source;
        egui::ComboBox::from_id_salt("spill-source")
            .selected_text(NAMES[source])
            .show_ui(ui, |ui| {
                for i in (0..N).filter(other) {
                    ui.selectable_value(&mut source, i, NAMES[i]);
                }
            });
        if previous != source {
            *target = Some(source);
        }
        ui.weak("Drag the mics on the kit or in the side view");
    });
    for bottom in [false, true] {
        let title = p.mic_names(id)[usize::from(bottom)];
        let ink = if bottom { GOLD } else { AQUA };
        ui.push_id(title, |ui| {
            panel(ui, title, ink, |ui| {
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
                rejection(
                    ui,
                    positions.relative_cm(source, id),
                    source,
                    &mut mic,
                    bottom,
                );
                p.position_mic(mic, bottom);
            })
        });
    }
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

fn rejection(ui: &mut Ui, offset: [f32; 3], source: usize, mic: &mut Piece, bottom: bool) {
    ui.horizontal_wrapped(|ui|{
        if ui.add_enabled(mic.polar!=Polar::Omni, egui::Button::new("Reduce spill")).on_hover_text("Move around the drum and tilt toward the best rejection while keeping the drum center within 3 dB of on axis.").clicked(){
            *mic=aim(offset,*mic,bottom);
        }
        let incident = Incidence::at(offset,*mic,bottom);
        let gain=mic.polar.response(incident.cosine).abs();
        let text = if gain < 0.001 {"< −60".to_string()} else { format!("{:.1}",20.*gain.log10()) };
        ui.label(format!("{}  {text} dB",NAMES[source])).on_hover_text("Off-axis response relative to the same sound directly in front. Excludes distance loss and mixer settings.");
        if mic.bass_lift()>0. { ui.weak(format!("Bass +{:.1} dB",20.*(1.+mic.bass_lift()).log10())); }
    });
}

fn aim(offset: [f32; 3], mic: Piece, bottom: bool) -> Piece {
    let score = |p: Piece| {
        let direct = p.polar.response(p.axis_cosine());
        if direct < 0.708 {
            return f32::INFINITY;
        }
        let spill = p
            .polar
            .response(Incidence::at(offset, p, bottom).cosine)
            .abs();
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
    let paths = sound::overheads(id, k);
    let (r, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 168.), egui::Sense::drag());
    let p = ui.painter_at(r);
    p.rect_filled(r, 6., plot_bg(ui));
    let base = pos2(r.center().x, r.bottom() - 20.);
    let unit = ((r.width() - 26.) / 420.).min((r.height() - 55.) / 250.);
    let source = base
        + vec2(
            (k.positions.0[id][0] - 0.5) * 180.,
            if metal(id) { -30. } else { 0. },
        ) * unit;
    let center = base + vec2(k.bar.offset, -k.height) * unit;
    let half = 0.5 * k.spread * unit;
    p.hline(r.shrink(9.).x_range(), base.y, (1., plot_grid(ui)));
    p.hline(
        center.x - half..=center.x + half,
        center.y,
        (3., ui.visuals().weak_text_color()),
    );
    for (i, side) in [-1., 1.].into_iter().enumerate() {
        let mic = center + vec2(side * half, 0.);
        let ink = trace_color(ui, [AQUA, GOLD][i]);
        let axis = std::f32::consts::FRAC_PI_2 - side * k.bar.angle.to_radians() * 0.5;
        let outline = (0..=64)
            .map(|n| {
                let a = n as f32 * std::f32::consts::TAU / 64.;
                mic + egui::Vec2::angled(a + axis) * k.bar.pattern.response(a.cos()).abs() * 30.
            })
            .collect();
        p.add(egui::Shape::line(outline, (1., ink.gamma_multiply(0.65))));
        p.line_segment([mic, source], (1.5, ink));
        p.circle_filled(mic + vec2(3. * side, 0.), 4., ink);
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
            format!("{label}  {:.2} ms  {level}", path.distance / 34.3),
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
            NAMES[id],
            (paths[0].distance - paths[1].distance).abs() / 34.3
        ),
        FontId::proportional(12.),
        ui.visuals().text_color(),
    );
    let response = response.on_hover_cursor(egui::CursorIcon::Grab).on_hover_text("Drag the pair sideways or up and down. Times are acoustic arrivals before alignment. Gain shows directional pickup alone. Ø marks a reversed rear lobe.");
    if response.dragged() {
        let delta = response.drag_delta() / unit;
        k.bar.offset = (k.bar.offset + delta.x).clamp(-90., 90.);
        k.height = (k.height - delta.y).clamp(40., 250.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn avoiding_the_hat_retains_the_snare_and_improves_rejection() {
        let mut p = Kit::default().pieces[SNARE];
        p.polar = Polar::Super;
        let offset = Positions::default().relative_cm(HAT, SNARE);
        let pickup = |mic: Piece| {
            mic.polar
                .response(Incidence::at(offset, mic, false).cosine)
                .abs()
        };
        let tilted = aim(offset, p, false);
        assert!(pickup(tilted) < pickup(p) && pickup(tilted) < 0.01);
        assert!(tilted.polar.response(tilted.axis_cosine()) >= 0.708);
        assert_eq!(tilted.radial, p.radial);
        assert_eq!(tilted.close, p.close);
    }
}
