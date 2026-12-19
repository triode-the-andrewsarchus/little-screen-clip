//! Native clipboard payloads use exactly the same encodings and validation
//! as the file commands. An ordinary "Copy view" stays a display image.
use super::*;
use crate::tools::art::ToolExport;
use little_clip_core::clipboard::{ClipboardSelection, read_system_clipboard_bytes};
use std::sync::Arc;

pub(in super::super) use clip_optics::archive::Media;

pub(in super::super) trait Exchange {
    fn read(self) -> Result<Vec<u8>, String>;
    fn copy(
        self,
        ui: &mut Ui,
        save: &mut ToolExport,
        name: &'static str,
        bytes: u64,
        encode: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static,
    );
    fn offer(
        self,
        ui: &mut Ui,
        save: &mut ToolExport,
        name: &'static str,
        bytes: usize,
        encode: impl Fn() -> Result<Vec<u8>, String> + Send + Sync + 'static,
    );
}

impl Exchange for Media {
    fn read(self) -> Result<Vec<u8>, String> {
        let (label, mime, cap) = self.details();
        read_system_clipboard_bytes(ClipboardSelection::Clipboard,Some(mime),cap)
            .map_err(|e|format!("Could not paste {label} · {e}. Use the corresponding Copy command in an optical bench."))
    }

    fn offer(
        self,
        ui: &mut Ui,
        save: &mut ToolExport,
        name: &'static str,
        bytes: usize,
        encode: impl Fn() -> Result<Vec<u8>, String> + Send + Sync + 'static,
    ) {
        let encode = Arc::new(encode);
        let file = encode.clone();
        save.bytes_export(ui, name, move |_| file());
        self.copy(ui, save, name, bytes as u64, move || encode());
    }

