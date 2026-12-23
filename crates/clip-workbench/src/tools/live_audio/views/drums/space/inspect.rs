//! Controls for a single physical object. All position readouts are the
//! constrained coordinates, even when the requested stand exceeds a wall.
use super::*;
use egui::{RichText, ScrollArea};

pub(super) fn show(ui: &mut Ui, k: &mut Kit, e: &mut Editor, s: &Study, reference: f32) {
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut e.tab, Tab::Place, "Placement");
        ui.selectable_value(&mut e.tab, Tab::Paths, "Paths");
        ui.selectable_value(&mut e.tab, Tab::Modes, "Modes");
        ui.selectable_value(&mut e.tab, Tab::Room, "Acoustics");
    });
    ScrollArea::vertical()
        .id_salt(("measure", e.tab as usize))
        .auto_shrink([false, false])
        .show(ui, |ui| match e.tab {
            Tab::Place => place(ui, k, e, s),
            Tab::Paths => paths(ui, k, e, s),
            Tab::Modes => modes(ui, k, e, s, reference),
            Tab::Room => room_settings(ui, k),
        });
}

fn place(ui: &mut Ui, k: &mut Kit, e: &mut Editor, s: &Study) {
    ui.horizontal_wrapped(|ui| {
        for (target, name) in [
            (Handle::Mic(s.target), "Mic"),
            (Handle::Body(s.id), "Source"),
            (Handle::Kit, "Kit"),
            (Handle::Rug, "Rug"),
        ] {
            if ui.selectable_label(e.focus == target, name).clicked() {
                e.focus(target);
            }
        }
    });
    match e.focus {
        Handle::Mic(_) => mic_settings(ui, k, e, s),
        Handle::Body(id) => source_settings(ui, k, id, s),
        Handle::Kit => kit_settings(ui, k, s),
        Handle::Rug => rug_settings(ui, &mut k.space),
    }
    direct(ui, s);
    alignment(ui, k, s);
}

fn coordinates(ui: &mut Ui, v: Point) {
    ui.monospace(format!("X {:.3}    Y {:.3}    Z {:.3} m", v.x, v.y, v.z))
        .on_hover_text("Metres from the left wall, back wall and floor");
}

fn warn(ui: &mut Ui, limit: Option<Limit>) {
    let Some(limit) = limit else {
        return;
    };
    let msg = match limit {
        Limit::Surface(wall) => format!("{} limit · position constrained", wall_name(wall)),
        Limit::Shell => "Inside kick · radius limited to 96%".to_owned(),
    };
    ui.colored_label(ui.visuals().warn_fg_color, msg);
}

fn room_settings(ui: &mut Ui, k: &mut Kit) {
    panel(ui, "Capture mode", AQUA, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label("Room ambience");
            egui::ComboBox::from_id_salt("room-ambience-mode")
                .width(180.)
                .selected_text(k.ambience.label())
                .show_ui(ui, |ui| {
                    for (mode, name) in Ambience::ALL {
                        ui.selectable_value(&mut k.ambience, mode, name);
                    }
                });
        });
        if k.ambience != Ambience::Modeled {
            ui.weak("Fixed impulse response active for the room mics.");
        }
    });
    let env_summary = format!(
        "{:.1} × {:.1} × {:.1} m",
        k.space.width, k.space.depth, k.space.ceiling
    );
    controls::section(
        ui,
        "room-acoustics-env",
        "Environment",
        &env_summary,
        AQUA,
        true,
        |ui| {
            preset(ui, &mut k.space);
            dimensions(ui, &mut k.space);
            ui.separator();
            quality(ui, &mut k.space);
        },
    );
    let surf_summary = format!(
        "Floor {} · Ceiling {}",
        k.space.treatment.walls[Wall::Floor as usize].label(),
        k.space.treatment.walls[Wall::Ceiling as usize].label()
    );
    controls::section(
        ui,
        "room-acoustics-surfaces",
        "Surfaces",
        &surf_summary,
        BLUE,
        false,
        |ui| wall_assemblies(ui, &mut k.space),
    );
    let rug_summary = if k.space.treatment.rug.enabled {
        format!(
            "{:.1} × {:.1} m · {}",
            k.space.treatment.rug.size[0],
            k.space.treatment.rug.size[1],
            k.space.treatment.rug.material.label()
        )
    } else {
        "Off".to_string()
    };
    controls::section(
        ui,
        "room-acoustics-rug",
        "Drum rug",
        &rug_summary,
        GOLD,
        k.space.treatment.rug.enabled,
        |ui| rug_body(ui, &mut k.space),
    );
    let mid_t60 = k.space.decay().seconds[1];
    let rev_summary = format!(
        "Mid {:.2} s · {}",
        mid_t60,
        if k.space.treatment.physical {
            "From surfaces"
        } else {
            "Manual"
        }
    );
    controls::section(
        ui,
        "room-acoustics-reverb",
        "Reverberation",
        &rev_summary,
        GOLD,
        true,
        |ui| decay(ui, &mut k.space),
    );
}

