use super::*;
use clip_harness::model::ConnectorDef;

fn field(ui: &mut Ui, title: &str, value: &mut String) {
    ui.horizontal(|ui| {
        ui.label(title);
        ui.add(egui::TextEdit::singleline(value).desired_width(ui.available_width()));
    });
}
fn number<T: egui::emath::Numeric>(ui: &mut Ui, title: &str, value: &mut T, max: T) {
    ui.horizontal(|ui| {
        ui.label(title);
        ui.add(egui::DragValue::new(value).range(T::from_f64(0.)..=max));
    });
}
mod catalog;
fn variants(ui: &mut Ui, def: &ConnectorDef, d: &mut Item) {
    let old = d.gender();
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut d.plug, true, def.gender_labels.plug);
        ui.selectable_value(&mut d.plug, false, def.gender_labels.receptacle);
    });
    if old != d.gender() && product(def.id, old).is_some_and(|prod| prod.housing == d.mpn) {
        d.make.clear();
        d.mpn.clear();
        d.contact.clear();
    }
    if def.profiles.len() > 1 {
        egui::ComboBox::from_id_salt("profile")
            .selected_text(def.profile(&d.profile).name)
            .show_ui(ui, |ui| {
                for p in def.profiles {
                    ui.selectable_value(&mut d.profile, p.id.into(), p.name);
                }
            });
    }
}
fn reference(ui: &mut Ui, d: &mut Item) {
    if let Some(p) = product(&d.part, d.gender()) {
        crate::harness::product_details(ui, &p);
        if ui.button("Use this combination").clicked() {
            d.make = p.make.into();
            d.mpn = p.housing.into();
            d.contact = p.contact.into();
        }
    } else {
        ui.weak("Generic geometry · check part drawing");
    }
}
fn connector_settings(ui: &mut Ui, d: &mut Item) {
    ui.label("Match cavity IDs to the part. Changing the profile keeps authored labels.");
    if let Some(def) = d.definition() {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(60., 45.), Sense::hover());
            faces::thumbnail(ui, rect, def, d.gender());
            ui.strong(def.name);
        });
        variants(ui, def, d);
        reference(ui, d);
    }
    ui.collapsing("Bind a different housing", |ui| {
        egui::ComboBox::from_id_salt("housing")
            .selected_text(d.definition().map_or("Unassigned", |c| c.short_name))
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(d.part.is_empty(), "Unassigned")
                    .clicked()
                {
                    d.part.clear();
                    d.profile.clear();
                }
                for def in connectors() {
                    if ui.selectable_label(d.part == def.id, def.name).clicked() {
                        d.part = def.id.into();
                        d.profile = def.profiles[0].id.into();
                        d.plug = def.canonical_gender == Gender::Plug;
                    }
                }
            });
    });
    field(ui, "Mate ID", &mut d.mate);
    field(ui, "Contact", &mut d.contact);
    ui.checkbox(&mut d.required, "All contacts required");
    ui.checkbox(&mut d.splice, "Splice · allow shared terminal");
}
fn cable_settings(ui: &mut Ui, d: &mut Item) {
    field(ui, "Branch", &mut d.route);
    number(ui, "Run (mm)", &mut d.mm, 1_000_000);
    number(ui, "Allowance (mm)", &mut d.slack, 10_000);
    number(ui, "Gauge (AWG)", &mut d.awg, 50);
    number(ui, "Strip (mm)", &mut d.strip, 1000);
    ui.small("Zero leaves a specification unset. Use confirmed tooling dimensions.");
    ui.checkbox(&mut d.pair, "Keep as twisted pair");
    ui.checkbox(&mut d.drain, "Terminate shield at both ends");
}
pub(super) struct Placement {
    pub(super) name: String,
    pub(super) item: Item,
    pub(super) cores: usize,
    pub(super) shield: bool,
    bundle: bool,
    pub(super) dragging: bool,
}

fn contacts(def: &ConnectorDef) -> usize {
    def.pins
        .iter()
        .filter(|p| p.shape != clip_harness::model::PinShape::MissingKey)
        .count()
}

