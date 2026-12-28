//! A contact sheet of the actual sampled pupils, ordered by object
//! coordinates. Detector blur is viewed from the same side as the film.
mod quantity;
use super::{
    super::super::{
        super::visual::log_intensity,
        plots::{AQUA, GOLD},
        probe::{Conditions, Pixel, Probe},
    },
    render::Film,
    survey::{Band, Survey},
    *,
};
use egui::{
    Color32, ColorImage, FontId, Rect, Sense, StrokeKind, TextureHandle, TextureOptions, pos2, vec2,
};
use quantity::{Metric, Scale};

#[derive(PartialEq, Clone)]
struct Key {
    optics: Optics,
    band: usize,
    plane: usize,
    span_um: f64,
    log: bool,
}

impl Key {
    // Keep the combined sheet below a 2048² texture on compact devices.
    fn resolution(&self) -> usize {
        match self.optics.grid {
            3 | 5 => 193,
            _ => 101,
        }
    }

    fn texture(
        &self,
        ctx: &Context,
        band: &Band,
        cancel: &AtomicBool,
    ) -> Result<TextureHandle, String> {
        let spots = &band.models[self.plane];
        let n = self.resolution();
        let side = spots.side() * n;
        let pitch = 0.001 * self.span_um / n as f64;
        let mut sheet = ColorImage::filled([side; 2], Color32::BLACK);
        for (index, spot) in spots.spots().iter().enumerate() {
            check(cancel)?;
            let Some(spot) = spot else { continue };
            let tile = spot.thumbnail(n, pitch)?;
            let peak = tile.iter().copied().fold(1e-50, f64::max);
            let ox = index % spots.side() * n;
            let oy = index / spots.side() * n;
            for (i, v) in tile.into_iter().enumerate() {
                let t = v / peak;
                let luminance = if self.log {
                    log_intensity(t, 1e4)
                } else {
                    t.sqrt()
                };
                // Physical +x points left when looking at the rear of the plate.
                let pixel = ox + n - 1 - i % n + side * (oy + i / n);
                sheet.pixels_mut()[pixel] = Color32::from_gray((255. * luminance).round() as u8);
            }
        }
        Ok(ctx.load_texture("camera-psfs", sheet, TextureOptions::LINEAR))
    }
}

pub(super) struct Grid {
    job: Delivery<Key, TextureHandle>,
    metric: Metric,
    span_um: Option<f64>,
    log: bool,
    cycles: f64,
    sensor: bool,
}

impl Default for Grid {
    fn default() -> Self {
        Self {
            job: Delivery::default(),
            metric: Metric::Spots,
            span_um: None,
            log: true,
            cycles: 40.,
            sensor: false,
        }
    }
}

pub(super) struct Pick {
    pub channel: usize,
    pub uv: [f64; 2],
    /// A plate point with no geometric inverse can still receive light.
    pub outside: Option<[f64; 2]>,
}

impl Pick {
    pub fn knot(&self, n: usize) -> usize {
        let [col, row] = self.uv.map(|t| (t * (n - 1) as f64).round() as usize);
        row * n + col
    }

    fn select(&mut self, n: usize, k: usize) {
        self.uv = [k % n, k / n].map(|v| v as f64 / (n - 1) as f64);
        self.outside = None;
    }
}

impl Grid {
    pub fn suspend(&mut self) {
        self.job.suspend();
    }

    pub fn release(&mut self) {
        self.job = Delivery::default();
    }

    pub fn target(&self, film: &Film, pick: &Pick, visible: bool) -> (Probe, bool) {
        let survey = &film.survey;
        let mtf = visible && self.metric.is_mtf();
        let detector = film.detector;
        let pixel = if mtf && self.sensor {
            Pixel::Fixed {
                pitch_mm: detector.pitch_mm,
                fill: detector.fill,
            }
        } else {
            Pixel::Optical
        };
        let conditions = Conditions {
            nm: survey.band(pick.channel).nm,
            polarization: survey.key.polarized.then(Default::default),
            z_mm: survey.key.z_mm,
            pixel,
        };
        let [u, v] = pick.uv;
        let point = Probe {
            field: V::new((2. * u - 1.) * survey.key.aspect, 2. * v - 1.),
            conditions,
            frequency: self.cycles,
            angle: if mtf && self.metric == Metric::Vertical {
                90.
            } else {
                0.
            },
            weight: 1.,
        };
        (point, mtf)
    }
    fn width(&self, survey: &Survey) -> f64 {
        self.span_um.unwrap_or_else(|| {
            // About five central Airy diameters across. Fix this reference
            // across wavelengths, even when the central point is blocked.
            let band = survey.band(1);
            let reference = band.fields[band.fields.len() / 2]
                .as_ref()
                .or_else(|| survey.bands.iter().flat_map(|b| &b.fields).flatten().next());
            reference.map_or(50., |m| (12_200. / m.profile.cutoff).clamp(0.01, 1e6))
        })
    }

