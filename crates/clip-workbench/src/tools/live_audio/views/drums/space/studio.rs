//! The inspector listens to the same prepared paths as the instrument.
//! No audio thread, graphics resources or synthesis state live in the view.
use super::*;
use egui::ComboBox;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(in super::super) enum Tab {
    #[default]
    Place,
    Paths,
    Modes,
    Room,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Handle {
    Body(usize),
    Mic(Destination),
    Kit,
    Rug,
}

pub(in super::super) struct Editor {
    pub(super) camera: view::Camera,
    pub(in super::super) tab: Tab,
    pub(super) target: Destination,
    pub(in super::super) solo_mic: bool,
    pub(super) focus: Handle,
    pub(super) path: [Option<Wall>; 2],
    pub(super) rear: bool,
    pub(super) order: [u8; 3],
    pub(super) spill_from: Option<usize>,
    pub(super) chart: chart::Plot,
}
impl Default for Editor {
    fn default() -> Self {
        Self {
            camera: Default::default(),
            tab: Tab::default(),
            target: Destination::Room(0),
            solo_mic: false,
            focus: Handle::Mic(Destination::Room(0)),
            path: [Some(Wall::Floor), None],
            rear: false,
            order: [0, 1, 0],
            spill_from: None,
            chart: Default::default(),
        }
    }
}

pub(super) fn key(path: &Arrival) -> [Option<Wall>; 2] {
    path.ray.bounces.map(|hit| hit.map(|h| h.wall))
}

pub(super) struct Study {
    pub g: Geometry,
    pub id: usize,
    pub rear: bool,
    pub pitch: Option<f32>,
    pub label: &'static str,
    pub room: Room,
    pub target: Destination,
    pub mic: Capsule,
    pub origin: Point,
    pub direct: sound::paths::Direct,
    pub fixed: bool,
    pub paths: Vec<Arrival>,
    pub bank: Arc<Spectrum>,
}
impl Study {
    pub fn new(k: &Kit, id: usize, target: Destination, rear: bool, bank: Arc<Spectrum>) -> Self {
        let g = Geometry::new(k);
        let p = Projector {
            id,
            geometry: &g,
            kit: k,
            target,
        };
        let mic = target.mic(&g);
        let rear = rear && !p.spill();
        let origin = p.origin(rear);
        let mut paths = p.images(rear);
        paths.retain(|a| a.score() > 1e-12);
        paths.sort_by(|a, b| a.ray.distance.total_cmp(&b.ray.distance));
        let (arrival, direct) = p.direct(rear);
        paths.insert(0, arrival);
        Self {
            g,
            id,
            rear,
            label: k.label(id),
            pitch: (k.pieces[id].build.is_none() && !metal(k.role(id)))
                .then(|| k.pieces[id].pitch(id)),
            room: k.space,
            target,
            mic,
            origin,
            paths,
            direct,
            fixed: matches!(target, Destination::Room(_)) && k.ambience != Ambience::Modeled,
            bank,
        }
    }
    pub fn ms(&self, path: &Arrival) -> f32 {
        self.direct.delay(path) * 1000. / voice::RATE
    }
    pub fn selected(&self, editor: &Editor) -> usize {
        self.paths
            .iter()
            .position(|p| key(p) == editor.path)
            .unwrap_or(0)
    }
    pub fn nearest(&self, hz: f32) -> Option<Mode> {
        self.bank
            .modes
            .iter()
            .min_by(|a, b| {
                (a.frequency - hz)
                    .abs()
                    .total_cmp(&(b.frequency - hz).abs())
            })
            .copied()
    }
    pub fn mode(&self, editor: &Editor) -> Option<Mode> {
        self.bank
            .modes
            .iter()
            .find(|m| m.order == editor.order)
            .or(self.bank.modes.first())
            .copied()
    }
}

pub(super) fn mic_name(d: Destination, k: &Kit) -> String {
    match d {
        Destination::Room(side) => format!("Room {}", ["L", "R"][side]),
        Destination::Overhead(side) => format!("Overhead {}", ["L", "R"][side]),
        Destination::Close(i, bottom) => {
            let face = k.pieces[i].mic_names(i)[usize::from(bottom)];
            format!("{} · {face}", k.label(i))
        }
    }
}

impl Editor {
    fn choose_mic(&mut self, ui: &mut Ui, k: &Kit, id: usize) {
        if let Destination::Close(i, _) = self.target
            && (!k.has(i) || percussion(i) != percussion(id))
        {
            self.target = Destination::Close(id, false);
        }
        let before = self.target;
        ComboBox::from_id_salt("destination")
            .width(170.)
            .height(525.)
            .selected_text(mic_name(before, k))
            .show_ui(ui, |ui| {
                for target in [
                    Destination::Room(0),
                    Destination::Room(1),
                    Destination::Overhead(0),
                    Destination::Overhead(1),
                ] {
                    ui.selectable_value(&mut self.target, target, mic_name(target, k));
                }
                ui.separator();
                for i in std::iter::once(id).chain(k.bank(percussion(id)).filter(|i| *i != id)) {
                    for side in 0..2 {
                        let d = Destination::Close(i, side == 1);
                        ui.selectable_value(&mut self.target, d, mic_name(d, k));
                    }
                }
            });
        if self.target != before || matches!(self.focus, Handle::Mic(_)) {
            self.focus = Handle::Mic(self.target);
        }
        if matches!(self.focus, Handle::Body(_)) {
            self.focus = Handle::Body(id);
        }
    }
    fn study(&self, ui: &Ui, k: &Kit, id: usize) -> Study {
        Study::new(
            k,
            id,
            self.target,
            self.rear && matches!(k.role(id), KICK | SNARE),
            spectrum(ui, &k.space),
        )
    }
    pub(super) fn focus(&mut self, handle: Handle) {
        self.focus = handle;
        if let Handle::Mic(d) = handle {
            self.target = d;
        }
    }
    pub(in super::super) fn focus_mic(&mut self, dest: Destination) {
        self.tab = Tab::Place;
        self.target = dest;
        self.focus = Handle::Mic(dest);
    }
}

impl Drums {
    // Audition is a temporary override. Never retarget the strike or edit
    // the user's mixer solo mask while comparing microphones.
    pub(in super::super) fn monitor_play(&mut self) -> Play {
        let mut play = self.play;
        if self.desk != Desk::Room || play.bypass_mics || self.pad_view.visible {
            self.room.solo_mic = false;
        }
        if self.room.solo_mic {
            let (group, bus, side) = match self.room.target {
                Destination::Close(id, bottom) => (1 + usize::from(bottom), id, None),
                Destination::Overhead(side) => (3, OVERHEAD, Some(side)),
                Destination::Room(side) => (4, ROOM, Some(side)),
            };
            play.solo = group;
            play.solos = 1 << bus;
            play.solo_side = side;
        }
        play
    }

    fn path_bar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Source");
            let mut id = self.play.selected;
            ComboBox::from_id_salt("acoustic-source")
                .width(125.)
                .selected_text(self.kit.label(id))
                .show_ui(ui, |ui| {
                    for i in self.kit.bank(self.play.percussion) {
                        ui.selectable_value(&mut id, i, self.kit.label(i));
                    }
                });
            if id != self.play.selected {
                self.select(id);
                self.room.focus(Handle::Body(id));
            }
            if ui
                .button("Strike")
                .on_hover_text("Play the selected source · Space")
                .clicked()
            {
                self.strike();
            }
            if matches!(self.kit.role(id), KICK | SNARE)
                && !matches!(self.room.target,Destination::Close(other,_) if other!=id)
            {
                ui.selectable_value(
                    &mut self.room.rear,
                    false,
                    if self.kit.role(id) == KICK {
                        "Centre"
                    } else {
                        "Batter"
                    },
                );
                ui.selectable_value(&mut self.room.rear, true, "Resonant");
            }
            ui.separator();
            ui.label("Mic");
            self.room.choose_mic(ui, &self.kit, id);
            if ui.toggle_value(&mut self.room.solo_mic, "Solo mic")
                .on_hover_text("Hear only this microphone, including spill. Keeps the strike source and mixer solos intact.")
                .changed() && self.room.solo_mic {
                self.play.bypass_mics = false;
            }
            if self.play.bypass_mics {
                if ui.button("Hear microphones").clicked() {
                    self.play.bypass_mics = false;
                }
            } else if self.kit.ambience != Ambience::Modeled
                && matches!(self.room.target, Destination::Room(_))
            {
                ui.weak("Fixed recording active · virtual pair shown for comparison");
                if ui.button("Use modeled pair").clicked() {
                    self.kit.ambience = Ambience::Modeled;
                }
            }
        });
    }

    fn lab(&mut self, ui: &mut Ui, reference: f32) {
        self.transport(ui);
        self.path_bar(ui);
        let id = self.play.selected;
        let e = &mut self.room;
        let k = &mut self.kit;
        let study = e.study(ui, k, id);
        let width = ui.available_width();
        let right = (width * 0.30).clamp(342., 440.);
        let left = (width - right - ui.spacing().item_spacing.x).max(200.);
        let height = ui.available_height();
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                vec2(left, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    let chart_h = (height * 0.255).clamp(158., 365.);
                    view::show(ui, k, e, &study, chart_h);
                    chart::show(ui, e, &study);
                },
            );
            ui.allocate_ui_with_layout(
                vec2(right, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    inspect::show(ui, k, e, &study, reference);
                },
            );
        });
        if let Handle::Body(i) = e.focus
            && i != id
        {
            self.select(i);
        }
    }

    pub(in super::super) fn room_view(&mut self, ui: &mut Ui, reference: f32) {
        self.lab(ui, reference);
    }
}
