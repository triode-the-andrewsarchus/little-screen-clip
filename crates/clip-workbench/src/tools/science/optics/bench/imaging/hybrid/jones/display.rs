use super::*;
use crate::tools::science::optics::bench::visual::{log_intensity, phase_color};
use clip_optics::{C, field::jones::Matrix};
use egui::{Color32, ecolor::Hsva};
use image::Rgba;

const TITLES: [&str; 4] = ["S → S", "P → S", "S → P", "P → P"];

impl Drawing {
    fn level(self, x: f64) -> f64 {
        if self.log {
            log_intensity(x, 1e4)
        } else {
            x.max(0.).sqrt()
        }
    }

    fn components(self, ctx: &Context, f: &Focus, cancel: &AtomicBool) -> Result<Gallery, String> {
        let pupil = self.plane == Plane::Pupil;
        let grid = if pupil {
            f.pupil.grid()
        } else {
            f.amplitude.grid()
        };
        let each = |callback: &mut dyn FnMut(Matrix)| {
            if pupil {
                f.pupil.matrices(f.z_mm, f.ideal).for_each(callback);
            } else {
                f.amplitude.matrices().for_each(callback);
            }
        };
        let mut peak = [1e-30_f64; 4];
        each(&mut |m| {
            for (v, z) in peak.iter_mut().zip(m.0) {
                *v = v.max(z.norm_sqr());
            }
        });
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let common = peak.into_iter().fold(0., f64::max);
        let n = grid.side() as u32;
        let mut images = TITLES.map(|name| (name, RgbaImage::new(n, n)));
        let mut k = 0;
        each(&mut |m| {
            for (i, ((_, image), z)) in images.iter_mut().zip(m.0).enumerate() {
                let pixel = if self.phase {
                    Rgba(phase_color(z, common * 1e-18))
                } else {
                    let scale = if self.separate { peak[i] } else { common };
                    maps::gray(self.level(z.norm_sqr() / scale))
                };
                image.put_pixel(k % n, k / n, pixel);
            }
            k += 1;
        });
        Ok(Gallery::from_images(ctx, images))
    }

    pub(super) fn prepare(
        self,
        ctx: &Context,
        f: &Focus,
        m: &Measurement,
        cancel: &AtomicBool,
    ) -> Result<Gallery, String> {
        if self.plane != Plane::Light {
            return self.components(ctx, f, cancel);
        }
        let grid = f.amplitude.grid();
        let peak = m.states.iter().map(|v| v[0]).fold(1e-30, f64::max);
        let total = maps::raster(grid, |i| maps::gray(self.level(m.states[i][0] / peak)));
        let analyzed = maps::raster(grid, |i| {
            maps::gray(self.level(m.response.psf.samples()[i].re * m.response.gain / peak))
        });
        let axis = maps::raster(grid, |i| {
            let [s, q, u, _] = m.states[i];
            let hue = (u.atan2(q) / std::f64::consts::TAU).rem_euclid(1.);
            let saturation = (q.hypot(u) / s.max(1e-30)).clamp(0., 1.);
            Rgba(
                Color32::from(Hsva::new(
                    hue as f32,
                    saturation as f32,
                    self.level(s / peak) as f32,
                    1.,
                ))
                .to_array(),
            )
        });
        let circular = maps::raster(grid, |i| {
            let v = m.states[i][3] / peak;
            let y = (255. * self.level(v.abs()).min(1.)) as u8;
            if v >= 0. {
                Rgba([y, y / 8, 0, 255])
            } else {
                Rgba([0, y / 3, y, 255])
            }
        });
        Ok(Gallery::from_images(
            ctx,
            [
                ("Total · I", total),
                ("Analyzed", analyzed),
                ("Axis · DoLP", axis),
                ("Circular · V", circular),
            ],
        ))
    }
}

fn complex(z: C) -> String {
    if z.norm_sqr() < 1e-36 {
        return "dark".into();
    }
    format!("{:.3e} ∠ {:+.1}°", z.norm(), z.arg().to_degrees())
}

