//! Stable slots keep existing automation, microphones and pad assignments intact.
use super::*;
use controls::slider;
use model::percussion::SCALES;

impl Drums {
    fn edit_roster(&mut self, id: usize, add: Option<(Piece, usize)>) {
        self.undo[self.b as usize].add_undo(&self.library.snapshot(self.kit));
        Arc::make_mut(&mut self.library.designs).remove(&id);
        self.play.grips[id] = 0;
        self.play.stroke = Stroke::Surface;
        self.tuner.stop();
        self.motion.clear();
        self.designer.clear_selection();
        if let Some((p, role)) = add {
            self.kit.install(id, p, role);
            let (r, a) = p
                .build
                .map_or((Play::default().radius[role], 0.), |b| b.point(0));
            self.play.radius[id] = r;
            self.play.angle[id] = a;
            self.select(id);
        } else {
            self.kit.present &= !(1 << id);
        }
        self.reconcile_layout();
    }
    pub(super) fn roster(&mut self, ui: &mut Ui) {
        ui.menu_button("Kit pieces…", |ui| {
            let spare = self.kit.spare();
            ui.set_width(620.);
            ui.horizontal(|ui| {
                ui.heading("Kit pieces");
                ui.weak(format!(
                    "{} of {} custom slots free",
                    (LEFT_KICK..N).filter(|&i| !self.kit.has(i)).count(),
                    N - LEFT_KICK
                ));
            });
            ui.separator();
            ui.columns(3, |c| {
                c[0].strong("In this set");
                egui::ScrollArea::vertical()
                    .max_height(440.)
                    .show(&mut c[0], |ui| {
                        for id in self.kit.bank(false).chain(self.kit.bank(true)) {
                            ui.push_id(id, |ui| {
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_enabled(
                                            self.kit.present.count_ones() > 1,
                                            egui::Button::new("−"),
                                        )
                                        .on_hover_text("Remove from set")
                                        .clicked()
                                    {
                                        self.edit_roster(id, None);
                                    }
                                    if ui
                                        .selectable_label(
                                            self.play.selected == id,
                                            format!(
                                                "{}  {}",
                                                stage::KEYS[id].name(),
                                                self.kit.label(id)
                                            ),
                                        )
                                        .clicked()
                                    {
                                        self.select(id);
                                        self.pad_view.visible = false;
                                        self.desk = Desk::Kit;
                                        ui.close();
                                    }
                                })
                            });
                        }
                    });
                c[1].strong("Add drum or cymbal");
                for (role, &title) in NAMES[..LEFT_KICK].iter().enumerate() {
                    let slot = if self.kit.has(role) {
                        spare
                    } else {
                        Some(role)
                    };
                    if c[1]
                        .add_enabled(slot.is_some(), egui::Button::new(title))
                        .clicked()
                        && let Some(id) = slot
                    {
                        self.edit_roster(id, Some((Kit::default().pieces[role], role)));
                    }
                }
                c[2].strong("Add percussion");
                for family in FAMILIES {
                    if c[2]
                        .add_enabled(spare.is_some(), egui::Button::new(family.name()))
                        .clicked()
                        && let Some(id) = spare
                    {
                        let mut p = Kit::default().pieces[ROTO];
                        p.set_build(Build::new(family));
                        self.edit_roster(id, Some((p, ROTO)));
                    }
                }
            });
            ui.separator();
            let src = self.play.selected;
            if ui
                .add_enabled(
                    spare.is_some(),
                    egui::Button::new(format!("Duplicate {}", self.kit.label(src))),
                )
                .clicked()
                && let Some(id) = spare
            {
                self.edit_roster(id, Some((self.kit.pieces[src], self.kit.role(src))));
                if let Some(d) = self.library.designs.get(&src).cloned() {
                    Arc::make_mut(&mut self.library.designs).insert(id, d);
                }
            }
            ui.weak(
                "Use Arrange to move pieces. Each addition has its own close mics and mixer strip.",
            );
        });
    }
    pub(super) fn regions(&mut self, ui: &mut Ui, b: Build) {
        let id = self.play.selected;
        let zone = b.zone(self.play.radius[id], self.play.angle[id]);
        for j in 0..b.family.zones() {
            if ui.selectable_label(j == zone, b.zone_name(j)).clicked() {
                (self.play.radius[id], self.play.angle[id]) = b.point(j);
                self.strike();
            }
        }
    }
}