fn mic_settings(ui: &mut Ui, k: &mut Kit, e: &mut Editor, s: &Study) {
    panel(ui, &studio::mic_name(s.target, k), AQUA, |ui| {
        coordinates(ui, s.mic.position);
        warn(ui, s.mic.limit);
        for i in k.bank(percussion(s.id)) {
            if s.g.instruments[i].contains(s.mic.position)
                && !matches!(s.target,Destination::Close(id,_) if i==id)
            {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Inside {} · check stand clearance", k.label(i)),
                );
            }
        }
        if let Destination::Close(id, bottom) = s.target {
            if s.g.instruments[id].role == KICK && !bottom {
                pickup::kick_pair(ui, id, &mut k.pieces[id], &s.g);
            }
            let base = Kit::default().pieces[id].mic(bottom);
            let present = k.present;
            let mut mic = k.pieces[id].mic(bottom);
            ui.horizontal_wrapped(|ui| {
                pickup::polar(ui, &mut mic.polar, AQUA);
                ui.add_enabled_ui(mic.polar != Polar::Omni, |ui| {
                    ui.checkbox(&mut mic.proximity, "Proximity").on_hover_text(
                        "Add bass lift for nearby sources. Strongest on axis with a figure 8.",
                    );
                });
                if bottom {
                    ui.checkbox(&mut k.pieces[id].invert, "Reverse polarity");
                }
            });
            pickup::placement_controls(ui, &mut mic, base);
            slider(ui, "Mic level", &mut mic.level, 0., 1., base.level, "");
            if let Some(src) =
                pickup::pick_spill_source(ui, id, (present, &NAMES), &mut e.spill_from)
            {
                pickup::rejection(ui, &s.g, id, (src, NAMES[src]), &mut mic, bottom);
            }
            k.pieces[id].position_mic(mic, bottom);
        } else if let Some((pair, _)) = s.target.pair() {
            pair_settings(ui, k, s, pair);
        }
    });
}

fn pair_settings(ui: &mut Ui, k: &mut Kit, s: &Study, pair: Pair) {
    let [l, r] = pair.capsules(&s.g).map(|c| c.position);
    ui.weak(format!("Capsules {:.1} cm apart", (l - r).norm() * 100.));
    let free = mount(ui, k, pair);
    match pair {
        Pair::Room => {
            ui.horizontal(|ui| pickup::polar(ui, &mut k.placement.room_pattern, BLUE));
            slider(ui, "Room level", &mut k.room, 0., 1., 0.19, "");
        }
        Pair::Overheads => {
            controls::overhead_setups(ui, k);
            slider(ui, "Overheads", &mut k.overhead, 0., 1., 0.45, "");
            slider(ui, "Reflections", &mut k.reflections, 0., 1., 0.65, "");
        }
    }
    if free && pair.stands(&mut k.placement).is_some() {
        stand_position(ui, k, s.id, s.target);
        return;
    }
    let m = &mut k.placement;
    match pair {
        Pair::Room => {
            room_bar(ui, &mut k.space);
            let w = 0.5 * k.space.width;
            slider(ui, "Left / right", &mut m.room_x, -w, w, 0., " m");
            slider(ui, "Azimuth", &mut m.room_yaw, -180., 180., 0., "°");
            slider(ui, "Tilt from up", &mut m.room_tilt, 0., 180., 100., "°");
            if m.room_pattern != Polar::Omni {
                slider(ui, "Pair angle", &mut m.room_angle, 0., 180., 0., "°");
            }
        }
        Pair::Overheads => {
            slider(
                ui,
                "Front / back",
                &mut m.bar_y,
                -k.space.depth,
                k.space.depth,
                0.,
                " m",
            );
            slider(ui, "Azimuth", &mut m.bar_yaw, -180., 180., 0., "°");
            slider(ui, "Tilt from down", &mut m.bar_tilt, -180., 180., 0., "°");
            controls::overhead_bar(ui, k, s.id);
        }
    }
}

