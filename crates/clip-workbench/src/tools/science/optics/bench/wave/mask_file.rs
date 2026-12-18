//! Portable, non-executable mask drawings. Imported masks are re-sampled
//! in mm for the receiving bench. External images and file paths stay out.
use super::*;
use std::path::PathBuf;

use clip_optics::archive::Drawing as Document;

const LIMIT: usize = Document::LIMIT;

impl Settings {
    fn document(&self) -> Document {
        Document::new(
            self.mask.clone(),
            (self.input.independent() || self.jones_relay()).then_some(self.polarized.pupil),
        )
    }
}

impl Lab {
    pub(super) fn install_mask(&mut self, s: &mut Settings, doc: Document) {
        s.mode = Mode::Relay;
        s.mask = doc.mask;
        self.panel = Pane::Mask;
        self.editor = Default::default();
        if let Some(pupil) = doc.pupil {
            if !s.input.independent() {
                s.polarized.jones = true;
            }
            s.polarized.pupil = pupil;
            if pupil.pattern.orientation == clip_optics::relay::polarized::Orientation::Drawing {
                self.paint_axes();
            }
        }
    }

    pub(super) fn mask_presets(&mut self, ui: &mut Ui, s: &mut Settings) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .small_button("Remember")
                .on_hover_text("Keep a reusable copy of this mask for this session")
                .clicked()
            {
                self.bookmark = Some(s.document());
            }
            if let Some(stored) = &self.bookmark
                && ui.small_button("Recall").clicked()
            {
                self.install_mask(s, stored.clone());
            }
            if ui
                .small_button("Clear plane")
                .on_hover_text("Clear the drawing, external image layer and polarization pattern")
                .clicked()
            {
                s.mask = Mask::default();
                s.polarized.pupil = Default::default();
                self.editor = Default::default();
                s.image_mask = ImageMask::Off;
            }
        });
    }

    pub fn open_mask(&mut self, path: PathBuf) {
        self.panel = Pane::Mask;
        self.mask_import
            .start(Some(path), "Open mask…", LIMIT, |_, bytes, _| {
                Document::read(bytes)
            });
    }

    pub(super) fn mask_files(&mut self, ui: &mut Ui, s: &Settings, save: &mut ToolExport) {
        self.mask_import
            .button(ui, "Open mask…", LIMIT, |_, bytes, _| {
                Document::read(bytes)
            });
        self.mask_import.paste(ui, Media::Mask, Document::read);
        let doc = s.document();
        if doc.pupil.is_some() {
            ui.weak("Includes pupil axes and retardance. The receiving relay supplies the light and analyzer.");
        }
        Media::Mask.offer(ui, save, "fourier.lscmask", LIMIT, move || doc.encode());
        save.export_status(ui, &["fourier.lscmask"]);
        ui.weak("Saved in physical mm. Load into another relay or drag the file onto the bench.");
    }

    pub fn drop_mask_image(
        &mut self,
        ctx: &egui::Context,
        path: &std::path::Path,
        s: &Settings,
    ) -> bool {
        if self.panel != Pane::Mask || s.mode != Mode::Relay || s.image_mask == ImageMask::Off {
            return false;
        }
        self.mask_input.open(ctx, path.to_owned());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reusable_mask_keeps_physical_geometry_and_enforces_scope() {
        let mut m = Mask {
            preset: Preset::Notch,
            center_mm: [1.25, 0.55],
            ..Default::default()
        };
        m.strokes.push(Stroke {
            points: vec![[0., 0.], [0.2, 0.4]],
            phase_deg: 130.,
            ..Default::default()
        });
        let bytes = Document::new(m.clone(), None).encode().unwrap();
        assert_eq!(Document::read(&bytes).unwrap().mask, m);
        assert!(Document::read(br#"{"version":3,"mask":{}}"#).is_err());
        assert!(Document::read(br#"{"version":1,"mask":{"radius_mm":-0.8}}"#).is_err());
    }

    #[test]
    fn drawing_roundtrip_keeps_axes_without_importing_the_original_source_or_analyzer() {
        use clip_optics::relay::polarized::Orientation;
        let mut source = Settings::default();
        source.polarized.jones = true;
        source.polarized.launch.angle_deg = 13.;
        source.polarized.analyze = true;
        source.polarized.pupil.delay_nm = 260.;
        source.polarized.pupil.pattern.orientation = Orientation::Drawing;
        source.mask.strokes.push(Stroke {
            points: vec![[0.3, 0.2]],
            ..Default::default()
        });
        let bytes = source.document().encode().unwrap();
        let mut lab = Lab::default();
        for input in [Input::Chart, Input::StokesEmitter] {
            let mut dest = Settings {
                input,
                ..Default::default()
            };
            lab.install_mask(&mut dest, Document::read(&bytes).unwrap());
            assert_eq!(dest.document(), source.document());
            assert_eq!(dest.input, input);
            assert!(!dest.polarized.analyze);
            assert_eq!(dest.polarized.launch.angle_deg, 0.);
            assert_eq!(lab.editor.pen.ink, clip_optics::mask::paint::Ink::Phase);
        }
        let mut json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        json["version"] = 1.into();
        assert!(Document::read(&serde_json::to_vec(&json).unwrap()).is_err());
        json["version"] = 2.into();
        json["pupil"]["pattern"]["order"] = 87.into();
        assert!(Document::read(&serde_json::to_vec(&json).unwrap()).is_err());
        assert!(Document::read(br#"{"version":2,"mask":{}}"#).is_err());
    }
}
