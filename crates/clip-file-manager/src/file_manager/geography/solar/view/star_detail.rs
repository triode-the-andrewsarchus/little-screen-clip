//! Adapt the brightness threshold for instanced photospheres to observed
//! presentation cadence. No GPU readback or per-star CPU sorting.
use super::world::Backdrop;
use clip_geography::sky::{self, catalog::Star};
use egui::Context;

pub(super) fn surface(star: &Star, assets: Option<&sky::Assets>, day: f64) -> [f32; 4] {
    let p = assets
        .map(|a| a.profiles.properties(star))
        .unwrap_or_default();
    let radius = p
        .radius
        .or_else(|| star.estimated_radius_parsecs().map(|r| r / 2.2546e-8))
        .unwrap_or(1.);
    let temp = p
        .temperature
        .or_else(|| star.estimated_temperature())
        .unwrap_or(5772.);
    let mut surface = sky::profiles::surface(star.hip, radius, temp, day);
    if let Some(curve) = star.hip.and_then(|hip| assets?.profiles.periodic.get(&hip)) {
        let delta = curve.magnitude(day) - (curve.bright + curve.faint) * 0.5;
        // Compress the observed flux range for a resolved, auto-exposed disk.
        surface[3] = 10f32.powf(-0.18 * delta).clamp(0.12, 1.45);
        if curve.pulsating {
            surface[1] *= 1. - 0.05 * delta.clamp(-2., 2.);
        }
    } else if star.hip == Some(27989) {
        // Betelgeuse is semiregular. Phase and weights are illustrative.
        let wave = |d: f64| (std::f64::consts::TAU * day / d).sin() as f32;
        surface[3] = 1. + 0.13 * wave(420.) + 0.09 * wave(2200.);
    }
    surface
}

// Mira-like pulsation changes the apparent radius and temperature. The
// visual amplitude is illustrative and much smaller than the flux range.
pub(super) fn pulsation(
    star: &Star,
    assets: Option<&sky::Assets>,
    day: f64,
    radius: &mut f32,
    color: &mut [f32; 3],
) {
    let Some(curve) = star
        .hip
        .and_then(|id| assets?.profiles.periodic.get(&id))
        .filter(|v| v.pulsating)
    else {
        return;
    };
    let wave = (((day - curve.zero) / curve.days) * std::f64::consts::TAU).cos() as f32;
    let strength = (curve.faint - curve.bright).min(6.) / 6.;
    *radius *= 1. - 0.155 * strength * wave;
    color[1] *= 1. + 0.2 * strength * wave;
    color[2] *= 1. + 0.34 * strength * wave;
}

pub(super) fn light_curve(ui: &mut egui::Ui, curve: sky::profiles::LightCurve, day: f64) {
    ui.small(format!(
        "Modeled brightness · {:.2} Hp",
        curve.magnitude(day)
    ));
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.), egui::Sense::hover());
    let plot = rect.shrink(4.);
    let point = |phase: f32| {
        let value = curve.magnitude(curve.zero + f64::from(phase) * curve.days);
        let dim = (value - curve.bright) / (curve.faint - curve.bright).max(1e-5);
        egui::pos2(
            plot.left() + phase * plot.width(),
            plot.top() + dim * plot.height(),
        )
    };
    let line = (0..=96).map(|i| point(i as f32 / 96.)).collect();
    ui.painter().add(egui::Shape::line(
        line,
        egui::Stroke::new(1.5, egui::Color32::from_rgb(145, 202, 246)),
    ));
    let phase = ((day - curve.zero) / curve.days).rem_euclid(1.) as f32;
    ui.painter()
        .circle_filled(point(phase), 3., egui::Color32::WHITE);
}

#[derive(Default)]
pub(in crate::file_manager::geography::solar) struct Budget {
    previous: Option<f64>,
    elapsed: f32,
    frames: u32,
    pressure: f32,
    cutoff: f32,
}