impl Build {
    pub(super) fn zone_name(self, j: usize) -> String {
        if self.family == Family::Bongos {
            return ["Macho", "Hembra"][j].into();
        }
        if !self.family.pitched() {
            return "Body".into();
        }
        note(440. * 2f32.powf((self.note(j) as f32 - 69.) / 12.), 440.)
    }
}

pub(super) fn editor(ui: &mut Ui, p: &mut Piece, mut b: Build) {
    let family = b.family;
    let defaults = Build::new(family);
    let materials = family.materials();
    let const_summary = if family.pitched() && !family.keys() {
        format!("{} · {}", materials[b.material].0, SCALES[b.scale].0)
    } else {
        materials[b.material].0.to_string()
    };
    controls::section(
        ui,
        ("perc-construction", family as usize),
        "Construction",
        &const_summary,
        GOLD,
        true,
        |ui| {
            controls::pick(
                ui,
                "Material",
                &mut b.material,
                &materials.iter().map(|m| m.0).collect::<Vec<_>>(),
            );
            if family.pitched() && !family.keys() {
                controls::pick(
                    ui,
                    "Scale",
                    &mut b.scale,
                    &SCALES.iter().map(|s| s.0).collect::<Vec<_>>(),
                );
            }
            for (v, param) in b.body.iter_mut().zip(family.parameters()) {
                slider(ui, param.0, v, param.1, param.2, param.3, param.4);
                if param.4 == " MIDI" || param.0 == "Bead rows" {
                    *v = v.round();
                }
            }
        },
    );
    let resp_summary = format!("H {:.0}% · D {:.0}%", b.hardness * 100., b.damping * 100.);
    controls::section(
        ui,
        ("perc-response", family as usize),
        "Response",
        &resp_summary,
        AQUA,
        true,
        |ui| {
            slider(
                ui,
                "Hardness",
                &mut b.hardness,
                0.,
                1.,
                defaults.hardness,
                "",
            );
            slider(ui, "Damping", &mut b.damping, 0., 1., defaults.damping, "");
            if !matches!(
                family,
                Family::Gong | Family::Claves | Family::Cabasa | Family::Cowbell
            ) {
                slider(
                    ui,
                    "Coupling",
                    &mut b.coupling,
                    0.,
                    1.,
                    defaults.coupling,
                    "",
                );
            }
            if family == Family::Gong {
                ui.separator();
                ui.strong("Friction mallet");
                slider(
                    ui,
                    "Ball diameter",
                    &mut b.flumi_mm,
                    20.,
                    80.,
                    defaults.flumi_mm,
                    " mm",
                );
                slider(ui, "Grip", &mut b.coupling, 0., 1., defaults.coupling, "");
                ui.weak("Drag across the gong to rub. Velocity sets pressure. A larger ball favors lower tones.");
            }
            if ui.button("Reset instrument").clicked() {
                b = defaults;
            }
        },
    );
    p.set_build(b);
}