    pub fn controls(&mut self, ui: &mut Ui, film: &Film) {
        self.metric.menu(ui, film.survey.bands.len() == 3);
        if self.metric == Metric::Spots {
            let mut width = self.width(&film.survey);
            ui.label("Width");
            let speed = (width * 0.012).max(0.0001);
            if ui
                .add(
                    egui::DragValue::new(&mut width)
                        .speed(speed)
                        .range(0.01..=1e6)
                        .suffix(" µm")
                        .max_decimals(3),
                )
                .changed()
            {
                self.span_um = Some(width);
            }
            if ui
                .selectable_label(self.span_um.is_none(), "Auto")
                .clicked()
            {
                self.span_um = None;
            }
            ui.checkbox(&mut self.log, "Log").on_hover_text(
                "Expand faint rings over four decades. Each preview uses its own peak.",
            );
        }
        if self.metric.is_mtf() {
            ui.add(
                egui::DragValue::new(&mut self.cycles)
                    .speed(0.4)
                    .range(0.0..=1e6)
                    .suffix(" lp/mm"),
            );
            ui.checkbox(&mut self.sensor, "Pixel area")
                .on_hover_text("Include the square sensitive area before sampling.");
            let nyquist = 0.5 / film.detector.pitch_mm;
            if self.sensor && self.cycles > nyquist {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Above Nyquist · {nyquist:.2} lp/mm"),
                );
            }
        }
    }

    fn prepare(&mut self, ui: &mut Ui, survey: &Arc<Survey>, channel: usize, plane: usize) -> bool {
        if self.metric != Metric::Spots {
            self.suspend();
            return true;
        }
        let key = Key {
            optics: survey.key.clone(),
            band: channel,
            plane,
            span_um: self.width(survey),
            log: self.log,
        };
        let survey = survey.clone();
        self.job.update(ui.ctx(), key, move |ctx, k, _, cancel| {
            k.texture(ctx, survey.band(k.band), cancel)
        })
    }

    pub fn show(&mut self, ui: &mut Ui, film: &Film, rect: Rect, plane: usize, pick: &mut Pick) {
        let survey = &film.survey;
        let channel = pick.channel;
        if !self.prepare(ui, survey, channel, plane) {
            ui.put(rect, egui::Spinner::new());
            return;
        }
        if self.metric == Metric::Spots
            && let Some(msg) = self.job.error.as_ref()
        {
            ui.put(rect, egui::Label::new(msg));
            return;
        }
        let band = survey.band(channel);
        let n = survey.key.grid;
        let values = self.values(film, channel);
        let scale = Scale::new(self.metric, &values);
        let p = ui.painter_at(rect);
        self.caption(ui, &p, rect, band.nm, &scale);
        let space = rect
            .with_min_y(rect.min.y + 24.)
            .with_max_y(rect.max.y - 20.);
        let step = space.size().min_elem() / n as f32;
        let corner = space.center() - vec2(0.5, 0.5) * (step * n as f32);
        let tile = Tile {
            grid: self,
            band,
            scale,
            n,
        };
        for (k, value) in values.into_iter().enumerate() {
            let column = k % n;
            let row = k / n;
            let rect = Rect::from_min_size(
                corner + vec2(column as f32, row as f32) * step,
                egui::Vec2::splat(step),
            )
            .shrink(1.);
            let response = ui.interact(rect, ui.scope_id().with(("field-tile", k)), Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    true,
                    format!("Field pupil {}, {}", column + 1, row + 1),
                )
            });
            if response.clicked() {
                pick.select(n, k);
            }
            tile.paint(&p, k, rect, value);
            let selected = pick.outside.is_none() && k == pick.knot(n);
            if selected || response.hovered() {
                let color = if selected { GOLD } else { Color32::WHITE };
                p.rect_stroke(rect, 2., (2., color), StrokeKind::Inside);
            }
            response.on_hover_ui(|ui| tile.explain(ui, survey, k, value));
        }
    }

    fn caption(&self, ui: &Ui, painter: &egui::Painter, r: Rect, nm: f64, scale: &Scale) {
        let text = |y, label: String| {
            painter.text(
                pos2(r.center().x, y),
                egui::Align2::CENTER_CENTER,
                label,
                FontId::proportional(12.),
                ui.visuals().text_color(),
            );
        };
        let band = if self.metric == Metric::Color {
            "R ↔ B".to_owned()
        } else {
            format!("{nm:.1} nm")
        };
        text(r.min.y + 11., format!("Object grid   ·   {band}"));
        if self.metric == Metric::Spots {
            text(r.max.y - 10., self.metric.legend().into());
            return;
        }
        let y = r.max.y - 10.;
        let width = (r.width() * 0.28).min(90.);
        let mid = r.center().x;
        for k in 0..32 {
            let t = k as f32 / 32.;
            let v = scale.low + t as f64 * (scale.high - scale.low);
            let top = pos2(mid + width * (t - 0.5), y - 4.);
            painter.rect_filled(
                Rect::from_min_size(top, vec2(width / 32. + 0.5, 8.)),
                0.,
                scale.tint(v),
            );
        }
        for (x, align, value) in [
            (-1., egui::Align2::RIGHT_CENTER, scale.low),
            (1., egui::Align2::LEFT_CENTER, scale.high),
        ] {
            painter.text(
                pos2(mid + x * (width * 0.5 + 5.), y),
                align,
                self.metric.text(value),
                FontId::proportional(11.),
                ui.visuals().text_color(),
            );
        }
    }
}