fn source_settings(ui: &mut Ui, k: &mut Kit, id: usize, s: &Study) {
    panel(ui, k.label(id), mix::color(id), |ui| {
        let body = s.g.instruments[id];
        coordinates(ui, body.anchor);
        ui.weak(format!(
            "Ø {:.1} cm · {:.1} mm deep",
            body.radius * 200.,
            body.depth * 1000.
        ));
        warn(ui, body.limit);
        let mut local = body.anchor - s.g.bounds.origin;
        let base = local;
        slider(ui, "Left / right", &mut local.x, -0.9, 0.9, 0., " m");
        slider(ui, "Front / back", &mut local.y, -0.648, 0.648, 0., " m");
        if base != local {
            s.g.bounds.place(k, id, local + s.g.bounds.origin);
        }
        let default = placement::Stand::factory(k.role(id));
        let auto = placement::Stand::nominal_height(id, k.pieces[id]);
        let stand = &mut k.placement.stands[id];
        let mut height = stand.height.unwrap_or(auto) * 100.;
        if controls::guided(
            ui,
            if s.g.instruments[id].role == KICK {
                "Center height"
            } else {
                "Height"
            },
            &mut height,
            0.0..=100. * k.space.ceiling,
            auto * 100.,
            " cm",
            None,
        )
        .changed()
        {
            stand.height = Some(height * 0.01);
        }
        slider(ui, "Tilt", &mut stand.tilt, -180., 180., default.tilt, "°");
        slider(ui, "Azimuth", &mut stand.yaw, -180., 180., default.yaw, "°");
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(stand.height.is_some(), egui::Button::new("Auto height"))
                .clicked()
            {
                stand.height = None;
            }
            if ui.button("Reset stand").clicked() {
                *stand = default;
            }
        });
    });
}

fn kit_settings(ui: &mut Ui, k: &mut Kit, s: &Study) {
    panel(ui, "Kit origin", AQUA, |ui| {
        coordinates(ui, s.g.bounds.origin);
        let w = k.space.width * 0.5;
        let m = &mut k.placement;
        slider(ui, "Left / right", &mut m.kit_x, -w, w, 0., " m");
        slider(ui, "From back", &mut m.kit_y, 0., k.space.depth, 1.4, " m");
        if ui.button("Reset kit origin").clicked() {
            m.kit_x = 0.;
            m.kit_y = 1.4;
        }
        ui.weak("Stereo bars move with the kit. Independent stands and the rug stay put.");
        for id in k.bank(percussion(s.id)) {
            if let Some(Limit::Surface(wall)) = s.g.instruments[id].limit {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("{} at {}", k.label(id), wall_name(wall).to_lowercase()),
                );
            }
        }
    });
}

fn direct(ui: &mut Ui, s: &Study) {
    panel(ui, "Direct sound", GOLD, |ui| {
        travel(ui, s, &s.paths[0]);
        if s.mic.internal {
            ui.weak("Internal kick mic · no wall reflections");
        } else if let Some(p) = s.paths.get(1) {
            let ms = s.ms(p) - s.ms(&s.paths[0]);
            ui.weak(format!("{} first · {ms:.2} ms after direct", path_name(p)));
        }
    });
}

fn travel(ui: &mut Ui, s: &Study, a: &Arrival) {
    let ms = s.ms(a);
    let samples = voice::RATE * 0.001 * ms;
    let angle = a.ray.incidence(s.mic).acos().to_degrees();
    ui.monospace(format!(
        "{:.3} m   {ms:.2} ms   {samples:.1} smp",
        a.ray.distance
    ));
    ui.label(format!(
        "{angle:.1}° incidence · mic {:+.2}",
        a.ray.response(s.mic)
    ))
    .on_hover_text("Signed polar gain before channel polarity. 0° is directly on axis.");
}

fn alignment(ui: &mut Ui, k: &mut Kit, s: &Study) {
    panel(ui, "Overhead alignment", BLUE, |ui| {
        for id in [SNARE, KICK] {
            if !k.has(id) {
                continue;
            }
            let [l, r] = s.g.overhead_paths(id).map(|p| p.distance);
            let delta = r - l;
            ui.horizontal(|ui| {
                ui.strong(k.label(id));
                ui.monospace(format!("L {l:.3}   R {r:.3} m"));
                if ui
                    .small_button("Match")
                    .on_hover_text(
                        "Move the overheads to equalize the two distances. No time shift.",
                    )
                    .clicked()
                {
                    k.balance_overheads(id);
                }
            });
            ui.weak(format!(
                "R − L   {:+.1} mm   {:+.2} ms",
                delta * 1000.,
                milliseconds(delta)
            ));
        }
    });
}

pub(super) fn wall_name(w: Wall) -> &'static str {
    ["Left", "Right", "Back", "Front", "Floor", "Ceiling"][w as usize]
}

