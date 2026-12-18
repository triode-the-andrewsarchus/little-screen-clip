//! Portable, non-executable mask drawings. Imported masks are re-sampled
//! in mm for the receiving bench. External images and file paths stay out.
use super::*;
use std::path::PathBuf;

const LIMIT: usize = 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Document {
    version: u8,
    mask: Mask,
}
impl Document {
    fn read(bytes: &[u8]) -> Result<Mask, String> {
        let doc: Self = serde_json::from_slice(bytes).map_err(|e| format!("Invalid mask · {e}"))?;
        if doc.version != 1 || !doc.mask.valid() {
            return Err("Unsupported mask version, dimensions or drawing count.".into());
        }
        Ok(doc.mask)
    }
    fn encode(&self) -> Result<Vec<u8>, String> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if bytes.len() > LIMIT || !self.mask.valid() {
            return Err("Check mask dimensions and drawing limits before saving.".into());
        }
        Ok(bytes)
    }
}

impl Lab {
    pub fn open_mask(&mut self, path: PathBuf) {
        self.panel = Pane::Mask;
        self.mask_import
            .start(Some(path), "Open mask…", LIMIT, |_, bytes, _| {
                Document::read(bytes)
            });
    }

    pub(super) fn mask_files(&mut self, ui: &mut Ui, m: &Mask, save: &mut ToolExport) {
        self.mask_import
            .button(ui, "Open mask…", LIMIT, |_, bytes, _| {
                Document::read(bytes)
            });
        self.mask_import.paste(ui, Media::Mask, Document::read);
        let doc = Document {
            version: 1,
            mask: m.clone(),
        };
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
        let bytes = Document {
            version: 1,
            mask: m.clone(),
        }
        .encode()
        .unwrap();
        assert_eq!(Document::read(&bytes).unwrap(), m);
        assert!(Document::read(br#"{"version":3,"mask":{}}"#).is_err());
        assert!(Document::read(br#"{"version":1,"mask":{"radius_mm":-0.8}}"#).is_err());
    }
}