struct Tile<'a> {
    grid: &'a Grid,
    band: &'a Band,
    scale: Scale,
    n: usize,
}
impl Tile<'_> {
    fn paint(&self, p: &egui::Painter, k: usize, r: Rect, value: Option<f64>) {
        let Some(value) = value else {
            p.rect_filled(r, 2., Color32::from_gray(50));
            p.line_segment([r.left_bottom(), r.right_top()], (1., Color32::GRAY));
            return;
        };
        if let Some(tex) = self
            .grid
            .job
            .result
            .as_ref()
            .filter(|_| self.grid.metric == Metric::Spots)
        {
            // Keep the bilinear texture footprint within its own tile.
            let n = self.n;
            let step = 1. / n as f32;
            let start = pos2((k % n) as f32 * step, (k / n) as f32 * step);
            let uv = Rect::from_min_size(start, vec2(step, step))
                .shrink(0.5 / tex.resolution()[0] as f32);
            p.image(tex.id(), r, uv, Color32::WHITE);
        } else {
            let fill = self.scale.tint(value);
            p.rect_filled(r, 2., fill);
            if r.width() > 56. {
                let ink = if fill.g() > 140 {
                    Color32::BLACK
                } else {
                    Color32::WHITE
                };
                p.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{value:.3}"),
                    FontId::monospace(11.),
                    ink,
                );
            }
        }
        if self.band.fields[k]
            .as_ref()
            .is_some_and(|m| m.profile.stats.aliased())
        {
            p.circle_filled(r.left_top() + vec2(5., 5.), 3., GOLD);
        }
    }

    fn explain(&self, ui: &mut Ui, survey: &Survey, k: usize, value: Option<f64>) {
        let n = self.n;
        let [x, y] = std::array::from_fn(|a| {
            let i = [k % n, k / n][a];
            (i as f64 / (n - 1) as f64 - 0.5) * survey.object[a]
        });
        ui.strong(format!(
            "Object {x:+.3}, {y:+.3} mm · {:.1} nm",
            self.band.nm
        ));
        let Some(m) = self.band.fields[k].as_ref() else {
            ui.label("Blocked pupil · zero throughput");
            return;
        };
        let metric = self.grid.metric;
        if metric != Metric::Spots {
            let label = value.map_or_else(|| "unavailable".to_owned(), |v| metric.text(v));
            ui.label(format!("{} · {label}", metric.legend()));
        }
        if let Some(s) = &self.band.models[WAVE].spots()[k] {
            ui.label(format!(
                "{:.1}% through · sampled Strehl {:.4}",
                100. * s.power(),
                m.profile.strehl
            ));
        }
        ui.label(format!(
            "RMS {:.4} µm · cutoff {:.1} lp/mm",
            m.profile.stats.rms_um, m.profile.cutoff
        ));
        if let Some(focus) = m.focus_mm {
            ui.label(format!("Minimum RMS at {focus:+.5} mm"));
        }
        if m.profile.stats.aliased() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Undersampled pupil · increase Pupil or refocus",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, render};
    use super::*;

    #[test]
    fn field_maps_use_native_pupil_data_and_the_pixel_aperture_in_mm() {
        let (p, photo) = fixture();
        let frame = render(&p, &photo, None);
        let film = &frame.film;
        let mut grid = Grid::default();
        let width = film.detector.pitch_mm * film.detector.fill.sqrt();
        for metric in [Metric::Horizontal, Metric::Vertical] {
            grid.metric = metric;
            grid.cycles = 0.5 / width;
            grid.sensor = false;
            let plain = grid.values(film, 1);
            grid.sensor = true;
            let sensor = grid.values(film, 1);
            for (a, b) in plain.iter().zip(sensor) {
                assert!(a.unwrap() > 0.98);
                assert!((b.unwrap() / a.unwrap() - std::f64::consts::FRAC_2_PI).abs() < 1e-10);
            }
        }
        for (metric, expected) in [
            (Metric::Strehl, 1.),
            (Metric::Error, 0.),
            (Metric::Focus, 0.),
            (Metric::Color, 0.),
            (Metric::Power, 1.),
        ] {
            grid.metric = metric;
            for x in grid.values(film, 0) {
                assert!((x.unwrap() - expected).abs() < 1e-8, "{x:?} vs {expected}");
            }
        }
        grid.cycles = 250.;
        grid.sensor = false;
        grid.metric = Metric::Horizontal;
        let red = grid.values(film, 0)[4].unwrap();
        let blue = grid.values(film, 2)[4].unwrap();
        assert!(
            blue > red + 0.04,
            "longer wavelength should attenuate fine detail · {blue}, {red}"
        );
    }
}
