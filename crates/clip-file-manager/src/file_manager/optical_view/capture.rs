//! Analyzer frames are instrument readings. Show them before registration
//! with a common display transfer so exposure differences stay visible.
use super::{Target, Thumb, raster::SampleGrid};
use clip_optics::polarimetry::capture::{self, Encoding, Exposure, Manifest};
use egui::{Color32, ColorImage, Rect, Sense, Ui, vec2};
use std::{
    io::{Read, Seek},
    sync::atomic::AtomicBool,
};

pub(super) fn validate_copy(mut bytes: &[u8], cancel: &AtomicBool) -> Result<(), String> {
    let length = bytes.len() as u64;
    capture::decode(&mut bytes, length, cancel, |_, _, _| Ok(()))?;
    Ok(())
}

fn pixel(encoding: Encoding, linear: bool, raw: &[u8]) -> Result<Color32, String> {
    let rgb: [f32; 3] = std::array::from_fn(|i| match encoding {
        Encoding::Rgb8 => f32::from(raw[i]) / 255.,
        Encoding::Rgb16 => f32::from(u16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]])) / 65535.,
        Encoding::Rgb32F => f32::from_le_bytes(raw.as_chunks::<4>().0[i]),
    });
    if !rgb.iter().all(|v| v.is_finite()) {
        return Err("Non-finite analyzer sample.".into());
    }
    let [r, g, b] = if linear || encoding == Encoding::Rgb32F {
        rgb.map(egui::ecolor::gamma_u8_from_linear_f32)
    } else {
        rgb.map(|v| (v * 255.).round() as u8)
    };
    Ok(Color32::from_rgb(r, g, b))
}

fn sampling(frame: &Exposure, offset: u64, count: usize, target: Target) -> SampleGrid {
    // A wide float image can need 192 KiB per sampled row. Limit total
    // I/O across the sheet as well as the size of each thumbnail.
    let [w, h] = frame.size.map(|v| v as usize);
    let stride = frame.encoding.stride();
    let rows = (128 << 20) / (count * w * stride);
    let scale = (target.edge(320) as f64 / w.max(h) as f64)
        .min(rows as f64 / h as f64)
        .min(1.);
    SampleGrid {
        original: frame.size,
        shown: [w, h].map(|v| ((v as f64 * scale).floor() as usize).max(1)),
        offset,
        stride,
    }
}

pub(super) struct Contact {
    manifest: Manifest,
    pub(super) frames: Vec<Option<Thumb>>,
    selected: usize,
}

impl Contact {
    pub fn read(
        input: &mut (impl Read + Seek),
        length: u64,
        target: Target,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let (manifest, mut offset) = Manifest::inspect(input, length)?;
        let mut frames = Vec::with_capacity(manifest.options.count);
        for slot in &manifest.exposures {
            let Some(f) = slot else {
                frames.push(None);
                continue;
            };
            let grid = sampling(f, offset, manifest.options.count, target);
            let colors = grid.read(input, cancel, |raw| {
                pixel(f.encoding, manifest.options.linear, raw)
            })?;
            frames.push(Some(Thumb {
                image: ColorImage::new(grid.shown, colors),
                texture: None,
            }));
            if target != Target::Viewer {
                break;
            }
            offset += f.bytes()? as u64;
        }
        let selected = frames.iter().position(Option::is_some).unwrap_or(0);
        Ok(Self {
            manifest,
            frames,
            selected,
        })
    }

    pub fn description(&self) -> String {
        let o = &self.manifest.options;
        let present = self.manifest.exposures.iter().flatten().count();
        let kind = if present == 0 {
            "Settings only".into()
        } else {
            format!("{present} of {} exposures", o.count)
        };
        let source = if self
            .manifest
            .exposures
            .iter()
            .flatten()
            .any(|f| f.simulated)
        {
            "Virtual "
        } else {
            ""
        };
        let fit = if o.full_stokes {
            "I/Q/U/V fit"
        } else {
            "I/Q/U fit · V set to zero"
        };
        let pitch = if o.pitch_um > 0. {
            format!(" · {:.4} µm/px", o.pitch_um)
        } else {
            String::new()
        };
        format!("{kind} · {source}{fit}{pitch}")
    }

