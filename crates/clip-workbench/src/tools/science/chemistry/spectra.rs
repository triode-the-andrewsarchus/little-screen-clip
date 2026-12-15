//! NIST Handbook strong lines, wavelengths in air. The absorption view
//! marks possible line locations rather than a radiative-transfer model.
use super::{LazyLock, view};
use egui::{Align2, Color32, FontId, Rect, Sense, Ui, pos2, vec2};

struct Line {
    nm: f64,
    intensity: f32,
    stage: usize,
}
impl Line {
    fn stage(&self) -> &str {
        match self.stage {
            1 => "I",
            2 => "II",
            _ => "?",
        }
    }
    fn energy(&self) -> f64 {
        1239.841984 / self.nm
    }
}
static DATA: LazyLock<[Vec<Line>; 118]> = LazyLock::new(|| {
    let mut rows: [Vec<Line>; 118] = std::array::from_fn(|_| Vec::new());
    for row in include_str!("data/spectra.tsv").lines() {
        let mut f = row.split('\t');
        let z: usize = f.next().unwrap().parse().unwrap();
        rows[z - 1].push(Line {
            nm: f.next().unwrap().parse().unwrap(),
            intensity: f.next().unwrap().parse().unwrap_or_default(),
            stage: f.next().unwrap().parse().unwrap(),
        });
    }
    rows
});

