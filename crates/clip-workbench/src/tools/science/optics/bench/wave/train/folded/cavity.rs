//! A plane-wave comparison only applies to a straight pair of partial
//! reflectors. The actual field always comes from the folded Jones solver.
use super::*;
use crate::tools::science::optics::bench::imaging::plots::{AQUA, Chart, GOLD};
use clip_optics::experiment::etalon::Cavity;

struct Scan {
    pair: [usize; 2],
    direction: V,
    cavity: Cavity,
    nm: f64,
    visits: usize,
    reflected: bool,
}

impl Scan {
    fn new(layout: &Layout, p: &Project) -> Option<Self> {
        let s = &p.wave.train.folded;
        if s.visits == 0 || p.scene.iter().filter(|part| !part.muted).count() != 4 {
            return None;
        }
        let direct = layout
            .routes
            .iter()
            .find(|r| p.scene[r.receiver()].kind == Plate)?;
        let [a, b, _] = direct.0.as_slice() else {
            return None;
        };
        let pair = [a.id, b.id];
        let aligned = pair.iter().all(|&id| {
            let part = &p.scene[id];
            part.kind == Splitter && part.tangent().dot(&a.ray.d).abs() < 1e-10
        });
        if !aligned || a.reflect || b.reflect {
            return None;
        }
        Some(Self {
            pair,
            direction: a.ray.d,
            cavity: Cavity {
                mirrors: pair.map(|id| p.scene[id].light.split),
                gap_mm: b.distance,
                coherence: s.coherence,
            },
            nm: p.wave.reference_nm(p.nm),
            visits: s.visits,
            reflected: layout.receiver(s.receiver).ok()? == layout.source,
        })
    }

    fn resonance(&self) -> f64 {
        let half_wave = self.nm * 0.5e-6;
        let order = (self.cavity.gap_mm / half_wave - 0.5).round().max(0.);
        (order + 0.5) * half_wave
    }

    fn offset_nm(&self) -> f64 {
        (self.cavity.gap_mm - self.resonance()) * 1e6
    }

    fn tune(&self, p: &mut Project, offset_nm: f64) {
        let rear = self.pair[1];
        let delta_mm = (offset_nm - self.offset_nm()) * 1e-6;
        p.move_component(rear, p.scene[rear].pos + self.direction * delta_mm);
    }

    fn fractions(&self, gap_mm: f64) -> Option<[f64; 2]> {
        let response = Cavity {
            gap_mm,
            ..self.cavity
        }
        .response(self.nm, self.visits)
        .ok()?;
        Some(if self.reflected {
            [response.reflected, 1. - response.steady_transmission]
        } else {
            [response.transmitted, response.steady_transmission]
        })
    }

    fn plot(&self, ui: &mut Ui) -> Option<f64> {
        let half = 0.25 * self.nm;
        let mut limited = Vec::with_capacity(257);
        let mut steady = Vec::with_capacity(257);
        let center = self.resonance();
        for i in -128..=128 {
            let [a, b] = self.fractions(center + 1e-6 * half * (i as f64 / 128.))?;
            limited.push(100. * a);
            steady.push(100. * b);
        }
        Chart {
            title: if self.reflected {
                "Reflection %"
            } else {
                "Transmission %"
            },
            x: "Gap shift · nm",
            range: [-half, half],
            cursor: Some(self.offset_nm()),
            lines: vec![(GOLD, "Steady", steady), (AQUA, "Limited", limited)],
        }
        .draw_scrub(ui, 164.)
    }

    fn show(&self, ui: &mut Ui, p: &mut Project) {
        let Some([finite, steady]) = self.fractions(self.cavity.gap_mm) else {
            return;
        };
        let [a, b] = self.pair.map(|id| p.scene[id].group);
        let linked = a != 0 && a == b;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Plane wave");
            ui.label(format!("Gap {:.7} mm", self.cavity.gap_mm));
        });
        let tune = ui
            .add_enabled_ui(!linked, |ui| {
                let mut target = self.plot(ui);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Resonate").clicked() {
                        target = Some(0.)
                    }
                    if ui.button("Antiresonate").clicked() {
                        target = Some(0.25 * self.nm)
                    }
                    ui.label(format!("{:+.2} nm", self.offset_nm()));
                });
                target
            })
            .inner;
        if let Some(offset) = tune {
            self.tune(p, offset);
        }
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(
                AQUA,
                format!("{} visits {:.2}%", self.visits, finite * 100.),
            );
            ui.colored_label(GOLD, format!("Steady {:.2}%", steady * 100.));
        });
        if linked {
            ui.weak("Ungroup the mirrors in Section to change their spacing.");
        } else {
            ui.weak("Drag the curve to move the back mirror. The wave image also includes diffraction and clipping.");
        }
    }
}

impl Layout {
    pub(super) fn comparison(&self, ui: &mut Ui, p: &mut Project) {
        if let Some(scan) = Scan::new(self, p) {
            scan.show(ui, p);
            ui.separator();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(p: &Project) -> Option<Scan> {
        let layout = Layout::new(&p.scene, p.wave.train.folded.visits).unwrap();
        Scan::new(&layout, p)
    }

    #[test]
    fn scrubbing_moves_the_rear_mirror_on_the_actual_rotated_axis() {
        let mut p = Project::default();
        Example::FabryPerot.install(&mut p);
        let rotation = nalgebra::Rotation2::new(0.7);
        for part in &mut p.scene {
            part.pos = rotation * part.pos;
            part.angle += 0.7_f64.to_degrees();
        }
        let s = scan(&p).unwrap();
        assert!(s.offset_nm().abs() < 1e-6);
        let x = p.scene[2].pos;
        s.tune(&mut p, 91.);
        assert!((p.scene[2].pos - x - p.scene[0].axis() * 91e-6).norm() < 1e-10);
        let shifted = scan(&p).unwrap();
        assert!((shifted.offset_nm() - 91.).abs() < 1e-6);
        let [_, t] = shifted.fractions(shifted.cavity.gap_mm).unwrap();
        assert!(t < 0.2);
        p.wave.train.folded.receiver = Some(0);
        let [_, r] = scan(&p).unwrap().fractions(shifted.cavity.gap_mm).unwrap();
        assert!((r + t - 1.).abs() < 1e-10);
        p.scene[2].angle += 0.0001;
        assert!(scan(&p).is_none());
    }
}