    fn details(&self, ui: &mut Ui) {
        let n = self.selected;
        let o = &self.manifest.options;
        let a = o.instrument()[n];
        let p = o.manual[n];
        let label = self.manifest.exposures[n].as_ref().map_or_else(
            || "Empty slot".into(),
            |f| {
                let [w, h] = f.size;
                let transfer = if o.linear || f.encoding == Encoding::Rgb32F {
                    "linear"
                } else {
                    "sRGB"
                };
                format!("{w} × {h} · {:?} {transfer} · {}", f.encoding, f.name)
            },
        );
        ui.add(egui::Label::new(label).truncate());
        ui.label(format!(
            "Analyzer {:.2}° · exposure {:.3}× · transmission {:.2}% · leakage {:.3}%",
            a.angle,
            a.exposure,
            a.transmission * 100.,
            a.leakage * 100.
        ));
        ui.label(format!(
            "Retarder {:.2}° · RGB delay {:.2?}° · black {:.5?}",
            a.axis, a.delay, a.black
        ));
        ui.label(format!(
            "Linear noise RMS {:.5} · RGB multipliers {:.3?}",
            o.noise, a.noise_scale
        ));
        if o.recover_clipped {
            ui.weak(format!(
                "Refit without clipped readings · clip level {:.5}",
                o.white
            ));
        }
        ui.weak(format!(
            "Manual shift {:+.2?} px · rotation {:+.3}° · scale {:.5}×",
            p.offset, p.angle, p.scale
        ));
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        let height = ui.available_height();
        egui::ScrollArea::vertical().auto_shrink([false,false]).min_scrolled_height(0.).show(ui,|ui|{
            let top=ui.cursor().min.y;
            self.details(ui);
            if self.manifest.exposures.iter().flatten().any(|s|s.demo){
                ui.weak("OPID 029 · Yidong Luo et al. · CC BY 4.0 · reduced to 640 × 640.");
            }
            ui.weak("Sampled before alignment. Copying or opening in Optics verifies the entire file.");
            self.tiles(ui,height-(ui.cursor().min.y-top));
        });
    }
    fn tiles(&mut self, ui: &mut Ui, height: f32) {
        let angles = self.manifest.options.instrument();
        let columns = match self.frames.len() {
            4 => 2,
            3 | 5..=9 => 3,
            _ => 4,
        };
        let columns = columns.min((ui.available_width() / 108.).floor().max(1.) as usize);
        let rows = self.frames.len().div_ceil(columns);
        let extent = vec2(ui.available_width(), height.max(96. * rows as f32));
        let cell = extent / vec2(columns as f32, rows as f32);
        let (_, rect) = ui.allocate_space(extent);
        let origin = rect.min;
        for (i, thumb) in self.frames.iter_mut().enumerate() {
            let corner = origin + cell * vec2((i % columns) as f32, (i / columns) as f32);
            let rect = Rect::from_min_size(corner, cell).shrink(2.);
            let name = format!("{} · {:.1}°", i + 1, angles[i].angle);
            let title = Rect::from_min_size(rect.min, vec2(rect.width(), 24.));
            let control = egui::Button::new(name).selected(self.selected == i);
            if ui.put(title, control).clicked() {
                self.selected = i;
            }
            let body = Rect::from_min_max(rect.min + vec2(0., 26.), rect.max);
            if ui
                .interact(body, ui.scope_id().with(("exposure", i)), Sense::click())
                .clicked()
            {
                self.selected = i;
            }
            if let Some(thumb) = thumb {
                thumb.show(ui, body);
            } else {
                ui.painter_at(body).text(
                    body.center(),
                    egui::Align2::CENTER_CENTER,
                    "Empty",
                    egui::FontId::default(),
                    ui.visuals().weak_text_color(),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use capture::{Options, Pixels};
    use std::io::Cursor;

    fn frame(encoding: Encoding) -> Exposure {
        Exposure {
            name: "Recorded frame".into(),
            size: [5, 7],
            encoding,
            demo: false,
            simulated: false,
        }
    }
    #[test]
    fn native_previews_follow_slot_offsets_and_reject_unverified_clipboard_bytes() {
        let m = Manifest {
            options: Options::default(),
            exposures: vec![
                Some(frame(Encoding::Rgb8)),
                None,
                Some(frame(Encoding::Rgb16)),
                Some(frame(Encoding::Rgb32F)),
            ],
        };
        let mut bytes = Vec::new();
        capture::encode(&mut bytes, &m, &false.into(), |i| {
            Some(match i {
                0 => Pixels::Byte([0, 170, 255].repeat(35).into()),
                2 => Pixels::Word([65535, 0, 32768].repeat(35).into()),
                3 => Pixels::Float([0.5, 0., 1.2].repeat(35).into()),
                _ => return None,
            })
        })
        .unwrap();
        let sheet = Contact::read(
            &mut Cursor::new(&bytes),
            bytes.len() as u64,
            Target::Viewer,
            &false.into(),
        )
        .unwrap();
        assert!(sheet.frames[1].is_none());
        let mut source = Cursor::new(&bytes);
        let preview = Contact::read(
            &mut source,
            bytes.len() as u64,
            Target::Strip,
            &false.into(),
        )
        .unwrap();
        assert_eq!(preview.frames.len(), 1);
        assert_eq!(preview.description(), sheet.description());
        assert!(source.position() < bytes.len() as u64);
        assert_eq!(sheet.manifest, m);
        for (i, rgb) in [(0, [0, 170, 255]), (2, [255, 0, 128]), (3, [188, 0, 255])] {
            let [r, g, b] = rgb;
            assert_eq!(
                sheet.frames[i].as_ref().unwrap().image.pixels()[33],
                Color32::from_rgb(r, g, b)
            );
        }
        validate_copy(&bytes, &false.into()).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        assert!(validate_copy(&bytes, &false.into()).is_err());
        assert!(
            Contact::read(
                &mut Cursor::new(&bytes),
                bytes.len() as u64,
                Target::Viewer,
                &true.into()
            )
            .is_err()
        );
    }
    #[test]
    fn twelve_large_exposures_keep_sheet_io_within_the_row_budget() {
        for size in [[16384, 2900], [2900, 16384], [6800, 6800], [2, 16384]] {
            let g = sampling(
                &Exposure {
                    size,
                    ..frame(Encoding::Rgb32F)
                },
                0,
                12,
                Target::Viewer,
            );
            assert!(g.shown.iter().all(|n| (1..=320).contains(n)));
            assert!(12 * g.shown[1] * size[0] as usize * g.stride <= 128 << 20);
        }
    }
}
