//! Local changes to the illuminated object live upstream of the first lens.
//! The object and pupil keep independent pens and layer selections.
use super::*;
use clip_optics::mask::paint::Ink;

pub(in super::super) struct ObjectLayer {
    pub editor: editor::Editor,
}

impl Default for ObjectLayer {
    fn default() -> Self {
        let mut editor = editor::Editor::default();
        editor.pen.conjugate = false;
        editor.pen.phase_deg = 25.;
        Self { editor }
    }
}

const BASES: [(Preset, &str); 10] = [
    (Preset::Clear, "Uniform"),
    (Preset::LowPass, "Circular opening"),
    (Preset::HighPass, "Central stop"),
    (Preset::BandPass, "Annular opening"),
    (Preset::BandStop, "Annular stop"),
    (Preset::Knife, "Knife edge"),
    (Preset::PhaseContrast, "Phase disk"),
    (Preset::Vortex, "Vortex"),
    (Preset::Notch, "Twin stops"),
    (Preset::Formula, "Formula"),
];

impl ObjectLayer {
    pub(super) fn controls(&mut self, ui: &mut Ui, s: &mut Settings) {
        if s.guide == Some(Guide::Draw) {
            ui.label(Guide::Draw.hint());
        } else {
            ui.weak("Draw on Input or its mask. Light crosses this sheet before lens 1. Return to Mask to edit the Fourier plane.");
        }
        if s.coherence() == 0. {
            ui.weak("Independent pixels respond to amplitude only. A local phase cancels out.");
        }
        let plate = &mut s.object_mask;
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Clear sheet").clicked() {
                *plate = Mask::default();
                *self = Self::default();
            }
            if ui
                .small_button("Cut openings")
                .on_hover_text("Start with an opaque sheet and a fully transmitting pen")
                .clicked()
            {
                *plate = Mask {
                    transmission: 0.,
                    ..Default::default()
                };
                *self = Self::default();
                self.editor.pen.amplitude = 1.;
            }
        });
        ui.collapsing("Base transmission", |ui| {
            let name = BASES.iter().find(|(p,_)| *p == plate.preset).map_or(plate.preset.name(), |(_, name)| *name);
            ComboBox::from_id_salt("object-mask")
                .selected_text(name).show_ui(ui, |ui| {
                    for (value, name) in BASES {
                        ui.selectable_value(&mut plate.preset, value, name);
                    }
                });
            mask_fields(ui, plate, Units::MM);
            ui.weak("Drawings replace the selected quantity. Erase restores both amplitude and phase from this base.");
        });
        ui.separator();
        self.editor.controls(ui, plate, Units::MM, true);
        if self.editor.pen.ink == Ink::Phase && s.coherence() > 0. {
            ui.weak("Phase alone leaves input intensity unchanged. Try Zernike phase contrast or a knife edge in Mask.");
        }
    }
}
