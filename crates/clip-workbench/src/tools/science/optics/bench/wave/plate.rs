//! Image plates use calibrated physical coordinates. The older fit-to-grid
//! behavior remains available for existing projects and relative masks.
use super::{controls::Units, editor::Tool, *};
use clip_optics::mask::plate::{Bitmap, Plate};
use egui::PointerButton;
use std::sync::atomic::AtomicBool;

pub(super) fn image_mask(
    s: &Settings,
    assets: &Assets,
    g: Grid,
    cancel: &AtomicBool,
) -> Result<Option<Vec<C>>, String> {
    if s.image_mask == ImageMask::Off {
        return Ok(None);
    }
    let image = &assets
        .mask
        .as_ref()
        .ok_or("Choose a mask image or turn off Image mask.")?
        .1;
    s.bitmap(image).sample(image, g, cancel).map(Some)
}

impl Settings {
    pub(super) fn bitmap(&self, image: &RgbaImage) -> Bitmap {
        Bitmap {
            size: image.dimensions().into(),
            mode: self.image_mask,
            delay_nm: self.image_delay_nm,
            plate: self.image_plate,
        }
    }
}

struct Geometry {
    span_mm: f64,
    pitch_mm: f64,
}

impl Geometry {
    fn new(s: &Settings, nm: f64) -> Result<Self, String> {
        let object = s.grid(nm)?;
        let g = if s.relay.model == Model::Ideal {
            object.focal(s.relay.lenses[0].focal(nm))?
        } else {
            object
        };
        Ok(Self {
            span_mm: g.span_mm().clamp(1e-7, 1e4),
            pitch_mm: g.pitch_mm(),
        })
    }
}

pub(super) struct Grab {
    original: Plate,
    origin: [f64; 2],
    corner: bool,
}

impl Grab {
    fn new(original: Plate, size: [u32; 2], origin: [f64; 2], tolerance: f64) -> Self {
        let corner = original
            .corners(size)
            .iter()
            .any(|[x, y]| (x - origin[0]).hypot(y - origin[1]) < tolerance);
        Self {
            original,
            origin,
            corner,
        }
    }
    fn at(&self, pos: [f64; 2]) -> Plate {
        let mut plate = self.original;
        let center = plate.center_mm;
        if self.corner {
            let radial = |p: [f64; 2]| C::new(p[0] - center[0], p[1] - center[1]);
            let from = radial(self.origin);
            if from.norm() > 1e-12 {
                let change = radial(pos) / from;
                plate.span_mm = (plate.span_mm * change.norm()).clamp(1e-7, 1e4);
                plate.angle_deg =
                    (plate.angle_deg + change.arg().to_degrees() + 180.).rem_euclid(360.) - 180.;
            }
        } else {
            plate.center_mm =
                std::array::from_fn(|k| (center[k] + pos[k] - self.origin[k]).clamp(-1e5, 1e5));
        }
        plate
    }
}

impl Lab {
    pub(super) fn active_plate(&self, s: &Settings) -> Option<(Plate, [u32; 2])> {
        if self.editor.tool != Tool::Plate || s.image_mask == ImageMask::Off {
            return None;
        }
        Some((
            s.image_plate?,
            self.mask_input.art.as_ref()?.full.dimensions().into(),
        ))
    }

    pub(super) fn move_image(
        &mut self,
        response: &egui::Response,
        s: &mut Settings,
        origin: [f64; 2],
        p: [f64; 2],
        tolerance: f64,
    ) {
        let button = PointerButton::Primary;
        if response.drag_started_by(button) {
            self.plate_grab = self
                .active_plate(s)
                .map(|(plate, size)| Grab::new(plate, size, origin, tolerance));
        }
        if (response.dragged_by(button) || response.drag_stopped_by(button))
            && let Some(g) = &self.plate_grab
        {
            s.image_plate = Some(g.at(p));
        }
        if response.drag_stopped_by(button) {
            self.plate_grab = None;
        }
    }

