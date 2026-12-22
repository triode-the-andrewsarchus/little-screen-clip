//! Room controls share the same named planes and pressure coefficients as
//! the path inspector. Surface edits stay independent of the mixer sends.
use super::*;
use crate::tools::live_audio::meter::db;
use egui::Pos2;
mod chart;
mod inspect;
mod studio;
mod view;
use acoustics::modes::Mode;
use placement::{Capsule, Limit, Point, milliseconds};
use sound::paths::{Arrival, Projector};
pub(super) use studio::{Editor, Tab};
use studio::{Handle, Study};

use acoustics::modes::Spectrum;
use acoustics::{Material, Quality};
use controls::slider;
use placement::{Destination, Geometry, Pair, Wall};
use std::sync::Arc;

// The mode inspector also previews disabled resonances. Mic placement,
// high-band damping and sympathetic returns do not change the bass modes.
#[derive(Clone, Copy, PartialEq)]
enum SpectrumKey {
    Direct,
    Manual(Point, Quality, f32),
    Physical(Point, Quality, [Material; 6], Option<acoustics::Rug>),
}

impl SpectrumKey {
    fn new(room: &Room) -> Self {
        let (quality, walls, rug) = room.treatment.surfaces();
        if quality == Quality::Direct {
            Self::Direct
        } else if room.treatment.physical {
            Self::Physical(room.size(), quality, walls, rug)
        } else {
            Self::Manual(room.size(), quality, room.rt60)
        }
    }
}

fn spectrum(ui: &Ui, s: &Room) -> Arc<Spectrum> {
    let key = SpectrumKey::new(s);
    let id = egui::Id::unique("drums-room-spectrum");
    ui.data_mut(|data| {
        let cached = data.get_temp_mut_or_default::<Option<(SpectrumKey, Arc<Spectrum>)>>(id);
        if let Some((prior, bank)) = cached
            && *prior == key
        {
            return bank.clone();
        }
        let bank = Arc::new(s.spectrum());
        *cached = Some((key, bank.clone()));
        bank
    })
}

fn assembly(ui: &mut Ui, label: &str, material: &mut Material) {
    ui.horizontal(|ui| {
        ui.add_sized([70.,24.],egui::Label::new(label).halign(egui::Align::LEFT));
        egui::ComboBox::from_id_salt(("surface",label))
            .width((ui.available_width()-53.).max(110.))
            .height(415.)
            .selected_text(material.label()).show_ui(ui,|ui|{
                for m in Material::ALL {
                    ui.selectable_value(material,m,m.label());
                }
            });
        let (area,response)=ui.allocate_exact_size(vec2(40.,21.),egui::Sense::hover());
        let [low,mid,high]=material.reflection();
        for (n,(r,color)) in [(low,GOLD),(mid,AQUA),(high,BLUE)].into_iter().enumerate() {
            let x=area.left()+n as f32*13.;
            let bar=Rect::from_min_max(pos2(x,area.bottom()-area.height()*r),pos2(x+10.,area.bottom()));
            ui.painter().rect_filled(bar,1.,trace_color(ui,color));
        }
        response.on_hover_text(format!("Approximate reflected pressure\nLow   {:.0}%     Mid   {:.0}%     High   {:.0}%\nGeneric assemblies. Diffuser scattering is estimated.",low*100.,mid*100.,high*100.));
    });
}

pub(super) fn preset(ui: &mut Ui, room: &mut Room) {
    let current = room.preset();
    let width = ui.available_width().min(252.);
    let menu = egui::ComboBox::from_id_salt("drum-acoustic-presets")
        .width(width)
        .selected_text(current.map_or("Custom room", |p| p.name))
        .show_ui(ui, |ui| {
            for preset in Room::PRESETS {
                ui.selectable_value(room, preset.room, preset.name)
                    .on_hover_text(preset.description);
            }
        });
    menu.response.on_hover_text(current.map_or(
        "Load room dimensions, surfaces and room mic spacing.",
        |p| p.description,
    ));
}