impl Report {
    fn readout(&self, ui: &mut Ui, k: usize) {
        let pupil = self.request.drawing.plane == Plane::Pupil;
        let Some(m) = self.focus.at(pupil, k) else {
            return;
        };
        let [i, q, u, v] = m.transfer(self.request.light);
        let y = self.request.analyzer.basis().analyze([i, q, u, v]);
        ui.horizontal_wrapped(|ui| {
            if pupil {
                let [x, y] = self.focus.pupil.grid().xy(k);
                ui.strong(format!("Pupil Δq ({:+.5}, {:+.5})", -x, -y));
            } else {
                let [x, y] = self.focus.amplitude.grid().xy(k);
                ui.strong(format!("({:+.3}, {:+.3}) µm", 1000. * x, 1000. * y));
            }
            ui.monospace(format!("I {i:.3e}   Q {q:+.3e}   U {u:+.3e}   V {v:+.3e}"));
            ui.label(format!("Analyzed {y:.3e}"));
        });
        ui.collapsing("Local Jones and Mueller matrices", |ui| {
            let s = controls::state([i, q, u, v]);
            let layout = if ui.available_width() < 670. {
                egui::Layout::top_down(egui::Align::LEFT)
            } else {
                egui::Layout::left_to_right(egui::Align::TOP)
            };
            ui.with_layout(layout, |ui| {
                let small = ui.available_width() < 395.;
                ui.vertical(|ui| {
                    ui.set_width(288.);
                    polarization::graphics(ui, s, None);
                    polarization::state(ui, s);
                });
                ui.vertical(|ui| {
                    ui.strong("Jones · amplitude and phase");
                    egui::Grid::new("local-jones").show(ui, |ui| {
                        for (j, z) in m.0.iter().enumerate() {
                            ui.monospace(format!("{}  {}", TITLES[j], complex(*z)));
                            if small || j % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });
                    ui.strong("Mueller · I Q U V");
                    let columns: [_; 4] = std::array::from_fn(|j| {
                        let mut v = [0.; 4];
                        v[j] = 1.;
                        m.transfer(v)
                    });
                    egui::Grid::new("local-mueller")
                        .spacing([5., 2.])
                        .show(ui, |ui| {
                            for r in 0..4 {
                                for c in columns {
                                    ui.monospace(format!("{:+.3e}", c[r]));
                                }
                                ui.end_row();
                            }
                        });
                });
            });
        });
    }
}

impl Session {
    pub(super) fn show(&mut self, ui: &mut Ui, r: &Report, height: f32, zoom: usize) {
        let view = r.request.drawing.plane;
        let p = &r.focus.pupil;
        let measured = &r.measurement.response;
        let n = p.grid().side();
        let warn = p.sampling_risk(r.profile.stats, r.focus.ideal);
        ui.horizontal_wrapped(|ui|{
            ui.strong(format!("Point flux {:.3}%",100.*r.input_flux));
            ui.label(format!("After analyzer {:.3}%",100.*measured.gain));
            if measured.gain>1e-14 {
                ui.label(format!("Relative peak {:.4}",measured.strehl)).on_hover_text("Peak relative to the upper bound for coherent, aligned analyzed amplitudes with this apodization.");
            }
            let text=format!("Pupil averaging loss {:.4}%",100.*p.averaging_loss());
            let color=if warn{ui.visuals().warn_fg_color}else{ui.visuals().weak_text_color()};
            ui.colored_label(color,text).on_hover_text("Unpolarized power lost when different Jones operators fall in the same angular cell. Increase the pupil grid to check convergence.");
        });
        if warn {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Rapid variation within the pupil. Increase the grid and compare the spot and power.",
            );
        }
        let grid = if view == Plane::Pupil {
            p.grid()
        } else {
            r.focus.amplitude.grid()
        };
        let center = (n + 1) * (n / 2);
        let anchor = self.anchor.and_then(|xy| {
            let [x, y] = xy.map(|v| ((n / 2) as f64 + v / grid.pitch_mm()).round());
            let extent = 0.0..n as f64;
            (extent.contains(&x) && extent.contains(&y)).then(|| x as usize + n * y as usize)
        });
        let (hover, clicked) = r
            .gallery
            .tiles(ui, height, zoom, &mut self.selected, anchor);
        if clicked {
            self.anchor = hover.map(|k| grid.xy(k));
        }
        let index = hover.or(anchor).unwrap_or(center);
        r.readout(ui, index);
        ui.horizontal_wrapped(|ui|{
            if self.anchor.is_some() && ui.small_button("Center probe").clicked(){self.anchor=None;}
            ui.weak(match view {
                Plane::Light=>"I and analyzer share a scale. Hue tracks axis, saturation tracks linear fraction. Red is +V, blue is −V.",
                _=>"Input → output in the transported S/P basis. Click to lock a cell. Phase is relative to the geometric piston and tilt reference."
            });
        });
    }

    pub(super) fn details(&self, ui: &mut Ui, r: &Report) {
        let stats = r.profile.stats;
        let step = r.focus.pupil.step_turns();
        let pitch = 1000. * r.focus.amplitude.grid().pitch_mm();
        ui.weak(format!("PSF pitch {pitch:.3} µm · Largest Jones step {step:.3} turns · Geometric path step {:.3} waves · In-cell RMS {:.3} waves", stats.max_step_waves, stats.spread_waves))
            .on_hover_text("The Jones step is the angle between normalized complex operators in adjacent illuminated cells. Whole rotations can be missed. Compare a finer grid.");
        ui.weak("Unit point source · direct transmission · transverse Jones model. Launch and detection use parallel transport to a common plane. Large angles need longitudinal fields.");
        if r.focus.ideal {
            ui.weak("Flat path retains the phase and polarization of coatings and plates.");
        }
    }
}
