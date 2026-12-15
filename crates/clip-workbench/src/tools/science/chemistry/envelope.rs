//! Sparse nominal isotope clusters. Carry probability and its first mass
//! moment together so different isotopologues share a weighted centroid.
use super::{ELEMENTS, Ui, accent, nuclides, view};
use crate::tools::cache::Cache;
use egui::{Align2, FontId, Sense, pos2, vec2};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
};
#[derive(Default, Copy, Clone)]
struct Bin {
    p: f64,
    moment: f64,
}
type Peaks = BTreeMap<i32, Bin>;
type Formula = BTreeMap<usize, u64>;
struct Spectrum {
    mono: f64,
    peaks: Peaks,
}
#[derive(Default)]
pub(super) struct Preview {
    data: Cache<Formula, Spectrum>,
}
fn combine(a: &Peaks, b: &Peaks) -> Peaks {
    let mut out = Peaks::new();
    for (&i, x) in a {
        for (&j, y) in b {
            let o = out.entry(i + j).or_default();
            o.p += x.p * y.p;
            o.moment += x.moment * y.p + y.moment * x.p;
        }
    }
    out.retain(|_, v| v.p > 1e-16);
    out
}
fn spectrum(atoms: Formula, cancel: &AtomicBool) -> Result<Spectrum, String> {
    let mut peaks = Peaks::from([(0, Bin { p: 1., moment: 0. })]);
    let mut mono = 0.;
    if atoms.values().sum::<u64>() > 10000 {
        return Err("Isotope preview supports up to 10,000 atoms.".into());
    }
    for (z, mut n) in atoms {
        let rows = nuclides::isotopes(z);
        let Some(base) = rows
            .iter()
            .filter(|i| i.abundance > 0.)
            .max_by(|a, b| a.abundance.total_cmp(&b.abundance))
        else {
            return Err(format!(
                "No natural isotope distribution for {}.",
                ELEMENTS[z - 1].name
            ));
        };
        mono += base.mass * n as f64;
        let total: f64 = rows.iter().map(|r| r.abundance).sum();
        let mut power: Peaks = rows
            .iter()
            .filter(|r| r.abundance > 0.)
            .map(|r| {
                let p = r.abundance / total;
                (
                    r.a as i32 - base.a as i32,
                    Bin {
                        p,
                        moment: p * r.mass,
                    },
                )
            })
            .collect();
        while n != 0 {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            if power.len() > 512 || peaks.len() > 512 {
                return Err("Too many isotope clusters for the preview.".into());
            }
            if n & 1 == 1 {
                peaks = combine(&peaks, &power);
            }
            n >>= 1;
            if n != 0 {
                power = combine(&power, &power);
            }
        }
    }
    Ok(Spectrum { mono, peaks })
}
fn label(i: i32) -> String {
    if i == 0 {
        "M".into()
    } else {
        format!("M{i:+}")
    }
}
impl Preview {
    pub fn show(&mut self, ui: &mut Ui, atoms: &Formula, average: f64) {
        view::panel(ui, |ui| {
            ui.strong("Isotope envelope");
            let Some(s) = self.data.get(ui, false, atoms.clone(), spectrum) else {
                return;
            };
            ui.horizontal_wrapped(|ui| {
                ui.weak("Monoisotopic");
                view::copy(ui, &format!("{:.7} u", s.mono), &format!("{:.7}", s.mono));
                ui.weak(format!("Average {average:.6} u"));
            });
            s.plot(ui);
            ui.weak("Neutral mass · M uses the most abundant isotope of each element. Hover for cluster centroids.");
        });
    }
}
impl Spectrum {
    fn plot(&self, ui: &mut Ui) {
        let max = self.peaks.values().map(|v| v.p).fold(0., f64::max);
        let main: Vec<_> = self
            .peaks
            .iter()
            .filter(|(_, b)| b.p >= max * 0.0001)
            .collect();
        let low = *main[0].0;
        let high = (*main.last().unwrap().0).max(low + 3);
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 176.), Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 4., view::plot_bg(ui));
        let r = rect.shrink2(vec2(6., 24.));
        let step = r.width() / (high - low + 1) as f32;
        let baseline = r.bottom();
        let stride = (56. / step).ceil().max(1.) as i32;
        let ink = ui.visuals().text_color();
        p.hline(r.x_range(), baseline, (1., view::plot_grid(ui)));
        for (&i, b) in main {
            let x = r.left() + step * (0.5 + (i - low) as f32);
            let h = (b.p / max) as f32;
            let y = baseline - (r.height() * h).max(1.);
            p.line_segment(
                [pos2(x, baseline), pos2(x, y)],
                (step.clamp(1., 24.) * 0.65, accent(ui)),
            );
            if (i - low) % stride == 0 {
                p.text(
                    pos2(x, baseline + 12.),
                    Align2::CENTER_CENTER,
                    label(i),
                    FontId::monospace(12.),
                    ink,
                );
                p.text(
                    pos2(x, y - 11.),
                    Align2::CENTER_CENTER,
                    format!("{:.2}%", 100. * b.p),
                    FontId::monospace(12.),
                    ink,
                );
            }
            if response
                .hover_pos()
                .is_some_and(|pos| (pos.x - x).abs() <= step * 0.5)
            {
                response.clone().on_hover_text(format!(
                    "{}   {:.7} u\nProbability {:.5}%\nRelative intensity {:.3}%",
                    label(i),
                    b.moment / b.p,
                    b.p * 100.,
                    100. * h
                ));
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chloroform_has_the_chlorine_ladder() {
        let s = spectrum(
            super::super::formula::parse("CHCl3").unwrap(),
            &false.into(),
        )
        .unwrap();
        assert!((s.mono - 117.91438).abs() < 0.00002);
        assert!((s.peaks[&2].p / s.peaks[&0].p - 0.96).abs() < 0.04);
        assert!(s.peaks[&4].p > s.peaks[&6].p);
        assert!((s.peaks.values().map(|b| b.p).sum::<f64>() - 1.).abs() < 1e-9);
    }
}