pub(super) fn mount(ui: &mut Ui, k: &mut Kit, pair: Pair) -> bool {
    let free = pair.stands(&mut k.placement).is_some();
    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(!free, "Stereo bar")
            .on_hover_text("Recall the bar geometry and follow the kit")
            .clicked()
        {
            *pair.stands(&mut k.placement) = None;
        }
        if ui
            .selectable_label(free, "Independent")
            .on_hover_text(
                "Put each mic on its own stand. Keep both positions when moving the kit.",
            )
            .clicked()
            && !free
        {
            pair.unlink(k, &Geometry::new(k));
        }
    });
    pair.stands(&mut k.placement).is_some()
}

pub(super) fn stand_position(ui: &mut Ui, k: &mut Kit, id: usize, d: Destination) {
    let Some((pair, side)) = d.pair() else {
        return;
    };
    let g = Geometry::new(k);
    let c = d.mic(&g);
    let mut position = c.position;
    for (axis, name) in ["From left", "From back", "Above floor"]
        .into_iter()
        .enumerate()
    {
        let max = g.bounds.size[axis] - 0.01;
        let reset = [0.5 * g.bounds.size.x, g.bounds.origin.y, 1.6][axis].clamp(0.01, max);
        slider(ui, name, &mut position[axis], 0.01, max, reset, " m");
    }
    if position != c.position {
        d.move_to(k, &g, position);
    }
    if let Some(stands) = pair.stands(&mut k.placement) {
        let mic = &mut stands[side];
        slider(ui, "Tilt from up", &mut mic.tilt, 0., 180., 90., "°");
        slider(ui, "Azimuth", &mut mic.yaw, -180., 180., 0., "°");
        if ui
            .button(format!("Aim at {}", k.pieces[id].label(id)))
            .clicked()
        {
            mic.aim(g.instruments[id].anchor - position);
        }
    }
}

pub(super) fn pair_positions(ui: &mut Ui, k: &mut Kit, id: usize, pair: Pair) {
    for (i, label) in ["Left stand", "Right stand"].into_iter().enumerate() {
        ui.collapsing(label, |ui| {
            let destination = match pair {
                Pair::Room => Destination::Room(i),
                Pair::Overheads => Destination::Overhead(i),
            };
            stand_position(ui, k, id, destination);
        });
    }
}

