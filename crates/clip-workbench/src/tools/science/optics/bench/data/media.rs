//! Native clipboard payloads use exactly the same encodings and validation
//! as the file commands. An ordinary "Copy view" stays a display image.
use super::*;
use crate::tools::art::ToolExport;
use little_clip_core::clipboard::{ClipboardSelection, read_system_clipboard_bytes};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(in super::super) enum Media {
    Field,
    Mask,
    Stokes,
}

impl Media {
    fn details(self) -> (&'static str, &'static str, usize) {
        match self {
            Self::Field => ("field", "application/x-lsc-optical-field", 64 << 20),
            Self::Mask => ("mask", "application/x-lsc-fourier-mask", 1 << 20),
            Self::Stokes => ("Stokes map", "application/x-lsc-stokes-rgb", 128 << 20),
        }
    }

    pub(in super::super) fn read(self) -> Result<Vec<u8>, String> {
        let (label, mime, cap) = self.details();
        read_system_clipboard_bytes(ClipboardSelection::Clipboard,Some(mime),cap)
            .map_err(|e|format!("Could not paste {label} · {e}. Use the corresponding Copy command in an optical bench."))
    }

    pub(in super::super) fn offer(
        self,
        ui: &mut Ui,
        save: &mut ToolExport,
        name: &'static str,
        bytes: usize,
        encode: impl Fn() -> Result<Vec<u8>, String> + Send + Sync + 'static,
    ) {
        let (label, mime, cap) = self.details();
        let encode = Arc::new(encode);
        let file = encode.clone();
        save.bytes_export(ui, name, move |_| file());
        if ui.add_enabled(!save.saving() && bytes <= cap,egui::Button::new(format!("Copy {label}")))
            .on_hover_text("Lossless optical data for another bench or window. Use Copy view for a conventional image.")
            .on_disabled_hover_text(format!("Wait for export to finish. Above {} MiB, save a file.",cap >> 20))
            .clicked() {
            save.copy_bytes(name,mime,move || {
                let data = encode()?;
                if data.len() > cap { return Err("Too large for the optical clipboard. Save a file instead.".into()); }
                Ok(data)
            });
        }
    }
}

impl<T: Send + 'static> Import<T> {
    pub(in super::super) fn paste(
        &mut self,
        ui: &mut Ui,
        kind: Media,
        decode: impl FnOnce(&[u8]) -> Result<T, String> + Send + 'static,
    ) {
        let label = kind.details().0;
        if ui
            .add_enabled(
                self.task.is_none(),
                egui::Button::new(format!("Paste {label}")),
            )
            .clicked()
        {
            self.error = None;
            self.task = Some(Task::start_unbounded(BackgroundJobs::global(), move |_| {
                decode(&kind.read()?).map(Some)
            }));
        }
    }
}

impl super::super::capture::solve::Map {
    pub(in super::super) fn exchange(
        self: &Arc<Self>,
        ui: &mut Ui,
        save: &mut ToolExport,
        name: &'static str,
    ) {
        let map = self.clone();
        let maximum =
            map.pixels.len() * clip_optics::archive::Samples::StokesRgb32.stride() + 16396;
        Media::Stokes.offer(ui, save, name, maximum, move || map.encode());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clip_optics::{
        C, archive,
        field::{Field, Grid},
    };

    #[test]
    #[ignore = "writes three custom types to a disposable desktop selection"]
    fn isolated_desktop_clipboard_preserves_binary_samples_and_mime_types() {
        assert_eq!(
            std::env::var("LSC_ISOLATED_CLIPBOARD").as_deref(),
            Ok("1"),
            "Launch under a disposable display instead of the desktop session."
        );
        let ctx = Context::default();
        let mut export = ToolExport::default();
        let g = Grid::new(256, 0.008, 510.).unwrap();
        let s = Field::generate(g, |x, y| C::new(x, y));
        let p = Field::generate(g, |x, y| C::from_polar(0.125, x + y));
        let field = archive::encode_field(&s, Some(&p), "intermediate").unwrap();
        for (kind, bytes) in [
            (Media::Field, field),
            (
                Media::Stokes,
                (0..0x10_0000).map(|k| (k % 256) as u8).collect(),
            ),
            (Media::Mask, br#"{"version":1,"mask":{}}"#.to_vec()),
        ] {
            let requested = bytes.clone();
            export.copy_bytes("sample", kind.details().1, move || Ok(requested));
            assert!(export.saving());
            let until = std::time::Instant::now() + Duration::from_secs(12);
            while export.saving() {
                export.poll(&ctx);
                assert!(std::time::Instant::now() < until);
                std::thread::sleep(Duration::from_millis(5));
            }
            let data = kind.read().unwrap();
            assert_eq!(data.len(), bytes.len());
            assert!(data == bytes);
            if matches!(kind, Media::Field) {
                let (header, decoded) = archive::decode_field(&data).unwrap();
                assert_eq!(header.plane, "intermediate");
                assert_eq!(decoded.grid(), g);
                assert_eq!(decoded.components()[1].samples(), p.samples());
            }
        }
    }
}