    pub(super) fn image_controls(
        &mut self,
        ui: &mut Ui,
        s: &mut Settings,
        item: Option<&crate::ClipItem>,
        nm: f64,
        units: Units,
    ) {
        let before = s.image_mask;
        ui.horizontal_wrapped(|ui| {
            for (v, label) in [
                (ImageMask::Off, "Off"),
                (ImageMask::Amplitude, "Amplitude"),
                (ImageMask::Phase, "Phase"),
                (ImageMask::Delay, "OPD"),
                (ImageMask::PhaseCode, "SLM code"),
            ] {
                ui.selectable_value(&mut s.image_mask, v, label);
            }
        });
        if s.image_mask == ImageMask::Off {
            return;
        }
        if before != s.image_mask && s.image_mask == ImageMask::PhaseCode {
            s.mask.plate_after_paint = true;
        }
        ui.checkbox(&mut s.mask.plate_after_paint,"Place after drawing").on_hover_text("Multiply the finished mask by this image. When off, brush strokes can overwrite image pixels.");
        self.mask_input.show(ui, item);
        if let Some(a) = &self.mask_input.art {
            self.studio.button(
                ui,
                "Edit mask in image studio",
                &a.full,
                studio::Sampling {
                    pitch_mm: s
                        .image_plate
                        .map(|p| p.pitch_mm(a.full.dimensions().into())),
                    nm,
                    title: "Fourier mask",
                },
            );
        }
        if s.image_mask == ImageMask::Delay {
            controls::number(
                ui,
                "White OPD",
                &mut s.image_delay_nm,
                -1e6..=1e6,
                " nm",
                1.,
            );
            ui.weak("Linear luminance sets optical path difference. Phase scales with inverse wavelength.");
        } else if s.image_mask == ImageMask::PhaseCode {
            ui.weak("Raw device values. Red byte ÷ 256 gives turns of phase. Code 128 adds π. A physical footprint keeps the pixel pitch fixed.");
        } else {
            ui.weak("Linear luminance maps to amplitude or 0–2π phase.");
        }
        let Ok(grid) = Geometry::new(s, nm) else {
            return;
        };
        let fit = Plate {
            span_mm: grid.span_mm,
            ..Default::default()
        };
        if before == ImageMask::Off && s.image_plate.is_none() {
            s.image_plate = Some(fit);
        }
        let mut calibrated = s.image_plate.is_some();
        if ui
            .checkbox(&mut calibrated, "Fixed physical size")
            .changed()
        {
            s.image_plate = calibrated.then_some(fit);
        }
        if let Some(plate) = &mut s.image_plate {
            self.plate_controls(ui, plate, units, fit, grid.pitch_mm);
        } else {
            ui.weak("Stretch to fill each Fourier grid. Physical size changes across wavelengths, resolutions and padding.");
        }
    }

    fn plate_controls(
        &mut self,
        ui: &mut Ui,
        plate: &mut Plate,
        units: Units,
        fit: Plate,
        pitch: f64,
    ) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_value(&mut self.editor.tool, Tool::Plate, "Position on spectrum")
                .clicked()
            {
                self.editor.finish();
                self.display.focus = display::View::Mask;
            }
            if ui.small_button("Fit and center").clicked() {
                *plate = fit;
            }
        });
        units.length(ui, "Long side", &mut plate.span_mm, false);
        units.coordinate(ui, &mut plate.center_mm);
        controls::number(
            ui,
            "Rotation",
            &mut plate.angle_deg,
            -360.0..=360.,
            "°",
            0.5,
        );
        ui.checkbox(&mut plate.clear_outside, "Transmit outside image");
        if let Some(art) = &self.mask_input.art {
            let pixel = plate.pitch_mm(art.full.dimensions().into());
            ui.weak(format!(
                "Image pitch {:.3} µm · grid {:.3} µm",
                1e3 * pixel,
                1e3 * pitch
            ));
            if pixel < pitch {
                ui.weak("The grid averages complex transmission. Unresolved phase steps can reduce the transmitted power.");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_mask_keeps_its_extent_when_resampling_and_delay_uses_the_current_wavelength() {
        let input = Assets {
            mask: Some((
                TextureId::Managed(1),
                Arc::new(RgbaImage::from_pixel(8, 4, image::Rgba([255; 4]))),
            )),
            ..Default::default()
        };
        let mut s = Settings {
            image_mask: ImageMask::Delay,
            image_delay_nm: 300.,
            image_plate: Some(Plate {
                span_mm: 0.8,
                clear_outside: false,
                ..Default::default()
            }),
            ..Default::default()
        };
        for (n, pitch, nm) in [(64, 0.025, 600.), (128, 0.025, 450.), (128, 0.015, 500.)] {
            let g = Grid::new(n, pitch, nm).unwrap();
            let samples = image_mask(&s, &input, g, &false.into()).unwrap().unwrap();
            let center = n / 2 + n * n / 2;
            let delay = clip_optics::field::phasor(300. / nm);
            assert!((samples[center] - delay).norm() < 1e-12);
            assert!((samples.iter().sum::<C>() * pitch.powi(2) - 0.32 * delay).norm() < 1e-11);
        }
        s.image_mask = ImageMask::Phase;
        s.image_plate = None;
        let g = Grid::new(64, 0.03, 500.).unwrap();
        assert!(
            image_mask(&s, &input, g, &false.into())
                .unwrap()
                .unwrap()
                .iter()
                .all(|z| (z.re - 1.).abs() < 1e-10)
        );
    }

    #[test]
    fn image_handle_keeps_the_center_fixed_and_unwinds_a_full_quarter_turn() {
        let plate = Plate {
            span_mm: 2.,
            center_mm: [0.25, -0.75],
            ..Default::default()
        };
        let corner = plate.corners([4, 2])[2];
        let grab = Grab::new(plate, [4, 2], corner, 0.01);
        let moved = grab.at([-0.75, 1.25]);
        assert_eq!(moved.center_mm, plate.center_mm);
        assert!((moved.angle_deg - 90.).abs() < 1e-10 && (moved.span_mm - 4.).abs() < 1e-10);
        let translated = Grab::new(moved, [4, 2], [0.5, -0.75], 0.01).at([0., 0.]);
        assert_eq!(translated.center_mm, [-0.25, 0.]);
        assert_eq!(translated.angle_deg, moved.angle_deg);
    }
}