impl Placement {
    pub(super) fn rows(&self) -> usize {
        if self.cores > 0 {
            self.cores + usize::from(self.shield)
        } else if let Some(c) = self.item.definition() {
            contacts(c)
        } else {
            self.item.pins.max(1) as usize
        }
    }

    pub(super) fn change(mut self, position: Option<[i32; 2]>) -> Change {
        self.item.position = position;
        Change::Place {
            name: self.name,
            item: self.item,
            cores: self.cores,
            shield: self.shield,
            bundle: self.bundle,
        }
    }
}

#[derive(Default)]
pub(super) struct Library {
    catalog: catalog::Catalog,
    part: String,
    custom_pins: u16,
    template: Item,
    cores: usize,
    shield: bool,
    bundle: bool,
    pub(super) designator: String,
}

impl Library {
    fn choose(&mut self, id: &str, item: Item) {
        self.part = id.into();
        self.designator.clear();
        self.custom_pins = item.pins.max(1);
        self.template = item;
    }

    fn categories(&mut self, ui: &mut Ui, build: &Build) {
        ui.horizontal_wrapped(|ui| {
            for (title, id) in [
                ("Connector", ""),
                ("Cable", "@cable"),
                ("Splice", "@splice"),
                ("Custom", "@custom"),
            ] {
                let selected = self.part == id || id.is_empty() && !self.part.starts_with('@');
                if ui.selectable_label(selected, title).clicked() {
                    self.choose(id, Item::default());
                }
            }
        });
        if !build.favorites.is_empty() {
            egui::ComboBox::from_id_salt("library_favorites")
                .selected_text("Project favorites")
                .show_ui(ui, |ui| {
                    for (key, item) in &build.favorites {
                        if ui.selectable_label(false, key).clicked() {
                            self.choose(
                                if item.part.is_empty() {
                                    "@custom"
                                } else {
                                    &item.part
                                },
                                item.clone(),
                            );
                        }
                    }
                });
        }
    }