impl Drums {
    pub(super) fn extra_pad(&mut self, ui: &mut Ui, id: usize) {
        let Some(mut note) = self.kit.pieces[id].midi_note else {
            return;
        };
        let count = self.kit.pieces[id].zone_count();
        ui.horizontal_wrapped(|ui| {
            ui.label("MIDI");
            if ui
                .add(egui::DragValue::new(&mut note).range(0..=128 - count))
                .changed()
            {
                self.kit.pieces[id].midi_note = Some(note);
            }
            if count > 1 {
                ui.weak(format!("through {} · consecutive zones", note + count - 1));
            }
            if self.kit.occupied(id, note, count) {
                ui.colored_label(ui.visuals().warn_fg_color, "Overlapping pads")
                    .on_hover_text("GM pads take priority, then the lowest slot number.");
                if ui.button("Find free range").clicked()
                    && let Some(start) =
                        (0..=128 - count).find(|&n| !self.kit.occupied(id, n, count))
                {
                    self.kit.pieces[id].midi_note = Some(start);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_extra_set_survives_storage_and_an_empty_bank_can_be_repopulated() {
        let mut d = Drums::default();
        for family in FAMILIES {
            let mut p = Kit::default().pieces[ROTO];
            p.set_build(Build::new(family));
            let id = d.kit.spare().unwrap();
            d.edit_roster(id, Some((p, ROTO)));
            assert_eq!(d.kit.label(id), family.name());
            assert_eq!(d.kit.gm_mask() & (1 << id), 0);
            assert!(d.kit.valid());
        }
        let saved = serde_json::to_string(&d.kit).unwrap();
        assert!(serde_json::from_str::<Kit>(&saved).unwrap() == d.kit);
        for id in d.kit.bank(false) {
            d.edit_roster(id, None);
        }
        assert!(d.play.percussion && d.kit.has(d.play.selected));
        d.edit_roster(SNARE, Some((Kit::default().pieces[SNARE], SNARE)));
        for id in d.kit.bank(true) {
            d.edit_roster(id, None);
        }
        assert_eq!(d.kit.present, 1 << SNARE);
        assert!(d.kit.valid());
    }

    #[test]
    fn the_kit_menu_adds_and_duplicates_a_tuned_piece() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut h = Harness::builder()
            .with_size([1870., 1000.])
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .build_ui_state(|ui, d: &mut Drums| d.roster(ui), Drums::default());
        for label in [
            "Kit pieces…",
            "Vibraphone",
            "Kit pieces…",
            "Duplicate Vibraphone",
        ] {
            h.get_by_label(label).click();
            h.run_steps(4);
        }
        let kit = &h.state().kit;
        assert!(kit.has(FIXED) && kit.has(FIXED + 1));
        assert!(kit.pieces[FIXED].build == kit.pieces[FIXED + 1].build);
        assert_ne!(kit.pieces[FIXED].midi_note, kit.pieces[FIXED + 1].midi_note);
    }

    #[test]
    fn duplicate_roles_keep_their_original_identity_and_independent_construction() {
        let mut k = Kit::default();
        for role in 0..LEFT_KICK {
            let id = k.spare().unwrap();
            k.install(id, k.pieces[role], role);
            assert_eq!(k.role(id), role);
            assert_eq!(k.label(id), k.label(role));
            assert!(k.valid(), "{role}");
            let mut p = k.pieces[id];
            if role == HAT {
                p.open = 1. - p.open;
                assert!(!p.same_construction(&k.pieces[id]));
            }
            let mut v = voice::Voice::new(id, p);
            v.hit(p, 0.5, 0.7, 0.);
            let power: f32 = (0..4096).map(|_| v.frame(p, 0.)[0].powi(2)).sum();
            assert!(power.is_finite() && power > 1e-6, "role {role}");
        }
    }

    #[test]
    fn nineteen_slot_saves_keep_their_master_buses_and_spill() {
        let mut k = Kit::preset(8);
        k.channels[ROOM].spill[LEFT_KICK] = 0.123;
        let mut old = serde_json::to_value(k).unwrap();
        for field in ["pieces", "positions"] {
            old[field].as_array_mut().unwrap().truncate(FIXED);
        }
        old["placement"]["stands"]
            .as_array_mut()
            .unwrap()
            .truncate(FIXED);
        let channels = old["channels"].as_array_mut().unwrap();
        channels.drain(FIXED..N);
        for ch in channels {
            ch["spill"].as_array_mut().unwrap().truncate(FIXED);
        }
        let restored: Kit = serde_json::from_value(old).unwrap();
        assert!(restored.valid());
        assert!(restored.channels[N..] == k.channels[N..]);
        assert!(restored.pieces[..FIXED] == k.pieces[..FIXED]);
        assert_eq!(restored.present, k.present);
    }

    #[test]
    fn added_pieces_keep_their_models_across_build_mics_focus_and_mixer() {
        let mut d = Drums::default();
        let ctx = egui::Context::default();
        let setup = Setup::default();
        for family in FAMILIES {
            let mut p = Kit::default().pieces[ROTO];
            p.set_build(Build::new(family));
            d.edit_roster(FIXED, Some((p, ROTO)));
            let saved = d.kit;
            for page in [0, 2, 3] {
                d.page = page;
                d.desk = Desk::Kit;
                d.drawer = BottomDrawer::Spectrum;
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(1870., 1000.),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        if page == 3 {
                            d.mixer(ui, 950.);
                        } else {
                            d.kit_view(ui, 950., &setup, 440.);
                        }
                    },
                );
                out.textures_delta.clear();
                assert!(saved == d.kit, "{family:?} changed on page {page}");
            }
            d.edit_roster(FIXED, None);
        }
    }
}
