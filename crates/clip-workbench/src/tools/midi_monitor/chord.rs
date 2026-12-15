//! Exact pitch-class matches, with the lowest played key as the slash bass.
//! Prefer a root-position spelling for ambiguous sets (C6 versus Am7/C).
use super::{State, Ui, input};
use little_clip_core::audio::CHROMATIC_NOTE_NAMES as NAMES;

const fn mask(notes: &[u8]) -> u16 {
    let mut bits = 0;
    let mut i = 0;
    while i < notes.len() {
        bits |= 1 << (notes[i] % 12);
        i += 1;
    }
    bits
}
const SHAPES: &[(u16, &str)] = &[
    (mask(&[0, 4, 7]), ""),
    (mask(&[0, 3, 7]), "m"),
    (mask(&[0, 3, 6]), "dim"),
    (mask(&[0, 4, 8]), "aug"),
    (mask(&[0, 2, 7]), "sus2"),
    (mask(&[0, 5, 7]), "sus4"),
    (mask(&[0, 4, 7, 10]), "7"),
    (mask(&[0, 4, 7, 11]), "maj7"),
    (mask(&[0, 3, 7, 10]), "m7"),
    (mask(&[0, 3, 7, 11]), "m(maj7)"),
    (mask(&[0, 3, 6, 10]), "m7b5"),
    (mask(&[0, 3, 6, 9]), "dim7"),
    (mask(&[0, 4, 8, 10]), "7#5"),
    (mask(&[0, 4, 6, 10]), "7b5"),
    (mask(&[0, 5, 7, 10]), "7sus4"),
    (mask(&[0, 2, 7, 10]), "7sus2"),
    (mask(&[0, 4, 7, 9]), "6"),
    (mask(&[0, 3, 7, 9]), "m6"),
    (mask(&[0, 4, 7, 2]), "add9"),
    (mask(&[0, 3, 7, 2]), "m(add9)"),
    (mask(&[0, 4, 7, 9, 2]), "6/9"),
    (mask(&[0, 4, 7, 10, 2]), "9"),
    (mask(&[0, 4, 7, 11, 2]), "maj9"),
    (mask(&[0, 3, 7, 10, 2]), "m9"),
    (mask(&[0, 4, 7, 10, 1]), "7b9"),
    (mask(&[0, 4, 7, 10, 3]), "7#9"),
    (mask(&[0, 4, 7, 10, 2, 5]), "11"),
    (mask(&[0, 3, 7, 10, 2, 5]), "m11"),
    (mask(&[0, 4, 7, 10, 2, 9]), "13"),
    (mask(&[0, 4, 7, 10, 2, 5, 9]), "13"),
];
pub(super) fn name(keys: impl Iterator<Item = u8>) -> Option<String> {
    let mut classes = 0u16;
    let mut lowest = u8::MAX;
    for note in keys {
        classes |= 1 << (note % 12);
        lowest = lowest.min(note);
    }
    if !(3..=7).contains(&classes.count_ones()) {
        return None;
    }
    let bass = usize::from(lowest % 12);
    let doubled = u32::from(classes) * 0x1001;
    for offset in 0..12 {
        let root = (bass + offset) % 12;
        let shape = ((doubled >> root) & 0xfff) as u16;
        if let Some((_, suffix)) = SHAPES.iter().find(|(pattern, _)| *pattern == shape) {
            let mut title = format!("{}{suffix}", NAMES[root]);
            if root != bass {
                title.push('/');
                title.push_str(NAMES[bass]);
            }
            return Some(title);
        }
    }
    None
}

impl State {
    pub(super) fn voice_chords(&self, ui: &mut Ui) {
        if self.solo_key.is_some() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.weak("Chord");
            let mut any = false;
            for (id, device, p) in self.visible_ports() {
                let merged = self.modes.get(id, device).merged(p.zones);
                let channels = p
                    .channels
                    .iter()
                    .enumerate()
                    .filter(|(ch, _)| self.channel.is_none_or(|i| i == *ch));
                let keys = |c: &super::decoder::Channel| {
                    c.keys
                        .into_iter()
                        .enumerate()
                        .filter_map(|(i, v)| (v > 0).then_some(i as u8))
                };
                let mut show = |channel: Option<usize>, symbol: Option<String>| {
                    let Some(symbol) = symbol else { return };
                    if any {
                        ui.separator();
                    }
                    any = true;
                    if self.filter.is_empty() && self.ports.len() > 1 {
                        ui.label(input::caption(id, device));
                    }
                    if let Some(ch) = channel {
                        ui.weak(format!("Ch {}", ch + 1));
                    }
                    ui.strong(symbol).on_hover_text(
                        "Sounding MIDI keys, including sustain. A slash marks the bass note.",
                    );
                };
                if merged {
                    show(None, name(channels.flat_map(|(_, c)| keys(c))));
                } else {
                    for (ch, c) in channels {
                        show(Some(ch), name(keys(c)));
                    }
                }
            }
            if !any {
                ui.weak("—");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recognizes_inversions_doublings_and_extensions_without_guessing_missing_keys() {
        for (notes, label) in [
            (&[67, 60, 64, 72][..], "C"),
            (&[64, 67, 72], "C/E"),
            (&[43, 60, 64], "C/G"),
            (&[57, 60, 64], "Am"),
            (&[60, 63, 66, 69], "Cdim7"),
            (&[60, 65, 67], "Csus4"),
            (&[60, 64, 67, 71], "Cmaj7"),
            (&[60, 64, 67, 69], "C6"),
            (&[57, 60, 64, 67], "Am7"),
            (&[59, 62, 65, 67], "G7/B"),
            (&[61, 65, 68, 71, 75], "C#9"),
        ] {
            assert_eq!(name(notes.iter().copied()).as_deref(), Some(label));
        }
        for notes in [&[][..], &[60, 72, 84], &[64, 67], &[60, 61, 62, 63]] {
            assert!(name(notes.iter().copied()).is_none());
        }
    }

    #[test]
    fn voices_keep_chords_separate_by_input_and_respect_channel_filter() {
        use egui_kittest::kittest::Queryable;
        let mut state = State::default();
        for (input, channel, notes) in [
            ("Upper", 0, [60, 64, 67, 71]),
            ("Lower", 1, [62, 65, 69, 72]),
        ] {
            let port = state.ports.entry(input.into()).or_default();
            for key in notes {
                port.parse(&[0x90 + channel, key, 90], 0);
            }
        }
        let mut h = egui_kittest::Harness::builder()
            .with_size([1160., 550.])
            .build_ui_state(|ui, state| state.voices(ui), state);
        h.get_by_label("Dm7");
        h.get_by_label("Cmaj7");
        h.state_mut().channel = Some(1);
        h.run();
        h.get_by_label("Dm7");
        assert!(h.query_by_label("Cmaj7").is_none());
        h.state_mut().filter = "Upper".into();
        h.run();
        assert!(h.query_by_label("Dm7").is_none());
    }
}