    fn detail(&mut self, ui: &mut Ui) {
        let item = &mut self.template;
        match self.part.as_str() {
            "@cable" => {
                ui.horizontal(|ui| {
                    ui.label("Conductors");
                    ui.add(egui::DragValue::new(&mut self.cores).range(1..=128));
                });
                ui.checkbox(&mut self.shield, "Separate shield");
                ui.checkbox(&mut self.bundle, "Bundle individual wires");
                cable_settings(ui, item);
            }
            "@splice" => {
                item.splice = true;
                ui.label("One common junction. Connect each branch conductor here.");
            }
            "@custom" => {
                ui.horizontal(|ui| {
                    ui.label("Pins");
                    ui.add(egui::DragValue::new(&mut self.custom_pins).range(1..=512));
                });
                item.pins = self.custom_pins;
                field(ui, "Manufacturer", &mut item.make);
                field(ui, "Part no.", &mut item.mpn);
                field(ui, "Contact", &mut item.contact);
            }
            _ => {
                let Some(def) = item.definition() else {
                    return;
                };
                variants(ui, def, item);
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 139.), Sense::hover());
                faces::draw_connector(
                    ui,
                    rect,
                    def,
                    def.profile(&item.profile),
                    &faces::RenderOptions {
                        gender: item.gender(),
                        ..Default::default()
                    },
                );
                reference(ui, item);
                if !item.mpn.is_empty() {
                    ui.small(format!("Selected {}", item.mpn));
                }
            }
        }
    }

    fn placement(&self, dragging: bool) -> Placement {
        let cable = self.part == "@cable";
        Placement {
            name: self.designator.trim().into(),
            item: self.template.clone(),
            dragging,
            cores: if cable { self.cores.max(1) } else { 0 },
            shield: cable && self.shield,
            bundle: cable && self.bundle,
        }
    }

    fn configure(&mut self, ui: &mut Ui, m: &Model) -> Option<bool> {
        if let Some(def) = self.template.definition() {
            let mut back = false;
            ui.horizontal_wrapped(|ui| {
                back = ui
                    .add(ButtonRole::Secondary.for_ui(ui, "‹ Library"))
                    .clicked();
                ui.strong(def.name);
            });
            if back {
                self.choose("", Item::default());
                return None;
            }
        }
        let h = m.editable.harness();
        if self.designator.is_empty() && !ui.memory(|m| m.has_focus(ui.scope_id().with("part_id")))
        {
            let prefix = match self.part.as_str() {
                "@cable" => "W",
                "@splice" => "S",
                _ => "J",
            };
            self.designator = next_name(h, prefix);
        }
        let id = ui.scope_id().with("part_id");
        ui.horizontal(|ui| {
            ui.label("ID");
            ui.add(
                egui::TextEdit::singleline(&mut self.designator)
                    .id(id)
                    .desired_width(ui.available_width()),
            );
        });
        let name = self.designator.trim();
        let taken =
            h.connectors.iter().any(|c| c.name == name) || h.cables.iter().any(|c| c.name == name);
        let mut auto = None;
        ui.add_enabled_ui(!name.is_empty() && !taken, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(ButtonRole::Primary.for_ui(ui, "Place on canvas"))
                    .on_hover_text("Click the board to set the position")
                    .clicked()
                {
                    auto = Some(false);
                }
                if ui
                    .add(ButtonRole::Secondary.for_ui(ui, "Auto place"))
                    .on_hover_text("Insert into an open space and fit the board")
                    .clicked()
                {
                    auto = Some(true);
                }
            });
        });
        if taken {
            ui.colored_label(ui.visuals().error_fg_color, "This ID is in use.");
        }
        ui.separator();
        self.cores = self.cores.max(1);
        ScrollArea::vertical()
            .id_salt(("part_details", self.part.clone()))
            .auto_shrink([false, false])
            .show(ui, |ui| self.detail(ui));
        auto
    }
}

impl WireEditor {
    pub(super) fn library(&mut self, ui: &mut Ui, m: &Model, drag: bool) {
        if let Some(p) = &self.designer.placing {
            ui.strong(format!("Placing {}", p.name));
            ui.label("Choose a clear spot on the board. Press Escape to cancel.");
            if ui.add(ButtonRole::Secondary.for_ui(ui, "Cancel")).clicked() {
                self.designer.placing = None;
            }
            return;
        }
        let lib = &mut self.designer.library;
        lib.categories(ui, &m.build);
        if lib.part.is_empty() {
            if let Some((item, dragging)) = lib.catalog.browse(ui, drag) {
                if dragging {
                    self.designer.placing = Some(Placement {
                        name: next_name(m.editable.harness(), "J"),
                        item,
                        cores: 0,
                        shield: false,
                        bundle: false,
                        dragging,
                    });
                } else {
                    lib.choose(item.definition().unwrap().id, item);
                }
            }
            return;
        }
        if let Some(auto) = lib.configure(ui, m) {
            let part = lib.placement(false);
            self.designer.tab = Tab::Design;
            self.designer.narrow = false;
            if auto {
                self.designer.camera.fitted = false;
                self.queue(part.change(None));
            } else {
                self.designer.placing = Some(part);
            }
        }
    }
    pub(super) fn properties(&mut self, ui: &mut Ui, m: &Model) {
        let Some(e) = self.selected else {
            ui.label("Select a block or terminal first.");
            return;
        };
        let h = m.editable.harness();
        let name = owner(h, e);
        let cable = matches!(e, Endpoint::Cable { .. });
        let draft = self
            .designer
            .draft
            .get_or_insert_with(|| (name.to_owned(), m.build.items[name].clone()));
        if draft.0 != name {
            *draft = (name.into(), m.build.items[name].clone());
        }
        let d = &mut draft.1;
        ui.heading(name);
        let mut save = false;
        let changed = *d != m.build.items[name];
        ui.horizontal_wrapped(|ui| {
            save = ui
                .add_enabled(changed, ButtonRole::Primary.for_ui(ui, "Apply properties"))
                .clicked();
            if ui
                .add_enabled(changed, ButtonRole::Secondary.for_ui(ui, "Reset"))
                .clicked()
            {
                *d = m.build.items[name].clone();
            }
        });
        ui.separator();
        let mut favorite = false;
        let mut remove = false;
        let confirm = &mut self.designer.confirm_remove;
        ScrollArea::vertical()
            .id_salt(("part_properties", name))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                favorite = part_fields(ui, m, e, d);
                ui.separator();
                if *confirm {
                    ui.label("Remove the entire isolated component?");
                    remove = ui.button(format!("Remove {name}")).clicked();
                    if ui.button("Keep").clicked() {
                        *confirm = false;
                    }
                } else if ui.button("Remove part…").clicked() {
                    *confirm = true;
                }
            });
        if remove {
            self.select(None);
            self.queue(Change::Remove {
                name: name.into(),
                cable,
            });
            return;
        }
        if save || favorite {
            let mut value = d.clone();
            self.save_build(|b| {
                if favorite {
                    value.position = None;
                    value.mate.clear();
                    if let Endpoint::Connector(i) | Endpoint::Pin { connector: i, .. } = e {
                        value.pins = h.connectors[i].pins.len() as u16;
                    }
                    let key = if value.mpn.is_empty() {
                        name
                    } else {
                        &value.mpn
                    };
                    b.favorites.insert(key.into(), value);
                } else {
                    b.items.insert(name.into(), value);
                }
            });
        }
    }
}