fn color(x: f32) -> Color32 {
    let (r, g, b) = match x {
        v if v < 440. => ((440. - x) / 60., 0., 1.),
        v if v < 490. => (0., (x - 440.) / 50., 1.),
        v if v < 510. => (0., 1., (510. - x) / 20.),
        v if v < 580. => ((x - 510.) / 70., 1., 0.),
        v if v < 645. => (1., (645. - x) / 65., 0.),
        _ => (1., 0., 0.),
    };
    let channel = |value: f32| (255. * value.clamp(0., 1.).powf(0.75)) as u8;
    Color32::from_rgb(channel(r), channel(g), channel(b))
}
#[derive(Default)]
pub(super) struct Spectra {
    absorb: bool,
    stage: usize,
    focus: Option<(usize, f64)>,
}
impl Spectra {
    pub fn show(&mut self, ui: &mut Ui, z: usize) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.absorb, false, "Emission");
            ui.selectable_value(&mut self.absorb, true, "Absorption");
        });
        ui.horizontal_wrapped(|ui| {
            for (i, label) in ["All", "Neutral I", "Ion II"].into_iter().enumerate() {
                if ui.selectable_value(&mut self.stage, i, label).changed() {
                    self.focus = None;
                }
            }
        });
        let mut lines: Vec<_> = DATA[z - 1]
            .iter()
            .filter(|l| self.stage == 0 || self.stage == l.stage)
            .collect();
        if lines.is_empty() {
            ui.weak("No visible strong lines in this NIST selection.");
            return;
        }
        let focus = self.focus.filter(|&(atom, _)| atom == z).map(|(_, n)| n);
        let low = focus.map(|n| (n - 2.).clamp(380., 746.)).unwrap_or(380.);
        let high = if focus.is_some() { low + 4. } else { 750. };
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} strong lines", lines.len()));
            if focus.is_some() {
                if ui.button("Full range").clicked() {
                    self.focus = None;
                }
            } else {
                ui.weak("Click a line to zoom");
            }
        });
        let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 97.), Sense::click());
        let frame = Rect::from_min_max(r.min, r.max - vec2(0., 22.));
        self.paint(ui, frame, &lines, low, high);
        let hovered = response
            .hover_pos()
            .map(|p| egui::remap(p.x as f64, r.left() as f64..=r.right() as f64, low..=high));
        if let Some(at) = hovered.or(focus)
            && let Some(line) = lines
                .iter()
                .filter(|l| (low..=high).contains(&l.nm))
                .min_by(|a, b| (a.nm - at).abs().total_cmp(&(b.nm - at).abs()))
        {
            let x = egui::remap(
                line.nm,
                low..=high,
                frame.left() as f64..=frame.right() as f64,
            ) as f32;
            ui.painter()
                .circle_filled(pos2(x, frame.top() + 3.), 3., Color32::WHITE);
            ui.strong(format!(
                "{} {} · {:.5} nm · ≈ {:.4} eV",
                super::ELEMENTS[z - 1].symbol,
                line.stage(),
                line.nm,
                line.energy()
            ));
            if response.clicked() {
                self.focus = Some((z, line.nm));
            }
        } else {
            ui.weak("Hover for wavelength and photon energy");
        }
        ui.separator();
        if lines.iter().all(|l| l.intensity == 0.) {
            ui.strong("Lines · intensity unavailable");
        } else {
            ui.strong("Strongest listed lines");
        }
        if lines.iter().any(|l| l.stage == 0) {
            ui.weak("? · Ionization stage unavailable");
        }
        lines.sort_by(|a, b| b.intensity.total_cmp(&a.intensity));
        ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = 23.;
            ui.spacing_mut().button_padding.y = 2.;
            ui.spacing_mut().item_spacing.y = 3.;
            egui::Grid::new("line_data")
                .min_col_width(7.)
                .striped(true)
                .show(ui, |ui| {
                    for line in lines.iter().take(10) {
                        let (swatch, _) = ui.allocate_exact_size(vec2(7., 18.), Sense::hover());
                        ui.painter().rect_filled(swatch, 2., color(line.nm as f32));
                        if ui
                            .selectable_label(focus == Some(line.nm), format!("{:.5} nm", line.nm))
                            .clicked()
                        {
                            self.focus = Some((z, line.nm));
                        }
                        ui.label(line.stage());
                        ui.weak(format!("{:.4} eV", line.energy()));
                        view::copy(ui, "Copy nm", &line.nm.to_string());
                        ui.end_row();
                    }
                });
        });
        ui.weak("NIST Handbook · air wavelengths. Brightness and absorption depth are illustrative. Relative intensities depend on excitation.");
    }
    fn paint(&self, ui: &Ui, r: Rect, lines: &[&Line], low: f64, high: f64) {
        let p = ui.painter();
        p.rect_filled(r, 0., Color32::BLACK);
        if self.absorb {
            for i in 0..370 {
                let x = r.left() + r.width() * i as f32 / 370.;
                let nm = egui::lerp(low..=high, i as f64 / 370.);
                p.rect_filled(
                    Rect::from_min_size(pos2(x, r.top()), vec2(r.width() / 370. + 0.5, r.height())),
                    0.,
                    color(nm as f32),
                );
            }
        }
        let max = lines.iter().map(|l| l.intensity).fold(1., f32::max);
        for line in lines.iter().filter(|l| (low..=high).contains(&l.nm)) {
            let x = egui::remap(line.nm, low..=high, r.left() as f64..=r.right() as f64) as f32;
            let intensity = (line.intensity / max).sqrt();
            let ink = if self.absorb {
                Color32::BLACK
            } else {
                color(line.nm as f32).gamma_multiply(0.48 + 0.52 * intensity)
            };
            p.line_segment(
                [pos2(x, r.top()), pos2(x, r.bottom())],
                (1. + intensity * 1.5, ink),
            );
        }
        for (x, n, align) in [
            (r.left(), low, Align2::LEFT_TOP),
            (r.center().x, (low + high) * 0.5, Align2::CENTER_TOP),
            (r.right(), high, Align2::RIGHT_TOP),
        ] {
            p.text(
                pos2(x, r.bottom() + 3.),
                align,
                format!("{n:.1} nm"),
                FontId::proportional(12.),
                ui.visuals().text_color(),
            );
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn visible_hydrogen_and_sodium() {
        assert!(DATA[0].iter().any(|l| l.stage == 1
            && (l.nm - 656.28).abs() < 0.02
            && (l.energy() - 1.889).abs() < 0.002));
        assert!(
            DATA[10]
                .iter()
                .filter(|l| l.stage == 1 && (588.9..589.7).contains(&l.nm))
                .count()
                >= 2
        );
    }
}
