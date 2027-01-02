//! All recipes produce normal, editable inserts and modulation sources.
use super::{Editor, Studio};
use clip_timeline::{
    Id, Project, Track,
    audacity::{Builtin, Effect},
    compression::Model,
    effects::{
        Insert, MAX_INSERTS, MAX_SOURCES, Rack, Unit,
        modulation::{Follower, Source, Target},
    },
    equalizer::{Band, Shape},
};
use egui::{Button, Ui};

pub(super) enum Add {
    Native(Unit),
    Builtin(Builtin),
    Tremolo,
    Follow,
}

impl Add {
    fn source(&self) -> bool {
        matches!(
            self,
            Self::Tremolo | Self::Follow | Self::Builtin(Builtin::Wahwah)
        )
    }
    fn insert(self, rack: &mut Rack, rate: u32) {
        match self {
            Self::Native(unit) => rack.entries.push(Insert::new(unit)),
            Self::Builtin(kind) => rack.add_builtin(
                Effect {
                    kind,
                    active: true,
                    version: 4,
                    parameters: Default::default(),
                },
                rate,
            ),
            Self::Tremolo => rack.tremolo(),
            Self::Follow => {
                let mut entry = Insert::new(Unit::eq([Band {
                    q: 2.2,
                    ..Band::new(Shape::HighCut, 200., 0.)
                }]));
                entry.map(rack.sources.len(), Target::Frequency(0), 4.5);
                rack.sources.push(Source::Follower(Follower::default()));
                rack.entries.push(entry);
            }
        }
    }
}

pub(super) const COMPRESSORS: [(Model, &str); 5] = [
    (Model::Clean, "Clean"),
    (Model::Fet, "FET"),
    (Model::Optical, "Optical"),
    (Model::Bus, "Bus"),
    (Model::VariMu, "Variable bias"),
];

pub(super) fn insert_name(entry: &Insert) -> String {
    match &entry.unit {
        Unit::Compressor(c) => {
            let name = COMPRESSORS
                .iter()
                .find(|(m, _)| *m == c.model)
                .map(|p| p.1)
                .unwrap_or("Stereo");
            format!("{name} compressor")
        }
        Unit::Equalizer(_) => entry.origin().map_or_else(
            || entry.unit.name().into(),
            |v| format!("EQ · {}", v.name()),
        ),
        _ => entry.unit.name().into(),
    }
}

pub(super) fn find(p: &Project, id: Id) -> Option<&Rack> {
    if id == 0 {
        Some(&p.master_effects)
    } else {
        Some(&p.track(id)?.effects)
    }
}

fn catalog(ui: &mut Ui) -> Option<Add> {
    let mut picked = None;
    if ui.button("Parametric EQ").clicked() {
        picked = Some(Add::Native(Unit::eq([])));
    }
    ui.menu_button("Filter presets", |ui| {
        for (name, shape, hz) in [
            ("Low cut", Shape::LowCut, 80.),
            ("High cut", Shape::HighCut, 12000.),
            ("Notch", Shape::Notch, 60.),
            ("Band pass", Shape::BandPass, 1000.),
            ("Tilt", Shape::Tilt, 800.),
        ] {
            if ui.button(name).clicked() {
                picked = Some(Add::Native(Unit::eq([Band::new(shape, hz, 0.)])));
            }
        }
        if ui.button("31-band graphic").clicked() {
            picked = Some(Add::Native(Unit::graphic()));
        }
    });
    ui.menu_button("Compressor", |ui| {
        for (model, name) in COMPRESSORS {
            if ui.button(name).clicked() {
                picked = Some(Add::Native(Unit::compressor(model)));
            }
        }
    });
    if ui.button("Stereo utility").clicked() {
        picked = Some(Add::Native(Unit::Utility(Default::default())));
    }
    ui.separator();
    if ui.button("Tremolo    ·    LFO → Level").clicked() {
        picked = Some(Add::Tremolo);
    }
    if ui.button("Auto-wah    ·    Follower → Filter").clicked() {
        picked = Some(Add::Follow);
    }
    ui.menu_button("Audacity effects", |ui| {
        for kind in Builtin::ALL {
            if ui.button(kind.name()).clicked() {
                picked = Some(Add::Builtin(kind));
            }
        }
    });
    if picked.is_some() {
        ui.close();
    }
    picked
}

enum Change {
    Toggle,
    Open,
    Up,
    Down,
    Duplicate,
    Delete,
}