/// Returns a request to remember the displayed settings as a reusable part.
/// Only connectors can become project favorites.
fn part_fields(ui: &mut Ui, m: &Model, e: Endpoint, d: &mut Item) -> bool {
    let cable = matches!(e, Endpoint::Cable { .. });
    if cable {
        cable_settings(ui, d);
    } else {
        if let Endpoint::Pin { connector, pin } = e {
            let id = &m.editable.harness().connectors[connector].pins[pin].id;
            pin_role(ui, d, id, &m.report.names[&e]);
        }
        connector_settings(ui, d);
    }
    order_details(ui, d);
    !cable
        && ui
            .add(ButtonRole::Secondary.for_ui(ui, "Save to project favorites"))
            .clicked()
}

fn order_details(ui: &mut Ui, d: &mut Item) {
    field(ui, "Make", &mut d.make);
    field(ui, "Part no.", &mut d.mpn);
    egui::ComboBox::from_id_salt("accessory")
        .selected_text(if d.accessory.is_empty() {
            "Add accessory"
        } else {
            &d.accessory
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut d.accessory, String::new(), "None");
            for &a in ACCESSORIES {
                ui.selectable_value(&mut d.accessory, a.into(), a);
            }
        });
    if !d.accessory.is_empty() {
        field(ui, "Item", &mut d.accessory);
        d.quantity = d.quantity.max(1);
        number(ui, "Quantity", &mut d.quantity, 10000);
    }
    ui.add(
        egui::TextEdit::multiline(&mut d.note)
            .desired_rows(2)
            .hint_text("Crimp, assembly or tooling notes"),
    );
}

fn pin_role(ui: &mut Ui, d: &mut Item, id: &PinId, title: &str) {
    use clip_harness::model::PinRole::{self, *};
    let key = format!("{id:?}");
    let mut role = d.roles.get(&key).copied();
    egui::ComboBox::from_label(title)
        .selected_text(role.map_or("Profile role", PinRole::label))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut role, None, "Profile role");
            for value in [
                PowerPos, PowerNeg, Ground, Data, DiffPos, DiffNeg, Clock, AudioHot, AudioCold,
                Control, Shield, NcKey,
            ] {
                ui.selectable_value(&mut role, Some(value), value.label());
            }
        });
    if let Some(r) = role {
        d.roles.insert(key, r);
    } else {
        d.roles.remove(&key);
    }
}