impl Budget {
    pub(super) fn animate(
        &mut self,
        ctx: &Context,
        camera: &super::star_camera::Camera,
        sky: &mut Backdrop,
    ) {
        let active = camera.active();
        if let Some(scene) = &sky.stellar {
            // Expensive static volumes only need a frame when the camera or
            // date changes. The pulse inspector owns its slow rotation clock.
            if scene.focus.system.bodies.iter().any(|b| {
                !matches!(
                    b.kind,
                    sky::stellar::Kind::Shell
                        | sky::stellar::Kind::Magnetar
                        | sky::stellar::Kind::Pulsar
                )
            }) {
                ctx.request_repaint_after_secs(1. / 30.);
            }
            *self = Self::default();
            return;
        }
        let catalog = sky.assets.as_ref().and_then(|a| a.star_catalog());
        let distance = sky.distance_pc();
        if !active || catalog.is_none() || distance >= 1000. {
            // Only schedule idle frames where the disk particles can glint.
            let close_neighbor = camera
                .sight
                .as_ref()
                .and_then(|s| s.object.as_ref()?.galaxy.as_ref())
                .is_some_and(|g| camera.range().is_some_and(|r| r < g.radius * 6.));
            if active
                && ((1000.0..180_000.).contains(&distance) || close_neighbor)
                && catalog.is_some_and(|c| c.deep.volume.disk.is_some())
            {
                ctx.request_repaint_after_secs(1. / 24.);
            }
            *self = Self::default();
            return;
        }
        let (now, refresh) = ctx.input(|input| {
            let hz = input.viewport().monitor_refresh_rate.filter(|&hz| hz > 0.);
            (input.time, hz.map_or(input.predicted_dt, f32::recip))
        });
        let target = refresh.clamp(1.0 / 120.0, 1.0 / 60.0);
        if refresh < 1.0 / 120.0 {
            ctx.request_repaint_after_secs(target);
        } else {
            // Swap interval already limits us to this monitor's refresh rate.
            ctx.request_repaint();
        }
        sky.detail_cutoff = 2.6 + self.observe(now, target);
    }

    fn observe(&mut self, now: f64, target: f32) -> f32 {
        let previous = self.previous.replace(now).unwrap_or(now);
        let dt = (now - previous) as f32;
        if dt > 0.25 {
            // Returning from an idle view should not count as lost frames.
            self.elapsed = 0.0;
            self.frames = 0;
        } else if dt > 0.0 {
            self.elapsed += dt.min(3.0 * target);
            self.frames += 1;
        }
        if self.elapsed >= 0.3 {
            let ratio = self.elapsed / (target * self.frames as f32);
            // Separate thresholds and slower recovery avoid hunting around
            // the frame budget. One slow upload cannot trigger a downgrade.
            if ratio > 1.14 {
                self.pressure = (self.pressure + 1.25).min(12.0);
            } else if ratio < 1.045 {
                self.pressure = (self.pressure - 0.35).max(0.0);
            }
            self.elapsed = 0.0;
            self.frames = 0;
        }
        let blend = 1.0 - (-dt.max(0.0) * 9.0).exp();
        self.cutoff += (self.pressure - self.cutoff) * blend;
        self.cutoff
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolated_hitches_and_idle_time_do_not_drop_detail_but_sustained_load_does() {
        for hz in [60.0, 120.0] {
            let mut budget = Budget::default();
            let mut now = 0.0;
            let target = 1.0 / hz;
            let mut tick = |frames: u32, periods: f32| {
                let mut cutoff = 0.0;
                for _ in 0..frames {
                    now += f64::from(periods * target);
                    cutoff = budget.observe(now, target);
                }
                cutoff
            };
            let base = tick(12, 1.0);
            tick(1, 6.0);
            assert_eq!(tick(45, 1.0), base);
            assert_eq!(tick(1, 400.0), base);
            assert_eq!(tick(4, 2.0), base);
            let loaded = tick(45, 2.0);
            assert!(loaded > base + 0.5);
            assert!(tick(240, 1.0) < loaded);
        }
    }
}
