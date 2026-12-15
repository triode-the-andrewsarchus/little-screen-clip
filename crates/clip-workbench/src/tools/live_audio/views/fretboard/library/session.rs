//! Resume the last instrument in each tab without updating named presets.
use super::*;
use audition::{Audition, Sound};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Tab {
    name: Option<String>,
    factory: bool,
    // Unmodified instruments can be recalled by name. Keep a separate working
    // copy only for edits and unnamed setups.
    edits: Option<Preset>,
    sound: Sound,
}

impl Tab {
    fn starter(bass: bool) -> Self {
        Self {
            name: Some(if bass { "J Walk" } else { "S’master" }.into()),
            factory: true,
            edits: None,
            sound: Sound::starter(bass),
        }
    }

    fn original(&self, bass: bool, lib: &Library) -> Option<Selection> {
        let name = self.name.as_ref()?;
        let preset = if self.factory {
            &FACTORY[bass as usize]
                .iter()
                .find(|f| f.name == name)?
                .preset
        } else {
            lib.entries.as_ref()?[bass as usize]
                .get(name)?
                .as_ref()
                .ok()?
        };
        Some(Selection {
            name: name.clone(),
            factory: self.factory,
            preset: preset.clone(),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
struct View {
    bass_active: bool,
    key: Key,
    units: strings::Units,
    play_on_click: bool,
    link_courses: bool,
    pickups: bool,
    left_handed: bool,
    reference_hz: f32,
}

#[derive(Clone, Serialize, Deserialize)]
struct Document {
    view: View,
    guitar: Tab,
    bass: Tab,
}

#[derive(Default)]
pub(super) struct Session {
    last: Option<Document>,
    due: Option<Instant>,
    pub(super) writer: settings::Writer<()>,
}

impl Session {
    pub(super) fn poll(&mut self, ctx: &egui::Context) -> bool {
        self.writer.poll(ctx);
        if self.writer.busy() {
            return true;
        }
        let Some(due) = self.due else { return false };
        if !ctx.input(|i| i.viewport().close_requested()) && Instant::now() < due {
            ctx.request_repaint_after(due.saturating_duration_since(Instant::now()));
            return true;
        }
        self.due = None;
        let Some(doc) = self.last.clone() else {
            return false;
        };
        self.writer.start(ctx, move || {
            let value = toml::Value::try_from(doc).map_err(|e| e.to_string())?;
            AppConfig::save_fretboard(value).map_err(|e| e.to_string())
        });
        true
    }
}

impl Fretboard {
    fn view(&self, music: &music::Music) -> View {
        View {
            bass_active: self.bass,
            key: self.board.key,
            units: self.units,
            play_on_click: self.preview.on_click,
            link_courses: self.board.link_courses,
            pickups: self.pickups,
            left_handed: self.board.lefty,
            reference_hz: music.reference_hz,
        }
    }

    fn tab(&self, music: &music::Music) -> Tab {
        let selected = self.library.selected.as_ref();
        let preset = self.snapshot(music);
        Tab {
            name: selected.map(|s| s.name.clone()),
            factory: selected.is_some_and(|s| s.factory),
            edits: selected
                .is_none_or(|s| s.preset != preset)
                .then_some(preset),
            sound: self.audition[self.bass as usize].sound(),
        }
    }

    fn install(&mut self, bass: bool, tab: &Tab, music: &mut music::Music) {
        let original = tab.original(bass, &self.library);
        let preset = tab
            .edits
            .as_ref()
            .filter(|p| p.valid() && p.instrument.neck.layout.bass == bass)
            .or_else(|| original.as_ref().map(|s| &s.preset))
            .cloned();
        let (preset, selection) = match preset {
            Some(p) => (p, original),
            None => {
                let starter = Tab::starter(bass)
                    .original(bass, &self.library)
                    .expect("built-in starter instrument");
                (starter.preset.clone(), Some(starter))
            }
        };
        self.recall(music, String::new(), preset, false);
        self.library.selected = selection;
        let layout = self.layout();
        self.banks.get_mut(&layout).unwrap().undo = Default::default();
        self.audition[bass as usize] = if tab.sound.valid() {
            Audition::restore(&tab.sound)
        } else {
            Audition::restore(&Sound::starter(bass))
        };
    }

    pub(super) fn restore(&mut self, saved: Option<&toml::Value>, music: &mut music::Music) {
        self.preview.on_click = true;
        let mut doc = saved
            .and_then(|v| v.clone().try_into::<Document>().ok())
            .unwrap_or_else(|| Document {
                view: self.view(music),
                guitar: Tab::starter(false),
                bass: Tab::starter(true),
            });
        let view = doc.view;
        // Install the visible tab last, using normal layout switching to retain
        // the other instrument's fret count, spacing and library selection.
        for bass in [!view.bass_active, view.bass_active] {
            self.install(bass, if bass { &doc.bass } else { &doc.guitar }, music);
        }
        if view.key.root < 12 && view.key.display <= 2 {
            self.board.key = view.key;
        }
        self.units = view.units;
        self.preview.on_click = view.play_on_click;
        self.board.link_courses = view.link_courses;
        self.pickups = view.pickups;
        self.board.lefty = view.left_handed;
        if (390.0..=490.).contains(&view.reference_hz) {
            music.reference_hz = view.reference_hz;
        }
        doc.view = self.view(music);
        self.library.session.last = Some(doc);
    }

    pub(in crate::tools::live_audio::views::fretboard) fn remember(
        &mut self,
        ctx: &egui::Context,
        music: &music::Music,
    ) {
        let view = self.view(music);
        let active = self.tab(music);
        let session = &mut self.library.session;
        let Some(last) = &mut session.last else {
            return;
        };
        let tab = if self.bass {
            &mut last.bass
        } else {
            &mut last.guitar
        };
        if last.view == view && *tab == active {
            return;
        }
        last.view = view;
        *tab = active;
        let delay = Duration::from_millis(400);
        session.due = Some(Instant::now() + delay);
        ctx.request_repaint_after(delay);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::config::WorkbenchConfig;

    #[test]
    fn starter_is_e_blues_with_distinct_playable_rigs_and_no_automatic_write() {
        let mut f = Fretboard::default();
        let mut music = music::Music::default();
        f.configure(&WorkbenchConfig::default(), &mut music);
        assert!(!f.bass && f.preview.on_click);
        assert_eq!(f.library.selected.as_ref().unwrap().name, "S’master");
        assert_eq!(f.board.key.caption(40), "R");
        assert_eq!(f.board.key.caption(46), "♭5");
        let intervals: Vec<_> = (0..12).filter(|&n| f.board.key.degrees[n]).collect();
        assert_eq!(intervals, [0, 3, 5, 6, 7, 10]);
        assert_eq!(f.board.key.root, 4);
        let layout = Layout {
            bass: true,
            count: 4,
        };
        assert_eq!(
            f.library.previous[&layout].0.as_ref().unwrap().name,
            "J Walk"
        );
        for (i, (amp, cab, enabled)) in [
            ("Glass · clean", "Open 1×10", false),
            ("Harbor · clean", "Closed 2×10", true),
        ]
        .into_iter()
        .enumerate()
        {
            let settings = toml::Value::try_from(f.audition[i].sound()).unwrap();
            assert_eq!(settings["amp"].as_str(), Some(amp));
            assert_eq!(settings["cab"].as_str(), Some(cab));
            assert_eq!(settings["compressor"]["enabled"].as_bool(), Some(enabled));
        }
        f.remember(&egui::Context::default(), &music);
        assert!(f.library.session.due.is_none());
    }

    #[test]
    fn resume_keeps_the_active_bass_and_separate_sounds_and_unsaved_guitar_edits() {
        let ctx = egui::Context::default();
        let mut music = music::Music::default();
        let mut f = Fretboard::default();
        let mut config = WorkbenchConfig::default();
        f.configure(&config, &mut music);
        let guitar = f.layout();
        f.banks.get_mut(&guitar).unwrap().instrument.neck.wires[0].cents = -8;
        f.board.key.root = 7;
        f.board.key.display = 2;
        f.preview.on_click = false;
        let mut guitar_sound = toml::Value::try_from(f.audition[0].sound()).unwrap();
        guitar_sound["amp"] = "Custom NAM".into();
        guitar_sound["amp_file"] = "/projects/tone.nam".into();
        guitar_sound["cab"] = "Vintage 4×12".into();
        guitar_sound["compressor"]["amount"] = 0.77.into();
        guitar_sound["drive"] = 6.0.into();
        guitar_sound["input"] = 6.0.into();
        guitar_sound["output"] = (-3.0).into();
        f.audition[0] = Audition::restore(&guitar_sound.try_into().unwrap());
        f.remember(&ctx, &music);
        let bass = FACTORY[1]
            .iter()
            .find(|b| b.name == "Long Reach 6")
            .unwrap();
        f.recall(&mut music, bass.name.into(), bass.preset.clone(), true);
        f.remember(&ctx, &music);
        assert!(f.library.session.due.is_some());
        config.fretboard = Some(toml::Value::try_from(f.library.session.last.unwrap()).unwrap());
        let saved = toml::to_string(&config).unwrap();
        let mut next = Fretboard::default();
        next.configure(&toml::from_str(&saved).unwrap(), &mut music);
        assert!(next.bass && !next.preview.on_click);
        assert_eq!(next.board.key.root, 7);
        assert_eq!(next.board.key.display, 2);
        assert_eq!(next.library.selected.as_ref().unwrap().name, "Long Reach 6");
        assert!(next.snapshot(&music) == bass.preset);
        assert_eq!(next.banks[&guitar].instrument.neck.wires[0].cents, -8);
        for (a, b) in next.audition.iter().zip(&f.audition) {
            assert!(a.sound() == b.sound());
        }
        next.board.key.root = 3;
        next.configure(&config, &mut music);
        assert_eq!(next.board.key.root, 3);
    }
}