pub(super) fn quality(ui: &mut Ui, s: &mut Room) {
    ui.horizontal_wrapped(|ui|{
        for (q,name,help) in [
            (Quality::Direct,"Direct","Turn off modeled returns, including the late field."),
            (Quality::Live,"Live","Floor to spots and overheads. Six surfaces to the room pair."),
            (Quality::Studio,"Studio","Floor plus one other reflection at close mics. Six at overheads and up to ten at room mics."),
            (Quality::Detailed,"Detailed","Up to six spot reflections, ten overhead images and all 24 room images per radiating face."),
        ] {
            ui.selectable_value(&mut s.treatment.quality,q,name).on_hover_text(help);
        }
    });
    if s.treatment.quality != Quality::Direct {
        ui.checkbox(&mut s.treatment.reflected_coupling, "Reflections excite other drums")
            .on_hover_text("Adds the strongest reflected paths to sympathetic vibration. This can increase CPU use. It works even with microphones bypassed.");
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut s.treatment.modes, "Standing waves")
                .on_hover_text("Low notes build up or cancel as you move drums and microphones.");
            if s.treatment.modes {
                let bank = spectrum(ui,s);
                if bank.modes.is_empty() {
                    ui.weak("No resonances in range");
                } else {
                    ui.weak(format!("{} modes · {:.0} Hz crossover", bank.modes.len(), bank.crossover))
                        .on_hover_text(format!("Schroeder frequency ≈ {:.0} Hz. Higher quality makes room for more modes before the diffuse field takes over.", bank.schroeder));
                }
            }
        });
    }
}
pub(super) fn wall_assemblies(ui: &mut Ui, s: &mut Room) {
    let walls = &mut s.treatment.walls;
    for (wall, label) in [
        (Wall::Floor, "Floor"),
        (Wall::Ceiling, "Ceiling"),
        (Wall::Left, "Left"),
        (Wall::Right, "Right"),
        (Wall::Back, "Back"),
        (Wall::Front, "Front"),
    ] {
        assembly(ui, label, &mut walls[wall as usize]);
    }
}
pub(super) fn rug_body(ui: &mut Ui, s: &mut Room) {
    let r = &mut s.treatment.rug;
    ui.checkbox(&mut r.enabled, "Cover part of the floor");
    if r.enabled {
        assembly(ui, "Surface", &mut r.material);
        slider(ui, "Width", &mut r.size[0], 0.1, s.width, 2.2, " m");
        slider(ui, "Depth", &mut r.size[1], 0.1, s.depth, 1.8, " m");
        slider(
            ui,
            "From left",
            &mut r.centre[0],
            0.,
            s.width,
            s.width * 0.5,
            " m",
        );
        slider(ui, "From back", &mut r.centre[1], 0., s.depth, 1.45, " m");
    }
}
pub(super) fn surfaces(ui: &mut Ui, s: &mut Room) {
    panel(ui, "Surfaces", BLUE, |ui| wall_assemblies(ui, s));
    rug_settings(ui, s);
}
fn rug_settings(ui: &mut Ui, s: &mut Room) {
    panel(ui, "Drum rug", GOLD, |ui| rug_body(ui, s));
}

pub(super) fn decay(ui: &mut Ui, s: &mut Room) {
    let manual = Room::default();
    ui.horizontal_wrapped(|ui| {
        ui.label("Decay");
        ui.selectable_value(&mut s.treatment.physical, true, "From surfaces");
        ui.selectable_value(&mut s.treatment.physical, false, "Manual");
    });
    if !s.treatment.physical {
        slider(ui, "Decay (T60)", &mut s.rt60, 0.15, 3.5, manual.rt60, " s");
        slider(ui, "HF damping", &mut s.damping, 0., 1., manual.damping, "");
    }
    let d = s.decay();
    let [lo, mid, hi] = d.seconds;
    ui.weak(format!("T60    Low {lo:.2}    Mid {mid:.2}    High {hi:.2} s"))
        .on_hover_text(format!("Estimated decay to −60 dB\nVolume   {:.1} m³\nMean free path   {:.2} m\nFloor absorption at 1 kHz   {:.0}%",d.volume,d.free_path,100.*d.faces[Wall::Floor as usize][1]));
}

pub(super) fn room_bar(ui: &mut Ui, s: &mut Room) {
    let base = Room::default();
    slider(
        ui,
        "Distance",
        &mut s.distance,
        0.9,
        s.depth - 1.7,
        base.distance.min(s.depth - 1.7),
        " m",
    );
    slider(
        ui,
        "Spacing",
        &mut s.spacing,
        0.,
        s.width - 0.5,
        base.spacing,
        " m",
    );
    slider(
        ui,
        "Mic height",
        &mut s.height,
        0.35,
        s.ceiling - 0.2,
        base.height,
        " m",
    );
}

pub(super) fn dimensions(ui: &mut Ui, s: &mut Room) {
    let base = Room::default();
    slider(ui, "Width", &mut s.width, 3., 10., base.width, " m");
    slider(ui, "Depth", &mut s.depth, 3.5, 12., base.depth, " m");
    slider(ui, "Ceiling", &mut s.ceiling, 2.3, 7., base.ceiling, " m");
    s.distance = s.distance.min(s.depth - 1.7);
    s.spacing = s.spacing.min(s.width - 0.5);
    s.height = s.height.min(s.ceiling - 0.2);
}

#[cfg(test)]
mod tests;