pub(super) fn path_name(a: &Arrival) -> String {
    match studio::key(a) {
        [Some(a), Some(b)] => format!("{} → {}", wall_name(a), wall_name(b)),
        [Some(a), _] => wall_name(a).to_owned(),
        _ => "Direct".to_owned(),
    }
}

fn paths(ui: &mut Ui, k: &Kit, e: &mut Editor, s: &Study) {
    let selected = s.selected(e);
    let a = &s.paths[selected];
    panel(ui, &path_name(a), GOLD, |ui| {
        travel(ui, s, a);
        if selected != 0 {
            let dt = s.ms(a) - s.ms(&s.paths[0]);
            ui.weak(format!("{dt:+.3} ms relative to direct"));
        }
        for b in a.ray.bounces.iter().flatten() {
            let mat = k.space.treatment.material(*b);
            ui.label(format!("{} · {}", wall_name(b.wall), mat.label()));
            coordinates(ui, b.point);
        }
        let [l, m, h] = a.gain.map(db);
        ui.label(format!("L {l:.1}    M {m:.1}    H {h:.1} dB"))
            .on_hover_text("Low, mid and high pressure gains relative to the source. Before channel gain and room decay.");
    });
    panel(ui, "Arrival order", AQUA, |ui| {
        egui::Grid::new("arrival-order")
            .num_columns(4)
            .spacing([10., 4.])
            .show(ui, |ui| {
                for name in ["Surface", "m", "ms", "dB"] {
                    ui.weak(name);
                }
                ui.end_row();
                for (i, path) in s.paths.iter().enumerate() {
                    if ui
                        .selectable_label(i == selected, path_name(path))
                        .clicked()
                    {
                        e.path = studio::key(path);
                    }
                    let level = path.gain[1];
                    ui.monospace(format!("{:.2}", path.ray.distance));
                    ui.monospace(format!("{:5.2}", s.ms(path)));
                    ui.monospace(format!("{:5.1}", db(level)))
                        .on_hover_text(format!("Signed mid-band pressure {level:+.4}"));
                    ui.end_row();
                }
            });
        if s.paths.len() == 1 {
            ui.weak(if s.mic.internal {
                "Internal pickup"
            } else {
                "No active early returns."
            });
        }
    });
}

fn modes(ui: &mut Ui, k: &mut Kit, e: &mut Editor, s: &Study, reference: f32) {
    let Some(m) = s.mode(e) else {
        ui.weak("Choose a reflective room and Live, Studio or Detailed quality.");
        return;
    };
    e.order = m.order;
    if let Some(pitch) = s.pitch {
        panel(ui, &format!("{} tuning", k.label(s.id)), GOLD, |ui| {
            controls::pitch_control(ui, &mut k.pieces[s.id], s.id, reference);
            let nearest = s.nearest(pitch).unwrap_or(m);
            let diff = pitch - nearest.frequency;
            if ui.button(format!("Nearest mode  {:.1} Hz   ·   {diff:+.1} Hz",nearest.frequency))
                .on_hover_text("Show the resonance closest to the estimated drum pitch. This leaves the tuning unchanged.").clicked(){
                e.order=nearest.order;
            }
        });
    }
    panel(ui, "Standing wave", AQUA, |ui| {
        let [x, y, z] = m.order;
        ui.label(RichText::new(format!("{:.1} Hz   ·   {x} {y} {z}", m.frequency)).size(20.));
        ui.label(format!(
            "T60 {:.2} s · {:.1} Hz crossover",
            m.seconds, s.bank.crossover
        ));
        if !k.space.treatment.modes && ui.button("Enable modes in playback").clicked() {
            k.space.treatment.modes = true;
        }
        e.camera.slice_controls(ui, s);
        let [p, v] = m.pickup(s.mic);
        ui.monospace(format!(
            "Pressure   source {:+.2}   mic {:+.2}",
            m.pressure(s.origin),
            m.pressure(s.mic.position)
        ));
        ui.weak(format!("Mic response   P {p:+.2}   V {v:+.2}")).on_hover_text("Pressure and velocity are 90° apart. A directional mic can still respond at a pressure node.");
    });
    panel(ui, "Resonances", GOLD, |ui| {
        ui.weak("Order along X, Y and Z · decay to −60 dB");
        egui::Grid::new("room-mode-index")
            .spacing([13., 3.])
            .show(ui, |ui| {
                for m in &s.bank.modes {
                    let [x, y, z] = m.order;
                    if ui
                        .selectable_label(e.order == m.order, format!("{:6.1} Hz", m.frequency))
                        .clicked()
                    {
                        e.order = m.order;
                    }
                    ui.monospace(format!("{x}  {y}  {z}"));
                    ui.monospace(format!("{:.2} s", m.seconds));
                    ui.end_row();
                }
            });
    });
}
