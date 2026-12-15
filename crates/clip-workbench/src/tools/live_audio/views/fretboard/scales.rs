use super::*;
use little_clip_core::audio::CHROMATIC_NOTE_NAMES;

const FLATS: [&str; 12] = [
    "C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B",
];
const DEGREES: [&str; 12] = [
    "R", "♭2", "2", "♭3", "3", "4", "♭5", "5", "♭6", "6", "♭7", "7",
];
// Index by distance from the tonic, independently of octave and spelling.
pub(super) fn interval_color(degree: usize) -> Color32 {
    let [r, g, b] = [
        [255, 110, 93],
        [249, 163, 199],
        [252, 211, 113],
        [198, 162, 245],
        [123, 199, 252],
        [141, 222, 195],
        [240, 151, 105],
        [230, 221, 101],
        [166, 210, 120],
        [210, 164, 128],
        [116, 210, 225],
        [162, 169, 229],
    ][degree];
    Color32::from_rgb(r, g, b)
}

const BLUES: &[usize] = &[0, 3, 5, 6, 7, 10];
const SCALES: &[(&str, &[usize])] = &[
    ("Major", &[0, 2, 4, 5, 7, 9, 11]),
    ("Natural minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("Major pentatonic", &[0, 2, 4, 7, 9]),
    ("Minor pentatonic", &[0, 3, 5, 7, 10]),
    ("Blues", BLUES),
    ("Harmonic minor", &[0, 2, 3, 5, 7, 8, 11]),
    ("Melodic minor", &[0, 2, 3, 5, 7, 9, 11]),
    ("Dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("Phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("Lydian", &[0, 2, 4, 6, 7, 9, 11]),
    ("Mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("Locrian", &[0, 1, 3, 5, 6, 8, 10]),
    ("Whole tone", &[0, 2, 4, 6, 8, 10]),
    ("Chromatic", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
    ("Major triad", &[0, 4, 7]),
    ("Minor triad", &[0, 3, 7]),
    ("Major 7", &[0, 4, 7, 11]),
    ("Minor 7", &[0, 3, 7, 10]),
    ("Dominant 7", &[0, 4, 7, 10]),
    ("Diminished 7", &[0, 3, 6, 9]),
];

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Key {
    pub root: usize,
    pub degrees: [bool; 12],
    flats: bool,
    pub(super) display: usize,
}

impl Default for Key {
    fn default() -> Self {
        Self {
            root: 4, // E
            degrees: mask(BLUES),
            flats: false,
            display: 1,
        }
    }
}

fn mask(pitches: &[usize]) -> [bool; 12] {
    std::array::from_fn(|i| pitches.contains(&i))
}

impl Key {
    pub fn degree(&self, note: i32) -> usize {
        (note - self.root as i32).rem_euclid(12) as usize
    }

    fn name(&self, pitch: usize) -> &'static str {
        if self.flats {
            FLATS[pitch]
        } else {
            CHROMATIC_NOTE_NAMES[pitch]
        }
    }

    pub fn spelling(&self, note: i32) -> String {
        format!(
            "{}{}",
            self.name(note.rem_euclid(12) as usize),
            note.div_euclid(12) - 1
        )
    }

    pub fn caption(&self, note: i32) -> &'static str {
        match self.display {
            0 => self.name(note.rem_euclid(12) as usize),
            1 => DEGREES[self.degree(note)],
            _ => "",
        }
    }

    pub fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Key");
            for i in 0..12 {
                let name = self.name(i);
                ui.selectable_value(&mut self.root, i, name);
            }
            ui.toggle_value(&mut self.flats, "♭")
                .on_hover_text("Spell accidentals as flats");
            ui.separator();
            let title = SCALES
                .iter()
                .find(|(_, p)| mask(p) == self.degrees)
                .map_or("Custom", |s| s.0);
            egui::ComboBox::from_id_salt("scale")
                .width(160.)
                .selected_text(title)
                .show_ui(ui, |ui| {
                    for &(name, pitches) in SCALES {
                        ui.selectable_value(&mut self.degrees, mask(pitches), name);
                    }
                });
            for (i, label) in ["Notes", "Intervals", "Dots"].into_iter().enumerate() {
                ui.selectable_value(&mut self.display, i, label);
            }
        });
    }

    pub fn intervals(&mut self, ui: &mut Ui) {
        ui.weak("Intervals");
        for (i, degree) in DEGREES.iter().enumerate() {
            let pitch = self.name((self.root + i) % 12);
            let mut button = egui::Button::selectable(self.degrees[i], *degree);
            if self.degrees[i] {
                button = egui::Button::new(RichText::new(*degree).color(Color32::BLACK))
                    .fill(interval_color(i));
            }
            if ui
                .add(button)
                .on_hover_text(format!("Toggle {pitch} in the pattern"))
                .clicked()
            {
                self.degrees[i] ^= true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_colors_follow_transposition_and_repeat_across_octaves() {
        for root in 0..12 {
            let key = Key {
                root,
                ..Key::default()
            };
            for step in 0..12 {
                for octave in [0, 1, 4, 7] {
                    let note = root as i32 + 12 * octave + step;
                    assert_eq!(
                        interval_color(key.degree(note)),
                        interval_color(step as usize)
                    );
                }
                for other in 0..step {
                    assert_ne!(
                        interval_color(other as usize),
                        interval_color(step as usize)
                    );
                }
            }
        }
    }
}