    fn copy(
        self,
        ui: &mut Ui,
        save: &mut ToolExport,
        name: &'static str,
        bytes: u64,
        encode: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static,
    ) {
        let (label, mime, cap) = self.details();
        if ui.add_enabled(!save.saving() && bytes <= cap as u64,egui::Button::new(format!("Copy {label}")))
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
        let maximum = map.pixels.len() * clip_optics::archive::Samples::StokesRgb32.stride()
            + clip_optics::archive::MAX_PREFIX;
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
    #[ignore = "writes optical data types to a disposable desktop selection"]
    fn isolated_desktop_clipboard_preserves_binary_samples_and_mime_types() {
        assert_eq!(
            std::env::var("LSC_ISOLATED_CLIPBOARD").as_deref(),
            Ok("1"),
            "Launch under a disposable display instead of the desktop session."
        );
        let ctx = Context::default();
        let mut export = ToolExport::default();
        let g = Grid::new(256, 0.008, 510.).unwrap();
        let s = Field::generate(g, C::new);
        let p = Field::generate(g, |x, y| C::from_polar(0.125, x + y));
        let field = archive::encode_field(&s, Some(&p), "intermediate").unwrap();
        use super::super::super::capture::solve::{Map, Pixel};
        use clip_optics::{
            lightfield::{Array, Frame, Stack},
            relay::polarized::{Action, Orientation, Pattern, PolarMask},
        };
        let pupil = PolarMask {
            action: Action::Retarder,
            delay_nm: 275.,
            pattern: Pattern {
                orientation: Orientation::Azimuth,
                order: -3,
                ..Default::default()
            },
            ..Default::default()
        };
        let drawing = archive::Drawing::new(Default::default(), Some(pupil));
        use clip_optics::mask::plate::{Bitmap, ImageMask, Plate};
        let file = archive::MaskFile {
            drawing,
            image: Some(Bitmap {
                mode: ImageMask::Phase,
                plate: Some(Plate {
                    angle_deg: 18.,
                    ..Default::default()
                }),
                delay_nm: 0.,
                size: [600, 520],
            }),
        };
        let rgba = [73, 193, 104, 217].repeat(600 * 520);
        let measurement = Pixel {
            i: [3., 1., 0.25],
            q: [0.01; 3],
            u: [-0.15; 3],
            v: [0.1; 3],
            ..Default::default()
        };
        let mut map = Map::new(
            [192, 128],
            vec![measurement; 192 * 128],
            archive::Origin::MeasuredFull,
        );
        map.pitch_mm = Some(0.008);
        let array = Array {
            count: [3, 2],
            center: [1., -2.],
            ..Default::default()
        };
        let views = (0..array.views())
            .map(|view| {
                Arc::new(
                    Frame::stokes(map.size, map.origin, None, &false.into(), |_| {
                        [
                            measurement.i,
                            measurement.q,
                            measurement.u,
                            [0.03 * view as f32; 3],
                        ]
                    })
                    .unwrap(),
                )
            })
            .collect();
        let stack = Stack::new(array, 0.008, views).unwrap();
        use clip_optics::polarimetry::capture::{
            self as session, Encoding, Exposure, Manifest, Pixels,
        };
        let manifest = Manifest {
            options: Default::default(),
            exposures: vec![
                None,
                Some(Exposure {
                    name: "Analyzer 45".into(),
                    size: [64, 48],
                    encoding: Encoding::Rgb16,
                    demo: false,
                    simulated: false,
                }),
                None,
                None,
            ],
        };
        let mut capture = Vec::new();
        session::encode(&mut capture, &manifest, &false.into(), |_| {
            Some(Pixels::Word(vec![4567; 64 * 48 * 3].into()))
        })
        .unwrap();
        use archive::bundle::{self, Asset, Role};
        let project = super::super::super::Project::default();
        let layout = serde_json::to_vec(&project).unwrap();
        let mut portable = Vec::new();
        let bindings = [
            (Role::Layout, Asset::Layout(layout.as_slice().into())),
            (Role::Camera, Asset::Optical(map.encode().unwrap().into())),
            (Role::Field, Asset::Optical(field.as_slice().into())),
        ];
        bundle::encode(&mut portable, &bindings, &false.into()).unwrap();
        for (kind, bytes) in [
            (Media::Bench, portable),
            (Media::Capture, capture),
            (Media::Field, field.clone()),
            (Media::Stokes, map.encode().unwrap()),
            (Media::Mask, file.encode(&rgba, &false.into()).unwrap()),
            (Media::LightField, stack.encode().unwrap()),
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
            match kind {
                Media::Bench => {
                    let mut records = Vec::new();
                    bundle::decode(
                        &mut data.as_slice(),
                        data.len() as u64,
                        &false.into(),
                        |role, asset| {
                            records.push((role, asset));
                            Ok(())
                        },
                    )
                    .unwrap();
                    assert_eq!(records, bindings);
                }
                Media::Capture => {
                    let read = session::decode(
                        &mut data.as_slice(),
                        data.len() as u64,
                        &false.into(),
                        |k, _, v| {
                            assert_eq!(k, 1);
                            assert!(matches!(v,Pixels::Word(data) if data[1776]==4567));
                            Ok(())
                        },
                    )
                    .unwrap();
                    assert_eq!(read, manifest);
                }
                Media::Field => {
                    let (header, decoded) = archive::decode_field(&data).unwrap();
                    assert_eq!(header.plane, "intermediate");
                    assert_eq!(decoded.grid(), g);
                    assert_eq!(decoded.components()[1].samples(), p.samples());
                }
                Media::Stokes => {
                    let decoded = Map::decode(&data).unwrap();
                    assert_eq!(decoded.origin, map.origin);
                    assert_eq!(decoded.pitch_mm, map.pitch_mm);
                    assert_eq!(decoded.pixels[192].v, measurement.v);
                }
                Media::Mask => {
                    let (copied, image) = archive::MaskFile::read(&data, &false.into()).unwrap();
                    assert_eq!(copied, file);
                    assert_eq!(image, rgba);
                }
                Media::LightField => {
                    let decoded = Stack::decode(&data, &false.into()).unwrap();
                    assert_eq!(decoded.array(), array);
                    assert_eq!(decoded.pitch_mm(), stack.pitch_mm());
                    assert_eq!(decoded.frames()[5].at(80), stack.frames()[5].at(80));
                }
            }
        }
    }
}