impl Studio {
    pub(in crate::arrangement) fn fx_add(&mut self, ui: &mut Ui, id: Id, label: &str) {
        if let Some(add) = ui.menu_button(label, catalog).inner.flatten() {
            self.fx_create(id, add);
        }
    }

    pub(super) fn fx_rack(&mut self, id: Id) -> Option<&mut Rack> {
        let p = &mut self.doc.edit().project;
        if id == 0 {
            Some(&mut p.master_effects)
        } else {
            Some(&mut p.track_mut(id)?.effects)
        }
    }

    pub(super) fn fx_create(&mut self, id: Id, add: Add) {
        let rate = self.doc.project().rate;
        let Some(rack) = self.fx_rack(id) else {
            return;
        };
        let i = rack.entries.len();
        if i >= MAX_INSERTS || (add.source() && rack.sources.len() >= MAX_SOURCES) {
            self.warning = Some("No space for another device or modulator on this channel".into());
            return;
        }
        let new_source = add.source().then_some(rack.sources.len());
        add.insert(rack, rate);
        self.fx.select((id, i));
        if let Some(source) = new_source {
            self.fx.patch.focus(source, false);
        }
    }

    pub(in crate::arrangement) fn fx_strip(
        &mut self,
        ui: &mut Ui,
        row: Option<&Track>,
        ink: super::Ink,
    ) {
        let id = row.map_or(0, |t| t.id);
        let data = self.doc.snapshot();
        let Some(rack) = find(&data.project, id) else {
            return;
        };
        if rack.entries.is_empty() {
            return;
        }
        ui.push_id(("fx-strip", id), |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(rack.active, "FX")
                    .on_hover_text("Bypass this insert chain")
                    .clicked()
                    && let Some(r) = self.fx_rack(id)
                {
                    r.active = !rack.active;
                }
                ui.small(format!(
                    "{} inserts    ·    {} modulators",
                    rack.entries.len(),
                    rack.sources.len()
                ));
            });
            ui.spacing_mut().item_spacing.y = 2.;
            for (i, entry) in rack.entries.iter().enumerate() {
                let change = ui.push_id(i, |ui| self.fx.row(ui, id, i, entry, ink)).inner;
                if let Some(action) = change {
                    self.fx_change(id, i, action);
                    break;
                }
            }
        });
    }

    fn fx_change(&mut self, id: Id, i: usize, change: Change) {
        if matches!(change, Change::Open) {
            self.fx.select((id, i));
            return;
        }
        let Some(rack) = self.fx_rack(id) else {
            return;
        };
        let n = rack.entries.len();
        if i >= n {
            return;
        }
        match change {
            Change::Toggle => rack.entries[i].active = !rack.entries[i].active,
            Change::Delete => {
                rack.entries.remove(i);
                self.fx.close_channel(id);
            }
            Change::Duplicate if n < MAX_INSERTS => {
                rack.entries.insert(i + 1, rack.entries[i].clone());
                self.fx.select((id, i + 1));
            }
            Change::Up if i > 0 => {
                rack.entries.swap(i, i - 1);
                self.fx.select((id, i - 1));
            }
            Change::Down if i + 1 < n => {
                rack.entries.swap(i, i + 1);
                self.fx.select((id, i + 1));
            }
            _ => {}
        }
    }
}

impl Editor {
    fn row(
        &self,
        ui: &mut Ui,
        id: Id,
        i: usize,
        entry: &Insert,
        ink: super::Ink,
    ) -> Option<Change> {
        let mut change = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            let color = if entry.active { ink.focus } else { ink.dim };
            if ui
                .add(Button::new(
                    egui::RichText::new(format!("{:02}", i + 1)).color(color),
                ))
                .on_hover_text("Toggle this insert")
                .clicked()
            {
                change = Some(Change::Toggle);
            }
            let width = (ui.available_width() - 35.).max(40.);
            if ui
                .add_sized(
                    [width, 25.],
                    Button::new(insert_name(entry))
                        .selected(self.focus == Some((id, i)))
                        .truncate(),
                )
                .on_hover_text("Open device controls")
                .clicked()
            {
                change = Some(Change::Open);
            }
            ui.menu_button("⋯", |ui| {
                for (title, action) in [
                    ("Move up", Change::Up),
                    ("Move down", Change::Down),
                    ("Duplicate", Change::Duplicate),
                    ("Remove", Change::Delete),
                ] {
                    if ui.button(title).clicked() {
                        change = Some(action);
                        ui.close();
                    }
                }
            });
        });
        change
    }
}
